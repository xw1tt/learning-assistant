//! Локальный мост для расширения браузера: принимает открытые вкладки по адресу http://127.0.0.1:47821.
//! Слушает только локальный интерфейс и требует секретный токен из настроек.

use serde::Deserialize;
use std::io::Read;
use tauri::{AppHandle, Emitter};

pub const PORT: u16 = 47821;

#[derive(Deserialize)]
struct Tab {
    url: String,
    #[serde(default)]
    title: String,
}

#[derive(Deserialize)]
struct Payload {
    tabs: Vec<Tab>,
}

/// Ссылки, которые имеет смысл разбирать: обычные веб-страницы, кроме служебных и поисковых.
pub fn is_learnable(url: &str) -> bool {
    let u = url.to_lowercase();
    if !(u.starts_with("http://") || u.starts_with("https://")) {
        return false;
    }
    const SKIP: &[&str] = &[
        "://localhost", "://127.0.0.1", "google.com/search", "yandex.ru/search", "ya.ru/search", "bing.com/search",
        "duckduckgo.com/?", "mail.google.com", "mail.yandex", "web.telegram.org", "accounts.google.com",
        "youtube.com/results", "youtube.com/feed", "chatgpt.com", "claude.ai", "gemini.google.com",
        "aistudio.google.com", "github.com/settings", "/login", "/signin", "/auth",
    ];
    if SKIP.iter().any(|s| u.contains(s)) {
        return false;
    }
    // Главная YouTube и каналы без конкретного видео
    if u.contains("youtube.com") && !(u.contains("watch?v=") || u.contains("/shorts/") || u.contains("/live/")) {
        return false;
    }
    true
}

/// Убирает метки отслеживания и время в YouTube, чтобы одна и та же ссылка не попадала дважды.
pub fn normalize_url(url: &str) -> String {
    let url = url.trim();
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, q),
        None => return url.trim_end_matches('/').to_string(),
    };
    let query = query.split('#').next().unwrap_or("");
    let is_yt = base.contains("youtube.com");
    let kept: Vec<&str> = query
        .split('&')
        .filter(|kv| {
            let k = kv.split('=').next().unwrap_or("");
            if is_yt {
                k == "v" || k == "list"
            } else {
                !(k.starts_with("utm_") || k == "fbclid" || k == "gclid" || k == "yclid" || k == "ref")
            }
        })
        .collect();
    if kept.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", kept.join("&"))
    }
}

pub fn start(app: AppHandle) -> Result<(), String> {
    let server = tiny_http::Server::http(("127.0.0.1", PORT)).map_err(|e| format!("Порт {PORT} занят: {e}"))?;
    std::thread::spawn(move || {
        for mut req in server.incoming_requests() {
            let cors = [
                tiny_http::Header::from_bytes("Access-Control-Allow-Origin", "*").unwrap(),
                tiny_http::Header::from_bytes("Access-Control-Allow-Headers", "Content-Type, X-Token").unwrap(),
                tiny_http::Header::from_bytes("Access-Control-Allow-Methods", "GET, POST, OPTIONS").unwrap(),
                tiny_http::Header::from_bytes("Content-Type", "application/json; charset=utf-8").unwrap(),
            ];
            let respond = |req: tiny_http::Request, code: u16, body: String| {
                let mut r = tiny_http::Response::from_string(body).with_status_code(code);
                for h in cors.iter().cloned() {
                    r.add_header(h);
                }
                let _ = req.respond(r);
            };
            let method = req.method().clone();
            let path = req.url().to_string();
            match (method, path.as_str()) {
                (tiny_http::Method::Options, _) => respond(req, 204, String::new()),
                (tiny_http::Method::Get, "/ping") => {
                    respond(req, 200, format!("{{\"app\":\"learning-assistant\",\"version\":\"{}\"}}", env!("CARGO_PKG_VERSION")))
                }
                (tiny_http::Method::Post, "/tabs") => {
                    let token = req
                        .headers()
                        .iter()
                        .find(|h| h.field.equiv("X-Token"))
                        .map(|h| h.value.as_str().to_string())
                        .unwrap_or_default();
                    let expected = crate::with_db(&app, crate::db::load_settings).map(|s| s.bridge_token).unwrap_or_default();
                    if expected.is_empty() || token != expected {
                        respond(req, 401, "{\"error\":\"Неверный токен. Скопируйте его из Настроек приложения.\"}".into());
                        continue;
                    }
                    let mut body = String::new();
                    if req.as_reader().take(2_000_000).read_to_string(&mut body).is_err() {
                        respond(req, 400, "{\"error\":\"bad body\"}".into());
                        continue;
                    }
                    let Ok(payload) = serde_json::from_str::<Payload>(&body) else {
                        respond(req, 400, "{\"error\":\"bad json\"}".into());
                        continue;
                    };
                    let (added, skipped) = crate::receive_tabs(&app, payload.tabs.into_iter().map(|t| (t.url, t.title)).collect());
                    let _ = app.emit("inbox-updated", added);
                    respond(req, 200, format!("{{\"added\":{added},\"skipped\":{skipped}}}"));
                }
                _ => respond(req, 404, "{\"error\":\"not found\"}".into()),
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_and_normalizes() {
        assert!(is_learnable("https://www.youtube.com/watch?v=abc&t=10s"));
        assert!(!is_learnable("https://www.youtube.com/"));
        assert!(!is_learnable("chrome://extensions"));
        assert!(!is_learnable("https://www.google.com/search?q=sql"));
        assert!(is_learnable("https://habr.com/ru/articles/123/"));
        assert_eq!(normalize_url("https://www.youtube.com/watch?v=abc&t=10s&pp=x"), "https://www.youtube.com/watch?v=abc");
        assert_eq!(normalize_url("https://habr.com/a/?utm_source=x&id=2#top"), "https://habr.com/a/?id=2");
        assert_eq!(normalize_url("https://habr.com/a/"), "https://habr.com/a");
    }
}
