//! Статьи по ссылке: скачиваем страницу и вытаскиваем основной текст (алгоритм Readability).

pub struct Article {
    pub title: String,
    pub text: String,
}

pub async fn fetch(url: &str, proxy: &str) -> Result<Article, String> {
    let http = crate::llm::client(proxy)?;
    let resp = http.get(url).send().await.map_err(|e| format!("Не удалось открыть страницу: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("Страница ответила {status}"));
    }
    let html = resp.text().await.map_err(|e| e.to_string())?;
    extract(&html, url)
}

pub fn extract(html: &str, url: &str) -> Result<Article, String> {
    let mut r = dom_smoothie::Readability::new(html, Some(url), None).map_err(|e| format!("Не удалось разобрать страницу: {e}"))?;
    let a = r.parse().map_err(|e| format!("На странице не найден основной текст: {e}"))?;
    let text = normalize(&a.text_content);
    if text.chars().count() < 200 {
        return Err("На странице слишком мало текста. Возможно, она требует входа или подгружается скриптом: вставьте текст вручную.".into());
    }
    Ok(Article { title: a.title.trim().to_string(), text })
}

fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut blank = 0;
    for line in s.lines() {
        let l = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if l.is_empty() {
            blank += 1;
            if blank == 1 {
                out.push('\n');
            }
        } else {
            blank = 0;
            out.push_str(&l);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn extracts_main_text() {
        let body = "<p>Индекс B-tree ускоряет поиск по диапазону, потому что ключи упорядочены. </p>".repeat(10);
        let html = format!("<html><head><title>Индексы</title></head><body><nav>Меню Главная Контакты</nav><article><h1>Индексы</h1>{body}</article><footer>© 2026</footer></body></html>");
        let a = super::extract(&html, "https://example.com/x").unwrap();
        assert!(a.text.contains("B-tree"));
        assert!(!a.text.contains("Контакты"));
    }
}
