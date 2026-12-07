//! Получение метаданных и субтитров YouTube через yt-dlp.
//! Субтитры бесплатны и экономят токены: видео целиком отправляется в ИИ только как запасной вариант.

use serde_json::Value;
use std::path::PathBuf;
use tokio::process::Command;

pub struct VideoInfo {
    pub title: String,
    pub duration_sec: i64,
    pub transcript: Option<String>,
}

fn cmd(ytdlp: &str, proxy: &str) -> Command {
    let mut c = Command::new(ytdlp);
    #[cfg(windows)]
    {
        // Не показывать окно консоли на Windows.
        c.creation_flags(0x0800_0000);
    }
    c.arg("--no-playlist").arg("--no-warnings").arg("--skip-download");
    if !proxy.trim().is_empty() {
        c.arg("--proxy").arg(proxy.trim());
    }
    c.kill_on_drop(true);
    c
}

pub async fn version(ytdlp: &str) -> Result<String, String> {
    let mut c = Command::new(ytdlp);
    #[cfg(windows)]
    {
        c.creation_flags(0x0800_0000);
    }
    let out = c
        .arg("--version")
        .output()
        .await
        .map_err(|e| format!("yt-dlp не найден ({ytdlp}): {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Выбирает дорожку субтитров: ручные в порядке предпочтения языков,
/// затем автоматические на языке оригинала (*-orig), затем автоматические по предпочтению.
fn pick_track(meta: &Value, prefs: &[String]) -> Option<(String, bool)> {
    let manual = meta.get("subtitles").and_then(Value::as_object);
    let auto = meta.get("automatic_captions").and_then(Value::as_object);
    let has = |m: Option<&serde_json::Map<String, Value>>, k: &str| m.map_or(false, |m| m.contains_key(k));

    for p in prefs {
        if has(manual, p) {
            return Some((p.clone(), false));
        }
        // ручные дорожки вида en-US, ru-RU
        if let Some(m) = manual {
            if let Some(k) = m.keys().find(|k| k.starts_with(&format!("{p}-"))) {
                return Some((k.clone(), false));
            }
        }
    }
    if let Some(a) = auto {
        if let Some(k) = a.keys().find(|k| k.ends_with("-orig")) {
            return Some((k.clone(), true));
        }
    }
    for p in prefs {
        if has(auto, p) {
            return Some((p.clone(), true));
        }
    }
    None
}

pub async fn fetch(url: &str, ytdlp: &str, proxy: &str, sub_langs: &str) -> Result<VideoInfo, String> {
    let out = cmd(ytdlp, proxy)
        .arg("-J")
        .arg(url)
        .output()
        .await
        .map_err(|e| format!("Не удалось запустить yt-dlp ({ytdlp}): {e}. Установите yt-dlp или укажите путь в настройках."))?;
    if !out.status.success() {
        return Err(format!(
            "yt-dlp завершился с ошибкой: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let meta: Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("yt-dlp вернул некорректный JSON: {e}"))?;
    let title = meta.get("title").and_then(Value::as_str).unwrap_or("Без названия").to_string();
    let duration_sec = meta.get("duration").and_then(Value::as_f64).unwrap_or(0.0) as i64;

    let prefs: Vec<String> = sub_langs
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let Some((lang, is_auto)) = pick_track(&meta, &prefs) else {
        return Ok(VideoInfo { title, duration_sec, transcript: None });
    };

    let dir: PathBuf = std::env::temp_dir().join(format!(
        "learning-assistant-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    ));
    tokio::fs::create_dir_all(&dir).await.map_err(|e| e.to_string())?;
    let template = dir.join("sub.%(ext)s");

    let mut c = cmd(ytdlp, proxy);
    c.arg(if is_auto { "--write-auto-subs" } else { "--write-subs" })
        .arg("--sub-langs")
        .arg(&lang)
        .arg("--sub-format")
        .arg("vtt")
        .arg("-o")
        .arg(&template)
        .arg(url);
    let res = c.output().await.map_err(|e| e.to_string())?;

    let mut transcript = None;
    if res.status.success() {
        if let Ok(mut rd) = tokio::fs::read_dir(&dir).await {
            while let Ok(Some(entry)) = rd.next_entry().await {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("vtt") {
                    if let Ok(raw) = tokio::fs::read_to_string(&p).await {
                        let text = vtt_to_text(&raw);
                        if !text.trim().is_empty() {
                            transcript = Some(text);
                        }
                    }
                    break;
                }
            }
        }
    }
    let _ = tokio::fs::remove_dir_all(&dir).await;

    Ok(VideoInfo {
        title,
        duration_sec,
        transcript,
    })
}

/// Превращает WebVTT в сплошной текст: убирает таймкоды, теги и повторы строк
/// (автосубтитры YouTube дублируют каждую строку в соседних блоках).
pub fn vtt_to_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() / 3);
    let mut recent: std::collections::VecDeque<String> = std::collections::VecDeque::with_capacity(4);
    let mut in_header = true;
    for line in raw.lines() {
        let line = line.trim();
        if in_header {
            if line.is_empty() {
                in_header = false;
            }
            continue;
        }
        if line.is_empty() || line.contains("-->") || line.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if line.starts_with("NOTE") || line.starts_with("STYLE") {
            continue;
        }
        let clean = strip_tags(line);
        let clean = clean.trim();
        if clean.is_empty() || recent.iter().any(|r| r == clean) {
            continue;
        }
        if recent.len() == 3 {
            recent.pop_front();
        }
        recent.push_back(clean.to_string());
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(clean);
    }
    out
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vtt_dedupes_auto_captions() {
        let raw = "WEBVTT\nKind: captions\nLanguage: en\n\n00:00:00.000 --> 00:00:02.000 align:start\nhello<00:00:01.000><c> world</c>\n\n00:00:02.000 --> 00:00:02.010\nhello world\n\n00:00:02.010 --> 00:00:04.000\nhello world\nthis is SQL &amp; more\n";
        assert_eq!(vtt_to_text(raw), "hello world this is SQL & more");
    }
}
