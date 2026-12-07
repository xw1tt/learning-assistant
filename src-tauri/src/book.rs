//! Книги: PDF и EPUB разбиваются на главы, чтобы ИИ оценил каждую.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct Book {
    pub title: String,
    pub chapters: Vec<(String, String)>,
}

pub fn read(path: &Path) -> Result<Book, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    match ext.as_str() {
        "pdf" => read_pdf(path),
        "epub" => read_epub(path),
        "txt" | "md" => {
            let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            Ok(Book { title: stem(path), chapters: split_plain(&text, 40_000, "Часть") })
        }
        _ => Err(format!("Формат .{ext} не поддерживается. Поддерживаются PDF, EPUB, TXT, MD.")),
    }
}

fn stem(path: &Path) -> String {
    path.file_stem().and_then(|s| s.to_str()).unwrap_or("Книга").to_string()
}

fn read_pdf(path: &Path) -> Result<Book, String> {
    let pages = pdf_extract::extract_text_by_pages(path).map_err(|e| format!("Не удалось прочитать PDF: {e}"))?;
    let total_chars: usize = pages.iter().map(|p| p.len()).sum();
    if total_chars < 500 {
        return Err("В PDF почти нет текста: похоже, это скан. Нужен PDF с текстовым слоем.".into());
    }
    // Оглавление PDF извлекается ненадёжно, поэтому делим по страницам на равные части.
    let per = 15usize;
    let mut chapters = Vec::new();
    for (i, chunk) in pages.chunks(per).enumerate() {
        let from = i * per + 1;
        let to = from + chunk.len() - 1;
        let text = chunk.join("\n");
        let first_line = text
            .lines()
            .map(str::trim)
            .find(|l| l.chars().count() > 3 && l.chars().count() < 90)
            .unwrap_or("")
            .to_string();
        chapters.push((format!("Стр. {from}–{to}: {first_line}"), text));
    }
    Ok(Book { title: stem(path), chapters })
}

fn read_epub(path: &Path) -> Result<Book, String> {
    let mut doc = epub::doc::EpubDoc::new(path).map_err(|e| format!("Не удалось открыть EPUB: {e}"))?;
    let title = doc.get_title().unwrap_or_else(|| stem(path));
    let mut labels: HashMap<PathBuf, String> = HashMap::new();
    fn walk(points: &[epub::doc::NavPoint], out: &mut HashMap<PathBuf, String>) {
        for p in points {
            let s = p.content.to_string_lossy();
            let clean = PathBuf::from(s.split('#').next().unwrap_or(&s));
            out.entry(clean).or_insert_with(|| p.label.trim().to_string());
            walk(&p.children, out);
        }
    }
    walk(&doc.toc, &mut labels);

    let mut chapters: Vec<(String, String)> = Vec::new();
    let n = doc.get_num_chapters();
    for i in 0..n {
        if !doc.set_current_chapter(i) {
            continue;
        }
        let path = doc.get_current_path();
        let Some((html, _)) = doc.get_current_str() else { continue };
        let text = html2text::from_read(html.as_bytes(), 10_000).unwrap_or_default();
        let text = text.trim().to_string();
        if text.is_empty() {
            continue;
        }
        let label = path.as_ref().and_then(|p| {
            labels.iter().find(|(k, _)| p.ends_with(k) || k.ends_with(p)).map(|(_, v)| v.clone())
        });
        match (label, chapters.last_mut()) {
            // Мелкие файлы без своей главы в оглавлении приклеиваем к предыдущей главе.
            (None, Some(last)) if text.chars().count() < 3_000 => {
                last.1.push_str("\n\n");
                last.1.push_str(&text);
            }
            (label, _) => chapters.push((label.unwrap_or_else(|| format!("Раздел {}", chapters.len() + 1)), text)),
        }
    }
    if chapters.is_empty() {
        return Err("В EPUB не найден текст".into());
    }
    Ok(Book { title, chapters })
}

pub fn split_plain(text: &str, size: usize, label: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunks(size.max(1))
        .enumerate()
        .map(|(i, c)| (format!("{label} {}", i + 1), c.iter().collect()))
        .collect()
}
