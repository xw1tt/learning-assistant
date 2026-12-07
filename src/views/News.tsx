import { useCallback, useEffect, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, errText, NewsItem, Skill } from "../api";

export default function News({ skills, onGoSkills }: { skills: Skill[]; onGoSkills: () => void }) {
  const [items, setItems] = useState<NewsItem[]>([]);
  const [min, setMin] = useState(() => Number(localStorage.getItem("newsMin") ?? "0.5"));
  const [busy, setBusy] = useState(false);
  const [info, setInfo] = useState("");

  const load = useCallback(() => api.listNews(min).then(setItems).catch((e) => setInfo(errText(e))), [min]);
  useEffect(() => {
    load();
    localStorage.setItem("newsMin", String(min));
  }, [load, min]);

  const refresh = async () => {
    setBusy(true);
    setInfo("");
    try {
      const r = await api.refreshNews();
      setInfo(`Новых записей: ${r.added}.${r.errors.length ? " Ошибки лент: " + r.errors.join("; ") : ""}`);
      localStorage.setItem("newsAt", String(Date.now()));
      await load();
    } catch (e) {
      setInfo(errText(e));
    } finally {
      setBusy(false);
    }
  };

  const act = async (id: number, action: "add" | "hide") => {
    try {
      await api.newsAction(id, action);
      setItems(items.filter((i) => i.id !== id));
      if (action === "add") setInfo("Отправлено в разбор: смотрите «Материалы».");
    } catch (e) {
      setInfo(errText(e));
    }
  };

  const hasFeeds = skills.some((s) => s.feeds.trim());

  return (
    <div className="page">
      <div className="row head">
        <h1>Новости</h1>
        <button className="primary" disabled={busy || !hasFeeds} onClick={refresh}>
          {busy ? "Обновляю…" : "Обновить"}
        </button>
      </div>
      {!hasFeeds ? (
        <div className="empty">
          Добавьте RSS-ленты к навыку (например, блоги, Хабр по тегу, каналы YouTube), и ИИ будет оставлять только полезное для
          вашей цели.{" "}
          <a href="#" onClick={(e) => (e.preventDefault(), onGoSkills())}>
            Перейти к навыкам
          </a>
        </div>
      ) : (
        <>
          <label className="row">
            Показывать с полезностью от {Math.round(min * 100)}%
            <input type="range" min={0} max={0.9} step={0.1} value={min} onChange={(e) => setMin(Number(e.target.value))} style={{ maxWidth: 220 }} />
          </label>
          {items.length === 0 && <p className="muted">Нет подходящих новостей. Нажмите «Обновить».</p>}
          <div className="news">
            {items.map((n) => (
              <div key={n.id} className="card news-item">
                <div className="row">
                  <span className="badge busy">{Math.round(n.relevance * 100)}%</span>
                  <a href="#" className="news-title" onClick={(e) => (e.preventDefault(), openUrl(n.url))}>
                    {n.title}
                  </a>
                </div>
                {n.reason && <div className="muted small">{n.reason}</div>}
                {n.snippet && <div className="small">{n.snippet.slice(0, 280)}</div>}
                <div className="row">
                  <span className="muted small">
                    {n.skill_name} · {n.published.slice(0, 10)}
                  </span>
                  <button onClick={() => act(n.id, "add")}>Сделать выжимку</button>
                  <button onClick={() => act(n.id, "hide")}>Скрыть</button>
                </div>
              </div>
            ))}
          </div>
        </>
      )}
      {info && <p className="muted">{info}</p>}
    </div>
  );
}
