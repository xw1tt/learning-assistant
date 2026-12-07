//! Экспорт конспекта в хранилище Obsidian в виде обычного markdown-файла.

use crate::db::Source;
use crate::llm::QA;
use std::path::PathBuf;

fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '^' | '[' | ']' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = collapsed.chars().take(120).collect();
    out = out.trim_end_matches('.').trim().to_string();
    if out.is_empty() {
        "Без названия".into()
    } else {
        out
    }
}

fn yaml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn verdict_ru(v: &str) -> &'static str {
    match v {
        "watch" => "смотреть целиком",
        "skip" => "можно пропустить",
        _ => "достаточно конспекта / выборочно",
    }
}

pub fn render(src: &Source, cards: &[QA]) -> String {
    let mut md = String::new();
    md.push_str("---\n");
    md.push_str(&format!("title: {}\n", yaml_str(&src.title)));
    if !src.url.is_empty() {
        md.push_str(&format!("source: {}\n", yaml_str(&src.url)));
    }
    if let Some(skill) = &src.skill_name {
        md.push_str(&format!("skill: {}\n", yaml_str(skill)));
    }
    md.push_str(&format!("verdict: {}\n", src.verdict));
    md.push_str(&format!("created: {}\n", &src.created_at[..10.min(src.created_at.len())]));
    let tag = src
        .skill_name
        .as_deref()
        .map(|s| s.to_lowercase().split_whitespace().collect::<Vec<_>>().join("-"))
        .unwrap_or_default();
    md.push_str("tags: [learning");
    if !tag.is_empty() {
        md.push_str(&format!(", {tag}"));
    }
    md.push_str("]\n---\n\n");

    md.push_str(&format!("# {}\n\n", src.title));
    if !src.url.is_empty() {
        md.push_str(&format!("Источник: {}\n\n", src.url));
    }
    md.push_str(&format!("> **Вердикт:** {}. {}\n\n", verdict_ru(&src.verdict), src.verdict_reason));
    md.push_str("## Конспект\n\n");
    md.push_str(src.summary.trim());
    md.push_str("\n\n");
    if !src.facts.is_empty() {
        md.push_str("## Ключевые факты\n\n");
        for f in &src.facts {
            let mark = if f.importance == "high" { "⭐ " } else { "" };
            md.push_str(&format!("- {mark}{}\n", f.text.trim()));
        }
        md.push('\n');
    }
    if !cards.is_empty() {
        md.push_str("## Вопросы для самопроверки\n\n");
        for c in cards {
            md.push_str(&format!("**В:** {}\n**О:** {}\n\n", c.question.trim(), c.answer.trim()));
        }
    }
    md
}

/// Пишет файл и возвращает его путь. Существующий файл с тем же именем перезаписывается.
pub fn write(vault: &str, folder: &str, src: &Source, cards: &[QA]) -> Result<String, String> {
    let vault = vault.trim();
    if vault.is_empty() {
        return Err("Не указана папка хранилища Obsidian (Настройки).".into());
    }
    let mut dir = PathBuf::from(vault);
    if !dir.is_dir() {
        return Err(format!("Папка хранилища не найдена: {vault}"));
    }
    for part in folder.split(['/', '\\']).filter(|p| !p.trim().is_empty() && *p != "..") {
        dir.push(sanitize(part));
    }
    if let Some(skill) = &src.skill_name {
        dir.push(sanitize(skill));
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("Не удалось создать папку {}: {e}", dir.display()))?;
    let path = dir.join(format!("{}.md", sanitize(&src.title)));
    std::fs::write(&path, render(src, cards)).map_err(|e| format!("Не удалось записать {}: {e}", path.display()))?;
    Ok(path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sanitizes_names() {
        assert_eq!(sanitize("SQL: JOIN / GROUP BY?"), "SQL JOIN GROUP BY");
        assert_eq!(sanitize("..."), "Без названия");
    }
}
