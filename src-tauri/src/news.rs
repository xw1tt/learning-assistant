//! Лента новостей: RSS/Atom-ленты навыков, ИИ оставляет только полезное для цели.

use crate::db::{self, Skill};
use crate::llm::{self, LearnerContext};
use rusqlite::params;
use tauri::AppHandle;

struct Item {
    url: String,
    title: String,
    snippet: String,
    published: String,
}

async fn fetch_feed(http: &reqwest::Client, url: &str) -> Result<Vec<Item>, String> {
    let bytes = http
        .get(url)
        .send()
        .await
        .map_err(|e| format!("{url}: {}", crate::llm::err_chain(&e)))?
        .bytes()
        .await
        .map_err(|e| format!("{url}: {}", crate::llm::err_chain(&e)))?;
    let feed = feed_rs::parser::parse(&bytes[..]).map_err(|e| format!("{url}: не RSS/Atom ({e})"))?;
    let mut out = Vec::new();
    for e in feed.entries.into_iter().take(50) {
        let Some(link) = e.links.first().map(|l| l.href.clone()) else { continue };
        let title = e.title.map(|t| t.content).unwrap_or_default();
        let raw = e
            .summary
            .map(|s| s.content)
            .or_else(|| e.content.and_then(|c| c.body))
            .unwrap_or_default();
        let snippet = html2text::from_read(raw.as_bytes(), 10_000).unwrap_or(raw);
        let snippet: String = snippet.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(500).collect();
        let published = e
            .published
            .or(e.updated)
            .map(|d| d.timestamp().to_string())
            .unwrap_or_default();
        out.push(Item { url: crate::bridge::normalize_url(&link), title: title.trim().to_string(), snippet, published });
    }
    Ok(out)
}

/// Скачивает ленты всех навыков, сохраняет новое и оценивает его. Возвращает число новых записей и ошибки лент.
pub async fn refresh(app: &AppHandle) -> Result<(usize, Vec<String>), String> {
    let (settings, skills) = crate::with_db(app, |c| Ok((db::load_settings(c)?, db::list_skills(c)?)))?;
    let http = llm::client(&settings.proxy)?;
    let mut added = 0;
    let mut errors = Vec::new();
    for skill in skills.iter().filter(|s| !s.feeds.trim().is_empty()) {
        for feed in skill.feeds.lines().map(str::trim).filter(|l| l.starts_with("http")) {
            match fetch_feed(&http, feed).await {
                Ok(items) => {
                    let now = crate::now();
                    added += crate::with_db(app, |c| {
                        let mut n = 0;
                        for it in &items {
                            n += c.execute(
                                "INSERT INTO news(skill_id, feed, url, title, snippet, published, fetched_at)
                                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT(url) DO NOTHING",
                                params![skill.id, feed, it.url, it.title, it.snippet, it.published, now],
                            )?;
                        }
                        Ok(n)
                    })?;
                }
                Err(e) => errors.push(e),
            }
        }
        rank_skill(app, &settings, skill).await.map_err(|e| format!("Оценка новостей: {e}"))?;
    }
    Ok((added, errors))
}

async fn rank_skill(app: &AppHandle, settings: &db::Settings, skill: &Skill) -> Result<(), String> {
    loop {
        let batch: Vec<(i64, String, String)> = crate::with_db(app, |c| {
            let mut st = c.prepare("SELECT id, title, snippet FROM news WHERE skill_id = ?1 AND relevance < 0 LIMIT 40")?;
            let rows = st.query_map(params![skill.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect()
        })?;
        if batch.is_empty() {
            return Ok(());
        }
        let ctx = LearnerContext {
            skill: Some(skill.clone()),
            known_facts: vec![],
            topics: vec![],
            topic_hint: String::new(),
            language: settings.output_language.clone(),
        };
        let pairs: Vec<(String, String)> = batch.iter().map(|(_, t, s)| (t.clone(), s.clone())).collect();
        let scores = llm::rank_news(settings, &ctx, &pairs).await?;
        crate::with_db(app, |c| {
            for (i, (id, _, _)) in batch.iter().enumerate() {
                let sc = scores.iter().find(|s| s.n == i + 1);
                let (rel, reason) = sc.map(|s| (s.relevance.clamp(0.0, 1.0), s.reason.clone())).unwrap_or((0.0, String::new()));
                c.execute("UPDATE news SET relevance = ?1, reason = ?2 WHERE id = ?3", params![rel, reason, id])?;
            }
            Ok(())
        })?;
    }
}
