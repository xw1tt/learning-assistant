//! Локальное хранилище на SQLite. Все данные остаются на компьютере пользователя.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;

const SCHEMA_V1: &str = r#"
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
    kind             TEXT NOT NULL,
    url              TEXT NOT NULL DEFAULT '',
    title            TEXT NOT NULL DEFAULT '',
    duration_sec     INTEGER NOT NULL DEFAULT 0,
    content_chars    INTEGER NOT NULL DEFAULT 0,
    content          TEXT NOT NULL DEFAULT '',
    status           TEXT NOT NULL,
    error            TEXT NOT NULL DEFAULT '',
    summary          TEXT NOT NULL DEFAULT '',
    verdict          TEXT NOT NULL DEFAULT '',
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
    due        TEXT NOT NULL,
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
"#;

/// Версия 2: темы, факты отдельной таблицей с эмбеддингами, входящие из браузера, новости, книги и файлы.
const SCHEMA_V2: &str = r#"
CREATE TABLE topics (
    id          INTEGER PRIMARY KEY,
    skill_id    INTEGER REFERENCES skills(id) ON DELETE SET NULL,
    name        TEXT NOT NULL,
    overview    TEXT NOT NULL DEFAULT '',
    overview_at TEXT NOT NULL DEFAULT '',
    note_path   TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL
);
ALTER TABLE sources ADD COLUMN topic_id INTEGER REFERENCES topics(id) ON DELETE SET NULL;
ALTER TABLE sources ADD COLUMN chapters_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE sources ADD COLUMN novelty REAL NOT NULL DEFAULT -1;
ALTER TABLE sources ADD COLUMN file_path TEXT NOT NULL DEFAULT '';
ALTER TABLE skills ADD COLUMN feeds TEXT NOT NULL DEFAULT '';
ALTER TABLE cards ADD COLUMN embedding BLOB;
CREATE INDEX idx_sources_topic ON sources(topic_id);
CREATE INDEX idx_sources_url ON sources(url);

CREATE TABLE facts (
    id         INTEGER PRIMARY KEY,
    source_id  INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    skill_id   INTEGER REFERENCES skills(id) ON DELETE SET NULL,
    text       TEXT NOT NULL,
    importance TEXT NOT NULL DEFAULT '',
    embedding  BLOB,
    dup_of     INTEGER REFERENCES facts(id) ON DELETE SET NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_facts_source ON facts(source_id);
CREATE INDEX idx_facts_skill ON facts(skill_id);

CREATE TABLE inbox (
    id       INTEGER PRIMARY KEY,
    url      TEXT NOT NULL UNIQUE,
    title    TEXT NOT NULL DEFAULT '',
    origin   TEXT NOT NULL DEFAULT 'browser',
    status   TEXT NOT NULL DEFAULT 'new',      -- new | done | hidden
    added_at TEXT NOT NULL
);

CREATE TABLE news (
    id         INTEGER PRIMARY KEY,
    skill_id   INTEGER REFERENCES skills(id) ON DELETE CASCADE,
    feed       TEXT NOT NULL,
    url        TEXT NOT NULL UNIQUE,
    title      TEXT NOT NULL,
    snippet    TEXT NOT NULL DEFAULT '',
    published  TEXT NOT NULL DEFAULT '',
    relevance  REAL NOT NULL DEFAULT -1,
    reason     TEXT NOT NULL DEFAULT '',
    status     TEXT NOT NULL DEFAULT 'new',    -- new | hidden | added
    fetched_at TEXT NOT NULL
);
CREATE INDEX idx_news_status ON news(status, relevance);
"#;

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;")?;
    migrate(&conn)?;
    Ok(conn)
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version < 1 {
        conn.execute_batch(SCHEMA_V1)?;
        conn.execute_batch("PRAGMA user_version = 1")?;
    }
    if version < 2 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(SCHEMA_V2)?;
        // Перенос фактов из версии 0.1 в отдельную таблицу.
        let rows: Vec<(i64, Option<i64>, String, String)> = {
            let mut st = tx.prepare("SELECT id, skill_id, facts_json, created_at FROM sources")?;
            let it = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            it.collect::<rusqlite::Result<_>>()?
        };
        for (sid, skill, json, at) in rows {
            let facts: Vec<NewFact> = serde_json::from_str(&json).unwrap_or_default();
            for f in facts {
                tx.execute(
                    "INSERT INTO facts(source_id, skill_id, text, importance, created_at) VALUES(?1, ?2, ?3, ?4, ?5)",
                    params![sid, skill, f.text, f.importance, at],
                )?;
            }
        }
        tx.execute_batch("PRAGMA user_version = 2")?;
        tx.commit()?;
    }
    if version < 3 {
        // Версия 3: вложенные папки тем.
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE topics ADD COLUMN parent_id INTEGER REFERENCES topics(id) ON DELETE SET NULL;
             CREATE INDEX idx_topics_parent ON topics(parent_id);
             PRAGMA user_version = 3;
             COMMIT;",
        )?;
    }
    Ok(())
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
    /// Модель эмбеддингов Ollama (когда нет ключа Gemini)
    pub ollama_embed_model: String,
    /// Прокси для ИИ, YouTube, статей и лент, например socks5://127.0.0.1:1080
    pub proxy: String,
    pub ytdlp_path: String,
    pub sub_langs: String,
    pub obsidian_vault: String,
    pub obsidian_folder: String,
    pub output_language: String,
    pub desired_retention: f64,
    pub new_cards_per_day: i64,

    /// Сколько материалов обрабатывать одновременно
    pub max_parallel: i64,
    /// Обновлять общий конспект темы вручную, а не после каждого нового материала
    pub topic_overview_manual: bool,
    /// Не раскладывать новые материалы по темам автоматически
    pub manual_topics: bool,
    /// Отключить поиск повторов по эмбеддингам
    pub embeddings_off: bool,
    /// Порог похожести для «уже знаю» (0.80–0.97)
    pub dup_threshold: f64,

    /// Сразу разбирать вкладки, пришедшие из браузера
    pub auto_process_tabs: bool,
    /// Секрет для расширения браузера
    pub bridge_token: String,

    /// Расшифровка локальных видео: gemini | whisper
    pub transcriber: String,
    pub ffmpeg_path: String,
    pub whisper_cli_path: String,
    pub whisper_model_path: String,

    /// Глубина разбора: brief | normal | deep
    pub depth: String,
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
        set(&mut self.ollama_embed_model, "nomic-embed-text");
        set(&mut self.ytdlp_path, "yt-dlp");
        set(&mut self.sub_langs, "ru,en");
        set(&mut self.obsidian_folder, "Learning");
        set(&mut self.output_language, "русский");
        set(&mut self.transcriber, "gemini");
        if !matches!(self.depth.as_str(), "brief" | "normal" | "deep") {
            self.depth = "normal".into();
        }
        set(&mut self.ffmpeg_path, "ffmpeg");
        set(&mut self.whisper_cli_path, "whisper-cli");
        if self.bridge_token.trim().is_empty() {
            self.bridge_token = random_token();
        }
        if !(0.7..=0.97).contains(&self.desired_retention) {
            self.desired_retention = 0.9;
        }
        if !(0.8..=0.97).contains(&self.dup_threshold) {
            self.dup_threshold = 0.87;
        }
        if self.new_cards_per_day <= 0 {
            self.new_cards_per_day = 20;
        }
        if !(1..=6).contains(&self.max_parallel) {
            self.max_parallel = 2;
        }
        self
    }
}

fn random_token() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for _ in 0..2 {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default() as u128);
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

pub fn load_settings(conn: &Connection) -> rusqlite::Result<Settings> {
    let raw: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key = 'app'", [], |r| r.get(0))
        .optional()?;
    let s = raw
        .and_then(|j| serde_json::from_str::<Settings>(&j).ok())
        .unwrap_or_default();
    let had_token = !s.bridge_token.is_empty();
    let s = s.with_defaults();
    if !had_token {
        save_settings(conn, &s)?; // токен должен быть постоянным
    }
    Ok(s)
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
    pub feeds: String,
    pub created_at: String,
}

fn map_skill(r: &rusqlite::Row) -> rusqlite::Result<Skill> {
    Ok(Skill {
        id: r.get(0)?,
        name: r.get(1)?,
        level: r.get(2)?,
        goal: r.get(3)?,
        feeds: r.get(4)?,
        created_at: r.get(5)?,
    })
}

pub fn list_skills(conn: &Connection) -> rusqlite::Result<Vec<Skill>> {
    let mut st = conn.prepare("SELECT id, name, level, goal, feeds, created_at FROM skills ORDER BY name")?;
    let rows = st.query_map([], map_skill)?;
    rows.collect()
}

pub fn get_skill(conn: &Connection, id: i64) -> rusqlite::Result<Option<Skill>> {
    conn.query_row(
        "SELECT id, name, level, goal, feeds, created_at FROM skills WHERE id = ?1",
        params![id],
        map_skill,
    )
    .optional()
}

// ---------- topics ----------

#[derive(Debug, Clone, Serialize)]
pub struct Topic {
    pub id: i64,
    pub parent_id: Option<i64>,
    /// Имена от корня до самой темы: ["Алгоритмы", "Графы"]
    pub path: Vec<String>,
    pub skill_id: Option<i64>,
    pub skill_name: Option<String>,
    pub name: String,
    pub overview: String,
    pub overview_at: String,
    pub note_path: String,
    pub created_at: String,
    pub source_count: i64,
    pub fact_count: i64,
    pub card_count: i64,
    pub minutes: i64,
    pub last_added: String,
}

const TOPIC_SELECT: &str = "SELECT t.id, t.skill_id, k.name, t.name, t.overview, t.overview_at, t.note_path, t.created_at,
        (SELECT COUNT(*) FROM sources s WHERE s.topic_id = t.id),
        (SELECT COUNT(*) FROM facts f JOIN sources s ON s.id = f.source_id WHERE s.topic_id = t.id AND f.dup_of IS NULL),
        (SELECT COUNT(*) FROM cards c JOIN sources s ON s.id = c.source_id WHERE s.topic_id = t.id),
        (SELECT COALESCE(SUM(duration_sec), 0) / 60 FROM sources s WHERE s.topic_id = t.id),
        COALESCE((SELECT MAX(created_at) FROM sources s WHERE s.topic_id = t.id), t.created_at),
        t.parent_id
     FROM topics t LEFT JOIN skills k ON k.id = t.skill_id";

fn map_topic(r: &rusqlite::Row) -> rusqlite::Result<Topic> {
    Ok(Topic {
        id: r.get(0)?,
        parent_id: r.get(13)?,
        path: vec![],
        skill_id: r.get(1)?,
        skill_name: r.get(2)?,
        name: r.get(3)?,
        overview: r.get(4)?,
        overview_at: r.get(5)?,
        note_path: r.get(6)?,
        created_at: r.get(7)?,
        source_count: r.get(8)?,
        fact_count: r.get(9)?,
        card_count: r.get(10)?,
        minutes: r.get(11)?,
        last_added: r.get(12)?,
    })
}

pub fn list_topics(conn: &Connection) -> rusqlite::Result<Vec<Topic>> {
    let mut st = conn.prepare(&format!("{TOPIC_SELECT} ORDER BY 13 DESC"))?;
    let mut list: Vec<Topic> = st.query_map([], map_topic)?.collect::<rusqlite::Result<_>>()?;
    let parents = topic_parents(conn)?;
    for t in &mut list {
        t.path = path_of(&parents, t.id);
    }
    Ok(list)
}

pub fn get_topic(conn: &Connection, id: i64) -> rusqlite::Result<Option<Topic>> {
    let t = conn.query_row(&format!("{TOPIC_SELECT} WHERE t.id = ?1"), params![id], map_topic).optional()?;
    match t {
        Some(mut t) => {
            t.path = path_of(&topic_parents(conn)?, t.id);
            Ok(Some(t))
        }
        None => Ok(None),
    }
}

type Parents = std::collections::HashMap<i64, (Option<i64>, String)>;

fn topic_parents(conn: &Connection) -> rusqlite::Result<Parents> {
    let mut st = conn.prepare("SELECT id, parent_id, name FROM topics")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, (r.get(1)?, r.get(2)?))))?;
    rows.collect()
}

fn path_of(parents: &Parents, id: i64) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = Some(id);
    while let Some(c) = cur {
        let Some((p, name)) = parents.get(&c) else { break };
        out.push(name.clone());
        cur = *p;
        if out.len() > 32 {
            break; // защита от цикла
        }
    }
    out.reverse();
    out
}

/// Путь папки темы (для Obsidian).
pub fn topic_path(conn: &Connection, id: Option<i64>) -> rusqlite::Result<Vec<String>> {
    match id {
        Some(id) => Ok(path_of(&topic_parents(conn)?, id)),
        None => Ok(vec![]),
    }
}

/// Тема и все вложенные в неё папки.
pub fn topic_subtree(conn: &Connection, id: i64) -> rusqlite::Result<Vec<i64>> {
    let mut st = conn.prepare(
        "WITH RECURSIVE sub(id) AS (SELECT ?1 UNION SELECT t.id FROM topics t JOIN sub ON t.parent_id = sub.id) SELECT id FROM sub",
    )?;
    let rows = st.query_map(params![id], |r| r.get(0))?;
    rows.collect()
}

/// Названия тем для подсказки ИИ: сначала темы этого навыка, затем остальные.
pub fn topic_names(conn: &Connection, skill_id: Option<i64>) -> rusqlite::Result<Vec<String>> {
    let mut st = conn.prepare("SELECT DISTINCT name FROM topics ORDER BY skill_id IS ?1 DESC, name LIMIT 300")?;
    let rows = st.query_map(params![skill_id], |r| r.get(0))?;
    rows.collect()
}

/// Находит тему по имени без учёта регистра (сначала у того же навыка, потом у любого) или создаёт новую.
pub fn find_or_create_topic(conn: &Connection, skill_id: Option<i64>, name: &str, now: &str) -> rusqlite::Result<Option<i64>> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(None);
    }
    let mut st = conn.prepare("SELECT id, name FROM topics ORDER BY skill_id IS ?1 DESC, id")?;
    let existing: Vec<(i64, String)> = st
        .query_map(params![skill_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let key = name.to_lowercase();
    if let Some((id, _)) = existing.iter().find(|(_, n)| n.to_lowercase() == key) {
        return Ok(Some(*id));
    }
    conn.execute(
        "INSERT INTO topics(skill_id, name, created_at) VALUES(?1, ?2, ?3)",
        params![skill_id, name, now],
    )?;
    Ok(Some(conn.last_insert_rowid()))
}

/// Создаёт папку внутри `parent` (или открывает существующую с тем же именем там же).
/// Навык по умолчанию наследуется от родителя.
pub fn create_folder(conn: &Connection, parent: Option<i64>, skill_id: Option<i64>, name: &str, now: &str) -> rusqlite::Result<Option<i64>> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(None);
    }
    let mut st = conn.prepare("SELECT id, name FROM topics WHERE parent_id IS ?1")?;
    let existing: Vec<(i64, String)> = st
        .query_map(params![parent], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let key = name.to_lowercase();
    if let Some((id, _)) = existing.iter().find(|(_, n)| n.to_lowercase() == key) {
        return Ok(Some(*id));
    }
    let skill = match (skill_id, parent) {
        (Some(s), _) => Some(s),
        (None, Some(p)) => conn.query_row("SELECT skill_id FROM topics WHERE id = ?1", params![p], |r| r.get(0)).optional()?.flatten(),
        _ => None,
    };
    conn.execute(
        "INSERT INTO topics(skill_id, parent_id, name, created_at) VALUES(?1, ?2, ?3, ?4)",
        params![skill, parent, name, now],
    )?;
    Ok(Some(conn.last_insert_rowid()))
}

/// Переносит папку в другую. Нельзя положить папку саму в себя или в свою подпапку.
pub fn move_topic(conn: &Connection, id: i64, parent: Option<i64>) -> Result<(), String> {
    if let Some(p) = parent {
        let sub = topic_subtree(conn, id).map_err(|e| e.to_string())?;
        if sub.contains(&p) {
            return Err("Нельзя переместить папку внутрь самой себя".into());
        }
    }
    conn.execute("UPDATE topics SET parent_id = ?1 WHERE id = ?2", params![parent, id]).map_err(|e| e.to_string())?;
    Ok(())
}

/// Удаляет папку как в проводнике, но бережно: материалы и подпапки поднимаются на уровень выше.
pub fn delete_folder(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    let parent: Option<i64> = conn.query_row("SELECT parent_id FROM topics WHERE id = ?1", params![id], |r| r.get(0))?;
    conn.execute("UPDATE sources SET topic_id = ?1 WHERE topic_id = ?2", params![parent, id])?;
    conn.execute("UPDATE topics SET parent_id = ?1 WHERE parent_id = ?2", params![parent, id])?;
    conn.execute("DELETE FROM topics WHERE id = ?1", params![id])?;
    Ok(())
}

// ---------- sources ----------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct NewFact {
    pub text: String,
    pub importance: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FactRow {
    pub id: i64,
    pub text: String,
    pub importance: String,
    /// Факт уже встречался в другом материале
    pub known: bool,
    pub source_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Chapter {
    pub title: String,
    pub verdict: String,
    pub reason: String,
}

/// Строка списка: без тяжёлых полей.
#[derive(Debug, Clone, Serialize)]
pub struct SourceListItem {
    pub id: i64,
    pub skill_id: Option<i64>,
    pub skill_name: Option<String>,
    pub topic_id: Option<i64>,
    pub topic_name: Option<String>,
    pub kind: String,
    pub url: String,
    pub title: String,
    pub duration_sec: i64,
    pub status: String,
    pub verdict: String,
    pub novelty: f64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Source {
    #[serde(flatten)]
    pub item: SourceListItem,
    pub content_chars: i64,
    pub error: String,
    pub summary: String,
    pub verdict_reason: String,
    pub facts: Vec<FactRow>,
    pub chapters: Vec<Chapter>,
    pub note_path: String,
    pub file_path: String,
    pub card_count: i64,
    /// Путь папки темы от корня
    pub topic_path: Vec<String>,
}

const LIST_SELECT: &str = "SELECT s.id, s.skill_id, k.name, s.topic_id, t.name, s.kind, s.url, s.title, s.duration_sec,
        s.status, s.verdict, s.novelty, s.created_at
     FROM sources s LEFT JOIN skills k ON k.id = s.skill_id LEFT JOIN topics t ON t.id = s.topic_id";

fn map_item(r: &rusqlite::Row) -> rusqlite::Result<SourceListItem> {
    Ok(SourceListItem {
        id: r.get(0)?,
        skill_id: r.get(1)?,
        skill_name: r.get(2)?,
        topic_id: r.get(3)?,
        topic_name: r.get(4)?,
        kind: r.get(5)?,
        url: r.get(6)?,
        title: r.get(7)?,
        duration_sec: r.get(8)?,
        status: r.get(9)?,
        verdict: r.get(10)?,
        novelty: r.get(11)?,
        created_at: r.get(12)?,
    })
}

pub fn list_sources(conn: &Connection, topic_id: Option<i64>) -> rusqlite::Result<Vec<SourceListItem>> {
    match topic_id {
        Some(t) => {
            let mut st = conn.prepare(&format!("{LIST_SELECT} WHERE s.topic_id = ?1 ORDER BY s.id"))?;
            let rows = st.query_map(params![t], map_item)?;
            rows.collect()
        }
        None => {
            let mut st = conn.prepare(&format!("{LIST_SELECT} ORDER BY s.id DESC LIMIT 1000"))?;
            let rows = st.query_map([], map_item)?;
            rows.collect()
        }
    }
}

fn map_fact(r: &rusqlite::Row) -> rusqlite::Result<FactRow> {
    Ok(FactRow { id: r.get(0)?, text: r.get(1)?, importance: r.get(2)?, known: r.get(3)?, source_id: r.get(4)? })
}

pub fn source_facts(conn: &Connection, source_id: i64) -> rusqlite::Result<Vec<FactRow>> {
    let mut st = conn.prepare(
        "SELECT id, text, importance, dup_of IS NOT NULL, source_id FROM facts WHERE source_id = ?1 ORDER BY id",
    )?;
    let rows = st.query_map(params![source_id], map_fact)?;
    rows.collect()
}

pub fn topic_facts(conn: &Connection, topic_id: i64) -> rusqlite::Result<Vec<FactRow>> {
    let mut st = conn.prepare(
        "SELECT f.id, f.text, f.importance, 0, f.source_id FROM facts f JOIN sources s ON s.id = f.source_id
         WHERE s.topic_id = ?1 AND f.dup_of IS NULL ORDER BY f.importance = 'high' DESC, f.id",
    )?;
    let rows = st.query_map(params![topic_id], map_fact)?;
    rows.collect()
}

pub fn get_source(conn: &Connection, id: i64) -> rusqlite::Result<Option<Source>> {
    let row = conn
        .query_row(
            "SELECT s.id, s.skill_id, k.name, s.topic_id, t.name, s.kind, s.url, s.title, s.duration_sec,
                    s.status, s.verdict, s.novelty, s.created_at,
                    s.content_chars, s.error, s.summary, s.verdict_reason, s.chapters_json, s.note_path, s.file_path,
                    (SELECT COUNT(*) FROM cards c WHERE c.source_id = s.id)
             FROM sources s LEFT JOIN skills k ON k.id = s.skill_id LEFT JOIN topics t ON t.id = s.topic_id
             WHERE s.id = ?1",
            params![id],
            |r| {
                let chapters: String = r.get(17)?;
                Ok(Source {
                    item: map_item(r)?,
                    content_chars: r.get(13)?,
                    error: r.get(14)?,
                    summary: r.get(15)?,
                    verdict_reason: r.get(16)?,
                    facts: vec![],
                    chapters: serde_json::from_str(&chapters).unwrap_or_default(),
                    note_path: r.get(18)?,
                    file_path: r.get(19)?,
                    card_count: r.get(20)?,
                    topic_path: vec![],
                })
            },
        )
        .optional()?;
    match row {
        Some(mut s) => {
            s.facts = source_facts(conn, id)?;
            s.topic_path = topic_path(conn, s.item.topic_id)?;
            Ok(Some(s))
        }
        None => Ok(None),
    }
}

/// Последние факты по навыку: подсказка для ИИ, что пользователь уже знает.
pub fn recent_facts_for_skill(conn: &Connection, skill_id: i64, exclude_source: i64, limit: i64) -> rusqlite::Result<Vec<String>> {
    let mut st = conn.prepare(
        "SELECT text FROM facts WHERE skill_id = ?1 AND source_id != ?2 AND dup_of IS NULL
         ORDER BY importance = 'high' DESC, id DESC LIMIT ?3",
    )?;
    let rows = st.query_map(params![skill_id, exclude_source, limit], |r| r.get(0))?;
    rows.collect()
}

/// Есть ли уже такой URL среди материалов (чтобы не разбирать дважды).
pub fn source_by_url(conn: &Connection, url: &str) -> rusqlite::Result<Option<i64>> {
    conn.query_row("SELECT id FROM sources WHERE url = ?1 LIMIT 1", params![url], |r| r.get(0))
        .optional()
}

// ---------- embeddings ----------

pub fn vec_to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub fn blob_to_vec(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let (mut dot, mut na, mut nb) = (0f32, 0f32, 0f32);
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

/// Все известные эмбеддинги фактов навыка (кроме указанного источника).
pub fn skill_embeddings(conn: &Connection, skill_id: Option<i64>, exclude_source: i64) -> rusqlite::Result<Vec<(i64, Vec<f32>)>> {
    let mut st = conn.prepare(
        "SELECT id, embedding FROM facts WHERE skill_id IS ?1 AND source_id != ?2 AND embedding IS NOT NULL AND dup_of IS NULL",
    )?;
    let rows = st.query_map(params![skill_id, exclude_source], |r| {
        let b: Vec<u8> = r.get(1)?;
        Ok((r.get(0)?, blob_to_vec(&b)))
    })?;
    rows.collect()
}

// ---------- cards ----------

#[derive(Debug, Clone, Serialize)]
pub struct CardRow {
    pub id: i64,
    pub source_id: Option<i64>,
    pub source_title: Option<String>,
    pub skill_name: Option<String>,
    pub topic_name: Option<String>,
    pub question: String,
    pub answer: String,
    pub due: String,
    pub fsrs_json: String,
}

const CARD_SELECT: &str = "SELECT c.id, c.source_id, s.title, k.name, t.name, c.question, c.answer, c.due, c.fsrs_json
     FROM cards c LEFT JOIN sources s ON s.id = c.source_id LEFT JOIN skills k ON k.id = c.skill_id
     LEFT JOIN topics t ON t.id = s.topic_id";

fn map_card(r: &rusqlite::Row) -> rusqlite::Result<CardRow> {
    Ok(CardRow {
        id: r.get(0)?,
        source_id: r.get(1)?,
        source_title: r.get(2)?,
        skill_name: r.get(3)?,
        topic_name: r.get(4)?,
        question: r.get(5)?,
        answer: r.get(6)?,
        due: r.get(7)?,
        fsrs_json: r.get(8)?,
    })
}

pub fn load_card(conn: &Connection, id: i64) -> rusqlite::Result<Option<CardRow>> {
    conn.query_row(&format!("{CARD_SELECT} WHERE c.id = ?1"), params![id], map_card)
        .optional()
}

/// Очередь: сначала карточки на повторение, затем новые в пределах дневного лимита.
/// Можно ограничить одной темой.
pub fn due_cards(
    conn: &Connection,
    now_rfc3339: &str,
    new_left_today: i64,
    limit: i64,
    topic_id: Option<i64>,
) -> rusqlite::Result<Vec<CardRow>> {
    let base = format!("{CARD_SELECT} WHERE c.suspended = 0 AND c.due <= ?1 AND (?3 IS NULL OR s.topic_id = ?3)");
    let mut out: Vec<CardRow> = {
        let mut st = conn.prepare(&format!(
            "{base} AND EXISTS (SELECT 1 FROM reviews r WHERE r.card_id = c.id) ORDER BY c.due LIMIT ?2"
        ))?;
        let rows = st.query_map(params![now_rfc3339, limit, topic_id], map_card)?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let room = (limit - out.len() as i64).min(new_left_today.max(0));
    if room > 0 {
        let mut st = conn.prepare(&format!(
            "{base} AND NOT EXISTS (SELECT 1 FROM reviews r WHERE r.card_id = c.id) ORDER BY c.id LIMIT ?2"
        ))?;
        let rows = st.query_map(params![now_rfc3339, room, topic_id], map_card)?;
        for r in rows {
            out.push(r?);
        }
    }
    Ok(out)
}

pub fn new_cards_reviewed_since(conn: &Connection, since_rfc3339: &str) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT COUNT(*) FROM (SELECT card_id, MIN(reviewed_at) AS first FROM reviews GROUP BY card_id)
         WHERE first >= ?1",
        params![since_rfc3339],
        |r| r.get(0),
    )
}

// ---------- inbox ----------

#[derive(Debug, Clone, Serialize)]
pub struct InboxItem {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub origin: String,
    pub added_at: String,
}

pub fn list_inbox(conn: &Connection) -> rusqlite::Result<Vec<InboxItem>> {
    let mut st = conn.prepare("SELECT id, url, title, origin, added_at FROM inbox WHERE status = 'new' ORDER BY id DESC")?;
    let rows = st.query_map([], |r| {
        Ok(InboxItem { id: r.get(0)?, url: r.get(1)?, title: r.get(2)?, origin: r.get(3)?, added_at: r.get(4)? })
    })?;
    rows.collect()
}

/// Добавляет ссылку во входящие. Возвращает false, если она уже разобрана или уже была во входящих.
pub fn inbox_add(conn: &Connection, url: &str, title: &str, origin: &str, now: &str) -> rusqlite::Result<bool> {
    if source_by_url(conn, url)?.is_some() {
        return Ok(false);
    }
    let n = conn.execute(
        "INSERT INTO inbox(url, title, origin, added_at) VALUES(?1, ?2, ?3, ?4) ON CONFLICT(url) DO NOTHING",
        params![url, title, origin, now],
    )?;
    Ok(n > 0)
}

// ---------- news ----------

#[derive(Debug, Clone, Serialize)]
pub struct NewsItem {
    pub id: i64,
    pub skill_id: Option<i64>,
    pub skill_name: Option<String>,
    pub feed: String,
    pub url: String,
    pub title: String,
    pub snippet: String,
    pub published: String,
    pub relevance: f64,
    pub reason: String,
}

pub fn list_news(conn: &Connection, min_relevance: f64) -> rusqlite::Result<Vec<NewsItem>> {
    let mut st = conn.prepare(
        "SELECT n.id, n.skill_id, k.name, n.feed, n.url, n.title, n.snippet, n.published, n.relevance, n.reason
         FROM news n LEFT JOIN skills k ON k.id = n.skill_id
         WHERE n.status = 'new' AND n.relevance >= ?1 ORDER BY n.relevance DESC, n.published DESC LIMIT 200",
    )?;
    let rows = st.query_map(params![min_relevance], |r| {
        Ok(NewsItem {
            id: r.get(0)?,
            skill_id: r.get(1)?,
            skill_name: r.get(2)?,
            feed: r.get(3)?,
            url: r.get(4)?,
            title: r.get(5)?,
            snippet: r.get(6)?,
            published: r.get(7)?,
            relevance: r.get(8)?,
            reason: r.get(9)?,
        })
    })?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{SecondsFormat, Utc};

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("la-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn new_card_flows_through_fsrs_queue() {
        let dir = temp_dir("fsrs");
        let conn = open(&dir.join("t.db")).unwrap();
        let now = Utc::now();
        let ts = |t: chrono::DateTime<Utc>| t.to_rfc3339_opts(SecondsFormat::Secs, true);
        let fresh = serde_json::to_string(&rs_fsrs::Card::new()).unwrap();
        conn.execute(
            "INSERT INTO cards(question, answer, due, fsrs_json, created_at) VALUES('q', 'a', ?1, ?2, ?1)",
            params![ts(now), fresh],
        )
        .unwrap();

        assert_eq!(due_cards(&conn, &ts(now), 1, 10, None).unwrap().len(), 1);
        assert_eq!(due_cards(&conn, &ts(now), 0, 10, None).unwrap().len(), 0);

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
        assert_eq!(due_cards(&conn, &ts(now), 5, 10, None).unwrap().len(), 0);
        assert_eq!(new_cards_reviewed_since(&conn, &ts(now - chrono::Duration::hours(1))).unwrap(), 1);
        let later = next.due + chrono::Duration::seconds(1);
        assert_eq!(due_cards(&conn, &ts(later), 0, 10, None).unwrap().len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn nested_folders_move_and_delete() {
        let dir = temp_dir("folders");
        let c = open(&dir.join("f.db")).unwrap();
        let algo = create_folder(&c, None, None, "Алгоритмы", "t").unwrap().unwrap();
        let graphs = create_folder(&c, Some(algo), None, "Графы", "t").unwrap().unwrap();
        let bfs = create_folder(&c, Some(graphs), None, "BFS", "t").unwrap().unwrap();
        assert_eq!(create_folder(&c, Some(algo), None, "графы", "t").unwrap(), Some(graphs));
        assert_eq!(get_topic(&c, bfs).unwrap().unwrap().path, vec!["Алгоритмы", "Графы", "BFS"]);
        // Нельзя положить папку в собственную подпапку.
        assert!(move_topic(&c, algo, Some(bfs)).is_err());
        move_topic(&c, bfs, None).unwrap();
        assert_eq!(get_topic(&c, bfs).unwrap().unwrap().path, vec!["BFS"]);
        c.execute("INSERT INTO sources(kind, status, topic_id, created_at) VALUES('text', 'done', ?1, 'x')", params![graphs]).unwrap();
        move_topic(&c, bfs, Some(graphs)).unwrap();
        delete_folder(&c, graphs).unwrap();
        let topic: Option<i64> = c.query_row("SELECT topic_id FROM sources", [], |r| r.get(0)).unwrap();
        assert_eq!(topic, Some(algo));
        assert_eq!(get_topic(&c, bfs).unwrap().unwrap().parent_id, Some(algo));
        assert_eq!(get_source(&c, 1).unwrap().unwrap().topic_path, vec!["Алгоритмы"]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn migrates_v1_facts_and_finds_topics() {
        let dir = temp_dir("mig");
        let p = dir.join("old.db");
        {
            let c = Connection::open(&p).unwrap();
            c.execute_batch(SCHEMA_V1).unwrap();
            c.execute_batch("PRAGMA user_version = 1").unwrap();
            c.execute(
                "INSERT INTO sources(kind, status, facts_json, created_at) VALUES('text', 'done', ?1, 'x')",
                params![r#"[{"text":"a","importance":"high"},{"text":"b"}]"#],
            )
            .unwrap();
        }
        let c = open(&p).unwrap();
        assert_eq!(source_facts(&c, 1).unwrap().len(), 2);
        let a = find_or_create_topic(&c, None, "Алгоритмы", "t").unwrap();
        let b = find_or_create_topic(&c, None, "алгоритмы ", "t").unwrap();
        assert_eq!(a, b);
        assert_eq!(list_topics(&c).unwrap().len(), 1);
        assert!(inbox_add(&c, "https://x", "X", "browser", "t").unwrap());
        assert!(!inbox_add(&c, "https://x", "X", "browser", "t").unwrap());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn embeddings_roundtrip() {
        let v = vec![0.5f32, -1.0, 2.0];
        assert_eq!(blob_to_vec(&vec_to_blob(&v)), v);
        assert!((cosine(&v, &v) - 1.0).abs() < 1e-6);
    }
}
