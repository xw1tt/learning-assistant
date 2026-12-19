mod article;
mod book;
mod bridge;
mod db;
mod llm;
mod media;
mod news;
mod obsidian;
mod youtube;

use chrono::{DateTime, Local, SecondsFormat, TimeZone, Utc};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Semaphore;

pub struct AppState {
    db: Mutex<Connection>,
    /// Ограничивает число материалов, которые разбираются одновременно.
    jobs: Arc<Semaphore>,
    bridge_error: Mutex<Option<String>>,
}

type Res<T> = Result<T, String>;

fn e<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

fn ts(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub(crate) fn now() -> String {
    ts(Utc::now())
}

/// Начало сегодняшнего дня по местному времени, в UTC.
fn start_of_today_utc() -> DateTime<Utc> {
    let today = Local::now().date_naive().and_hms_opt(0, 0, 0).expect("midnight");
    Local
        .from_local_datetime(&today)
        .earliest()
        .unwrap_or_else(Local::now)
        .with_timezone(&Utc)
}

pub(crate) fn with_db<T>(app: &AppHandle, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Res<T> {
    let state = app.state::<AppState>();
    let conn = state.db.lock().map_err(e)?;
    f(&conn).map_err(e)
}

// ---------------- settings ----------------

#[tauri::command]
fn get_settings(state: State<AppState>) -> Res<db::Settings> {
    db::load_settings(&*state.db.lock().map_err(e)?).map_err(e)
}

#[tauri::command]
fn save_settings(state: State<AppState>, settings: db::Settings) -> Res<db::Settings> {
    let s = settings.with_defaults();
    db::save_settings(&*state.db.lock().map_err(e)?, &s).map_err(e)?;
    Ok(s)
}

#[derive(Serialize)]
struct ToolsStatus {
    ytdlp: Result<String, String>,
    ffmpeg: Result<String, String>,
    whisper: Result<String, String>,
    bridge: Result<String, String>,
}

async fn tool_version(program: &str, arg: &str) -> Result<String, String> {
    let mut c = tokio::process::Command::new(program);
    #[cfg(windows)]
    {
        c.creation_flags(0x0800_0000);
    }
    let out = c.arg(arg).output().await.map_err(|err| format!("не найден ({program}): {err}"))?;
    let text = String::from_utf8_lossy(if out.stdout.is_empty() { &out.stderr } else { &out.stdout }).to_string();
    Ok(text.lines().next().unwrap_or("").trim().chars().take(80).collect())
}

#[tauri::command]
async fn check_tools(app: AppHandle) -> Res<ToolsStatus> {
    let s = with_db(&app, db::load_settings)?;
    let bridge = match app.state::<AppState>().bridge_error.lock().map_err(e)?.clone() {
        Some(err) => Err(err),
        None => Ok(format!("слушает 127.0.0.1:{}", bridge::PORT)),
    };
    let whisper = if s.transcriber == "whisper" {
        tool_version(&s.whisper_cli_path, "--help").await.map(|_| "найден".to_string())
    } else {
        Ok("не используется".to_string())
    };
    Ok(ToolsStatus {
        ytdlp: youtube::version(&s.ytdlp_path).await,
        ffmpeg: tool_version(&s.ffmpeg_path, "-version").await,
        whisper,
        bridge,
    })
}

// ---------------- skills ----------------

#[derive(Deserialize)]
struct SkillInput {
    id: Option<i64>,
    name: String,
    level: String,
    goal: String,
    #[serde(default)]
    feeds: String,
}

#[tauri::command]
fn list_skills(state: State<AppState>) -> Res<Vec<db::Skill>> {
    db::list_skills(&*state.db.lock().map_err(e)?).map_err(e)
}

#[tauri::command]
fn save_skill(state: State<AppState>, skill: SkillInput) -> Res<i64> {
    let name = skill.name.trim();
    if name.is_empty() {
        return Err("Введите название навыка".into());
    }
    let conn = state.db.lock().map_err(e)?;
    match skill.id {
        Some(id) => {
            conn.execute(
                "UPDATE skills SET name = ?1, level = ?2, goal = ?3, feeds = ?4 WHERE id = ?5",
                params![name, skill.level.trim(), skill.goal.trim(), skill.feeds.trim(), id],
            )
            .map_err(e)?;
            Ok(id)
        }
        None => {
            conn.execute(
                "INSERT INTO skills(name, level, goal, feeds, created_at) VALUES(?1, ?2, ?3, ?4, ?5)",
                params![name, skill.level.trim(), skill.goal.trim(), skill.feeds.trim(), now()],
            )
            .map_err(e)?;
            Ok(conn.last_insert_rowid())
        }
    }
}

#[tauri::command]
fn delete_skill(state: State<AppState>, id: i64) -> Res<()> {
    state.db.lock().map_err(e)?.execute("DELETE FROM skills WHERE id = ?1", params![id]).map_err(e)?;
    Ok(())
}

// ---------------- topics ----------------

#[tauri::command]
fn list_topics(state: State<AppState>) -> Res<Vec<db::Topic>> {
    db::list_topics(&*state.db.lock().map_err(e)?).map_err(e)
}

#[derive(Serialize)]
struct TopicDetail {
    topic: db::Topic,
    sources: Vec<db::SourceListItem>,
    facts: Vec<db::FactRow>,
    due_cards: i64,
}

#[tauri::command]
fn get_topic(state: State<AppState>, id: i64) -> Res<Option<TopicDetail>> {
    let conn = state.db.lock().map_err(e)?;
    let Some(topic) = db::get_topic(&conn, id).map_err(e)? else { return Ok(None) };
    let due: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM cards c JOIN sources s ON s.id = c.source_id WHERE s.topic_id = ?1 AND c.suspended = 0 AND c.due <= ?2",
            params![id, now()],
            |r| r.get(0),
        )
        .map_err(e)?;
    Ok(Some(TopicDetail {
        sources: db::list_sources(&conn, Some(id)).map_err(e)?,
        facts: db::topic_facts(&conn, id).map_err(e)?,
        topic,
        due_cards: due,
    }))
}

#[tauri::command]
fn create_topic(app: AppHandle, name: String, skill_id: Option<i64>, parent_id: Option<i64>) -> Res<i64> {
    let id = with_db(&app, |c| db::create_folder(c, parent_id, skill_id, &name, &now()))?
        .ok_or_else(|| "Введите название папки".to_string())?;
    let _ = app.emit("topic-updated", id);
    Ok(id)
}

fn has_vault(app: &AppHandle) -> bool {
    with_db(app, db::load_settings).map(|s| !s.obsidian_vault.trim().is_empty()).unwrap_or(false)
}

/// После переименования или переноса папки переписывает заметки всего поддерева в Obsidian.
fn reexport_subtree(app: &AppHandle, id: i64) {
    if !has_vault(app) {
        return;
    }
    let ids = with_db(app, |c| db::topic_subtree(c, id)).unwrap_or_default();
    for t in ids {
        let _ = export_topic_all(app, t);
    }
}

#[tauri::command]
fn rename_topic(app: AppHandle, id: i64, name: String, skill_id: Option<i64>) -> Res<()> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Введите название темы".into());
    }
    with_db(&app, |c| c.execute("UPDATE topics SET name = ?1, skill_id = ?2 WHERE id = ?3", params![name, skill_id, id]))?;
    let _ = app.emit("topic-updated", id);
    reexport_subtree(&app, id);
    Ok(())
}

/// Переименование папки без смены навыка.
#[tauri::command]
fn rename_folder(app: AppHandle, id: i64, name: String) -> Res<()> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Введите название папки".into());
    }
    with_db(&app, |c| c.execute("UPDATE topics SET name = ?1 WHERE id = ?2", params![name, id]))?;
    let _ = app.emit("topic-updated", id);
    reexport_subtree(&app, id);
    Ok(())
}

/// Перенос папки в другую папку (`parent_id = None` — на верхний уровень).
#[tauri::command]
fn move_topic(app: AppHandle, id: i64, parent_id: Option<i64>) -> Res<()> {
    if Some(id) == parent_id {
        return Ok(());
    }
    with_db(&app, |c| Ok(db::move_topic(c, id, parent_id)))??;
    let _ = app.emit("topic-updated", id);
    reexport_subtree(&app, id);
    Ok(())
}

/// Сливает тему `from` в `into`: все материалы и подпапки переезжают, общий конспект пересобирается.
#[tauri::command]
fn merge_topics(app: AppHandle, from: i64, into: i64) -> Res<()> {
    if from == into {
        return Ok(());
    }
    let inside = with_db(&app, |c| db::topic_subtree(c, from))?;
    if inside.contains(&into) {
        return Err("Нельзя объединить папку с её собственной подпапкой".into());
    }
    let old_note: String = with_db(&app, |c| {
        let note: String = c.query_row("SELECT note_path FROM topics WHERE id = ?1", params![from], |r| r.get(0))?;
        c.execute("UPDATE sources SET topic_id = ?1 WHERE topic_id = ?2", params![into, from])?;
        c.execute("UPDATE topics SET parent_id = ?1 WHERE parent_id = ?2", params![into, from])?;
        c.execute("DELETE FROM topics WHERE id = ?1", params![from])?;
        Ok(note)
    })?;
    remove_note(&app, &old_note);
    reexport_subtree(&app, into);
    let _ = app.emit("topic-updated", into);
    let _ = app.emit("source-updated", -1);
    schedule_overview(app, into, true);
    Ok(())
}

/// Удаляет папку. Материалы и подпапки не удаляются, а поднимаются на уровень выше.
#[tauri::command]
fn delete_topic(app: AppHandle, id: i64) -> Res<()> {
    let (note, parent, moved): (String, Option<i64>, Vec<i64>) = with_db(&app, |c| {
        let (note, parent): (String, Option<i64>) =
            c.query_row("SELECT note_path, parent_id FROM topics WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let mut st = c.prepare("SELECT id FROM sources WHERE topic_id = ?1")?;
        let moved = st.query_map(params![id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
        db::delete_folder(c, id)?;
        Ok((note, parent, moved))
    })?;
    remove_note(&app, &note);
    if let Some(p) = parent {
        reexport_subtree(&app, p);
        if !moved.is_empty() {
            schedule_overview(app.clone(), p, false);
        }
    } else if has_vault(&app) {
        for sid in &moved {
            let _ = export_source(&app, *sid);
        }
    }
    let _ = app.emit("topic-updated", id);
    let _ = app.emit("source-updated", -1);
    Ok(())
}

fn remove_note(app: &AppHandle, path: &str) {
    if path.is_empty() {
        return;
    }
    if let Ok(s) = with_db(app, db::load_settings) {
        let p = PathBuf::from(path);
        if !s.obsidian_vault.is_empty() && p.starts_with(&s.obsidian_vault) && p.is_file() {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[tauri::command]
async fn refresh_topic_overview(app: AppHandle, id: i64) -> Res<()> {
    update_overview(&app, id).await?;
    let _ = app.emit("topic-updated", id);
    Ok(())
}

#[tauri::command]
fn export_topic(app: AppHandle, id: i64) -> Res<String> {
    export_topic_all(&app, id)
}

/// Переписывает заметки всех материалов темы и страницу темы в Obsidian.
fn export_topic_all(app: &AppHandle, id: i64) -> Res<String> {
    let s = with_db(app, db::load_settings)?;
    if s.obsidian_vault.trim().is_empty() {
        return Err("Не указана папка хранилища Obsidian (Настройки).".into());
    }
    let ids: Vec<i64> = with_db(app, |c| Ok(db::list_sources(c, Some(id))?.into_iter().map(|x| x.id).collect()))?;
    for sid in ids {
        let _ = export_source(app, sid);
    }
    export_topic_note(app, id)
}

fn export_topic_note(app: &AppHandle, id: i64) -> Res<String> {
    let s = with_db(app, db::load_settings)?;
    if s.obsidian_vault.trim().is_empty() {
        return Err("Не указана папка хранилища Obsidian (Настройки).".into());
    }
    let (topic, sources) = with_db(app, |c| {
        let t = db::get_topic(c, id)?;
        let items = db::list_sources(c, Some(id))?;
        let mut full = Vec::new();
        for it in items.iter().filter(|x| x.status == "done") {
            if let Some(src) = db::get_source(c, it.id)? {
                full.push(src);
            }
        }
        Ok((t, full))
    })?;
    let topic = topic.ok_or("Тема не найдена")?;
    let path = obsidian::write_topic(&s.obsidian_vault, &s.obsidian_folder, &topic, &sources)?;
    with_db(app, |c| c.execute("UPDATE topics SET note_path = ?1 WHERE id = ?2", params![path, id]))?;
    Ok(path)
}

/// Пересобирает общий конспект темы из конспектов всех её материалов.
async fn update_overview(app: &AppHandle, topic_id: i64) -> Res<()> {
    let (settings, topic, materials, skill) = with_db(app, |c| {
        let s = db::load_settings(c)?;
        let t = db::get_topic(c, topic_id)?;
        let items = db::list_sources(c, Some(topic_id))?;
        let mut mats = Vec::new();
        for it in items.iter().filter(|x| x.status == "done" && x.verdict != "skip") {
            if let Some(src) = db::get_source(c, it.id)? {
                let facts = src.facts.iter().filter(|f| !f.known).map(|f| f.text.clone()).collect();
                mats.push((src.item.title.clone(), src.summary.clone(), facts));
            }
        }
        let skill = match t.as_ref().and_then(|t| t.skill_id) {
            Some(id) => db::get_skill(c, id)?,
            None => None,
        };
        Ok((s, t, mats, skill))
    })?;
    let topic = topic.ok_or("Тема не найдена")?;
    if materials.is_empty() {
        return Ok(());
    }
    let ctx = llm::LearnerContext {
        skill,
        known_facts: vec![],
        topics: vec![],
        topic_hint: String::new(),
        language: settings.output_language.clone(),
    };
    let overview = llm::topic_overview(&settings, &ctx, &topic.name, &materials).await?;
    with_db(app, |c| {
        c.execute("UPDATE topics SET overview = ?1, overview_at = ?2 WHERE id = ?3", params![overview, now(), topic_id])
    })?;
    if !settings.obsidian_vault.trim().is_empty() {
        let _ = export_topic_note(app, topic_id);
    }
    Ok(())
}

/// Обновляет конспект темы в фоне. Пока в теме что-то разбирается, ждём последнего материала.
fn schedule_overview(app: AppHandle, topic_id: i64, force: bool) {
    tauri::async_runtime::spawn(async move {
        let busy: i64 = with_db(&app, |c| {
            c.query_row("SELECT COUNT(*) FROM sources WHERE topic_id = ?1 AND status = 'processing'", params![topic_id], |r| r.get(0))
        })
        .unwrap_or(0);
        if busy > 0 && !force {
            return;
        }
        let settings = with_db(&app, db::load_settings);
        let manual = settings.as_ref().map(|s| s.topic_overview_manual).unwrap_or(false);
        let has_vault = settings.as_ref().map(|s| !s.obsidian_vault.trim().is_empty()).unwrap_or(false);
        if manual && !force {
            if has_vault {
                let _ = export_topic_note(&app, topic_id);
            }
        } else if let Err(err) = update_overview(&app, topic_id).await {
            eprintln!("overview {topic_id}: {err}");
        }
        let _ = app.emit("topic-updated", topic_id);
    });
}

// ---------------- sources ----------------

#[tauri::command]
fn list_sources(state: State<AppState>, topic_id: Option<i64>) -> Res<Vec<db::SourceListItem>> {
    db::list_sources(&*state.db.lock().map_err(e)?, topic_id).map_err(e)
}

#[tauri::command]
fn get_source(state: State<AppState>, id: i64) -> Res<Option<db::Source>> {
    db::get_source(&*state.db.lock().map_err(e)?, id).map_err(e)
}

#[tauri::command]
fn delete_source(app: AppHandle, id: i64) -> Res<()> {
    let (note, topic): (String, Option<i64>) = with_db(&app, |c| {
        let r = c.query_row("SELECT note_path, topic_id FROM sources WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        c.execute("DELETE FROM sources WHERE id = ?1", params![id])?;
        Ok(r)
    })?;
    remove_note(&app, &note);
    if let Some(t) = topic {
        let _ = export_topic_note(&app, t);
    }
    Ok(())
}

fn is_youtube(url: &str) -> bool {
    let u = url.to_lowercase();
    u.contains("youtube.com/") || u.contains("youtu.be/")
}

#[allow(clippy::too_many_arguments)]
fn insert_source(
    app: &AppHandle,
    kind: &str,
    url: &str,
    title: &str,
    skill_id: Option<i64>,
    topic_id: Option<i64>,
    file_path: &str,
    content: &str,
) -> Res<i64> {
    with_db(app, |c| {
        c.execute(
            "INSERT INTO sources(skill_id, topic_id, kind, url, title, file_path, content, content_chars, status, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'processing', ?9)",
            params![skill_id, topic_id, kind, url, title, file_path, content, content.chars().count() as i64, now()],
        )?;
        let id = c.last_insert_rowid();
        if !url.is_empty() {
            c.execute("UPDATE inbox SET status = 'done' WHERE url = ?1", params![url])?;
        }
        Ok(id)
    })
}

/// Добавляет ссылку: YouTube или статью. Уже разобранная ссылка не дублируется.
pub(crate) fn add_url_internal(app: &AppHandle, url: &str, title: &str, skill_id: Option<i64>, topic_id: Option<i64>) -> Res<i64> {
    let url = bridge::normalize_url(url);
    if !url.starts_with("http") {
        return Err("Нужна ссылка, начинающаяся с http".into());
    }
    if let Some(id) = with_db(app, |c| db::source_by_url(c, &url))? {
        return Ok(id);
    }
    let kind = if is_youtube(&url) { "youtube" } else { "article" };
    let shown = if title.trim().is_empty() { url.as_str() } else { title.trim() };
    let id = insert_source(app, kind, &url, shown, skill_id, topic_id, "", "")?;
    spawn_processing(app.clone(), id);
    Ok(id)
}

#[tauri::command]
fn add_url(app: AppHandle, url: String, skill_id: Option<i64>, topic_id: Option<i64>) -> Res<Vec<i64>> {
    // Можно вставить сразу несколько ссылок через пробел или с новой строки.
    let mut ids = Vec::new();
    for line in url.split_whitespace().filter(|l| l.starts_with("http")) {
        ids.push(add_url_internal(&app, line, "", skill_id, topic_id)?);
    }
    if ids.is_empty() {
        return Err("Вставьте ссылку на видео или статью".into());
    }
    Ok(ids)
}

#[tauri::command]
fn add_text(app: AppHandle, title: String, text: String, url: String, skill_id: Option<i64>, topic_id: Option<i64>) -> Res<i64> {
    if text.trim().chars().count() < 50 {
        return Err("Текст слишком короткий".into());
    }
    let title = if title.trim().is_empty() { "Заметка".to_string() } else { title.trim().to_string() };
    let id = insert_source(&app, "text", url.trim(), &title, skill_id, topic_id, "", &text)?;
    spawn_processing(app, id);
    Ok(id)
}

fn file_kind(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_lowercase();
    if media::VIDEO_EXT.contains(&ext.as_str()) {
        Some("video")
    } else if ["pdf", "epub", "txt", "md"].contains(&ext.as_str()) {
        Some("book")
    } else {
        None
    }
}

/// Книги (PDF, EPUB, TXT) и локальные видео/аудио.
#[tauri::command]
fn add_files(app: AppHandle, paths: Vec<String>, skill_id: Option<i64>, topic_id: Option<i64>) -> Res<Vec<i64>> {
    let mut ids = Vec::new();
    for p in paths {
        let path = PathBuf::from(&p);
        let Some(kind) = file_kind(&path) else { continue };
        let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Файл").to_string();
        let id = insert_source(&app, kind, "", &title, skill_id, topic_id, &p, "")?;
        spawn_processing(app.clone(), id);
        ids.push(id);
    }
    if ids.is_empty() {
        return Err("Не найдено поддерживаемых файлов (видео, аудио, PDF, EPUB, TXT)".into());
    }
    Ok(ids)
}

/// Папка курса: все видео внутри становятся материалами одной темы с названием папки.
#[tauri::command]
fn add_course_folder(app: AppHandle, path: String, skill_id: Option<i64>, topic_id: Option<i64>) -> Res<Vec<i64>> {
    let dir = PathBuf::from(&path);
    let videos = media::list_videos(&dir);
    if videos.is_empty() {
        return Err("В папке нет видео".into());
    }
    let course = dir.file_name().and_then(|s| s.to_str()).unwrap_or("Курс").to_string();
    let topic = with_db(&app, |c| match topic_id {
        // Курс внутри открытой папки становится её подпапкой.
        Some(parent) => db::create_folder(c, Some(parent), skill_id, &course, &now()),
        None => db::find_or_create_topic(c, skill_id, &course, &now()),
    })?;
    let _ = app.emit("topic-updated", topic.unwrap_or(-1));
    let mut ids = Vec::new();
    for v in videos {
        let p = v.to_string_lossy().to_string();
        let exists: bool =
            with_db(&app, |c| c.query_row("SELECT COUNT(*) > 0 FROM sources WHERE file_path = ?1", params![p], |r| r.get(0)))?;
        if exists {
            continue;
        }
        let title = v.file_stem().and_then(|s| s.to_str()).unwrap_or("Урок").to_string();
        let id = insert_source(&app, "video", "", &title, skill_id, topic, &p, "")?;
        spawn_processing(app.clone(), id);
        ids.push(id);
    }
    Ok(ids)
}

#[tauri::command]
fn retry_source(app: AppHandle, id: i64) -> Res<()> {
    with_db(&app, |c| c.execute("UPDATE sources SET status = 'processing', error = '' WHERE id = ?1", params![id]))?;
    spawn_processing(app, id);
    Ok(())
}

/// Повторно отправляет в разбор все материалы с ошибкой.
#[tauri::command]
fn retry_failed(app: AppHandle) -> Res<usize> {
    let ids: Vec<i64> = with_db(&app, |c| {
        let mut st = c.prepare("SELECT id FROM sources WHERE status = 'error'")?;
        let rows = st.query_map([], |r| r.get(0))?;
        rows.collect()
    })?;
    for id in &ids {
        with_db(&app, |c| c.execute("UPDATE sources SET status = 'processing', error = '' WHERE id = ?1", params![id]))?;
        spawn_processing(app.clone(), *id);
    }
    Ok(ids.len())
}

/// Переносит материал в другую тему (или создаёт новую по имени).
#[tauri::command]
fn set_source_topic(app: AppHandle, id: i64, topic_id: Option<i64>, new_topic: Option<String>) -> Res<()> {
    let target = match new_topic.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => with_db(&app, |c| {
            let skill: Option<i64> = c.query_row("SELECT skill_id FROM sources WHERE id = ?1", params![id], |r| r.get(0))?;
            db::create_folder(c, None, skill, name, &now())
        })?,
        None => topic_id,
    };
    move_sources(app, vec![id], target)
}

/// Переносит материалы в папку темы (`topic_id = None` — «Без темы»).
#[tauri::command]
fn move_sources(app: AppHandle, ids: Vec<i64>, topic_id: Option<i64>) -> Res<()> {
    let mut touched: Vec<i64> = Vec::new();
    with_db(&app, |c| {
        let tx = c.unchecked_transaction()?;
        for id in &ids {
            let old: Option<i64> = tx.query_row("SELECT topic_id FROM sources WHERE id = ?1", params![id], |r| r.get(0))?;
            if old == topic_id {
                continue;
            }
            tx.execute("UPDATE sources SET topic_id = ?1 WHERE id = ?2", params![topic_id, id])?;
            touched.extend(old);
        }
        tx.commit()
    })?;
    touched.extend(topic_id);
    touched.sort_unstable();
    touched.dedup();
    for id in &ids {
        let _ = app.emit("source-updated", *id);
    }
    for t in &touched {
        let _ = app.emit("topic-updated", *t);
    }
    if has_vault(&app) {
        for id in &ids {
            let _ = export_source(&app, *id);
        }
    }
    for t in touched {
        schedule_overview(app.clone(), t, false);
    }
    Ok(())
}

fn spawn_processing(app: AppHandle, id: i64) {
    let _ = app.emit("source-updated", id);
    tauri::async_runtime::spawn(async move {
        let jobs = app.state::<AppState>().jobs.clone();
        let _permit = jobs.acquire_owned().await;
        let result = process_source(&app, id).await;
        if let Err(msg) = &result {
            let _ = with_db(&app, |c| c.execute("UPDATE sources SET status = 'error', error = ?1 WHERE id = ?2", params![msg, id]));
        }
        let _ = app.emit("source-updated", id);
        if let Ok(Some(topic)) = result {
            schedule_overview(app.clone(), topic, false);
        }
    });
}

struct Loaded {
    kind: String,
    url: String,
    title: String,
    file_path: String,
    content: String,
    skill_id: Option<i64>,
    topic_id: Option<i64>,
    duration_sec: i64,
}

/// Конвейер: получить содержимое → выжимка ИИ → тема, факты, повторы, карточки → Obsidian.
/// Возвращает тему материала.
async fn process_source(app: &AppHandle, id: i64) -> Res<Option<i64>> {
    let (settings, src) = with_db(app, |c| {
        let s = db::load_settings(c)?;
        let src = c.query_row(
            "SELECT kind, url, title, file_path, content, skill_id, topic_id, duration_sec FROM sources WHERE id = ?1",
            params![id],
            |r| {
                Ok(Loaded {
                    kind: r.get(0)?,
                    url: r.get(1)?,
                    title: r.get(2)?,
                    file_path: r.get(3)?,
                    content: r.get(4)?,
                    skill_id: r.get(5)?,
                    topic_id: r.get(6)?,
                    duration_sec: r.get(7)?,
                })
            },
        )?;
        Ok((s, src))
    })?;

    let topic_hint = match src.kind.as_str() {
        "video" | "book" => Path::new(&src.file_path)
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    };
    let ctx = with_db(app, |c| {
        let skill = match src.skill_id {
            Some(sid) => db::get_skill(c, sid)?,
            None => None,
        };
        let known = match src.skill_id {
            Some(sid) => db::recent_facts_for_skill(c, sid, id, 60)?,
            None => vec![],
        };
        Ok(llm::LearnerContext {
            skill,
            known_facts: known,
            topics: db::topic_names(c, src.skill_id)?,
            topic_hint,
            language: settings.output_language.clone(),
        })
    })?;

    let set_meta = |title: &str, duration: i64, content: &str| -> Res<()> {
        with_db(app, |c| {
            c.execute(
                "UPDATE sources SET title = ?1, duration_sec = CASE WHEN ?2 > 0 THEN ?2 ELSE duration_sec END,
                     content = ?3, content_chars = ?4 WHERE id = ?5",
                params![title, duration, content, content.chars().count() as i64, id],
            )
        })?;
        let _ = app.emit("source-updated", id);
        Ok(())
    };

    let mut title = src.title.clone();
    let digest = match src.kind.as_str() {
        "youtube" => {
            let mut text = src.content.clone();
            let mut ytdlp_err = String::new();
            let mut duration_sec = src.duration_sec;
            if text.is_empty() {
                match youtube::fetch(&src.url, &settings.ytdlp_path, &settings.proxy, &settings.sub_langs).await {
                    Ok(info) => {
                        title = info.title.clone();
                        if info.duration_sec > 0 {
                            duration_sec = info.duration_sec;
                        }
                        text = info.transcript.unwrap_or_default();
                        set_meta(&title, info.duration_sec, &text)?;
                    }
                    Err(err) if settings.provider != "gemini" => return Err(err),
                    Err(err) => ytdlp_err = err,
                }
            }
            if text.trim().is_empty() {
                llm::digest(&settings, &ctx, llm::Material::YoutubeVideo { url: &src.url, duration_sec })
                    .await
                    .map_err(|err| if ytdlp_err.is_empty() { err } else { format!("{err}\n\nСубтитры не получены: {ytdlp_err}") })?
            } else {
                llm::digest(&settings, &ctx, llm::Material::Text { title: &title, text: &text }).await?
            }
        }
        "article" => {
            let mut text = src.content.clone();
            if text.is_empty() {
                let a = article::fetch(&src.url, &settings.proxy).await?;
                if !a.title.is_empty() {
                    title = a.title;
                }
                text = a.text;
                set_meta(&title, 0, &text)?;
            }
            llm::digest(&settings, &ctx, llm::Material::Text { title: &title, text: &text }).await?
        }
        "book" => {
            let path = PathBuf::from(&src.file_path);
            let b = tauri::async_runtime::spawn_blocking(move || book::read(&path)).await.map_err(e)??;
            title = b.title.clone();
            let chars: i64 = b.chapters.iter().map(|(_, t)| t.chars().count() as i64).sum();
            with_db(app, |c| c.execute("UPDATE sources SET title = ?1, content_chars = ?2 WHERE id = ?3", params![title, chars, id]))?;
            let _ = app.emit("source-updated", id);
            llm::digest(&settings, &ctx, llm::Material::Book { title: &title, chapters: &b.chapters }).await?
        }
        "video" => {
            let input = PathBuf::from(&src.file_path);
            if !input.is_file() {
                return Err(format!("Файл не найден: {}", src.file_path));
            }
            if !src.content.trim().is_empty() {
                llm::digest(&settings, &ctx, llm::Material::Text { title: &title, text: &src.content }).await?
            } else {
                let dir = media::temp_dir("media");
                let whisper = settings.transcriber == "whisper";
                let result = async {
                    let (audio, duration) = media::extract_audio(&settings.ffmpeg_path, &input, &dir, whisper).await?;
                    if whisper {
                        let text = media::whisper(&settings.whisper_cli_path, &settings.whisper_model_path, &audio, &dir).await?;
                        set_meta(&title, duration, &text)?;
                        llm::digest(&settings, &ctx, llm::Material::Text { title: &title, text: &text }).await
                    } else {
                        set_meta(&title, duration, "")?;
                        let uri = llm::gemini_upload(&settings, &audio, "audio/mpeg").await?;
                        llm::digest(&settings, &ctx, llm::Material::GeminiFile { title: &title, uri: &uri, mime: "audio/mpeg", duration_sec: duration }).await
                    }
                }
                .await;
                let _ = tokio::fs::remove_dir_all(&dir).await;
                result?
            }
        }
        _ => llm::digest(&settings, &ctx, llm::Material::Text { title: &title, text: &src.content }).await?,
    };

    // Название: для текстов без заголовка берём предложенное моделью.
    let final_title = if (title.is_empty() || title == src.url || title == "Заметка") && !digest.title.trim().is_empty() {
        digest.title.trim().to_string()
    } else {
        title.clone()
    };

    // Эмбеддинги считаем до записи, чтобы не держать базу заблокированной во время сетевого запроса.
    let fact_texts: Vec<String> = digest.facts.iter().map(|f| f.text.trim().to_string()).collect();
    let card_texts: Vec<String> = digest.cards.iter().map(|c| format!("{} {}", c.question.trim(), c.answer.trim())).collect();
    let mut all = fact_texts.clone();
    all.extend(card_texts.iter().cloned());
    let vectors: Option<Vec<Vec<f32>>> = match llm::embed(&settings, &all).await {
        Ok(Some(v)) if v.len() == all.len() && !all.is_empty() => Some(v),
        Ok(_) => None,
        Err(err) => {
            eprintln!("embeddings: {err}");
            None
        }
    };
    let (fact_vecs, card_vecs) = match &vectors {
        Some(v) => (Some(&v[..fact_texts.len()]), Some(&v[fact_texts.len()..])),
        None => (None, None),
    };

    let fresh_json = serde_json::to_string(&rs_fsrs::Card::new()).map_err(e)?;
    let stamp = now();
    let threshold = settings.dup_threshold as f32;
    let topic_id = with_db(app, |c| {
        let tx = c.unchecked_transaction()?;
        let topic_id = match src.topic_id {
            Some(t) => Some(t),
            None if settings.manual_topics => None,
            None => db::find_or_create_topic(&tx, src.skill_id, &digest.topic, &stamp)?,
        };

        // Факты: сравниваем с уже известными по навыку.
        let known = if fact_vecs.is_some() { db::skill_embeddings(&tx, src.skill_id, id)? } else { vec![] };
        tx.execute("DELETE FROM facts WHERE source_id = ?1", params![id])?;
        let mut new_count = 0usize;
        for (i, f) in digest.facts.iter().enumerate() {
            let vec = fact_vecs.map(|v| &v[i]);
            let dup = vec.and_then(|v| {
                known
                    .iter()
                    .map(|(kid, kv)| (*kid, db::cosine(v, kv)))
                    .filter(|(_, sim)| *sim >= threshold)
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(kid, _)| kid)
            });
            if dup.is_none() {
                new_count += 1;
            }
            tx.execute(
                "INSERT INTO facts(source_id, skill_id, text, importance, embedding, dup_of, created_at) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id, src.skill_id, f.text.trim(), f.importance, vec.map(|v| db::vec_to_blob(v)), dup, stamp],
            )?;
        }
        let novelty = if fact_vecs.is_some() && !digest.facts.is_empty() {
            new_count as f64 / digest.facts.len() as f64
        } else {
            -1.0
        };

        // Карточки: без истории повторений заменяем; почти совпадающие с существующими отключаем.
        tx.execute(
            "DELETE FROM cards WHERE source_id = ?1 AND NOT EXISTS (SELECT 1 FROM reviews r WHERE r.card_id = cards.id)",
            params![id],
        )?;
        let existing_cards: Vec<Vec<f32>> = if card_vecs.is_some() {
            let mut st = tx.prepare("SELECT embedding FROM cards WHERE skill_id IS ?1 AND source_id != ?2 AND embedding IS NOT NULL")?;
            let rows = st.query_map(params![src.skill_id, id], |r| r.get::<_, Vec<u8>>(0))?;
            rows.filter_map(|r| r.ok()).map(|b| db::blob_to_vec(&b)).collect()
        } else {
            vec![]
        };
        for (i, qa) in digest.cards.iter().enumerate() {
            let vec = card_vecs.map(|v| &v[i]);
            let dup = vec.map(|v| existing_cards.iter().any(|k| db::cosine(v, k) >= threshold)).unwrap_or(false);
            tx.execute(
                "INSERT INTO cards(source_id, skill_id, question, answer, due, fsrs_json, suspended, embedding, created_at)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?5)",
                params![id, src.skill_id, qa.question.trim(), qa.answer.trim(), stamp, fresh_json, dup as i64, vec.map(|v| db::vec_to_blob(v))],
            )?;
        }

        tx.execute(
            "UPDATE sources SET title = ?1, summary = ?2, verdict = ?3, verdict_reason = ?4, chapters_json = ?5,
                 topic_id = ?6, novelty = ?7, status = 'done', error = '' WHERE id = ?8",
            params![
                final_title,
                digest.summary,
                digest.verdict,
                digest.verdict_reason,
                serde_json::to_string(&digest.chapters).unwrap_or_else(|_| "[]".into()),
                topic_id,
                novelty,
                id
            ],
        )?;
        tx.commit()?;
        Ok(topic_id)
    })?;

    if !settings.obsidian_vault.trim().is_empty() {
        if let Err(err) = export_source(app, id) {
            with_db(app, |c| c.execute("UPDATE sources SET error = ?1 WHERE id = ?2", params![format!("Obsidian: {err}"), id]))?;
        }
    }
    Ok(topic_id)
}

fn export_source(app: &AppHandle, id: i64) -> Res<String> {
    let s = with_db(app, db::load_settings)?;
    let (src, cards) = with_db(app, |c| {
        let src = db::get_source(c, id)?;
        let mut st = c.prepare("SELECT question, answer FROM cards WHERE source_id = ?1 AND suspended = 0 ORDER BY id")?;
        let cards = st
            .query_map(params![id], |r| Ok(llm::QA { question: r.get(0)?, answer: r.get(1)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((src, cards))
    })?;
    let src = src.ok_or("Источник не найден")?;
    if src.item.status != "done" {
        return Err("Материал ещё не разобран".into());
    }
    let path = obsidian::write_source(&s.obsidian_vault, &s.obsidian_folder, &src, &cards)?;
    with_db(app, |c| c.execute("UPDATE sources SET note_path = ?1 WHERE id = ?2", params![path, id]))?;
    Ok(path)
}

#[tauri::command]
fn export_to_obsidian(app: AppHandle, id: i64) -> Res<String> {
    let path = export_source(&app, id)?;
    let topic: Option<i64> = with_db(&app, |c| c.query_row("SELECT topic_id FROM sources WHERE id = ?1", params![id], |r| r.get(0)))?;
    if let Some(t) = topic {
        let _ = export_topic_note(&app, t);
    }
    Ok(path)
}

// ---------------- inbox (вкладки браузера) ----------------

/// Вызывается мостом расширения. Возвращает (добавлено, пропущено).
pub(crate) fn receive_tabs(app: &AppHandle, tabs: Vec<(String, String)>) -> (usize, usize) {
    let auto = with_db(app, db::load_settings).map(|s| s.auto_process_tabs).unwrap_or(false);
    let stamp = now();
    let (mut added, mut skipped) = (0, 0);
    for (url, title) in tabs {
        if !bridge::is_learnable(&url) {
            skipped += 1;
            continue;
        }
        let url = bridge::normalize_url(&url);
        if auto {
            let known = with_db(app, |c| db::source_by_url(c, &url)).ok().flatten().is_some();
            if !known && add_url_internal(app, &url, &title, None, None).is_ok() {
                added += 1;
            } else {
                skipped += 1;
            }
        } else {
            match with_db(app, |c| db::inbox_add(c, &url, &title, "browser", &stamp)) {
                Ok(true) => added += 1,
                _ => skipped += 1,
            }
        }
    }
    (added, skipped)
}

#[tauri::command]
fn list_inbox(state: State<AppState>) -> Res<Vec<db::InboxItem>> {
    db::list_inbox(&*state.db.lock().map_err(e)?).map_err(e)
}

#[tauri::command]
fn process_inbox(app: AppHandle, ids: Vec<i64>, skill_id: Option<i64>) -> Res<usize> {
    let mut n = 0;
    for id in ids {
        let item: Option<(String, String)> = with_db(&app, |c| {
            match c.query_row("SELECT url, title FROM inbox WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?))) {
                Ok(v) => Ok(Some(v)),
                Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                Err(err) => Err(err),
            }
        })?;
        if let Some((url, title)) = item {
            add_url_internal(&app, &url, &title, skill_id, None)?;
            with_db(&app, |c| c.execute("UPDATE inbox SET status = 'done' WHERE id = ?1", params![id]))?;
            n += 1;
        }
    }
    Ok(n)
}

#[tauri::command]
fn hide_inbox(state: State<AppState>, ids: Vec<i64>) -> Res<()> {
    let conn = state.db.lock().map_err(e)?;
    for id in ids {
        conn.execute("UPDATE inbox SET status = 'hidden' WHERE id = ?1", params![id]).map_err(e)?;
    }
    Ok(())
}

#[derive(Serialize)]
struct BridgeInfo {
    port: u16,
    token: String,
    error: Option<String>,
}

#[tauri::command]
fn bridge_info(app: AppHandle) -> Res<BridgeInfo> {
    let s = with_db(&app, db::load_settings)?;
    let error = app.state::<AppState>().bridge_error.lock().map_err(e)?.clone();
    Ok(BridgeInfo { port: bridge::PORT, token: s.bridge_token, error })
}

// ---------------- news ----------------

#[tauri::command]
fn list_news(state: State<AppState>, min_relevance: f64) -> Res<Vec<db::NewsItem>> {
    db::list_news(&*state.db.lock().map_err(e)?, min_relevance).map_err(e)
}

#[derive(Serialize)]
struct NewsRefresh {
    added: usize,
    errors: Vec<String>,
}

#[tauri::command]
async fn refresh_news(app: AppHandle) -> Res<NewsRefresh> {
    let (added, errors) = news::refresh(&app).await?;
    Ok(NewsRefresh { added, errors })
}

#[tauri::command]
fn news_action(app: AppHandle, id: i64, action: String) -> Res<()> {
    let (url, title, skill): (String, String, Option<i64>) = with_db(&app, |c| {
        c.query_row("SELECT url, title, skill_id FROM news WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
    })?;
    if action == "add" {
        add_url_internal(&app, &url, &title, skill, None)?;
        with_db(&app, |c| c.execute("UPDATE news SET status = 'added' WHERE id = ?1", params![id]))?;
    } else {
        with_db(&app, |c| c.execute("UPDATE news SET status = 'hidden' WHERE id = ?1", params![id]))?;
    }
    Ok(())
}

// ---------------- review (FSRS) ----------------

fn fsrs(settings: &db::Settings) -> rs_fsrs::FSRS {
    rs_fsrs::FSRS::new(rs_fsrs::Parameters {
        request_retention: settings.desired_retention,
        ..Default::default()
    })
}

fn rating_from(n: u8) -> Res<rs_fsrs::Rating> {
    Ok(match n {
        1 => rs_fsrs::Rating::Again,
        2 => rs_fsrs::Rating::Hard,
        3 => rs_fsrs::Rating::Good,
        4 => rs_fsrs::Rating::Easy,
        _ => return Err("Оценка должна быть от 1 до 4".into()),
    })
}

#[derive(Serialize)]
struct QueueCard {
    #[serde(flatten)]
    card: db::CardRow,
    /// Через сколько секунд карточка вернётся при каждой оценке 1..4.
    intervals: [i64; 4],
}

#[derive(Serialize)]
struct Queue {
    cards: Vec<QueueCard>,
    new_left_today: i64,
}

#[tauri::command]
fn review_queue(state: State<AppState>, topic_id: Option<i64>) -> Res<Queue> {
    let conn = state.db.lock().map_err(e)?;
    let s = db::load_settings(&conn).map_err(e)?;
    let new_done = db::new_cards_reviewed_since(&conn, &ts(start_of_today_utc())).map_err(e)?;
    let new_left = (s.new_cards_per_day - new_done).max(0);
    let rows = db::due_cards(&conn, &now(), new_left, 200, topic_id).map_err(e)?;
    let f = fsrs(&s);
    let t = Utc::now();
    let cards = rows
        .into_iter()
        .map(|row| {
            let card: rs_fsrs::Card = serde_json::from_str(&row.fsrs_json).unwrap_or_else(|_| rs_fsrs::Card::new());
            let log = f.repeat(card, t);
            let mut intervals = [0i64; 4];
            for (i, r) in rs_fsrs::Rating::iter().enumerate() {
                if let Some(info) = log.get(r) {
                    intervals[i] = (info.card.due - t).num_seconds().max(0);
                }
            }
            QueueCard { card: row, intervals }
        })
        .collect();
    Ok(Queue { cards, new_left_today: new_left })
}

#[tauri::command]
fn review_card(state: State<AppState>, id: i64, rating: u8) -> Res<()> {
    let r = rating_from(rating)?;
    let conn = state.db.lock().map_err(e)?;
    let s = db::load_settings(&conn).map_err(e)?;
    let row = db::load_card(&conn, id).map_err(e)?.ok_or("Карточка не найдена")?;
    let card: rs_fsrs::Card = serde_json::from_str(&row.fsrs_json).unwrap_or_else(|_| rs_fsrs::Card::new());
    let t = Utc::now();
    let next = fsrs(&s).next(card, t, r).card;
    let tx = conn.unchecked_transaction().map_err(e)?;
    tx.execute(
        "UPDATE cards SET due = ?1, fsrs_json = ?2 WHERE id = ?3",
        params![ts(next.due), serde_json::to_string(&next).map_err(e)?, id],
    )
    .map_err(e)?;
    tx.execute("INSERT INTO reviews(card_id, rating, reviewed_at) VALUES(?1, ?2, ?3)", params![id, rating as i64, ts(t)])
        .map_err(e)?;
    tx.commit().map_err(e)
}

#[tauri::command]
fn update_card(state: State<AppState>, id: i64, question: String, answer: String, suspended: bool) -> Res<()> {
    state
        .db
        .lock()
        .map_err(e)?
        .execute(
            "UPDATE cards SET question = ?1, answer = ?2, suspended = ?3 WHERE id = ?4",
            params![question.trim(), answer.trim(), suspended as i64, id],
        )
        .map_err(e)?;
    Ok(())
}

// ---------------- stats ----------------

#[derive(Serialize)]
struct Stats {
    sources_done: i64,
    topics: i64,
    cards_total: i64,
    due_now: i64,
    reviews_today: i64,
    streak_days: i64,
    video_minutes: i64,
    saved_minutes: i64,
    skipped_sources: i64,
    known_facts: i64,
    inbox: i64,
    retention_30d: Option<f64>,
}

#[tauri::command]
fn stats(state: State<AppState>) -> Res<Stats> {
    let conn = state.db.lock().map_err(e)?;
    let one = |sql: &str, p: &[&dyn rusqlite::ToSql]| -> Res<i64> { conn.query_row(sql, p, |r| r.get(0)).map_err(e) };
    let today = ts(start_of_today_utc());
    let n = now();

    let sources_done = one("SELECT COUNT(*) FROM sources WHERE status = 'done'", &[])?;
    let topics = one("SELECT COUNT(*) FROM topics", &[])?;
    let cards_total = one("SELECT COUNT(*) FROM cards WHERE suspended = 0", &[])?;
    let due_now = one("SELECT COUNT(*) FROM cards WHERE suspended = 0 AND due <= ?1", &[&n])?;
    let reviews_today = one("SELECT COUNT(*) FROM reviews WHERE reviewed_at >= ?1", &[&today])?;
    let skipped_sources = one("SELECT COUNT(*) FROM sources WHERE status = 'done' AND verdict = 'skip'", &[])?;
    let known_facts = one("SELECT COUNT(*) FROM facts WHERE dup_of IS NOT NULL", &[])?;
    let inbox = one("SELECT COUNT(*) FROM inbox WHERE status = 'new'", &[])?;
    let video_sec = one("SELECT COALESCE(SUM(duration_sec), 0) FROM sources WHERE status = 'done'", &[])?;
    // Время чтения конспекта: около 1000 символов в минуту.
    let read_sec = one(
        "SELECT COALESCE(SUM(LENGTH(summary)), 0) * 60 / 1000 FROM sources WHERE status = 'done' AND duration_sec > 0",
        &[],
    )?;

    // Серия: подряд идущие дни (по местному времени) с повторениями или новыми материалами.
    let mut days: Vec<chrono::NaiveDate> = Vec::new();
    {
        let mut st = conn
            .prepare("SELECT reviewed_at FROM reviews UNION ALL SELECT created_at FROM sources WHERE status = 'done'")
            .map_err(e)?;
        let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(e)?;
        for r in rows.flatten() {
            if let Ok(t) = DateTime::parse_from_rfc3339(&r) {
                days.push(t.with_timezone(&Local).date_naive());
            }
        }
    }
    days.sort_unstable();
    days.dedup();
    let mut streak = 0;
    let mut day = Local::now().date_naive();
    if days.binary_search(&day).is_err() {
        day = day.pred_opt().unwrap_or(day); // сегодня ещё не занимались: серия не сгорает до конца дня
    }
    while days.binary_search(&day).is_ok() {
        streak += 1;
        day = match day.pred_opt() {
            Some(d) => d,
            None => break,
        };
    }

    let since = ts(Utc::now() - chrono::Duration::days(30));
    let (ok, total): (i64, i64) = conn
        .query_row(
            "SELECT COALESCE(SUM(rating > 1), 0), COUNT(*) FROM reviews WHERE reviewed_at >= ?1",
            params![since],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(e)?;

    Ok(Stats {
        sources_done,
        topics,
        cards_total,
        due_now,
        reviews_today,
        streak_days: streak,
        video_minutes: video_sec / 60,
        saved_minutes: ((video_sec - read_sec).max(0)) / 60,
        skipped_sources,
        known_facts,
        inbox,
        retention_30d: if total > 0 { Some(ok as f64 / total as f64) } else { None },
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let conn = db::open(&dir.join("learning.db"))?;
            // Источники, обработка которых прервалась закрытием приложения.
            conn.execute(
                "UPDATE sources SET status = 'error', error = 'Обработка прервана. Нажмите «Разобрать заново».' WHERE status = 'processing'",
                [],
            )?;
            let parallel = db::load_settings(&conn)?.max_parallel as usize;
            app.manage(AppState {
                db: Mutex::new(conn),
                jobs: Arc::new(Semaphore::new(parallel.max(1))),
                bridge_error: Mutex::new(None),
            });
            let handle = app.handle().clone();
            if let Err(err) = bridge::start(handle.clone()) {
                if let Ok(mut slot) = handle.state::<AppState>().bridge_error.lock() {
                    *slot = Some(err);
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            check_tools,
            list_skills,
            save_skill,
            delete_skill,
            list_topics,
            get_topic,
            create_topic,
            rename_topic,
            merge_topics,
            delete_topic,
            refresh_topic_overview,
            export_topic,
            list_sources,
            get_source,
            delete_source,
            add_url,
            add_text,
            add_files,
            add_course_folder,
            retry_source,
            retry_failed,
            set_source_topic,
            move_sources,
            move_topic,
            rename_folder,
            export_to_obsidian,
            list_inbox,
            process_inbox,
            hide_inbox,
            bridge_info,
            list_news,
            refresh_news,
            news_action,
            review_queue,
            review_card,
            update_card,
            stats
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
