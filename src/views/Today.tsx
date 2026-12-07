import { useCallback, useEffect, useState } from "react";
import { api, errText, fmtInterval, fmtMinutes, QueueCard, Stats } from "../api";
import { renderMarkdown } from "../markdown";

const RATINGS: { n: 1 | 2 | 3 | 4; label: string; key: string; cls: string }[] = [
  { n: 1, label: "Не помню", key: "1", cls: "again" },
  { n: 2, label: "С трудом", key: "2", cls: "hard" },
  { n: 3, label: "Помню", key: "3", cls: "good" },
  { n: 4, label: "Легко", key: "4", cls: "easy" },
];

export default function Today({
  onGoLibrary,
  topicId,
  topicName,
  onClearTopic,
}: {
  onGoLibrary: () => void;
  topicId: number | null;
  topicName: string | null;
  onClearTopic: () => void;
}) {
  const [stats, setStats] = useState<Stats | null>(null);
  const [queue, setQueue] = useState<QueueCard[]>([]);
  const [shown, setShown] = useState(false);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    try {
      const [s, q] = await Promise.all([api.stats(), api.reviewQueue(topicId)]);
      setStats(s);
      setQueue(q.cards);
      setShown(false);
    } catch (e) {
      setError(errText(e));
    } finally {
      setLoading(false);
    }
  }, [topicId]);

  useEffect(() => {
    load();
  }, [load]);

  const card = queue[0];

  const rate = useCallback(
    async (n: 1 | 2 | 3 | 4) => {
      if (!card) return;
      try {
        await api.reviewCard(card.id, n);
        setShown(false);
        const rest = queue.slice(1);
        // «Не помню» с коротким интервалом: вернуть карточку в конец текущей сессии.
        if (n === 1) rest.push({ ...card });
        setQueue(rest);
        if (rest.length === 0) load();
        else api.stats().then(setStats).catch(() => {});
      } catch (e) {
        setError(errText(e));
      }
    },
    [card, queue, load],
  );

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.target as HTMLElement)?.tagName === "INPUT" || (e.target as HTMLElement)?.tagName === "TEXTAREA") return;
      if (!card) return;
      if (!shown && (e.key === " " || e.key === "Enter")) {
        e.preventDefault();
        setShown(true);
      } else if (shown && ["1", "2", "3", "4"].includes(e.key)) {
        rate(Number(e.key) as 1 | 2 | 3 | 4);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [card, shown, rate]);

  if (loading) return <p className="muted">Загрузка…</p>;

  return (
    <div className="page">
      <h1>Сегодня</h1>
      {error && <div className="error">{error}</div>}
      {stats && (
        <div className="stats">
          <Stat value={stats.due_now} label="к повторению" />
          <Stat value={stats.reviews_today} label="повторено сегодня" />
          <Stat value={`${stats.streak_days} 🔥`} label="дней подряд" />
          <Stat value={stats.sources_done} label="материалов разобрано" />
          <Stat value={stats.topics} label="тем" />
          <Stat value={stats.known_facts} label="повторов отсеяно" />
          <Stat value={fmtMinutes(stats.saved_minutes)} label="сэкономлено времени" />
          <Stat
            value={stats.retention_30d == null ? "—" : `${Math.round(stats.retention_30d * 100)}%`}
            label="вспоминаете (30 дней)"
          />
        </div>
      )}

      {stats && stats.inbox > 0 && (
        <div className="verdict v-skim">
          Во «Входящих» ждут разбора {stats.inbox} вкладок из браузера.
        </div>
      )}
      <h2>
        Повторение{topicName ? `: ${topicName}` : ""}
        {topicId != null && (
          <button className="link small" onClick={onClearTopic}>
            {" "}
            (все темы)
          </button>
        )}
      </h2>
      {!card ? (
        <div className="empty">
          <p>На сегодня всё повторено. 🎉</p>
          <p className="muted">
            Новые карточки появляются автоматически из разобранных материалов.{" "}
            <a href="#" onClick={(e) => (e.preventDefault(), onGoLibrary())}>
              Добавить материал
            </a>
          </p>
        </div>
      ) : (
        <div className="review">
          <div className="review-meta">
            <span>{card.topic_name ?? card.skill_name ?? "Без темы"}</span>
            <span className="muted">{card.source_title}</span>
            <span className="muted">осталось: {queue.length}</span>
          </div>
          <div className="question" dangerouslySetInnerHTML={{ __html: renderMarkdown(card.question) }} />
          {shown ? (
            <>
              <div className="answer" dangerouslySetInnerHTML={{ __html: renderMarkdown(card.answer) }} />
              <div className="ratings">
                {RATINGS.map((r) => (
                  <button key={r.n} className={`rate ${r.cls}`} onClick={() => rate(r.n)}>
                    <span>{r.label}</span>
                    <small>
                      {fmtInterval(card.intervals[r.n - 1])} · {r.key}
                    </small>
                  </button>
                ))}
              </div>
            </>
          ) : (
            <button className="primary wide" onClick={() => setShown(true)}>
              Показать ответ <small>(пробел)</small>
            </button>
          )}
        </div>
      )}
    </div>
  );
}

function Stat({ value, label }: { value: string | number; label: string }) {
  return (
    <div className="stat">
      <div className="stat-value">{value}</div>
      <div className="stat-label">{label}</div>
    </div>
  );
}
