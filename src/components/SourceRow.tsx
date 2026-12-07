import { KIND_ICON, SourceItem, VERDICT } from "../api";

export default function SourceRow({ s, active, onClick, showTopic = true }: { s: SourceItem; active: boolean; onClick: () => void; showTopic?: boolean }) {
  return (
    <button className={`item ${active ? "active" : ""}`} onClick={onClick}>
      <div className="item-title">
        <span className="kind">{KIND_ICON[s.kind]}</span> {s.title || s.url}
      </div>
      <div className="item-meta">
        {s.status === "processing" && <span className="badge busy">обработка…</span>}
        {s.status === "error" && <span className="badge err">ошибка</span>}
        {s.status === "done" && s.verdict && <span className={`badge ${VERDICT[s.verdict]?.cls}`}>{VERDICT[s.verdict]?.label}</span>}
        {s.status === "done" && s.novelty >= 0 && s.novelty < 0.34 && <span className="badge v-skip">мало нового</span>}
        {showTopic && s.topic_name && <span className="muted">{s.topic_name}</span>}
      </div>
    </button>
  );
}
