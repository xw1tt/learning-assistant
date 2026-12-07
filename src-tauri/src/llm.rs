//! Клиенты ИИ-провайдеров: Gemini, OpenRouter, Ollama.
//! Для длинных материалов используется схема «сжать по частям, затем объединить»,
//! чтобы укладываться в контекст локальных моделей.

use crate::db::Settings;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Digest {
    pub title: String,
    pub summary: String,
    pub verdict: String,
    pub verdict_reason: String,
    pub facts: Vec<crate::db::Fact>,
    pub cards: Vec<QA>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct QA {
    pub question: String,
    pub answer: String,
}

pub struct LearnerContext {
    pub skill: Option<crate::db::Skill>,
    pub known_facts: Vec<String>,
    pub language: String,
}

/// Что отдаём модели: готовый текст или ссылку на видео (только Gemini умеет смотреть YouTube напрямую).
pub enum Material<'a> {
    Text { title: &'a str, text: &'a str },
    YoutubeVideo { url: &'a str },
}

fn client(proxy: &str) -> Result<reqwest::Client, String> {
    let mut b = reqwest::Client::builder()
        .timeout(Duration::from_secs(600))
        .connect_timeout(Duration::from_secs(20));
    if !proxy.trim().is_empty() {
        b = b.proxy(reqwest::Proxy::all(proxy.trim()).map_err(|e| format!("Неверный адрес прокси: {e}"))?);
    }
    b.build().map_err(|e| e.to_string())
}

/// Максимальный объём текста за один запрос, символов.
fn max_chars(s: &Settings) -> usize {
    match s.provider.as_str() {
        "gemini" => 1_500_000,
        "openrouter" => 120_000,
        _ => 24_000,
    }
}

const SYSTEM: &str = "Ты помощник для ускоренного обучения. Твоя задача: убрать воду, рекламу, повторы и \
очевидные вещи, оставить только новое и полезное для ученика. Пиши кратко и по делу. \
Отвечай строго одним JSON-объектом без пояснений и без markdown-обёртки.";

fn digest_prompt(ctx: &LearnerContext, title: &str) -> String {
    let mut p = String::new();
    if let Some(s) = &ctx.skill {
        p.push_str(&format!("Навык ученика: {}.\n", s.name));
        if !s.level.trim().is_empty() {
            p.push_str(&format!("Текущий уровень: {}.\n", s.level));
        }
        if !s.goal.trim().is_empty() {
            p.push_str(&format!("Цель: {}.\n", s.goal));
        }
    }
    if !ctx.known_facts.is_empty() {
        p.push_str("Ученик УЖЕ знает следующее, не повторяй эти факты и не делай по ним карточки:\n");
        for f in &ctx.known_facts {
            p.push_str("- ");
            p.push_str(f);
            p.push('\n');
        }
    }
    if !title.is_empty() {
        p.push_str(&format!("Материал: «{title}».\n"));
    }
    p.push_str(&format!(
        r#"Язык ответа: {lang}.
Верни JSON такого вида:
{{
  "title": "короткое понятное название материала",
  "summary": "конспект в markdown: 5-12 пунктов, только суть, с примерами кода или формулами, если они важны",
  "verdict": "watch | skim | skip",
  "verdict_reason": "одно предложение: стоит ли тратить время на оригинал с учётом уровня и цели ученика, и какие части смотреть",
  "facts": [{{"text": "один конкретный новый факт или приём", "importance": "high | medium | low"}}],
  "cards": [{{"question": "вопрос для самопроверки", "answer": "краткий точный ответ"}}]
}}
Правила: facts от 3 до 15, только действительно полезное. cards от 3 до 12, каждая проверяет одну мысль, \
вопросы на понимание и применение, а не на запоминание формулировок. Если материал пустой или бесполезный, \
верни verdict "skip" и пустые списки."#,
        lang = ctx.language
    ));
    p
}

/// Главная функция: делает выжимку материала.
pub async fn digest(s: &Settings, ctx: &LearnerContext, material: Material<'_>) -> Result<Digest, String> {
    let http = client(&s.proxy)?;
    match material {
        Material::YoutubeVideo { url } => {
            if s.provider != "gemini" {
                return Err("У видео нет субтитров. Смотреть видео напрямую умеет только Gemini: выберите его в настройках.".into());
            }
            let prompt = digest_prompt(ctx, "");
            let parts = vec![json!({"fileData": {"fileUri": url}}), json!({"text": prompt})];
            let raw = gemini(&http, s, SYSTEM, parts, true).await?;
            parse_digest(&raw)
        }
        Material::Text { title, text } => {
            let limit = max_chars(s);
            let body: String = if text.chars().count() > limit {
                condense(&http, s, ctx, text, limit).await?
            } else {
                text.to_string()
            };
            let prompt = format!("{}\n\n=== МАТЕРИАЛ ===\n{}", digest_prompt(ctx, title), body);
            let raw = complete(&http, s, SYSTEM, &prompt, true).await?;
            parse_digest(&raw)
        }
    }
}

/// Сжимает слишком длинный текст: делит на части и из каждой извлекает конспект.
async fn condense(http: &reqwest::Client, s: &Settings, ctx: &LearnerContext, text: &str, limit: usize) -> Result<String, String> {
    let chunk = (limit * 3 / 4).max(4_000);
    let chars: Vec<char> = text.chars().collect();
    let mut notes = String::new();
    let total = chars.len().div_ceil(chunk);
    for (i, piece) in chars.chunks(chunk).enumerate() {
        let piece: String = piece.iter().collect();
        let prompt = format!(
            "Это часть {} из {} длинного учебного материала. Выпиши подробный конспект этой части на языке «{}»: \
все конкретные факты, определения, приёмы, примеры кода. Без вступлений и воды.\n\n{}",
            i + 1,
            total,
            ctx.language,
            piece
        );
        let part = complete(http, s, "Ты аккуратно конспектируешь учебные материалы.", &prompt, false).await?;
        notes.push_str(&format!("\n\n## Часть {}\n{}", i + 1, part.trim()));
    }
    // Если даже конспекты не влезают, обрезаем: лучше потерять хвост, чем упасть.
    Ok(notes.chars().take(limit).collect())
}

async fn complete(http: &reqwest::Client, s: &Settings, system: &str, prompt: &str, json_mode: bool) -> Result<String, String> {
    match s.provider.as_str() {
        "gemini" => gemini(http, s, system, vec![json!({"text": prompt})], json_mode).await,
        "openrouter" => openrouter(http, s, system, prompt).await,
        "ollama" => ollama(s, system, prompt, json_mode).await,
        other => Err(format!("Неизвестный провайдер: {other}")),
    }
}

async fn gemini(http: &reqwest::Client, s: &Settings, system: &str, parts: Vec<Value>, json_mode: bool) -> Result<String, String> {
    match gemini_once(http, s, s.gemini_model.trim(), system, parts.clone(), json_mode).await {
        // Google снимает старые модели и в тексте ошибки называет замену: пробуем её один раз.
        Err(err) if err.starts_with("Gemini 404") => match suggested_model(&err) {
            Some(m) if m != s.gemini_model.trim() => gemini_once(http, s, &m, system, parts, json_mode)
                .await
                .map_err(|e2| format!("{err}\nПопытка с {m}: {e2}")),
            _ => Err(err),
        },
        other => other,
    }
}

/// Достаёт имя модели из фразы вида «use models/gemini-3.5-flash-lite for ...».
fn suggested_model(err: &str) -> Option<String> {
    let i = err.find("models/")?;
    let rest = &err[i + "models/".len()..];
    // первое упоминание — это снятая модель, ищем следующее
    let j = rest.find("models/")?;
    let name: String = rest[j + "models/".len()..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '.' || *c == '_')
        .collect();
    let name = name.trim_end_matches('.').to_string();
    (!name.is_empty()).then_some(name)
}

async fn gemini_once(
    http: &reqwest::Client,
    s: &Settings,
    model: &str,
    system: &str,
    parts: Vec<Value>,
    json_mode: bool,
) -> Result<String, String> {
    if s.gemini_api_key.trim().is_empty() {
        return Err("Не указан ключ Gemini API (Настройки).".into());
    }
    // Перегрузка (429/500/503) у Google обычно проходит за секунды: повторяем с паузой.
    let delays = [3u64, 8, 20];
    let mut attempt = 0;
    loop {
        match gemini_request(http, s, model, system, &parts, json_mode).await {
            Err(err) if attempt < delays.len() && is_transient(&err) => {
                tokio::time::sleep(Duration::from_secs(delays[attempt])).await;
                attempt += 1;
            }
            other => return other,
        }
    }
}

fn is_transient(err: &str) -> bool {
    ["429", "500", "502", "503", "504", "превышено время"].iter().any(|c| err.contains(c))
}

async fn gemini_request(
    http: &reqwest::Client,
    s: &Settings,
    model: &str,
    system: &str,
    parts: &[Value],
    json_mode: bool,
) -> Result<String, String> {
    let url = format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent");
    let mut cfg = json!({"temperature": 0.3});
    if json_mode {
        cfg["responseMimeType"] = json!("application/json");
    }
    let body = json!({
        "systemInstruction": {"parts": [{"text": system}]},
        "contents": [{"role": "user", "parts": parts}],
        "generationConfig": cfg
    });
    let resp = http
        .post(url)
        .header("x-goog-api-key", s.gemini_api_key.trim())
        .json(&body)
        .send()
        .await
        .map_err(|e| net_err("Gemini", e))?;
    let status = resp.status();
    let v: Value = resp.json().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        let msg = v.pointer("/error/message").and_then(Value::as_str).unwrap_or("неизвестная ошибка");
        return Err(format!("Gemini {status}: {msg}"));
    }
    let text: String = v
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
        .map(|ps| ps.iter().filter_map(|p| p.get("text").and_then(Value::as_str)).collect())
        .unwrap_or_default();
    if text.is_empty() {
        let reason = v.pointer("/candidates/0/finishReason").and_then(Value::as_str).unwrap_or("пустой ответ");
        return Err(format!("Gemini не вернул текст ({reason})"));
    }
    Ok(text)
}

async fn openrouter(http: &reqwest::Client, s: &Settings, system: &str, prompt: &str) -> Result<String, String> {
    if s.openrouter_api_key.trim().is_empty() {
        return Err("Не указан ключ OpenRouter (Настройки).".into());
    }
    let body = json!({
        "model": s.openrouter_model.trim(),
        "temperature": 0.3,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": prompt}
        ]
    });
    let resp = http
        .post("https://openrouter.ai/api/v1/chat/completions")
        .bearer_auth(s.openrouter_api_key.trim())
        .header("X-Title", "Learning Assistant")
        .json(&body)
        .send()
        .await
        .map_err(|e| net_err("OpenRouter", e))?;
    let status = resp.status();
    let v: Value = resp.json().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        let msg = v.pointer("/error/message").and_then(Value::as_str).unwrap_or("неизвестная ошибка");
        return Err(format!("OpenRouter {status}: {msg}"));
    }
    v.pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "OpenRouter вернул пустой ответ".into())
}

async fn ollama(s: &Settings, system: &str, prompt: &str, json_mode: bool) -> Result<String, String> {
    let base = s.ollama_url.trim().trim_end_matches('/');
    let mut body = json!({
        "model": s.ollama_model.trim(),
        "stream": false,
        "options": {"temperature": 0.3, "num_ctx": 16384},
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": prompt}
        ]
    });
    if json_mode {
        body["format"] = json!("json");
    }
    // Локальный сервер: прокси не нужен.
    let local = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(1800))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = local
        .post(format!("{base}/api/chat"))
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Ollama недоступна по адресу {base}. Запущена ли она? ({e})"))?;
    let status = resp.status();
    let v: Value = resp.json().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        let msg = v.get("error").and_then(Value::as_str).unwrap_or("неизвестная ошибка");
        return Err(format!("Ollama {status}: {msg}"));
    }
    v.pointer("/message/content")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "Ollama вернула пустой ответ".into())
}

fn net_err(who: &str, e: reqwest::Error) -> String {
    if e.is_timeout() {
        format!("{who}: превышено время ожидания")
    } else if e.is_connect() {
        format!("{who}: нет соединения. Если сервис недоступен в вашем регионе, укажите прокси в настройках. ({e})")
    } else {
        format!("{who}: {e}")
    }
}

/// Достаёт JSON из ответа модели, даже если он обёрнут в ```json или окружён текстом.
pub fn parse_digest(raw: &str) -> Result<Digest, String> {
    let start = raw.find('{');
    let end = raw.rfind('}');
    let slice = match (start, end) {
        (Some(a), Some(b)) if b > a => &raw[a..=b],
        _ => return Err(format!("Модель вернула не JSON: {}", raw.chars().take(300).collect::<String>())),
    };
    let mut d: Digest = serde_json::from_str(slice).map_err(|e| format!("Не удалось разобрать ответ модели: {e}"))?;
    d.verdict = match d.verdict.trim().to_lowercase().as_str() {
        v @ ("watch" | "skim" | "skip") => v.to_string(),
        _ => "skim".to_string(),
    };
    d.facts.retain(|f| !f.text.trim().is_empty());
    d.cards.retain(|c| !c.question.trim().is_empty() && !c.answer.trim().is_empty());
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_suggested_model() {
        let err = "Gemini 404 Not Found: This model models/gemini-2.5-flash is no longer available to new users. Please update your code to use models/gemini-3.5-flash-lite for the latest features.";
        assert_eq!(suggested_model(err).as_deref(), Some("gemini-3.5-flash-lite"));
        assert_eq!(suggested_model("Gemini 404: models/x gone"), None);
    }

    #[test]
    fn parses_fenced_json() {
        let raw = "```json\n{\"title\":\"T\",\"summary\":\"- a\",\"verdict\":\"SKIP\",\"facts\":[{\"text\":\"f\"}],\"cards\":[{\"question\":\"q\",\"answer\":\"a\"},{\"question\":\"\",\"answer\":\"x\"}]}\n```";
        let d = parse_digest(raw).unwrap();
        assert_eq!(d.verdict, "skip");
        assert_eq!(d.facts.len(), 1);
        assert_eq!(d.cards.len(), 1);
    }
}
