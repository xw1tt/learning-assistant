// Общие функции для всплывающего окна и фоновой страницы.
const API = "http://127.0.0.1:47821";

function isLearnable(url) {
  if (!/^https?:\/\//i.test(url)) return false;
  const u = url.toLowerCase();
  const skip = [
    "://localhost", "://127.0.0.1", "google.com/search", "yandex.ru/search", "ya.ru/search", "bing.com/search",
    "duckduckgo.com/?", "mail.google.com", "mail.yandex", "web.telegram.org", "accounts.google.com",
    "youtube.com/results", "youtube.com/feed", "chatgpt.com", "claude.ai", "gemini.google.com", "aistudio.google.com",
  ];
  if (skip.some((s) => u.includes(s))) return false;
  if (u.includes("youtube.com") && !/(watch\?v=|\/shorts\/|\/live\/)/.test(u)) return false;
  return true;
}

async function getToken() {
  const { token } = await chrome.storage.local.get("token");
  return token || "";
}

async function sendTabs(tabs) {
  const token = await getToken();
  if (!token) throw new Error("Сначала вставьте токен из приложения (Настройки → Браузер).");
  let res;
  try {
    res = await fetch(`${API}/tabs`, {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Token": token },
      body: JSON.stringify({ tabs: tabs.map((t) => ({ url: t.url, title: t.title || "" })) }),
    });
  } catch {
    throw new Error("Приложение Learning Assistant не запущено.");
  }
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(data.error || `Ошибка ${res.status}`);
  return data; // { added, skipped }
}
