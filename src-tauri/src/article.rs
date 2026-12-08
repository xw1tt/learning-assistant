//! Статьи по ссылке: скачиваем страницу и вытаскиваем основной текст (алгоритм Readability).

pub struct Article {
    pub title: String,
    pub text: String,
}

/// Сначала через прокси из настроек (или системный), при сетевой ошибке пробуем напрямую:
/// российские сайты часто недоступны через зарубежный VPN и наоборот.
pub async fn fetch(url: &str, proxy: &str) -> Result<Article, String> {
    let first = get_html(&crate::llm::client(proxy)?, url).await;
    let html = match first {
        Ok(h) => h,
        Err(FetchErr::Http(msg)) => return Err(msg),
        Err(FetchErr::Net(e1)) => match get_html(&crate::llm::direct_client()?, url).await {
            Ok(h) => h,
            Err(FetchErr::Http(msg)) => return Err(msg),
            Err(FetchErr::Net(e2)) => {
                return Err(format!(
                    "Не удалось открыть страницу.\nЧерез прокси/VPN: {e1}\nНапрямую: {e2}\nМожно вставить текст статьи вручную во вкладке «Текст»."
                ))
            }
        },
    };
    extract(&html, url)
}

enum FetchErr {
    /// Сайт ответил, но с ошибкой: повтор другим путём не поможет.
    Http(String),
    Net(String),
}

async fn get_html(http: &reqwest::Client, url: &str) -> Result<String, FetchErr> {
    let resp = http
        .get(url)
        .header("Accept", "text/html,application/xhtml+xml;q=0.9,*/*;q=0.8")
        .header("Accept-Language", "ru-RU,ru;q=0.9,en;q=0.8")
        .send()
        .await
        .map_err(|e| FetchErr::Net(crate::llm::err_chain(&e)))?;
    let status = resp.status();
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        // Часто это блокировка по IP: стоит попробовать другим путём.
        return Err(FetchErr::Net(format!("сайт ответил {status}")));
    }
    if !status.is_success() {
        return Err(FetchErr::Http(format!("Страница ответила {status}")));
    }
    resp.text().await.map_err(|e| FetchErr::Net(crate::llm::err_chain(&e)))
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
