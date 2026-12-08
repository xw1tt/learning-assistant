import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { openUrl, openPath } from "@tauri-apps/plugin-opener";
import { api, errText, fmtMinutes, KIND_ICON, Source, Topic, VERDICT } from "../api";
import { renderMarkdown } from "../markdown";
import { FolderOptions } from "../folders";

const CHAPTER: Record<string, string> = { read: "читать", skim: "просмотреть", skip: "пропустить" };

export default function SourceDetail({
  id,
  topics,
  onDeleted,
  onOpenTopic,
}: {
  id: number;
  topics: Topic[];
  onDeleted: () => void;
  onOpenTopic?: (id: number) => void;
}) {
  const [src, setSrc] = useState<Source | null>(null);
  const [info, setInfo] = useState("");
  const [newTopic, setNewTopic] = useState<string | null>(null);

  const load = useCallback(() => api.getSource(id).then(setSrc).catch((e) => setInfo(errText(e))), [id]);

  useEffect(() => {
    load();
    const un = listen<number>("source-updated", (ev) => {
      if (ev.payload === id) load();
    });
    return () => {
      un.then((f) => f());
    };
  }, [id, load]);

  if (!src) return <p className="muted">{info || "Загрузка…"}</p>;

  const v = VERDICT[src.verdict];
  const readMin = Math.max(1, Math.round(src.summary.length / 1000));
  const known = src.facts.filter((f) => f.known);
  const fresh = src.facts.filter((f) => !f.known);

  const run = async (f: () => Promise<unknown>) => {
    setInfo("");
    try {
      await f();
    } catch (e) {
      setInfo(errText(e));
    }
  };

  const moveTo = (value: string) =>
    run(async () => {
      if (value === "__new") {
        setNewTopic("");
        return;
      }
      await api.setSourceTopic(src.id, value ? Number(value) : null, null);
      await load();
    });

  const known_topic = src.topic_id == null || topics.some((t) => t.id === src.topic_id);

  return (
    <article>
      <h2>
        <span className="kind">{KIND_ICON[src.kind]}</span> {src.title || src.url}
      </h2>
      <div className="row wrap meta">
        {src.url && (
          <button className="link" onClick={() => run(() => openUrl(src.url))}>
            Открыть источник
          </button>
        )}
        {src.file_path && (
          <button className="link" onClick={() => run(() => openPath(src.file_path))}>
            Открыть файл
          </button>
        )}
        {src.duration_sec > 0 && (
          <span className="muted">
            {fmtMinutes(Math.round(src.duration_sec / 60))} → чтение ≈ {readMin} мин
          </span>
        )}
        {src.novelty >= 0 && <span className="muted">новизна {Math.round(src.novelty * 100)}%</span>}
      </div>

      <div className="row wrap topic-row">
        <span className="muted">Тема:</span>
        {newTopic === null ? (
          <select value={src.topic_id ?? ""} onChange={(e) => moveTo(e.target.value)}>
            <option value="">— без темы —</option>
            <FolderOptions topics={topics} />
            {!known_topic && <option value={src.topic_id!}>{src.topic_path.join(" / ") || src.topic_name}</option>}
            <option value="__new">+ Новая тема…</option>
          </select>
        ) : (
          <form
            className="row"
            onSubmit={(e) => {
              e.preventDefault();
              run(async () => {
                await api.setSourceTopic(src.id, null, newTopic);
                setNewTopic(null);
                await load();
              });
            }}
          >
            <input autoFocus placeholder="Название темы" value={newTopic} onChange={(e) => setNewTopic(e.target.value)} />
            <button type="submit">ОК</button>
            <button type="button" onClick={() => setNewTopic(null)}>
              Отмена
            </button>
          </form>
        )}
        {src.topic_id && onOpenTopic && (
          <button className="link" onClick={() => onOpenTopic(src.topic_id!)}>
            Открыть тему →
          </button>
        )}
      </div>

      {src.status === "processing" && <p className="busy-text">ИИ разбирает материал… Можно переключиться на другие вкладки.</p>}
      {src.error && <div className="error">{src.error}</div>}

      {src.status === "done" && (
        <>
          {v && (
            <div className={`verdict ${v.cls}`}>
              <strong>{src.kind === "book" && src.verdict === "watch" ? "Читать целиком" : v.label}.</strong> {src.verdict_reason}
            </div>
          )}
          {src.chapters.length > 0 && (
            <>
              <h3>Главы</h3>
              <table className="chapters">
                <tbody>
                  {src.chapters.map((c, i) => (
                    <tr key={i}>
                      <td>{c.title}</td>
                      <td>
                        <span className={`badge ch-${c.verdict}`}>{CHAPTER[c.verdict]}</span>
                      </td>
                      <td className="muted">{c.reason}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </>
          )}
          <section className="md" dangerouslySetInnerHTML={{ __html: renderMarkdown(src.summary) }} />
          {fresh.length > 0 && (
            <>
              <h3>Новое для вас</h3>
              <ul className="facts">
                {fresh.map((f) => (
                  <li key={f.id} className={f.importance === "high" ? "hi" : ""}>
                    {f.text}
                  </li>
                ))}
              </ul>
            </>
          )}
          {known.length > 0 && (
            <details>
              <summary className="muted">Уже знали из других материалов: {known.length}</summary>
              <ul className="facts known">
                {known.map((f) => (
                  <li key={f.id}>{f.text}</li>
                ))}
              </ul>
            </details>
          )}
          <p className="muted">Карточек для повторения: {src.card_count}</p>
        </>
      )}

      <div className="row wrap actions">
        {src.status === "done" && (
          <button onClick={() => run(async () => setInfo(`Сохранено: ${await api.exportToObsidian(src.id)}`))}>
            {src.note_path ? "Обновить заметку в Obsidian" : "Сохранить в Obsidian"}
          </button>
        )}
        {src.note_path && (
          <button onClick={() => run(() => openUrl(`obsidian://open?path=${encodeURIComponent(src.note_path)}`))}>
            Открыть в Obsidian
          </button>
        )}
        {src.status !== "processing" && <button onClick={() => run(() => api.retrySource(src.id))}>Разобрать заново</button>}
        <button
          className="danger"
          onClick={() =>
            run(async () => {
              await api.deleteSource(src.id);
              onDeleted();
            })
          }
        >
          Удалить
        </button>
      </div>
      {info && <p className="muted">{info}</p>}
    </article>
  );
}
