import { useCallback, useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errText, Skill, SourceItem, Topic } from "../api";
import SourceDetail from "../components/SourceDetail";
import SourceRow from "../components/SourceRow";
import { childrenMap, FolderOptions, subtree } from "../folders";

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

/** Что открыто в проводнике: все материалы, без темы, корень папок или конкретная папка. */
type Place = "all" | "none" | "root" | number;
type Drag = { kind: "sources"; ids: number[] } | { kind: "folder"; id: number };
type Menu = { x: number; y: number; id: number | null };

function loadPlace(): Place {
  const v = localStorage.getItem("libraryPlace");
  if (v === "none" || v === "root" || v === "all") return v;
  return v && !isNaN(Number(v)) ? Number(v) : "all";
}

function loadExpanded(): Set<number> {
  try {
    return new Set(JSON.parse(localStorage.getItem("libraryExpanded") ?? "[]"));
  } catch {
    return new Set();
  }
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
  const [checked, setChecked] = useState<Set<number>>(new Set());
  const [anchor, setAnchor] = useState<number | null>(null);
  const [mode, setMode] = useState<Mode>("links");
  const [links, setLinks] = useState("");
  const [title, setTitle] = useState("");
  const [text, setText] = useState("");
  const [skillId, setSkillId] = useSkillChoice(skills);
  const [error, setError] = useState("");
  const [filter, setFilter] = useState("");
  const [place, setPlaceRaw] = useState<Place>(loadPlace);
  const [expanded, setExpandedRaw] = useState<Set<number>>(loadExpanded);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [over, setOver] = useState<string | null>(null);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [renaming, setRenaming] = useState<{ id: number; name: string } | null>(null);
  const [creating, setCreating] = useState<{ parent: number | null; name: string } | null>(null);

  const reload = useCallback(() => api.listSources().then(setSources).catch((e) => setError(errText(e))), []);

  useEffect(() => {
    reload();
    const un = listen<number>("source-updated", () => reload());
    return () => {
      un.then((f) => f());
    };
  }, [reload]);

  useEffect(() => setSelected(focus), [focus]);

  useEffect(() => {
    if (!menu) return;
    const close = () => setMenu(null);
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setMenu(null);
    window.addEventListener("click", close);
    window.addEventListener("keydown", esc);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("keydown", esc);
    };
  }, [menu]);

  const kids = useMemo(() => childrenMap(topics), [topics]);
  const byId = useMemo(() => new Map(topics.map((t) => [t.id, t])), [topics]);

  // Открытая папка могла быть удалена.
  useEffect(() => {
    if (typeof place === "number" && topics.length && !byId.has(place)) setPlace("root");
  }, [topics, byId, place]);

  const setPlace = (p: Place) => {
    setPlaceRaw(p);
    localStorage.setItem("libraryPlace", String(p));
    setChecked(new Set());
    setAnchor(null);
    if (typeof p === "number") {
      // Раскрываем путь до папки в дереве.
      const next = new Set(expanded);
      let cur = byId.get(p)?.parent_id ?? null;
      while (cur != null && !next.has(cur)) {
        next.add(cur);
        cur = byId.get(cur)?.parent_id ?? null;
      }
      setExpanded(next);
    }
  };

  const setExpanded = (s: Set<number>) => {
    setExpandedRaw(s);
    localStorage.setItem("libraryExpanded", JSON.stringify([...s]));
  };

  const toggle = (id: number) => {
    const next = new Set(expanded);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    setExpanded(next);
  };

  const currentFolder = typeof place === "number" ? place : null;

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

  const act = async (f: () => Promise<unknown>) => {
    setError("");
    try {
      await f();
    } catch (e) {
      setError(errText(e));
    }
  };

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (mode === "links" && (await wrap(() => api.addUrl(links, skillId, currentFolder)))) setLinks("");
    if (mode === "text" && (await wrap(() => api.addText(title, text, "", skillId, currentFolder)))) {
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
    if (paths.length) await wrap(() => api.addFiles(paths, skillId, currentFolder));
  };

  const pickCourse = async () => {
    const res = await open({ directory: true });
    if (typeof res === "string") await wrap(() => api.addCourseFolder(res, skillId, currentFolder));
  };

  // ---------- содержимое открытого места ----------
  const q = filter.trim().toLowerCase();
  const folders: Topic[] = q
    ? topics.filter((t) => t.name.toLowerCase().includes(q))
    : place === "root"
      ? (kids.get(null) ?? [])
      : typeof place === "number"
        ? (kids.get(place) ?? [])
        : [];
  const visible = q
    ? sources.filter((s) => (s.title + " " + (s.topic_name ?? "") + " " + s.url).toLowerCase().includes(q))
    : place === "all"
      ? sources
      : place === "none"
        ? sources.filter((s) => s.topic_id == null)
        : typeof place === "number"
          ? sources.filter((s) => s.topic_id === place)
          : [];
  const noTopicCount = sources.filter((s) => s.topic_id == null).length;

  // ---------- выделение ----------
  const clickRow = (e: React.MouseEvent, id: number) => {
    if (e.ctrlKey || e.metaKey) {
      const next = new Set(checked);
      if (selected != null && next.size === 0 && selected !== id) next.add(selected);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      setChecked(next);
      setAnchor(id);
      return;
    }
    if (e.shiftKey && anchor != null) {
      const ids = visible.map((s) => s.id);
      const a = ids.indexOf(anchor);
      const b = ids.indexOf(id);
      if (a >= 0 && b >= 0) {
        setChecked(new Set(ids.slice(Math.min(a, b), Math.max(a, b) + 1)));
        return;
      }
    }
    setChecked(new Set());
    setAnchor(id);
    setSelected(id);
  };

  const listKeys = (e: React.KeyboardEvent) => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a" && (e.target as HTMLElement).tagName !== "INPUT") {
      e.preventDefault();
      setChecked(new Set(visible.map((s) => s.id)));
    }
    if (e.key === "Escape") setChecked(new Set());
  };

  // ---------- перетаскивание ----------
  const startDragSources = (e: React.DragEvent, id: number) => {
    const ids = checked.has(id) ? [...checked] : [id];
    setDrag({ kind: "sources", ids });
    e.dataTransfer.effectAllowed = "move";
    e.dataTransfer.setData("text/plain", ids.join(","));
  };

  const startDragFolder = (e: React.DragEvent, id: number) => {
    e.stopPropagation();
    setDrag({ kind: "folder", id });
    e.dataTransfer.effectAllowed = "move";
    e.dataTransfer.setData("text/plain", `folder:${id}`);
  };

  /** Цель: id папки, "none" — «Без темы», "root" — верхний уровень. */
  const canDrop = (target: number | "none" | "root") => {
    if (!drag) return false;
    if (drag.kind === "sources") return target !== "root";
    if (target === "none") return false;
    if (target === "root") return byId.get(drag.id)?.parent_id != null;
    return !subtree(topics, drag.id).has(target) && byId.get(drag.id)?.parent_id !== target;
  };

  const dropProps = (target: number | "none" | "root") => ({
    onDragOver: (e: React.DragEvent) => {
      if (!canDrop(target)) return;
      e.preventDefault();
      e.stopPropagation();
      e.dataTransfer.dropEffect = "move";
      if (over !== String(target)) setOver(String(target));
    },
    onDragLeave: () => setOver((o) => (o === String(target) ? null : o)),
    onDrop: (e: React.DragEvent) => {
      e.preventDefault();
      e.stopPropagation();
      const d = drag;
      setDrag(null);
      setOver(null);
      if (!d || !canDrop(target)) return;
      const dest = typeof target === "number" ? target : null;
      act(async () => {
        if (d.kind === "sources") {
          await api.moveSources(d.ids, dest);
          setChecked(new Set());
        } else {
          await api.moveTopic(d.id, dest);
        }
        if (typeof target === "number" && !expanded.has(target)) toggle(target);
        await reload();
      });
    },
  });

  const endDrag = () => {
    setDrag(null);
    setOver(null);
  };

  const moveChecked = (value: string) => {
    if (!value) return;
    const ids = checked.size ? [...checked] : selected != null ? [selected] : [];
    act(async () => {
      await api.moveSources(ids, value === "none" ? null : Number(value));
      setChecked(new Set());
      await reload();
    });
  };

  // ---------- папки ----------
  const startCreate = (parent: number | null) => {
    if (parent != null && !expanded.has(parent)) toggle(parent);
    setCreating({ parent, name: "" });
  };

  const finishCreate = () => {
    const c = creating;
    setCreating(null);
    if (!c || !c.name.trim()) return;
    const skill = c.parent != null ? null : skillId;
    act(async () => {
      await api.createTopic(c.name, skill, c.parent);
    });
  };

  const finishRename = () => {
    const r = renaming;
    setRenaming(null);
    if (!r || !r.name.trim() || r.name === byId.get(r.id)?.name) return;
    act(() => api.renameFolder(r.id, r.name));
  };

  const removeFolder = (id: number) =>
    act(async () => {
      const parent = byId.get(id)?.parent_id ?? null;
      await api.deleteTopic(id);
      if (place === id) setPlace(parent ?? "root");
      await reload();
    });

  const nameInput = (value: string, onChange: (v: string) => void, onDone: () => void, onCancel: () => void) => (
    <input
      className="tree-input"
      autoFocus
      value={value}
      onChange={(e) => onChange(e.target.value)}
      onClick={(e) => e.stopPropagation()}
      onBlur={onDone}
      onKeyDown={(e) => {
        if (e.key === "Enter") onDone();
        if (e.key === "Escape") onCancel();
      }}
      placeholder="Название папки"
    />
  );

  const creatingRow = (parent: number | null, depth: number) =>
    creating && creating.parent === parent ? (
      <div className="tree-node" style={{ paddingLeft: 8 + depth * 14 }}>
        <span className="tree-toggle" />
        📁 {nameInput(creating.name, (name) => setCreating({ parent, name }), finishCreate, () => setCreating(null))}
      </div>
    ) : null;

  const renderTree = (parent: number | null, depth: number): React.ReactNode => (
    <>
      {(kids.get(parent) ?? []).map((t) => {
        const hasKids = (kids.get(t.id)?.length ?? 0) > 0 || creating?.parent === t.id;
        const isOpen = expanded.has(t.id);
        return (
          <div key={t.id}>
            <div
              className={`tree-node ${place === t.id ? "on" : ""} ${over === String(t.id) ? "drop" : ""}`}
              style={{ paddingLeft: 8 + depth * 14 }}
              onClick={() => setPlace(t.id)}
              onDoubleClick={() => toggle(t.id)}
              onContextMenu={(e) => {
                e.preventDefault();
                setMenu({ x: e.clientX, y: e.clientY, id: t.id });
              }}
              draggable={renaming?.id !== t.id}
              onDragStart={(e) => startDragFolder(e, t.id)}
              onDragEnd={endDrag}
              title={t.path.join(" / ")}
              {...dropProps(t.id)}
            >
              <span
                className="tree-toggle"
                onClick={(e) => {
                  e.stopPropagation();
                  toggle(t.id);
                }}
              >
                {hasKids ? (isOpen ? "▾" : "▸") : ""}
              </span>
              {isOpen && hasKids ? "📂" : "📁"}{" "}
              {renaming?.id === t.id ? (
                nameInput(renaming.name, (name) => setRenaming({ id: t.id, name }), finishRename, () => setRenaming(null))
              ) : (
                <span className="tree-name">{t.name}</span>
              )}
              {t.source_count > 0 && <span className="tree-count">{t.source_count}</span>}
            </div>
            {isOpen && (
              <>
                {renderTree(t.id, depth + 1)}
                {creatingRow(t.id, depth + 1)}
              </>
            )}
          </div>
        );
      })}
    </>
  );

  const crumbs: { label: string; place: Place }[] =
    place === "all"
      ? [{ label: "Все материалы", place: "all" }]
      : place === "none"
        ? [{ label: "Без темы", place: "none" }]
        : [
            { label: "Темы", place: "root" },
            ...(typeof place === "number"
              ? (() => {
                  const chain: Topic[] = [];
                  let cur = byId.get(place);
                  while (cur && chain.length < 32) {
                    chain.unshift(cur);
                    cur = cur.parent_id != null ? byId.get(cur.parent_id) : undefined;
                  }
                  return chain.map((t) => ({ label: t.name, place: t.id as Place }));
                })()
              : []),
          ];
  const parentPlace: Place | null =
    typeof place === "number" ? (byId.get(place)?.parent_id ?? "root") : null;
  const selCount = checked.size;
  const menuTopic = menu?.id != null ? byId.get(menu.id) : undefined;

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
        <div className="row wrap">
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
          {currentFolder != null && (
            <span className="muted">
              → в папку «{byId.get(currentFolder)?.name}»{mode === "course" ? " (курс станет подпапкой)" : ""}
            </span>
          )}
        </div>
        {error && <div className="error">{error}</div>}
      </form>

      <div className="explorer">
        <div className="tree">
          <div className={`tree-node ${place === "all" ? "on" : ""}`} onClick={() => setPlace("all")}>
            <span className="tree-toggle" />
            📚 <span className="tree-name">Все материалы</span>
            <span className="tree-count">{sources.length}</span>
          </div>
          <div
            className={`tree-node ${place === "none" ? "on" : ""} ${over === "none" ? "drop" : ""}`}
            onClick={() => setPlace("none")}
            {...dropProps("none")}
          >
            <span className="tree-toggle" />
            📥 <span className="tree-name">Без темы</span>
            {noTopicCount > 0 && <span className="tree-count">{noTopicCount}</span>}
          </div>
          <div
            className={`tree-node ${place === "root" ? "on" : ""} ${over === "root" ? "drop" : ""}`}
            onClick={() => setPlace("root")}
            onContextMenu={(e) => {
              e.preventDefault();
              setMenu({ x: e.clientX, y: e.clientY, id: null });
            }}
            {...dropProps("root")}
          >
            <span className="tree-toggle" />
            🗂 <span className="tree-name">Темы</span>
            <button
              className="tree-add"
              title="Новая папка"
              onClick={(e) => {
                e.stopPropagation();
                startCreate(null);
              }}
            >
              +
            </button>
          </div>
          {renderTree(null, 1)}
          {creatingRow(null, 1)}
          <p className="muted small tree-hint">
            Перетаскивайте материалы и папки мышью. Правый клик по папке — меню. Ctrl/Shift+клик — выбрать несколько.
          </p>
        </div>

        <div className="list" tabIndex={0} onKeyDown={listKeys}>
          <div className="crumbs">
            {parentPlace != null && (
              <button className="link" title="На уровень вверх" onClick={() => setPlace(parentPlace)} {...dropProps(parentPlace === "root" ? "root" : (parentPlace as number))}>
                ⬆
              </button>
            )}
            {crumbs.map((c, i) => (
              <span key={i}>
                {i > 0 && <span className="muted"> › </span>}
                <button
                  className="link"
                  onClick={() => setPlace(c.place)}
                  {...(c.place === "all" ? {} : dropProps(c.place === "root" ? "root" : c.place === "none" ? "none" : (c.place as number)))}
                >
                  {c.label}
                </button>
              </span>
            ))}
          </div>
          <div className="row wrap">
            <input className="grow" placeholder="Поиск по названию и теме" value={filter} onChange={(e) => setFilter(e.target.value)} />
            {(place === "root" || typeof place === "number") && (
              <button title="Новая папка здесь" onClick={() => startCreate(currentFolder)}>
                + Папка
              </button>
            )}
          </div>
          {typeof place === "number" && (
            <div className="row wrap">
              <button className="link" onClick={() => onOpenTopic(place)}>
                Общий конспект темы →
              </button>
            </div>
          )}
          {selCount > 0 && (
            <div className="selbar">
              <span className="muted">Выбрано: {selCount}</span>
              <select value="" onChange={(e) => moveChecked(e.target.value)}>
                <option value="">Переместить в…</option>
                <option value="none">📥 Без темы</option>
                <FolderOptions topics={topics} />
              </select>
              <button className="link" onClick={() => setChecked(new Set())}>
                снять
              </button>
            </div>
          )}
          {sources.some((s) => s.status === "error") && (
            <button onClick={() => wrap(async () => (await api.retryFailed(), []))}>
              Повторить все с ошибкой ({sources.filter((s) => s.status === "error").length})
            </button>
          )}
          {folders.map((t) => (
            <button
              key={`f${t.id}`}
              className={`item folder-row ${over === String(t.id) ? "drop" : ""}`}
              onClick={() => setPlace(t.id)}
              onContextMenu={(e) => {
                e.preventDefault();
                setMenu({ x: e.clientX, y: e.clientY, id: t.id });
              }}
              draggable
              onDragStart={(e) => startDragFolder(e, t.id)}
              onDragEnd={endDrag}
              {...dropProps(t.id)}
            >
              <div className="item-title">📁 {t.name}</div>
              <div className="item-meta muted">
                {q && t.path.length > 1 && <span>{t.path.slice(0, -1).join(" / ")} · </span>}
                {t.source_count} матер.
                {(kids.get(t.id)?.length ?? 0) > 0 && ` · ${kids.get(t.id)!.length} папок`}
              </div>
            </button>
          ))}
          {place === "root" && !q && folders.length === 0 && !creating && (
            <p className="muted">Папок пока нет. Нажмите «+ Папка» или дождитесь, пока ИИ разложит материалы по темам.</p>
          )}
          {visible.length === 0 && folders.length === 0 && place !== "root" && <p className="muted">Пусто. Перетащите сюда материалы.</p>}
          {visible.map((s) => (
            <SourceRow
              key={s.id}
              s={s}
              active={selected === s.id && checked.size === 0}
              checked={checked.has(s.id)}
              showTopic={place === "all" || !!q}
              onClick={(e) => clickRow(e, s.id)}
              onDragStart={(e) => startDragSources(e, s.id)}
              onDragEnd={endDrag}
            />
          ))}
        </div>

        <div className="detail">
          {selected == null ? (
            <p className="muted">Выберите материал.</p>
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

      {menu && (
        <div className="ctx-menu" style={{ left: menu.x, top: menu.y }} onClick={(e) => e.stopPropagation()}>
          {menuTopic && (
            <button onClick={() => (setMenu(null), setPlace(menuTopic.id))}>Открыть</button>
          )}
          <button onClick={() => (setMenu(null), startCreate(menu.id))}>Новая папка{menuTopic ? " внутри" : ""}</button>
          {menuTopic && (
            <>
              <button onClick={() => (setMenu(null), setRenaming({ id: menuTopic.id, name: menuTopic.name }))}>Переименовать</button>
              <button onClick={() => (setMenu(null), onOpenTopic(menuTopic.id))}>Общий конспект темы</button>
              {menuTopic.parent_id != null && (
                <button onClick={() => (setMenu(null), act(() => api.moveTopic(menuTopic.id, null)))}>Вынести на верхний уровень</button>
              )}
              <button className="danger-text" onClick={() => (setMenu(null), removeFolder(menuTopic.id))}>
                Удалить папку (материалы переедут уровнем выше)
              </button>
            </>
          )}
        </div>
      )}
    </div>
  );
}
