import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, errText, fmtMinutes, Skill, Source } from "../api";
import { renderMarkdown } from "../markdown";

const VERDICT: Record<string, { label: string; cls: string }> = {
  watch: { label: "Смотреть целиком", cls: "v-watch" },
  skim: { label: "Хватит конспекта", cls: "v-skim" },
  skip: { label: "Можно пропустить", cls: "v-skip" },
};

export default function Library({ skills }: { skills: Skill[] }) {
  const [sources, setSources] = useState<Source[]>([]);
  const [selected, setSelected] = useState<number | null>(null);
  const [mode, setMode] = useState<"youtube" | "text">("youtube");
  const [url, setUrl] = useState("");
  const [title, setTitle] = useState("");
  const [text, setText] = useState("");
  const [skillId, setSkillId] = useState<number | null>(() => {
    const saved = localStorage.getItem("lastSkill");
    return saved ? Number(saved) : null;
  });
  const [error, setError] = useState("");
  const [info, setInfo] = useState("");
  const [filter, setFilter] = useState<number | "all">("all");

  const reload = useCallback(() => api.listSources().then(setSources).catch((e) => setError(errText(e))), []);

  useEffect(() => {
    reload();
    const un = listen<number>("source-updated", () => reload());
    return () => {
      un.then((f) => f());
    };
  }, [reload]);

  useEffect(() => {
    if (skillId != null && !skills.some((s) => s.id === skillId)) setSkillId(null);
  }, [skills, skillId]);

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError("");
    setInfo("");
    try {
      const id =
        mode === "youtube" ? await api.addYoutube(url, skillId) : await api.addText(title, text, url, skillId);
      localStorage.setItem("lastSkill", skillId == null ? "" : String(skillId));
      setUrl("");
      setTitle("");
      setText("");
      setSelected(id);
      reload();
    } catch (e) {
      setError(errText(e));
    }
  };

  const visible = filter === "all" ? sources : sources.filter((s) => s.skill_id === filter);
  const current = sources.find((s) => s.id === selected) ?? null;

  return (
    <div className="page library">
      <h1>Материалы</h1>
      <form className="card add-form" onSubmit={submit}>
        <div className="seg">
          <button type="button" className={mode === "youtube" ? "on" : ""} onClick={() => setMode("youtube")}>
            YouTube
          </button>
          <button type="button" className={mode === "text" ? "on" : ""} onClick={() => setMode("text")}>
            Текст / статья / урок курса
          </button>
        </div>
        {mode === "youtube" ? (
          <input
            placeholder="https://www.youtube.com/watch?v=…"
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            required
          />
        ) : (
          <>
            <input placeholder="Название (необязательно)" value={title} onChange={(e) => setTitle(e.target.value)} />
            <input placeholder="Ссылка на источник (необязательно)" value={url} onChange={(e) => setUrl(e.target.value)} />
            <textarea
              placeholder="Вставьте текст статьи, главы, расшифровку урока…"
              rows={6}
              value={text}
              onChange={(e) => setText(e.target.value)}
              required
            />
          </>
        )}
        <div className="row">
          <select value={skillId ?? ""} onChange={(e) => setSkillId(e.target.value ? Number(e.target.value) : null)}>
            <option value="">Без навыка</option>
            {skills.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
          <button className="primary" type="submit">
            Сделать выжимку
          </button>
        </div>
        {error && <div className="error">{error}</div>}
      </form>

      <div className="split">
        <div className="list">
          <select value={filter} onChange={(e) => setFilter(e.target.value === "all" ? "all" : Number(e.target.value))}>
            <option value="all">Все навыки</option>
            {skills.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
          {visible.length === 0 && <p className="muted">Пока пусто. Добавьте первое видео выше.</p>}
          {visible.map((s) => (
            <button
              key={s.id}
              className={`item ${selected === s.id ? "active" : ""}`}
              onClick={() => {
                setSelected(s.id);
                setInfo("");
              }}
            >
              <div className="item-title">{s.title || s.url}</div>
              <div className="item-meta">
                {s.status === "processing" && <span className="badge busy">обработка…</span>}
                {s.status === "error" && <span className="badge err">ошибка</span>}
                {s.status === "done" && s.verdict && (
                  <span className={`badge ${VERDICT[s.verdict]?.cls}`}>{VERDICT[s.verdict]?.label}</span>
                )}
                {s.skill_name && <span className="muted">{s.skill_name}</span>}
              </div>
            </button>
          ))}
        </div>

        <div className="detail">
          {!current ? (
            <p className="muted">Выберите материал слева.</p>
          ) : (
            <SourceDetail
              key={current.id}
              src={current}
              info={info}
              onInfo={setInfo}
              onDeleted={() => {
                setSelected(null);
                reload();
              }}
            />
          )}
        </div>
      </div>
    </div>
  );
}

function SourceDetail({
  src,
  info,
  onInfo,
  onDeleted,
}: {
  src: Source;
  info: string;
  onInfo: (s: string) => void;
  onDeleted: () => void;
}) {
  const v = VERDICT[src.verdict];
  const readMin = Math.max(1, Math.round((src.summary.length + src.facts.reduce((a, f) => a + f.text.length, 0)) / 1000));

  const run = async (f: () => Promise<unknown>) => {
    onInfo("");
    try {
      await f();
    } catch (e) {
      onInfo(errText(e));
    }
  };

  return (
    <article>
      <h2>{src.title || src.url}</h2>
      <div className="row wrap">
        {src.url && (
          <button className="link" onClick={() => run(() => openUrl(src.url))}>
            Открыть источник
          </button>
        )}
        {src.duration_sec > 0 && (
          <span className="muted">
            видео {fmtMinutes(Math.round(src.duration_sec / 60))} → чтение ≈ {readMin} мин
          </span>
        )}
      </div>

      {src.status === "processing" && <p className="busy-text">ИИ разбирает материал… Можно переключиться на другие вкладки.</p>}
      {src.error && <div className="error">{src.error}</div>}

      {src.status === "done" && (
        <>
          {v && (
            <div className={`verdict ${v.cls}`}>
              <strong>{v.label}.</strong> {src.verdict_reason}
            </div>
          )}
          <section className="md" dangerouslySetInnerHTML={{ __html: renderMarkdown(src.summary) }} />
          {src.facts.length > 0 && (
            <>
              <h3>Ключевые факты</h3>
              <ul className="facts">
                {src.facts.map((f, i) => (
                  <li key={i} className={f.importance === "high" ? "hi" : ""}>
                    {f.text}
                  </li>
                ))}
              </ul>
            </>
          )}
          <p className="muted">Карточек для повторения: {src.card_count}</p>
        </>
      )}

      <div className="row wrap actions">
        {src.status === "done" && (
          <button
            onClick={() =>
              run(async () => {
                const p = await api.exportToObsidian(src.id);
                onInfo(`Сохранено: ${p}`);
              })
            }
          >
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
