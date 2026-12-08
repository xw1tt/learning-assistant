import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, errText, fmtMinutes, Skill, Topic, TopicDetail } from "../api";
import { renderMarkdown } from "../markdown";
import SourceDetail from "../components/SourceDetail";
import SourceRow from "../components/SourceRow";
import { flatTree, indentName, subtree } from "../folders";

export default function Topics({
  skills,
  topics,
  reloadTopics,
  open,
  onOpen,
  onReview,
}: {
  skills: Skill[];
  topics: Topic[];
  reloadTopics: () => void;
  open: number | null;
  onOpen: (id: number | null) => void;
  onReview: (topicId: number) => void;
}) {
  const [skillFilter, setSkillFilter] = useState<number | "all">("all");
  const visible = skillFilter === "all" ? topics : topics.filter((t) => t.skill_id === skillFilter);

  if (open != null) {
    return <TopicPage key={open} id={open} topics={topics} skills={skills} onBack={() => onOpen(null)} onChanged={reloadTopics} onOpen={onOpen} onReview={onReview} />;
  }

  return (
    <div className="page">
      <div className="row head">
        <h1>Темы</h1>
        <select value={skillFilter} onChange={(e) => setSkillFilter(e.target.value === "all" ? "all" : Number(e.target.value))}>
          <option value="all">Все навыки</option>
          {skills.map((s) => (
            <option key={s.id} value={s.id}>
              {s.name}
            </option>
          ))}
        </select>
      </div>
      <p className="muted">
        ИИ сам раскладывает каждый материал по темам, а вручную их можно разложить по папкам во вкладке «Материалы». В теме собраны все видео, статьи и книги по ней и общий конспект, который
        обновляется после каждого нового материала.
      </p>
      {visible.length === 0 && <div className="empty">Тем пока нет. Добавьте несколько материалов, и они появятся здесь.</div>}
      <div className="topics">
        {visible.map((t) => (
          <button key={t.id} className="card topic-card" onClick={() => onOpen(t.id)}>
            {t.path.length > 1 && <div className="muted small">{t.path.slice(0, -1).join(" / ")}</div>}
            <div className="topic-name">{t.name}</div>
            {t.skill_name && <div className="muted small">{t.skill_name}</div>}
            <div className="topic-stats">
              <span>{t.source_count} матер.</span>
              <span>{t.fact_count} фактов</span>
              <span>{t.card_count} карточек</span>
              {t.minutes > 0 && <span>{fmtMinutes(t.minutes)} видео</span>}
            </div>
          </button>
        ))}
      </div>
    </div>
  );
}

function TopicPage({
  id,
  topics,
  skills,
  onBack,
  onChanged,
  onOpen,
  onReview,
}: {
  id: number;
  topics: Topic[];
  skills: Skill[];
  onBack: () => void;
  onChanged: () => void;
  onOpen: (id: number | null) => void;
  onReview: (topicId: number) => void;
}) {
  const [d, setD] = useState<TopicDetail | null>(null);
  const [busy, setBusy] = useState(false);
  const [info, setInfo] = useState("");
  const [edit, setEdit] = useState<{ name: string; skill: number | null } | null>(null);
  const [selected, setSelected] = useState<number | null>(null);
  const [tab, setTab] = useState<"overview" | "materials" | "facts">("overview");

  const load = useCallback(() => api.getTopic(id).then(setD).catch((e) => setInfo(errText(e))), [id]);

  useEffect(() => {
    load();
    const a = listen<number>("topic-updated", (ev) => ev.payload === id && load());
    const b = listen<number>("source-updated", () => load());
    return () => {
      a.then((f) => f());
      b.then((f) => f());
    };
  }, [id, load]);

  if (!d) return <p className="muted">{info || "Загрузка…"}</p>;
  const t = d.topic;

  const run = async (f: () => Promise<unknown>, after?: () => void) => {
    setInfo("");
    setBusy(true);
    try {
      await f();
      after?.();
    } catch (e) {
      setInfo(errText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="page">
      <button className="link" onClick={onBack}>
        ← Все темы
      </button>
      {edit ? (
        <form
          className="row head"
          onSubmit={(e) => {
            e.preventDefault();
            run(() => api.renameTopic(id, edit.name, edit.skill), () => {
              setEdit(null);
              load();
              onChanged();
            });
          }}
        >
          <input value={edit.name} onChange={(e) => setEdit({ ...edit, name: e.target.value })} />
          <select value={edit.skill ?? ""} onChange={(e) => setEdit({ ...edit, skill: e.target.value ? Number(e.target.value) : null })}>
            <option value="">Без навыка</option>
            {skills.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
          <button className="primary">Сохранить</button>
          <button type="button" onClick={() => setEdit(null)}>
            Отмена
          </button>
        </form>
      ) : (
        <div className="row head">
          <h1>{t.name}</h1>
          <button className="link" onClick={() => setEdit({ name: t.name, skill: t.skill_id })}>
            переименовать
          </button>
        </div>
      )}
      <div className="row wrap">
        <span className="muted">
          {t.skill_name ?? "Без навыка"} · {t.source_count} материалов · {t.fact_count} фактов · {t.card_count} карточек
          {t.minutes > 0 && ` · ${fmtMinutes(t.minutes)} видео`}
        </span>
      </div>
      <div className="row wrap actions">
        {d.due_cards > 0 && (
          <button className="primary" onClick={() => onReview(id)}>
            Повторить тему ({d.due_cards})
          </button>
        )}
        <button disabled={busy} onClick={() => run(() => api.refreshTopicOverview(id), load)}>
          {busy ? "Работаю…" : "Обновить общий конспект"}
        </button>
        <button disabled={busy} onClick={() => run(async () => setInfo(`Сохранено: ${await api.exportTopic(id)}`))}>
          Сохранить тему в Obsidian
        </button>
        {t.note_path && (
          <button onClick={() => run(() => openUrl(`obsidian://open?path=${encodeURIComponent(t.note_path)}`))}>Открыть в Obsidian</button>
        )}
        <select
          value=""
          onChange={(e) =>
            e.target.value &&
            run(() => api.mergeTopics(id, Number(e.target.value)), () => {
              onChanged();
              onOpen(Number(e.target.value));
            })
          }
        >
          <option value="">Объединить с темой…</option>
          {flatTree(topics)
            .filter(({ topic }) => !subtree(topics, id).has(topic.id))
            .map(({ topic: x, depth }) => (
              <option key={x.id} value={x.id}>
                {indentName(x.name, depth)}
              </option>
            ))}
        </select>
        <button className="danger" onClick={() => run(() => api.deleteTopic(id), () => (onChanged(), onBack()))}>
          Удалить тему (материалы останутся)
        </button>
      </div>
      {info && <p className="muted">{info}</p>}

      <div className="seg tabs">
        <button className={tab === "overview" ? "on" : ""} onClick={() => setTab("overview")}>
          Общий конспект
        </button>
        <button className={tab === "materials" ? "on" : ""} onClick={() => setTab("materials")}>
          Материалы ({d.sources.length})
        </button>
        <button className={tab === "facts" ? "on" : ""} onClick={() => setTab("facts")}>
          Все факты ({d.facts.length})
        </button>
      </div>

      {tab === "overview" &&
        (t.overview ? (
          <section className="card md" dangerouslySetInnerHTML={{ __html: renderMarkdown(t.overview) }} />
        ) : (
          <div className="empty">Общий конспект появится после разбора материалов. Можно собрать его вручную кнопкой выше.</div>
        ))}

      {tab === "facts" && (
        <ul className="card facts">
          {d.facts.map((f) => (
            <li key={f.id} className={f.importance === "high" ? "hi" : ""}>
              {f.text}
            </li>
          ))}
        </ul>
      )}

      {tab === "materials" && (
        <div className="split">
          <div className="list">
            {d.sources.map((s) => (
              <SourceRow key={s.id} s={s} active={selected === s.id} onClick={() => setSelected(s.id)} showTopic={false} />
            ))}
          </div>
          <div className="detail">
            {selected == null ? (
              <p className="muted">Выберите материал.</p>
            ) : (
              <SourceDetail key={selected} id={selected} topics={topics} onDeleted={() => (setSelected(null), load())} />
            )}
          </div>
        </div>
      )}
    </div>
  );
}
