import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errText, Skill, SourceItem, Topic } from "../api";
import SourceDetail from "../components/SourceDetail";
import SourceRow from "../components/SourceRow";

type Mode = "links" | "files" | "course" | "text";

export function useSkillChoice(skills: Skill[]) {
  const [skillId, setSkillId] = useState<number | null>(() => {
    const saved = localStorage.getItem("lastSkill");
    return saved ? Number(saved) : null;
  });
  useEffect(() => {
    if (skillId != null && skills.length && !skills.some((s) => s.id === skillId)) setSkillId(null);
  }, [skills, skillId]);
  const choose = (id: number | null) => {
    setSkillId(id);
    localStorage.setItem("lastSkill", id == null ? "" : String(id));
  };
  return [skillId, choose] as const;
}

export function SkillSelect({ skills, value, onChange }: { skills: Skill[]; value: number | null; onChange: (v: number | null) => void }) {
  return (
    <select value={value ?? ""} onChange={(e) => onChange(e.target.value ? Number(e.target.value) : null)}>
      <option value="">Без навыка</option>
      {skills.map((s) => (
        <option key={s.id} value={s.id}>
          {s.name}
        </option>
      ))}
    </select>
  );
}

export default function Library({
  skills,
  topics,
  onOpenTopic,
  focus,
}: {
  skills: Skill[];
  topics: Topic[];
  onOpenTopic: (id: number) => void;
  focus: number | null;
}) {
  const [sources, setSources] = useState<SourceItem[]>([]);
  const [selected, setSelected] = useState<number | null>(focus);
  const [mode, setMode] = useState<Mode>("links");
  const [links, setLinks] = useState("");
  const [title, setTitle] = useState("");
  const [text, setText] = useState("");
  const [skillId, setSkillId] = useSkillChoice(skills);
  const [error, setError] = useState("");
  const [filter, setFilter] = useState("");

  const reload = useCallback(() => api.listSources().then(setSources).catch((e) => setError(errText(e))), []);

  useEffect(() => {
    reload();
    const un = listen<number>("source-updated", () => reload());
    return () => {
      un.then((f) => f());
    };
  }, [reload]);

  useEffect(() => setSelected(focus), [focus]);

  const wrap = async (f: () => Promise<number[] | number>) => {
    setError("");
    try {
      const r = await f();
      const ids = Array.isArray(r) ? r : [r];
      if (ids.length) setSelected(ids[0]);
      reload();
      return true;
    } catch (e) {
      setError(errText(e));
      return false;
    }
  };

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (mode === "links" && (await wrap(() => api.addUrl(links, skillId)))) setLinks("");
    if (mode === "text" && (await wrap(() => api.addText(title, text, "", skillId)))) {
      setTitle("");
      setText("");
    }
  };

  const pickFiles = async () => {
    const res = await open({
      multiple: true,
      filters: [
        { name: "Видео, аудио и книги", extensions: ["mp4", "mkv", "webm", "mov", "avi", "m4v", "mp3", "m4a", "wav", "ogg", "flac", "pdf", "epub", "txt", "md"] },
      ],
    });
    const paths = Array.isArray(res) ? res : res ? [res] : [];
    if (paths.length) await wrap(() => api.addFiles(paths, skillId));
  };

  const pickCourse = async () => {
    const res = await open({ directory: true });
    if (typeof res === "string") await wrap(() => api.addCourseFolder(res, skillId));
  };

  const q = filter.trim().toLowerCase();
  const visible = q
    ? sources.filter((s) => (s.title + " " + (s.topic_name ?? "") + " " + s.url).toLowerCase().includes(q))
    : sources;

  return (
    <div className="page library">
      <h1>Материалы</h1>
      <form className="card add-form" onSubmit={submit}>
        <div className="seg">
          {(
            [
              ["links", "Ссылки"],
              ["files", "Файлы и книги"],
              ["course", "Папка курса"],
              ["text", "Текст"],
            ] as const
          ).map(([m, label]) => (
            <button type="button" key={m} className={mode === m ? "on" : ""} onClick={() => setMode(m)}>
              {label}
            </button>
          ))}
        </div>
        {mode === "links" && (
          <textarea
            rows={2}
            placeholder="Ссылки на YouTube или статьи, можно несколько, по одной в строке"
            value={links}
            onChange={(e) => setLinks(e.target.value)}
          />
        )}
        {mode === "files" && (
          <p className="muted">
            Локальные видео и аудио уроков, книги PDF/EPUB/TXT. Для видео нужен ffmpeg, для книг ИИ оценит каждую главу.
          </p>
        )}
        {mode === "course" && (
          <p className="muted">
            Выберите папку курса: все видео внутри станут одной темой с названием папки, уроки идут по порядку.
          </p>
        )}
        {mode === "text" && (
          <>
            <input placeholder="Название (необязательно)" value={title} onChange={(e) => setTitle(e.target.value)} />
            <textarea placeholder="Вставьте текст главы, конспекта, расшифровку урока…" rows={6} value={text} onChange={(e) => setText(e.target.value)} />
          </>
        )}
        <div className="row">
          <SkillSelect skills={skills} value={skillId} onChange={setSkillId} />
          {mode === "files" ? (
            <button className="primary" type="button" onClick={pickFiles}>
              Выбрать файлы…
            </button>
          ) : mode === "course" ? (
            <button className="primary" type="button" onClick={pickCourse}>
              Выбрать папку…
            </button>
          ) : (
            <button className="primary" type="submit">
              Сделать выжимку
            </button>
          )}
        </div>
        {error && <div className="error">{error}</div>}
      </form>

      <div className="split">
        <div className="list">
          <input placeholder="Поиск по названию и теме" value={filter} onChange={(e) => setFilter(e.target.value)} />
          {sources.some((s) => s.status === "error") && (
            <button onClick={() => wrap(async () => (await api.retryFailed(), []))}>
              Повторить все с ошибкой ({sources.filter((s) => s.status === "error").length})
            </button>
          )}
          {visible.length === 0 && <p className="muted">Пока пусто.</p>}
          {visible.map((s) => (
            <SourceRow key={s.id} s={s} active={selected === s.id} onClick={() => setSelected(s.id)} />
          ))}
        </div>
        <div className="detail">
          {selected == null ? (
            <p className="muted">Выберите материал слева.</p>
          ) : (
            <SourceDetail
              key={selected}
              id={selected}
              topics={topics}
              onOpenTopic={onOpenTopic}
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
