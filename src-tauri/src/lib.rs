mod db;
mod llm;
mod obsidian;
mod youtube;

use chrono::{DateTime, Local, SecondsFormat, TimeZone, Utc};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};

pub struct AppState {
    db: Mutex<Connection>,
}

type Res<T> = Result<T, String>;

fn e<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

fn ts(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn now() -> String {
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

fn with_db<T>(app: &AppHandle, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Res<T> {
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
}

#[tauri::command]
async fn check_tools(app: AppHandle) -> Res<ToolsStatus> {
    let s = with_db(&app, db::load_settings)?;
    Ok(ToolsStatus { ytdlp: youtube::version(&s.ytdlp_path).await })
}

// ---------------- skills ----------------

#[derive(Deserialize)]
struct SkillInput {
    id: Option<i64>,
    name: String,
    level: String,
    goal: String,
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
                "UPDATE skills SET name = ?1, level = ?2, goal = ?3 WHERE id = ?4",
                params![name, skill.level.trim(), skill.goal.trim(), id],
            )
            .map_err(e)?;
            Ok(id)
        }
        None => {
            conn.execute(
                "INSERT INTO skills(name, level, goal, created_at) VALUES(?1, ?2, ?3, ?4)",
                params![name, skill.level.trim(), skill.goal.trim(), now()],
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

// ---------------- sources ----------------

#[tauri::command]
fn list_sources(state: State<AppState>) -> Res<Vec<db::Source>> {
    db::list_sources(&*state.db.lock().map_err(e)?).map_err(e)
}

#[tauri::command]
fn get_source(state: State<AppState>, id: i64) -> Res<Option<db::Source>> {
    db::get_source(&*state.db.lock().map_err(e)?, id).map_err(e)
}

#[tauri::command]
fn delete_source(state: State<AppState>, id: i64) -> Res<()> {
    state.db.lock().map_err(e)?.execute("DELETE FROM sources WHERE id = ?1", params![id]).map_err(e)?;
    Ok(())
}

fn is_youtube(url: &str) -> bool {
    let u = url.to_lowercase();
    u.contains("youtube.com/") || u.contains("youtu.be/")
}

#[tauri::command]
fn add_youtube(app: AppHandle, url: String, skill_id: Option<i64>) -> Res<i64> {
    let url = url.trim().to_string();
    if !is_youtube(&url) {
        return Err("Это не похоже на ссылку YouTube".into());
    }
    let id = with_db(&app, |c| {
        c.execute(
            "INSERT INTO sources(skill_id, kind, url, title, status, created_at) VALUES(?1, 'youtube', ?2, ?2, 'processing', ?3)",
            params![skill_id, url, now()],
        )?;
        Ok(c.last_insert_rowid())
    })?;
    spawn_processing(app, id);
    Ok(id)
}

#[tauri::command]
fn add_text(app: AppHandle, title: String, text: String, url: String, skill_id: Option<i64>) -> Res<i64> {
    if text.trim().len() < 50 {
        return Err("Текст слишком короткий".into());
    }
    let title = if title.trim().is_empty() { "Заметка".to_string() } else { title.trim().to_string() };
    let id = with_db(&app, |c| {
        c.execute(
            "INSERT INTO sources(skill_id, kind, url, title, content, content_chars, status, created_at)
             VALUES(?1, 'text', ?2, ?3, ?4, ?5, 'processing', ?6)",
            params![skill_id, url.trim(), title, text, text.chars().count() as i64, now()],
        )?;
        Ok(c.last_insert_rowid())
    })?;
    spawn_processing(app, id);
    Ok(id)
}

#[tauri::command]
fn retry_source(app: AppHandle, id: i64) -> Res<()> {
    with_db(&app, |c| {
        c.execute("UPDATE sources SET status = 'processing', error = '' WHERE id = ?1", params![id])
    })?;
    spawn_processing(app, id);
    Ok(())
}

fn spawn_processing(app: AppHandle, id: i64) {
    let _ = app.emit("source-updated", id);
    tauri::async_runtime::spawn(async move {
        if let Err(msg) = process_source(&app, id).await {
            let _ = with_db(&app, |c| {
                c.execute("UPDATE sources SET status = 'error', error = ?1 WHERE id = ?2", params![msg, id])
            });
        }
        let _ = app.emit("source-updated", id);
    });
}

/// Конвейер: получить текст → выжимка ИИ → сохранить факты и карточки → экспорт в Obsidian.
async fn process_source(app: &AppHandle, id: i64) -> Res<()> {
    let (settings, src, content) = with_db(app, |c| {
        let s = db::load_settings(c)?;
        let src = db::get_source(c, id)?;
        let content: String = c.query_row("SELECT content FROM sources WHERE id = ?1", params![id], |r| r.get(0))?;
        Ok((s, src, content))
    })?;
    let src = src.ok_or("Источник не найден")?;
    let ctx = with_db(app, |c| {
        let skill = match src.skill_id {
            Some(sid) => db::get_skill(c, sid)?,
            None => None,
        };
        let known = match src.skill_id {
            Some(sid) => db::recent_facts_for_skill(c, sid, 60)?,
            None => vec![],
        };
        // Не считаем «известными» факты самого этого источника при повторной обработке.
        let own: Vec<String> = src.facts.iter().map(|f| f.text.clone()).collect();
        let known = known.into_iter().filter(|k| !own.contains(k)).collect();
        Ok(llm::LearnerContext { skill, known_facts: known, language: settings.output_language.clone() })
    })?;

    let mut title = src.title.clone();
    let mut text = content;
    let mut ytdlp_err = String::new();
    if src.kind == "youtube" && text.is_empty() {
        let info = youtube::fetch(&src.url, &settings.ytdlp_path, &settings.proxy, &settings.sub_langs).await;
        match info {
            Ok(info) => {
                title = info.title.clone();
                let transcript = info.transcript.unwrap_or_default();
                with_db(app, |c| {
                    c.execute(
                        "UPDATE sources SET title = ?1, duration_sec = ?2, content = ?3, content_chars = ?4 WHERE id = ?5",
                        params![info.title, info.duration_sec, transcript, transcript.chars().count() as i64, id],
                    )
                })?;
                text = transcript;
            }
            // yt-dlp недоступен: Gemini всё ещё может посмотреть видео сам.
            Err(err) if settings.provider != "gemini" => return Err(err),
            Err(err) => ytdlp_err = err,
        }
        let _ = app.emit("source-updated", id);
    }

    let digest = if text.trim().is_empty() && src.kind == "youtube" {
        llm::digest(&settings, &ctx, llm::Material::YoutubeVideo { url: &src.url })
            .await
            .map_err(|err| if ytdlp_err.is_empty() { err } else { format!("{err}\n\nСубтитры не получены: {ytdlp_err}") })?
    } else {
        llm::digest(&settings, &ctx, llm::Material::Text { title: &title, text: &text }).await?
    };

    let final_title = if src.kind == "youtube" && title != src.url {
        title.clone()
    } else if !digest.title.trim().is_empty() && (title == src.url || title == "Заметка") {
        digest.title.trim().to_string()
    } else {
        title.clone()
    };

    let fresh = rs_fsrs::Card::new();
    let fresh_json = serde_json::to_string(&fresh).map_err(e)?;
    let due = now();
    with_db(app, |c| {
        let tx = c.unchecked_transaction()?;
        tx.execute(
            "UPDATE sources SET title = ?1, summary = ?2, verdict = ?3, verdict_reason = ?4, facts_json = ?5,
                 status = 'done', error = '' WHERE id = ?6",
            params![
                final_title,
                digest.summary,
                digest.verdict,
                digest.verdict_reason,
                serde_json::to_string(&digest.facts).unwrap_or_else(|_| "[]".into()),
                id
            ],
        )?;
        // При повторной обработке старые карточки без истории повторений заменяются новыми.
        tx.execute(
            "DELETE FROM cards WHERE source_id = ?1 AND NOT EXISTS (SELECT 1 FROM reviews r WHERE r.card_id = cards.id)",
            params![id],
        )?;
        for qa in &digest.cards {
            tx.execute(
                "INSERT INTO cards(source_id, skill_id, question, answer, due, fsrs_json, created_at)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?5)",
                params![id, src.skill_id, qa.question.trim(), qa.answer.trim(), due, fresh_json],
            )?;
        }
        tx.commit()
    })?;

    if !settings.obsidian_vault.trim().is_empty() {
        if let Some(saved) = with_db(app, |c| db::get_source(c, id))? {
            match obsidian::write(&settings.obsidian_vault, &settings.obsidian_folder, &saved, &digest.cards) {
                Ok(path) => {
                    with_db(app, |c| c.execute("UPDATE sources SET note_path = ?1 WHERE id = ?2", params![path, id]))?;
                }
                Err(err) => {
                    with_db(app, |c| {
                        c.execute("UPDATE sources SET error = ?1 WHERE id = ?2", params![format!("Obsidian: {err}"), id])
                    })?;
                }
            }
        }
    }
    Ok(())
}

#[tauri::command]
fn export_to_obsidian(state: State<AppState>, id: i64) -> Res<String> {
    let conn = state.db.lock().map_err(e)?;
    let s = db::load_settings(&conn).map_err(e)?;
    let src = db::get_source(&conn, id).map_err(e)?.ok_or("Источник не найден")?;
    let mut st = conn.prepare("SELECT question, answer FROM cards WHERE source_id = ?1 ORDER BY id").map_err(e)?;
    let cards = st
        .query_map(params![id], |r| Ok(llm::QA { question: r.get(0)?, answer: r.get(1)? }))
        .map_err(e)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(e)?;
    let path = obsidian::write(&s.obsidian_vault, &s.obsidian_folder, &src, &cards)?;
    conn.execute("UPDATE sources SET note_path = ?1 WHERE id = ?2", params![path, id]).map_err(e)?;
    Ok(path)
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
fn review_queue(state: State<AppState>) -> Res<Queue> {
    let conn = state.db.lock().map_err(e)?;
    let s = db::load_settings(&conn).map_err(e)?;
    let new_done = db::new_cards_reviewed_since(&conn, &ts(start_of_today_utc())).map_err(e)?;
    let new_left = (s.new_cards_per_day - new_done).max(0);
    let rows = db::due_cards(&conn, &now(), new_left, 200).map_err(e)?;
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
    tx.execute(
        "INSERT INTO reviews(card_id, rating, reviewed_at) VALUES(?1, ?2, ?3)",
        params![id, rating as i64, ts(t)],
    )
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
    cards_total: i64,
    due_now: i64,
    reviews_today: i64,
    streak_days: i64,
    video_minutes: i64,
    saved_minutes: i64,
    skipped_sources: i64,
    retention_30d: Option<f64>,
}

#[tauri::command]
fn stats(state: State<AppState>) -> Res<Stats> {
    let conn = state.db.lock().map_err(e)?;
    let one = |sql: &str, p: &[&dyn rusqlite::ToSql]| -> Res<i64> { conn.query_row(sql, p, |r| r.get(0)).map_err(e) };
    let today = ts(start_of_today_utc());
    let n = now();

    let sources_done = one("SELECT COUNT(*) FROM sources WHERE status = 'done'", &[])?;
    let cards_total = one("SELECT COUNT(*) FROM cards WHERE suspended = 0", &[])?;
    let due_now = one("SELECT COUNT(*) FROM cards WHERE suspended = 0 AND due <= ?1", &[&n])?;
    let reviews_today = one("SELECT COUNT(*) FROM reviews WHERE reviewed_at >= ?1", &[&today])?;
    let skipped_sources = one("SELECT COUNT(*) FROM sources WHERE status = 'done' AND verdict = 'skip'", &[])?;
    let video_sec = one("SELECT COALESCE(SUM(duration_sec), 0) FROM sources WHERE status = 'done'", &[])?;
    // Время чтения конспекта: ~1000 символов в минуту.
    let read_sec = one(
        "SELECT COALESCE(SUM(LENGTH(summary) + LENGTH(facts_json)), 0) * 60 / 1000 FROM sources WHERE status = 'done' AND duration_sec > 0",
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
    if !days.contains(&day) {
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
        cards_total,
        due_now,
        reviews_today,
        streak_days: streak,
        video_minutes: video_sec / 60,
        saved_minutes: ((video_sec - read_sec).max(0)) / 60,
        skipped_sources,
        retention_30d: if total > 0 { Some(ok as f64 / total as f64) } else { None },
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let conn = db::open(&dir.join("learning.db"))?;
            // Источники, обработка которых прервалась закрытием приложения.
            conn.execute(
                "UPDATE sources SET status = 'error', error = 'Обработка прервана. Нажмите «Повторить».' WHERE status = 'processing'",
                [],
            )?;
            app.manage(AppState { db: Mutex::new(conn) });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            check_tools,
            list_skills,
            save_skill,
            delete_skill,
            list_sources,
            get_source,
            delete_source,
            add_youtube,
            add_text,
            retry_source,
            export_to_obsidian,
            review_queue,
            review_card,
            update_card,
            stats
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
