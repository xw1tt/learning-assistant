import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, errText, InboxItem, Skill } from "../api";
import { SkillSelect, useSkillChoice } from "./Library";

export default function Inbox({ skills, onChanged }: { skills: Skill[]; onChanged: () => void }) {
  const [items, setItems] = useState<InboxItem[]>([]);
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [skillId, setSkillId] = useSkillChoice(skills);
  const [info, setInfo] = useState("");

  const load = useCallback(async () => {
    const list = await api.listInbox();
    setItems(list);
    setPicked(new Set(list.map((i) => i.id)));
  }, []);

  useEffect(() => {
    load();
    const un = listen("inbox-updated", () => load());
    return () => {
      un.then((f) => f());
    };
  }, [load]);

  const toggle = (id: number) => {
    const next = new Set(picked);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    setPicked(next);
  };

  const act = async (f: () => Promise<unknown>, msg: string) => {
    try {
      await f();
      setInfo(msg);
      await load();
      onChanged();
    } catch (e) {
      setInfo(errText(e));
    }
  };

  const ids = [...picked];
  const yt = items.filter((i) => /youtube\.com|youtu\.be/.test(i.url)).length;

  return (
    <div className="page">
      <h1>Входящие</h1>
      <p className="muted">
        Сюда попадают вкладки, отправленные из браузера кнопкой расширения. Уже разобранные ссылки и служебные страницы
        отсеиваются автоматически. Расширение и токен: Настройки → Браузер.
      </p>
      {items.length === 0 ? (
        <div className="empty">Пусто. Откройте нужные видео и статьи в браузере и нажмите кнопку расширения.</div>
      ) : (
        <>
          <div className="row wrap">
            <span className="muted">
              {items.length} ссылок, из них YouTube: {yt}. Выбрано: {ids.length}.
            </span>
            <button className="link" onClick={() => setPicked(picked.size === items.length ? new Set() : new Set(items.map((i) => i.id)))}>
              выбрать всё / ничего
            </button>
          </div>
          <div className="card inbox">
            {items.map((i) => (
              <label key={i.id} className="inbox-item">
                <input type="checkbox" checked={picked.has(i.id)} onChange={() => toggle(i.id)} />
                <span className="kind">{/youtube\.com|youtu\.be/.test(i.url) ? "▶" : "📰"}</span>
                <span className="inbox-title">{i.title || i.url}</span>
                <button
                  className="link small"
                  onClick={(e) => {
                    e.preventDefault();
                    openUrl(i.url);
                  }}
                >
                  открыть
                </button>
              </label>
            ))}
          </div>
          <div className="row">
            <SkillSelect skills={skills} value={skillId} onChange={setSkillId} />
            <button className="primary" disabled={!ids.length} onClick={() => act(() => api.processInbox(ids, skillId), `Отправлено в разбор: ${ids.length}`)}>
              Разобрать выбранные ({ids.length})
            </button>
            <button disabled={!ids.length} onClick={() => act(() => api.hideInbox(ids), "Скрыто")}>
              Скрыть
            </button>
          </div>
        </>
      )}
      {info && <p className="muted">{info}</p>}
    </div>
  );
}
