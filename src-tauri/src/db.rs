//! Локальное хранилище на SQLite. Все данные остаются на компьютере пользователя.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        r#"
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;

        CREATE TABLE IF NOT EXISTS settings (
            key   TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS skills (
            id         INTEGER PRIMARY KEY,
            name       TEXT NOT NULL,
            level      TEXT NOT NULL DEFAULT '',
            goal       TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS sources (
            id               INTEGER PRIMARY KEY,
            skill_id         INTEGER REFERENCES skills(id) ON DELETE SET NULL,
            kind             TEXT NOT NULL,           -- youtube | text
            url              TEXT NOT NULL DEFAULT '',
            title            TEXT NOT NULL DEFAULT '',
            duration_sec     INTEGER NOT NULL DEFAULT 0,
            content_chars    INTEGER NOT NULL DEFAULT 0,
            content          TEXT NOT NULL DEFAULT '',  -- текст/расшифровка, для повторной обработки
            status           TEXT NOT NULL,           -- processing | done | error
            error            TEXT NOT NULL DEFAULT '',
            summary          TEXT NOT NULL DEFAULT '',
            verdict          TEXT NOT NULL DEFAULT '', -- watch | skim | skip
            verdict_reason   TEXT NOT NULL DEFAULT '',
            facts_json       TEXT NOT NULL DEFAULT '[]',
            note_path        TEXT NOT NULL DEFAULT '',
            created_at       TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS cards (
            id         INTEGER PRIMARY KEY,
            source_id  INTEGER REFERENCES sources(id) ON DELETE CASCADE,
            skill_id   INTEGER REFERENCES skills(id) ON DELETE SET NULL,
            question   TEXT NOT NULL,
            answer     TEXT NOT NULL,
            due        TEXT NOT NULL,                 -- RFC3339, UTC
            fsrs_json  TEXT NOT NULL,
            suspended  INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_cards_due ON cards(suspended, due);

        CREATE TABLE IF NOT EXISTS reviews (
            id          INTEGER PRIMARY KEY,
            card_id     INTEGER NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
            rating      INTEGER NOT NULL,
            reviewed_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_reviews_at ON reviews(reviewed_at);
        "#,
    )?;
    Ok(conn)
}

// ---------- settings ----------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Settings {
    /// gemini | openrouter | ollama
    pub provider: String,
    pub gemini_api_key: String,
    pub gemini_model: String,
    pub openrouter_api_key: String,
    pub openrouter_model: String,
    pub ollama_url: String,
    pub ollama_model: String,
    /// Прокси только для запросов к ИИ и YouTube, например socks5://127.0.0.1:1080
    pub proxy: String,
    /// Путь к yt-dlp, если он не в PATH
    pub ytdlp_path: String,
    /// Предпочитаемые языки субтитров через запятую
    pub sub_langs: String,
    /// Папка хранилища Obsidian (vault)
    pub obsidian_vault: String,
    /// Подпапка внутри хранилища
    pub obsidian_folder: String,
    /// Язык конспектов
    pub output_language: String,
    /// Желаемая доля вспоминания для FSRS (0.7–0.97)
    pub desired_retention: f64,
    /// Лимит новых карточек в день
    pub new_cards_per_day: i64,
}

impl Settings {
    pub fn with_defaults(mut self) -> Self {
        let set = |v: &mut String, d: &str| {
            if v.trim().is_empty() {
                *v = d.to_string();
            }
        };
        set(&mut self.provider, "gemini");
        // gemini-2.5-flash был прежним значением по умолчанию: Google закрыл его для новых ключей.
        if self.gemini_model.trim() == "gemini-2.5-flash" {
            self.gemini_model.clear();
        }
        set(&mut self.gemini_model, "gemini-3.5-flash-lite");
        set(&mut self.openrouter_model, "openrouter/free");
        set(&mut self.ollama_url, "http://127.0.0.1:11434");
        set(&mut self.ollama_model, "qwen3:8b");
        set(&mut self.ytdlp_path, "yt-dlp");
        set(&mut self.sub_langs, "ru,en");
        set(&mut self.obsidian_folder, "Learning");
        set(&mut self.output_language, "русский");
        if !(0.7..=0.97).contains(&self.desired_retention) {
            self.desired_retention = 0.9;
        }
        if self.new_cards_per_day <= 0 {
            self.new_cards_per_day = 20;
        }
        self
    }
}

pub fn load_settings(conn: &Connection) -> rusqlite::Result<Settings> {
    let raw: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key = 'app'", [], |r| r.get(0))
        .optional()?;
    let s = raw
        .and_then(|j| serde_json::from_str::<Settings>(&j).ok())
        .unwrap_or_default();
    Ok(s.with_defaults())
}

pub fn save_settings(conn: &Connection, s: &Settings) -> rusqlite::Result<()> {
    let json = serde_json::to_string(s).expect("settings serialize");
    conn.execute(
        "INSERT INTO settings(key, value) VALUES('app', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![json],
    )?;
    Ok(())
}

// ---------- skills ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Skill {
    pub id: i64,
    pub name: String,
    pub level: String,
    pub goal: String,
    pub created_at: String,
}

pub fn list_skills(conn: &Connection) -> rusqlite::Result<Vec<Skill>> {
    let mut st = conn.prepare("SELECT id, name, level, goal, created_at FROM skills ORDER BY name")?;
    let rows = st.query_map([], |r| {
        Ok(Skill {
            id: r.get(0)?,
            name: r.get(1)?,
            level: r.get(2)?,
            goal: r.get(3)?,
            created_at: r.get(4)?,
        })
    })?;
    rows.collect()
}

pub fn get_skill(conn: &Connection, id: i64) -> rusqlite::Result<Option<Skill>> {
    conn.query_row(
        "SELECT id, name, level, goal, created_at FROM skills WHERE id = ?1",
        params![id],
        |r| {
            Ok(Skill {
                id: r.get(0)?,
                name: r.get(1)?,
                level: r.get(2)?,
                goal: r.get(3)?,
                created_at: r.get(4)?,
            })
        },
    )
    .optional()
}

// ---------- sources ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fact {
    pub text: String,
    #[serde(default)]
    pub importance: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Source {
    pub id: i64,
    pub skill_id: Option<i64>,
    pub skill_name: Option<String>,
    pub kind: String,
    pub url: String,
    pub title: String,
    pub duration_sec: i64,
    pub content_chars: i64,
    pub status: String,
    pub error: String,
    pub summary: String,
    pub verdict: String,
    pub verdict_reason: String,
    pub facts: Vec<Fact>,
    pub note_path: String,
    pub created_at: String,
    pub card_count: i64,
}

const SOURCE_SELECT: &str = "SELECT s.id, s.skill_id, k.name, s.kind, s.url, s.title, s.duration_sec,
        s.content_chars, s.status, s.error, s.summary, s.verdict, s.verdict_reason, s.facts_json,
        s.note_path, s.created_at,
        (SELECT COUNT(*) FROM cards c WHERE c.source_id = s.id)
     FROM sources s LEFT JOIN skills k ON k.id = s.skill_id";

fn map_source(r: &rusqlite::Row) -> rusqlite::Result<Source> {
    let facts_json: String = r.get(13)?;
    Ok(Source {
        id: r.get(0)?,
        skill_id: r.get(1)?,
        skill_name: r.get(2)?,
        kind: r.get(3)?,
        url: r.get(4)?,
        title: r.get(5)?,
        duration_sec: r.get(6)?,
        content_chars: r.get(7)?,
        status: r.get(8)?,
        error: r.get(9)?,
        summary: r.get(10)?,
        verdict: r.get(11)?,
        verdict_reason: r.get(12)?,
        facts: serde_json::from_str(&facts_json).unwrap_or_default(),
        note_path: r.get(14)?,
        created_at: r.get(15)?,
        card_count: r.get(16)?,
    })
}

pub fn list_sources(conn: &Connection) -> rusqlite::Result<Vec<Source>> {
    let mut st = conn.prepare(&format!("{SOURCE_SELECT} ORDER BY s.id DESC LIMIT 500"))?;
    let rows = st.query_map([], map_source)?;
    rows.collect()
}

pub fn get_source(conn: &Connection, id: i64) -> rusqlite::Result<Option<Source>> {
    conn.query_row(&format!("{SOURCE_SELECT} WHERE s.id = ?1"), params![id], map_source)
        .optional()
}

/// Последние факты по навыку: подсказка для ИИ, что пользователь уже знает.
pub fn recent_facts_for_skill(conn: &Connection, skill_id: i64, limit: usize) -> rusqlite::Result<Vec<String>> {
    let mut st = conn.prepare(
        "SELECT facts_json FROM sources WHERE skill_id = ?1 AND status = 'done' ORDER BY id DESC LIMIT 30",
    )?;
    let rows = st.query_map(params![skill_id], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for raw in rows {
        let facts: Vec<Fact> = serde_json::from_str(&raw?).unwrap_or_default();
        for f in facts {
            if out.len() >= limit {
                return Ok(out);
            }
            out.push(f.text);
        }
    }
    Ok(out)
}

// ---------- cards ----------

#[derive(Debug, Clone, Serialize)]
pub struct CardRow {
    pub id: i64,
    pub source_id: Option<i64>,
    pub source_title: Option<String>,
    pub skill_name: Option<String>,
    pub question: String,
    pub answer: String,
    pub due: String,
    pub fsrs_json: String,
}

pub fn load_card(conn: &Connection, id: i64) -> rusqlite::Result<Option<CardRow>> {
    conn.query_row(
        "SELECT c.id, c.source_id, s.title, k.name, c.question, c.answer, c.due, c.fsrs_json
         FROM cards c LEFT JOIN sources s ON s.id = c.source_id LEFT JOIN skills k ON k.id = c.skill_id
         WHERE c.id = ?1",
        params![id],
        map_card,
    )
    .optional()
}

fn map_card(r: &rusqlite::Row) -> rusqlite::Result<CardRow> {
    Ok(CardRow {
        id: r.get(0)?,
        source_id: r.get(1)?,
        source_title: r.get(2)?,
        skill_name: r.get(3)?,
        question: r.get(4)?,
        answer: r.get(5)?,
        due: r.get(6)?,
        fsrs_json: r.get(7)?,
    })
}

/// Очередь на сегодня: сначала карточки на повторение, затем новые в пределах дневного лимита.
pub fn due_cards(
    conn: &Connection,
    now_rfc3339: &str,
    new_left_today: i64,
    limit: i64,
) -> rusqlite::Result<Vec<CardRow>> {
    let base = "SELECT c.id, c.source_id, s.title, k.name, c.question, c.answer, c.due, c.fsrs_json
         FROM cards c LEFT JOIN sources s ON s.id = c.source_id LEFT JOIN skills k ON k.id = c.skill_id
         WHERE c.suspended = 0 AND c.due <= ?1";
    let mut out: Vec<CardRow> = {
        let mut st = conn.prepare(&format!(
            "{base} AND EXISTS (SELECT 1 FROM reviews r WHERE r.card_id = c.id) ORDER BY c.due LIMIT ?2"
        ))?;
        let rows = st.query_map(params![now_rfc3339, limit], map_card)?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let room = (limit - out.len() as i64).min(new_left_today.max(0));
    if room > 0 {
        let mut st = conn.prepare(&format!(
            "{base} AND NOT EXISTS (SELECT 1 FROM reviews r WHERE r.card_id = c.id) ORDER BY c.id LIMIT ?2"
        ))?;
        let rows = st.query_map(params![now_rfc3339, room], map_card)?;
        for r in rows {
            out.push(r?);
        }
    }
    Ok(out)
}

pub fn new_cards_reviewed_since(conn: &Connection, since_rfc3339: &str) -> rusqlite::Result<i64> {
    // Карточка считается «новой сегодня», если её первая оценка была сегодня.
    conn.query_row(
        "SELECT COUNT(*) FROM (SELECT card_id, MIN(reviewed_at) AS first FROM reviews GROUP BY card_id)
         WHERE first >= ?1",
        params![since_rfc3339],
        |r| r.get(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{SecondsFormat, Utc};

    #[test]
    fn new_card_flows_through_fsrs_queue() {
        let dir = std::env::temp_dir().join(format!("la-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = open(&dir.join("t.db")).unwrap();
        let now = Utc::now();
        let ts = |t: chrono::DateTime<Utc>| t.to_rfc3339_opts(SecondsFormat::Secs, true);
        let fresh = serde_json::to_string(&rs_fsrs::Card::new()).unwrap();
        conn.execute(
            "INSERT INTO cards(question, answer, due, fsrs_json, created_at) VALUES('q', 'a', ?1, ?2, ?1)",
            params![ts(now), fresh],
        )
        .unwrap();

        // Новая карточка в очереди, но не сверх дневного лимита.
        assert_eq!(due_cards(&conn, &ts(now), 1, 10).unwrap().len(), 1);
        assert_eq!(due_cards(&conn, &ts(now), 0, 10).unwrap().len(), 0);

        // Оценка «Помню» переносит карточку в будущее.
        let row = load_card(&conn, 1).unwrap().unwrap();
        let card: rs_fsrs::Card = serde_json::from_str(&row.fsrs_json).unwrap();
        let next = rs_fsrs::FSRS::default().next(card, now, rs_fsrs::Rating::Good).card;
        assert!(next.due > now);
        conn.execute(
            "UPDATE cards SET due = ?1, fsrs_json = ?2 WHERE id = 1",
            params![ts(next.due), serde_json::to_string(&next).unwrap()],
        )
        .unwrap();
        conn.execute("INSERT INTO reviews(card_id, rating, reviewed_at) VALUES(1, 3, ?1)", params![ts(now)]).unwrap();
        assert_eq!(due_cards(&conn, &ts(now), 5, 10).unwrap().len(), 0);
        assert_eq!(new_cards_reviewed_since(&conn, &ts(now - chrono::Duration::hours(1))).unwrap(), 1);
        // Когда срок наступил, карточка возвращается как повторение.
        let later = next.due + chrono::Duration::seconds(1);
        assert_eq!(due_cards(&conn, &ts(later), 0, 10).unwrap().len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }
}
