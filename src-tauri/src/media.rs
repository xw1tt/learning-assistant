//! Локальные видео курсов: ffmpeg вынимает звук, затем расшифровка
//! локальным Whisper (whisper.cpp) или загрузка звука в Gemini.

use std::path::{Path, PathBuf};
use tokio::process::Command;

pub const VIDEO_EXT: &[&str] = &["mp4", "mkv", "webm", "mov", "avi", "m4v", "mp3", "m4a", "wav", "ogg", "flac"];

fn command(program: &str) -> Command {
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        c.creation_flags(0x0800_0000);
    }
    c.kill_on_drop(true);
    c
}

pub fn temp_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "learning-assistant-{tag}-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    ))
}

/// Извлекает звук. Для Gemini: сжатый mp3 (около 14 МБ в час), для Whisper: wav 16 кГц.
/// Возвращает путь к файлу и длительность в секундах.
pub async fn extract_audio(ffmpeg: &str, input: &Path, dir: &Path, for_whisper: bool) -> Result<(PathBuf, i64), String> {
    tokio::fs::create_dir_all(dir).await.map_err(|e| e.to_string())?;
    let out = dir.join(if for_whisper { "audio.wav" } else { "audio.mp3" });
    let mut c = command(ffmpeg);
    c.arg("-y").arg("-hide_banner").arg("-i").arg(input).arg("-vn").arg("-ac").arg("1").arg("-ar").arg("16000");
    if for_whisper {
        c.arg("-c:a").arg("pcm_s16le");
    } else {
        c.arg("-c:a").arg("libmp3lame").arg("-b:a").arg("32k");
    }
    c.arg(&out);
    let res = c
        .output()
        .await
        .map_err(|e| format!("ffmpeg не найден ({ffmpeg}): {e}. Установите: winget install --id Gyan.FFmpeg -e"))?;
    let stderr = String::from_utf8_lossy(&res.stderr);
    if !res.status.success() {
        let tail: String = stderr.lines().rev().take(3).collect::<Vec<_>>().join(" | ");
        return Err(format!("ffmpeg не смог извлечь звук: {tail}"));
    }
    Ok((out, parse_duration(&stderr)))
}

fn parse_duration(ffmpeg_stderr: &str) -> i64 {
    // "  Duration: 00:12:34.56, start: ..."
    ffmpeg_stderr
        .lines()
        .find_map(|l| l.trim().strip_prefix("Duration: "))
        .and_then(|rest| rest.split(',').next())
        .and_then(|hms| {
            let p: Vec<f64> = hms.split(':').filter_map(|x| x.trim().parse().ok()).collect();
            (p.len() == 3).then(|| (p[0] * 3600.0 + p[1] * 60.0 + p[2]) as i64)
        })
        .unwrap_or(0)
}

/// Расшифровка локальным whisper.cpp (whisper-cli). Полностью офлайн.
pub async fn whisper(cli: &str, model: &str, wav: &Path, dir: &Path) -> Result<String, String> {
    if model.trim().is_empty() {
        return Err("Не указан файл модели Whisper (Настройки → Локальные видео).".into());
    }
    let base = dir.join("transcript");
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8);
    let res = command(cli)
        .arg("-m")
        .arg(model.trim())
        .arg("-f")
        .arg(wav)
        .arg("-l")
        .arg("auto")
        .arg("-t")
        .arg(threads.to_string())
        .arg("-otxt")
        .arg("-of")
        .arg(&base)
        .output()
        .await
        .map_err(|e| format!("whisper-cli не найден ({cli}): {e}"))?;
    if !res.status.success() {
        let err = String::from_utf8_lossy(&res.stderr);
        let tail: String = err.lines().rev().take(3).collect::<Vec<_>>().join(" | ");
        return Err(format!("Whisper завершился с ошибкой: {tail}"));
    }
    let text = tokio::fs::read_to_string(base.with_extension("txt")).await.map_err(|e| e.to_string())?;
    Ok(text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" "))
}

/// Все видеофайлы в папке (рекурсивно), отсортированные по имени: так сохраняется порядок уроков.
pub fn list_videos(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p
                .extension()
                .and_then(|x| x.to_str())
                .map(|x| VIDEO_EXT.contains(&x.to_lowercase().as_str()))
                .unwrap_or(false)
            {
                out.push(p);
            }
        }
    }
    out.sort_by(|a, b| natural_key(a).cmp(&natural_key(b)));
    out
}

/// «Урок 2» раньше «Урок 10».
fn natural_key(p: &Path) -> Vec<(String, u64)> {
    let s = p.to_string_lossy().to_lowercase();
    let mut out = Vec::new();
    let mut text = String::new();
    let mut num = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            num.push(ch);
        } else {
            if !num.is_empty() {
                out.push((std::mem::take(&mut text), num.parse().unwrap_or(0)));
                num.clear();
            }
            text.push(ch);
        }
    }
    out.push((text, num.parse().unwrap_or(0)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_ffmpeg_duration() {
        assert_eq!(parse_duration("  Duration: 01:02:03.50, start: 0.000000, bitrate: 1 kb/s"), 3723);
    }
    #[test]
    fn natural_order() {
        let mut v = vec![PathBuf::from("Урок 10.mp4"), PathBuf::from("Урок 2.mp4")];
        v.sort_by(|a, b| natural_key(a).cmp(&natural_key(b)));
        assert_eq!(v[0], PathBuf::from("Урок 2.mp4"));
    }
}
