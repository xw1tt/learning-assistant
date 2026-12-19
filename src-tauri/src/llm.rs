//! Клиенты ИИ-провайдеров: Gemini, OpenRouter, Ollama.
//! Для длинных материалов используется схема «сжать по частям, затем объединить»,
//! чтобы укладываться в контекст локальных моделей.

use crate::db::{Chapter, NewFact, Settings};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Digest {
    pub title: String,
    pub topic: String,
    pub summary: String,
    pub verdict: String,
    pub verdict_reason: String,
    pub chapters: Vec<Chapter>,
    pub facts: Vec<NewFact>,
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
    pub topics: Vec<String>,
    /// Подсказка для темы (например, название курса или папки)
    pub topic_hint: String,
    pub language: String,
}

/// Что отдаём модели.
pub enum Material<'a> {
    Text { title: &'a str, text: &'a str },
    /// Только Gemini умеет смотреть YouTube напрямую. duration_sec = 0, если длительность неизвестна.
    YoutubeVideo { url: &'a str, duration_sec: i64 },
    /// Файл, загруженный в Gemini Files API (аудио локального видео)
    GeminiFile { title: &'a str, uri: &'a str, mime: &'a str, duration_sec: i64 },
    /// Книга: главы целиком
    Book { title: &'a str, chapters: &'a [(String, String)] },
}

/// Полный текст ошибки вместе с причинами: reqwest сам по себе пишет только «error sending request».
pub fn err_chain(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut cur = e.source();
    while let Some(src) = cur {
        let t = src.to_string();
        if !out.contains(&t) {
            out.push_str(": ");
            out.push_str(&t);
        }
        cur = src.source();
    }
    out
}

/// Клиент без какого-либо прокси (ни из настроек, ни системного).
pub fn direct_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .connect_timeout(Duration::from_secs(20))
        .no_proxy()
        .user_agent(UA)
        .build()
        .map_err(|e| e.to_string())
}

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";

pub fn client(proxy: &str) -> Result<reqwest::Client, String> {
    let mut b = reqwest::Client::builder()
        .timeout(Duration::from_secs(900))
        .connect_timeout(Duration::from_secs(20))
        .user_agent(UA);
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
очевидные вещи, но сохранить всё содержательное: идеи, объяснения, приёмы, примеры, цифры, код. \
Пиши плотно и по делу, без пересказа ради пересказа. Объём выжимки соответствует объёму полезного \
в материале: длинный насыщенный материал даёт подробный конспект, а не пару общих фраз. \
Отвечай строго одним JSON-объектом без пояснений и без markdown-обёртки.";

/// Сколько символов текста примерно соответствует минуте речи или чтения.
const CHARS_PER_MINUTE: f64 = 1_000.0;

/// Выше этого объёма текст сначала подробно конспектируется по частям, а итог собирается из конспектов.
/// Иначе модель на длинном входе пишет такую же короткую выжимку, как на коротком.
const DEEP_PASS_CHARS: usize = 40_000;
/// Размер части при подробном конспектировании.
const DEEP_PART_CHARS: usize = 25_000;

/// Сколько чего просить у модели в зависимости от объёма материала и выбранной глубины.
#[derive(Debug, Clone, PartialEq)]
pub struct Budget {
    /// Оценка объёма в минутах. None — неизвестно (видео без длительности).
    pub minutes: Option<f64>,
    pub points: (usize, usize),
    pub facts: (usize, usize),
    pub cards: (usize, usize),
    /// Конспект с разделами по ходу материала вместо одного списка
    pub sections: bool,
}

fn depth_factor(depth: &str) -> f64 {
    match depth {
        "brief" => 0.5,
        "deep" => 1.6,
        _ => 1.0,
    }
}

fn range(target: f64, min: usize, max: usize) -> (usize, usize) {
    let t = target.round().clamp(min as f64, max as f64);
    let lo = ((t * 0.75).round() as usize).max(min.min(3));
    let hi = ((t * 1.25).round() as usize).max(lo + 1);
    (lo, hi)
}

pub fn budget(depth: &str, minutes: Option<f64>) -> Budget {
    let k = depth_factor(depth);
    // Неизвестную длительность считаем средней, а в промпте просим модель подстроиться самой.
    let m = minutes.unwrap_or(30.0).max(1.0);
    Budget {
        minutes,
        points: range((5.0 + m * 0.5) * k, 4, 90),
        facts: range((4.0 + m * 0.7) * k, 3, 120),
        cards: range((3.0 + m * 0.4) * k, 3, 60),
        sections: depth != "brief" && m >= 15.0,
    }
}

fn minutes_of_chars(chars: usize) -> f64 {
    chars as f64 / CHARS_PER_MINUTE
}

fn minutes_of_secs(sec: i64) -> Option<f64> {
    (sec > 0).then(|| sec as f64 / 60.0)
}

fn learner_block(ctx: &LearnerContext) -> String {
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
    p
}

fn digest_prompt(ctx: &LearnerContext, title: &str, book: bool, b: &Budget) -> String {
    let mut p = learner_block(ctx);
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
    if ctx.topics.is_empty() {
        p.push_str("Тем у ученика пока нет.\n");
    } else {
        p.push_str(&format!("Существующие темы ученика: {}.\n", ctx.topics.join("; ")));
    }
    if !ctx.topic_hint.trim().is_empty() {
        p.push_str(&format!("Подсказка для темы: материал из «{}».\n", ctx.topic_hint.trim()));
    }
    let chapters = if book {
        r#"
  "chapters": [{"title": "название главы", "verdict": "read | skim | skip", "reason": "зачем читать или почему можно пропустить"}],"#
    } else {
        ""
    };
    p.push_str(&format!(
        r#"Язык ответа: {lang}.
Верни JSON такого вида:
{{
  "title": "короткое понятное название материала",
  "topic": "тема, к которой относится материал",
  "summary": "конспект в markdown (правила ниже)",
  "verdict": "watch | skim | skip",
  "verdict_reason": "одно предложение: стоит ли тратить время на оригинал с учётом уровня и цели ученика, и какие части смотреть",{chapters}
  "facts": [{{"text": "один конкретный новый факт или приём", "importance": "high | medium | low"}}],
  "cards": [{{"question": "вопрос для самопроверки", "answer": "краткий точный ответ"}}]
}}
Правила для topic: это широкая тема на 1-3 слова, в которую со временем попадут десятки материалов \
(например «Алгоритмы», «Оконные функции SQL», «Индексы БД»), а не название конкретного видео. \
Если материал подходит к существующей теме, верни её название в точности. Новую тему создавай, только если ни одна не подходит.
Правила для summary: {summary_rule}
Правила для facts: от {f0} до {f1}. Каждый факт конкретный и самодостаточный (понятен без материала): \
определение, приём, правило, нюанс, типичная ошибка, цифра, пример. Без общих фраз вроде «автор рассказывает о ...».
Правила для cards: от {c0} до {c1}, каждая проверяет одну мысль, вопросы на понимание и применение, \
а не на запоминание формулировок; покрывай весь материал, а не только начало.
{size_rule}
Если материал пустой или бесполезный, верни verdict "skip" и пустые списки."#,
        lang = ctx.language,
        summary_rule = summary_rule(b, book),
        size_rule = size_rule(b),
        f0 = b.facts.0,
        f1 = b.facts.1,
        c0 = b.cards.0,
        c1 = b.cards.1,
    ));
    if book {
        p.push_str("\nДля книги оцени каждую главу: read — читать целиком, skim — просмотреть, skip — пропустить с учётом уровня и цели. verdict для всей книги: watch означает «читать целиком».");
    }
    p
}

fn summary_rule(b: &Budget, book: bool) -> String {
    let (p0, p1) = b.points;
    if book {
        return format!(
            "раздел ## на каждую главу, которую стоит читать или просмотреть, в порядке книги; в разделе главные идеи, \
приёмы и примеры главы. Всего {p0}-{p1} пунктов на всю книгу, больше пунктов у самых полезных глав."
        );
    }
    if b.sections {
        format!(
            "раздели на разделы ## по ходу материала (по его логическим частям, обычно 3-10 разделов), в каждом пункты с сутью, \
объяснениями «почему и как», примерами кода, формулами и цифрами, если они есть. Всего {p0}-{p1} пунктов. \
Не обобщай несколько разных мыслей в один пункт."
        )
    } else {
        format!("{p0}-{p1} пунктов, только суть, с примерами кода или формулами, если они важны.")
    }
}

fn size_rule(b: &Budget) -> String {
    match b.minutes {
        Some(m) if m >= 1.0 => format!(
            "Объём материала: около {} мин. Указанные количества рассчитаны на такой объём насыщенного материала: \
не сокращай выжимку ради краткости. Опускайся ниже нижней границы, только если полезного в материале \
действительно меньше (много воды или повторов), и тогда скажи об этом в verdict_reason.",
            m.round() as i64
        ),
        _ => "Длительность материала неизвестна: количества даны для ролика примерно на 30 минут. \
Для коротких роликов уменьши их, для длинных увеличь пропорционально длительности (час — примерно вдвое больше). \
Не сокращай выжимку ради краткости."
            .to_string(),
    }
}

/// Главная функция: делает выжимку материала.
pub async fn digest(s: &Settings, ctx: &LearnerContext, material: Material<'_>) -> Result<Digest, String> {
    let http = client(&s.proxy)?;
    let raw = match material {
        Material::YoutubeVideo { url, duration_sec } => {
            if s.provider != "gemini" {
                return Err("У видео нет субтитров. Смотреть видео напрямую умеет только Gemini: выберите его в настройках.".into());
            }
            let b = budget(&s.depth, minutes_of_secs(duration_sec));
            let parts = vec![json!({"fileData": {"fileUri": url}}), json!({"text": digest_prompt(ctx, "", false, &b)})];
            gemini(&http, s, SYSTEM, parts, true).await?
        }
        Material::GeminiFile { title, uri, mime, duration_sec } => {
            let b = budget(&s.depth, minutes_of_secs(duration_sec));
            let parts = vec![
                json!({"fileData": {"fileUri": uri, "mimeType": mime}}),
                json!({"text": format!("Это аудиодорожка учебного видео.\n{}", digest_prompt(ctx, title, false, &b))}),
            ];
            gemini(&http, s, SYSTEM, parts, true).await?
        }
        Material::Text { title, text } => {
            let chars = text.chars().count();
            let b = budget(&s.depth, Some(minutes_of_chars(chars)));
            let limit = max_chars(s);
            let (label, body) = if chars > limit || (chars > DEEP_PASS_CHARS && s.depth != "brief") {
                // Сначала подробный конспект каждой части, чтобы детали второй половины не терялись.
                let part = DEEP_PART_CHARS.min(limit * 3 / 4).max(4_000);
                ("ПОДРОБНЫЙ КОНСПЕКТ МАТЕРИАЛА ПО ЧАСТЯМ", condense(&http, s, ctx, text, part, limit).await?)
            } else {
                ("МАТЕРИАЛ", text.to_string())
            };
            let prompt = format!("{}\n\n=== {label} ===\n{}", digest_prompt(ctx, title, false, &b), body);
            complete(&http, s, SYSTEM, &prompt, true).await?
        }
        Material::Book { title, chapters } => {
            let mut text = String::new();
            for (i, (t, body)) in chapters.iter().enumerate() {
                text.push_str(&format!("\n\n=== ГЛАВА {}: {} ===\n{}", i + 1, t, body));
            }
            let total = text.chars().count();
            let b = budget(&s.depth, Some(minutes_of_chars(total)));
            let limit = max_chars(s);
            let body = if total > limit {
                // Слишком длинно: для оценки глав хватит их начала.
                let per = (limit / chapters.len().max(1)).max(1_500);
                let mut short = String::new();
                for (i, (t, b)) in chapters.iter().enumerate() {
                    let head: String = b.chars().take(per).collect();
                    short.push_str(&format!("\n\n=== ГЛАВА {}: {} (начало) ===\n{}", i + 1, t, head));
                }
                short.chars().take(limit).collect()
            } else {
                text
            };
            let prompt = format!("{}\n\n=== КНИГА ===\n{}", digest_prompt(ctx, title, true, &b), body);
            complete(&http, s, SYSTEM, &prompt, true).await?
        }
    };
    parse_digest(&raw)
}

async fn fit(http: &reqwest::Client, s: &Settings, ctx: &LearnerContext, text: &str) -> Result<String, String> {
    let limit = max_chars(s);
    if text.chars().count() > limit {
        condense(http, s, ctx, text, (limit * 3 / 4).max(4_000), limit).await
    } else {
        Ok(text.to_string())
    }
}

/// Общий конспект темы из конспектов всех её материалов.
pub async fn topic_overview(
    s: &Settings,
    ctx: &LearnerContext,
    topic: &str,
    materials: &[(String, String, Vec<String>)],
) -> Result<String, String> {
    let http = client(&s.proxy)?;
    let mut body = String::new();
    for (i, (title, summary, facts)) in materials.iter().enumerate() {
        body.push_str(&format!("\n\n### Материал {}: {}\n{}\n", i + 1, title, summary));
        for f in facts {
            body.push_str(&format!("- {f}\n"));
        }
    }
    let body = fit(&http, s, ctx, &body).await?;
    let prompt = format!(
        "{}Тема: «{topic}». Ниже конспекты всех изученных по ней материалов.\n\
Собери из них единый структурированный конспект темы на языке «{lang}» в markdown:\n\
- разбей на логичные разделы с заголовками ## в порядке изучения, от основ к сложному;\n\
- объедини повторы, оставь лучшие формулировки и примеры кода;\n\
- в конце раздел «## Пробелы»: что важного по теме ещё не покрыто этими материалами с учётом цели ученика.\n\
Не упоминай номера материалов. Верни только markdown без вступлений.\n\n{body}",
        learner_block(ctx),
        lang = ctx.language
    );
    let out = complete(&http, s, "Ты опытный преподаватель и составляешь лаконичные структурированные конспекты.", &prompt, false).await?;
    Ok(strip_fence(&out))
}

fn strip_fence(s: &str) -> String {
    let t = s.trim();
    if let Some(rest) = t.strip_prefix("```markdown").or_else(|| t.strip_prefix("```md")).or_else(|| t.strip_prefix("```")) {
        return rest.trim_end().trim_end_matches("```").trim().to_string();
    }
    t.to_string()
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct NewsScore {
    pub n: usize,
    pub relevance: f64,
    pub reason: String,
}

/// Оценивает полезность новостей для ученика: 0..1 и короткая причина.
pub async fn rank_news(s: &Settings, ctx: &LearnerContext, items: &[(String, String)]) -> Result<Vec<NewsScore>, String> {
    let http = client(&s.proxy)?;
    let mut list = String::new();
    for (i, (title, snippet)) in items.iter().enumerate() {
        let sn: String = snippet.chars().take(300).collect();
        list.push_str(&format!("{}. {} — {}\n", i + 1, title, sn));
    }
    let prompt = format!(
        "{}Оцени, насколько каждая новость полезна ученику для его цели. Реклама, анонсы скидок, \
слухи и повторы получают 0. Верни JSON: {{\"items\": [{{\"n\": номер, \"relevance\": число от 0 до 1, \"reason\": \"до 12 слов на языке «{}»\"}}]}}\n\n{}",
        learner_block(ctx),
        ctx.language,
        list
    );
    let raw = complete(&http, s, SYSTEM, &prompt, true).await?;
    let v = extract_json(&raw)?;
    let items: Vec<NewsScore> = serde_json::from_value(v.get("items").cloned().unwrap_or(json!([]))).unwrap_or_default();
    Ok(items)
}

/// Эмбеддинги для поиска повторов. None — если ни один провайдер эмбеддингов не настроен.
pub async fn embed(s: &Settings, texts: &[String]) -> Result<Option<Vec<Vec<f32>>>, String> {
    if texts.is_empty() || s.embeddings_off {
        return Ok(Some(vec![]));
    }
    if !s.gemini_api_key.trim().is_empty() {
        let http = client(&s.proxy)?;
        let mut out = Vec::with_capacity(texts.len());
        for chunk in texts.chunks(100) {
            let requests: Vec<Value> = chunk
                .iter()
                .map(|t| {
                    json!({
                        "model": "models/gemini-embedding-001",
                        "content": {"parts": [{"text": t}]},
                        "taskType": "SEMANTIC_SIMILARITY",
                        "outputDimensionality": 768
                    })
                })
                .collect();
            let resp = http
                .post("https://generativelanguage.googleapis.com/v1beta/models/gemini-embedding-001:batchEmbedContents")
                .header("x-goog-api-key", s.gemini_api_key.trim())
                .json(&json!({"requests": requests}))
                .send()
                .await
                .map_err(|e| net_err("Gemini embeddings", e))?;
            let status = resp.status();
            let v: Value = resp.json().await.map_err(|e| e.to_string())?;
            if !status.is_success() {
                let msg = v.pointer("/error/message").and_then(Value::as_str).unwrap_or("ошибка");
                return Err(format!("Gemini embeddings {status}: {msg}"));
            }
            for e in v.get("embeddings").and_then(Value::as_array).cloned().unwrap_or_default() {
                out.push(to_f32(e.get("values")));
            }
        }
        return Ok(Some(out));
    }
    if s.provider == "ollama" {
        let base = s.ollama_url.trim().trim_end_matches('/');
        let local = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(600)).build().map_err(|e| e.to_string())?;
        let resp = local
            .post(format!("{base}/api/embed"))
            .json(&json!({"model": s.ollama_embed_model.trim(), "input": texts}))
            .send()
            .await
            .map_err(|e| format!("Ollama embeddings: {e}"))?;
        let status = resp.status();
        let v: Value = resp.json().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            let msg = v.get("error").and_then(Value::as_str).unwrap_or("ошибка");
            return Err(format!("Ollama embeddings {status}: {msg} (выполните ollama pull {})", s.ollama_embed_model));
        }
        let out = v.get("embeddings").and_then(Value::as_array).cloned().unwrap_or_default();
        return Ok(Some(out.iter().map(|e| to_f32(Some(e))).collect()));
    }
    Ok(None)
}

fn to_f32(v: Option<&Value>) -> Vec<f32> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_f64).map(|x| x as f32).collect())
        .unwrap_or_default()
}

/// Загружает файл в Gemini Files API и ждёт, пока он станет доступен. Возвращает URI.
pub async fn gemini_upload(s: &Settings, path: &std::path::Path, mime: &str) -> Result<String, String> {
    if s.gemini_api_key.trim().is_empty() {
        return Err("Для расшифровки через Gemini нужен ключ Gemini API.".into());
    }
    let http = client(&s.proxy)?;
    let bytes = tokio::fs::read(path).await.map_err(|e| e.to_string())?;
    let key = s.gemini_api_key.trim();
    let start = http
        .post("https://generativelanguage.googleapis.com/upload/v1beta/files")
        .header("x-goog-api-key", key)
        .header("X-Goog-Upload-Protocol", "resumable")
        .header("X-Goog-Upload-Command", "start")
        .header("X-Goog-Upload-Header-Content-Length", bytes.len().to_string())
        .header("X-Goog-Upload-Header-Content-Type", mime)
        .json(&json!({"file": {"display_name": "lesson-audio"}}))
        .send()
        .await
        .map_err(|e| net_err("Gemini upload", e))?;
    if !start.status().is_success() {
        let st = start.status();
        let t = start.text().await.unwrap_or_default();
        return Err(format!("Gemini upload {st}: {t}"));
    }
    let upload_url = start
        .headers()
        .get("x-goog-upload-url")
        .and_then(|v| v.to_str().ok())
        .ok_or("Gemini не вернул адрес загрузки")?
        .to_string();
    let resp = http
        .post(upload_url)
        .header("X-Goog-Upload-Offset", "0")
        .header("X-Goog-Upload-Command", "upload, finalize")
        .body(bytes)
        .send()
        .await
        .map_err(|e| net_err("Gemini upload", e))?;
    let v: Value = resp.json().await.map_err(|e| e.to_string())?;
    let uri = v.pointer("/file/uri").and_then(Value::as_str).ok_or_else(|| format!("Gemini upload: {v}"))?.to_string();
    let name = v.pointer("/file/name").and_then(Value::as_str).unwrap_or_default().to_string();
    // Файл обрабатывается асинхронно.
    for _ in 0..60 {
        let st: Value = http
            .get(format!("https://generativelanguage.googleapis.com/v1beta/{name}"))
            .header("x-goog-api-key", key)
            .send()
            .await
            .map_err(|e| net_err("Gemini files", e))?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        match st.get("state").and_then(Value::as_str) {
            Some("ACTIVE") => return Ok(uri),
            Some("FAILED") => return Err("Gemini не смог обработать аудио".into()),
            _ => tokio::time::sleep(Duration::from_secs(3)).await,
        }
    }
    Err("Gemini слишком долго обрабатывает аудио".into())
}

/// Делит длинный текст на части по `chunk` символов и из каждой извлекает подробный конспект.
async fn condense(
    http: &reqwest::Client,
    s: &Settings,
    ctx: &LearnerContext,
    text: &str,
    chunk: usize,
    limit: usize,
) -> Result<String, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut notes = String::new();
    let total = chars.len().div_ceil(chunk);
    for (i, piece) in chars.chunks(chunk).enumerate() {
        let piece: String = piece.iter().collect();
        let prompt = format!(
            "Это часть {} из {} длинного учебного материала. Выпиши подробный конспект этой части на языке «{}»: \
все конкретные факты, определения, объяснения «почему и как», приёмы, нюансы, цифры, примеры кода. \
Сохраняй порядок изложения и детали, не обобщай. Без вступлений, рекламы и воды.\n\n{}",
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
        "openrouter" => with_retry(|| openrouter(http, s, system, prompt)).await,
        "ollama" => ollama(s, system, prompt, json_mode).await,
        other => Err(format!("Неизвестный провайдер: {other}")),
    }
}

/// Перегрузка (429/5xx) у облачных моделей обычно проходит за секунды: повторяем с паузой.
async fn with_retry<F, Fut>(mut f: F) -> Result<String, String>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<String, String>>,
{
    let delays = [3u64, 8, 20];
    let mut attempt = 0;
    loop {
        match f().await {
            Err(err) if attempt < delays.len() && is_transient(&err) => {
                tokio::time::sleep(Duration::from_secs(delays[attempt])).await;
                attempt += 1;
            }
            other => return other,
        }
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
    with_retry(|| gemini_request(http, s, model, system, &parts, json_mode)).await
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
    let detail = err_chain(&e);
    if e.is_timeout() {
        format!("{who}: превышено время ожидания ({detail})")
    } else if e.is_connect() {
        format!("{who}: нет соединения. Если сервис недоступен в вашем регионе, укажите прокси в настройках. ({detail})")
    } else {
        format!("{who}: {detail}")
    }
}

/// Достаёт JSON из ответа модели, даже если он обёрнут в ```json или окружён текстом.
fn extract_json(raw: &str) -> Result<Value, String> {
    let start = raw.find('{');
    let end = raw.rfind('}');
    let slice = match (start, end) {
        (Some(a), Some(b)) if b > a => &raw[a..=b],
        _ => return Err(format!("Модель вернула не JSON: {}", raw.chars().take(300).collect::<String>())),
    };
    serde_json::from_str(slice).map_err(|e| format!("Не удалось разобрать ответ модели: {e}"))
}

pub fn parse_digest(raw: &str) -> Result<Digest, String> {
    let mut d: Digest = serde_json::from_value(extract_json(raw)?).map_err(|e| format!("Неожиданный формат ответа модели: {e}"))?;
    d.verdict = match d.verdict.trim().to_lowercase().as_str() {
        v @ ("watch" | "skim" | "skip") => v.to_string(),
        _ => "skim".to_string(),
    };
    for c in &mut d.chapters {
        c.verdict = match c.verdict.trim().to_lowercase().as_str() {
            v @ ("read" | "skim" | "skip") => v.to_string(),
            _ => "skim".to_string(),
        };
    }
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

    #[test]
    fn budget_grows_with_length() {
        let short = budget("normal", Some(20.0));
        let long = budget("normal", Some(60.0));
        assert!(long.facts.0 > short.facts.1, "{short:?} vs {long:?}");
        assert!(long.cards.0 > short.cards.0);
        assert!(long.points.0 > short.points.0);
        assert!(long.sections && short.sections);
        assert!(!budget("normal", Some(5.0)).sections);
    }

    #[test]
    fn depth_scales_budget() {
        let brief = budget("brief", Some(60.0));
        let normal = budget("normal", Some(60.0));
        let deep = budget("deep", Some(60.0));
        assert!(brief.facts.1 < normal.facts.1 && normal.facts.1 < deep.facts.1);
        assert!(!brief.sections);
        // огромные книги упираются в потолок, а не просят тысячи фактов
        assert!(budget("deep", Some(5_000.0)).facts.1 <= 150);
        assert!(budget("normal", None).minutes.is_none());
    }
}
