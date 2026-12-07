//! Экспорт в хранилище Obsidian: заметка на каждый материал и страница темы со ссылками на все её материалы.
//! Структура: <хранилище>/<подпапка>/<навык>/<тема>/<материал>.md и «Тема — <тема>.md» в той же папке.

use crate::db::{FactRow, Source, Topic};
use crate::llm::QA;
use std::path::{Path, PathBuf};

pub fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '^' | '[' | ']' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let out: String = collapsed.chars().take(120).collect();
    let out = out.trim_end_matches('.').trim().to_string();
    if out.is_empty() {
        "Без названия".into()
    } else {
        out
    }
}

fn yaml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn tag(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

fn verdict_ru(v: &str) -> &'static str {
    match v {
        "watch" => "смотреть целиком",
        "skip" => "можно пропустить",
        "read" => "читать",
        _ => "достаточно конспекта / выборочно",
    }
}

/// Папка темы относительно хранилища.
fn rel_dir(folder: &str, skill: Option<&str>, topic: Option<&str>) -> PathBuf {
    let mut dir = PathBuf::new();
    for part in folder.split(['/', '\\']).filter(|p| !p.trim().is_empty() && *p != "..") {
        dir.push(sanitize(part));
    }
    dir.push(sanitize(skill.unwrap_or("Без навыка")));
    if let Some(t) = topic {
        dir.push(sanitize(t));
    }
    dir
}

fn link(rel: &Path, label: &str) -> String {
    let target = rel.with_extension("").to_string_lossy().replace('\\', "/");
    format!("[[{target}|{}]]", label.replace('|', " ").replace(']', " "))
}

fn source_rel(folder: &str, src: &Source) -> PathBuf {
    rel_dir(folder, src.item.skill_name.as_deref(), src.item.topic_name.as_deref())
        .join(format!("{}.md", sanitize(&src.item.title)))
}

fn topic_rel(folder: &str, t: &Topic) -> PathBuf {
    rel_dir(folder, t.skill_name.as_deref(), Some(&t.name)).join(format!("Тема — {}.md", sanitize(&t.name)))
}

pub fn render_source(folder: &str, src: &Source, cards: &[QA]) -> String {
    let it = &src.item;
    let mut md = String::from("---\n");
    md.push_str(&format!("title: {}\n", yaml_str(&it.title)));
    if !it.url.is_empty() {
        md.push_str(&format!("source: {}\n", yaml_str(&it.url)));
    }
    if let Some(skill) = &it.skill_name {
        md.push_str(&format!("skill: {}\n", yaml_str(skill)));
    }
    if let Some(topic) = &it.topic_name {
        md.push_str(&format!("topic: {}\n", yaml_str(topic)));
    }
    md.push_str(&format!("verdict: {}\n", it.verdict));
    md.push_str(&format!("created: {}\n", &it.created_at[..10.min(it.created_at.len())]));
    let mut tags = vec!["learning".to_string()];
    tags.extend(it.skill_name.as_deref().map(tag));
    tags.extend(it.topic_name.as_deref().map(tag));
    md.push_str(&format!("tags: [{}]\n---\n\n", tags.join(", ")));

    md.push_str(&format!("# {}\n\n", it.title));
    if let Some(topic) = &it.topic_name {
        let trel = rel_dir(folder, it.skill_name.as_deref(), Some(topic)).join(format!("Тема — {}.md", sanitize(topic)));
        md.push_str(&format!("Тема: {}\n", link(&trel, topic)));
    }
    if !it.url.is_empty() {
        md.push_str(&format!("Источник: {}\n", it.url));
    }
    md.push_str(&format!("\n> **Вердикт:** {}. {}\n\n", verdict_ru(&it.verdict), src.verdict_reason));
    if !src.chapters.is_empty() {
        md.push_str("## Главы\n\n| Глава | Решение | Почему |\n|---|---|---|\n");
        for c in &src.chapters {
            md.push_str(&format!("| {} | {} | {} |\n", c.title.replace('|', "/"), verdict_ru(&c.verdict), c.reason.replace('|', "/")));
        }
        md.push('\n');
    }
    md.push_str("## Конспект\n\n");
    md.push_str(src.summary.trim());
    md.push_str("\n\n");
    push_facts(&mut md, &src.facts);
    if !cards.is_empty() {
        md.push_str("## Вопросы для самопроверки\n\n");
        for c in cards {
            md.push_str(&format!("**В:** {}\n**О:** {}\n\n", c.question.trim(), c.answer.trim()));
        }
    }
    md
}

fn push_facts(md: &mut String, facts: &[FactRow]) {
    let new: Vec<&FactRow> = facts.iter().filter(|f| !f.known).collect();
    if !new.is_empty() {
        md.push_str("## Ключевые факты\n\n");
        for f in new {
            let mark = if f.importance == "high" { "⭐ " } else { "" };
            md.push_str(&format!("- {mark}{}\n", f.text.trim()));
        }
        md.push('\n');
    }
}

pub fn render_topic(folder: &str, t: &Topic, sources: &[Source]) -> String {
    let mut md = String::from("---\n");
    md.push_str(&format!("title: {}\n", yaml_str(&t.name)));
    if let Some(skill) = &t.skill_name {
        md.push_str(&format!("skill: {}\n", yaml_str(skill)));
    }
    md.push_str(&format!("materials: {}\n", sources.len()));
    let mut tags = vec!["learning".to_string(), "topic".to_string()];
    tags.extend(t.skill_name.as_deref().map(tag));
    md.push_str(&format!("tags: [{}]\n---\n\n", tags.join(", ")));
    md.push_str(&format!("# {}\n\n", t.name));
    md.push_str(&format!(
        "Материалов: {} · новых фактов: {} · карточек: {}\n\n",
        t.source_count, t.fact_count, t.card_count
    ));
    if t.overview.trim().is_empty() {
        md.push_str("_Общий конспект темы ещё не составлен._\n\n");
    } else {
        md.push_str(t.overview.trim());
        md.push_str("\n\n");
    }
    md.push_str("## Материалы\n\n");
    for s in sources {
        let rel = source_rel(folder, s);
        let v = if s.item.verdict.is_empty() { String::new() } else { format!(" — {}", verdict_ru(&s.item.verdict)) };
        md.push_str(&format!("- {}{v}\n", link(&rel, &s.item.title)));
    }
    md
}

fn vault_dir(vault: &str) -> Result<PathBuf, String> {
    let vault = vault.trim();
    if vault.is_empty() {
        return Err("Не указана папка хранилища Obsidian (Настройки).".into());
    }
    let dir = PathBuf::from(vault);
    if !dir.is_dir() {
        return Err(format!("Папка хранилища не найдена: {vault}"));
    }
    Ok(dir)
}

fn write_file(path: &Path, content: &str) -> Result<String, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Не удалось создать папку {}: {e}", parent.display()))?;
    }
    std::fs::write(path, content).map_err(|e| format!("Не удалось записать {}: {e}", path.display()))?;
    Ok(path.to_string_lossy().into_owned())
}

/// Пишет заметку материала. Если материал переехал в другую тему, старый файл удаляется.
pub fn write_source(vault: &str, folder: &str, src: &Source, cards: &[QA]) -> Result<String, String> {
    let root = vault_dir(vault)?;
    let path = root.join(source_rel(folder, src));
    let written = write_file(&path, &render_source(folder, src, cards))?;
    if !src.note_path.is_empty() && src.note_path != written {
        let old = PathBuf::from(&src.note_path);
        if old.starts_with(&root) && old.is_file() {
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(written)
}

pub fn write_topic(vault: &str, folder: &str, t: &Topic, sources: &[Source]) -> Result<String, String> {
    let root = vault_dir(vault)?;
    let path = root.join(topic_rel(folder, t));
    let written = write_file(&path, &render_topic(folder, t, sources))?;
    if !t.note_path.is_empty() && t.note_path != written {
        let old = PathBuf::from(&t.note_path);
        if old.starts_with(&root) && old.is_file() {
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sanitizes_names() {
        assert_eq!(sanitize("SQL: JOIN / GROUP BY?"), "SQL JOIN GROUP BY");
        assert_eq!(sanitize("..."), "Без названия");
        assert_eq!(tag("Оконные функции SQL"), "оконные-функции-sql");
    }
    #[test]
    fn links_use_forward_slashes() {
        let rel = rel_dir("Learning", Some("SQL"), Some("Индексы")).join("Видео 1.md");
        assert_eq!(link(&rel, "Видео 1"), "[[Learning/SQL/Индексы/Видео 1|Видео 1]]");
    }
}
