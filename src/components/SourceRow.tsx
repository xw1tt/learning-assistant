import { KIND_ICON, SourceItem, VERDICT } from "../api";

export default function SourceRow({
  s,
  active,
  onClick,
  showTopic = true,
  checked = false,
  onDragStart,
  onDragEnd,
}: {
  s: SourceItem;
  active: boolean;
  onClick: (e: React.MouseEvent) => void;
  showTopic?: boolean;
  checked?: boolean;
  onDragStart?: (e: React.DragEvent) => void;
  onDragEnd?: () => void;
}) {
  return (
    <button
      className={`item ${active ? "active" : ""} ${checked ? "checked" : ""}`}
      onClick={onClick}
      draggable={!!onDragStart}
      onDragStart={onDragStart}
      onDragEnd={onDragEnd}
    >
      <div className="item-title">
        <span className="kind">{KIND_ICON[s.kind]}</span> {s.title || s.url}
      </div>
      <div className="item-meta">
        {s.status === "processing" && <span className="badge busy">обработка…</span>}
        {s.status === "error" && <span className="badge err">ошибка</span>}
        {s.status === "done" && s.verdict && <span className={`badge ${VERDICT[s.verdict]?.cls}`}>{VERDICT[s.verdict]?.label}</span>}
        {s.status === "done" && s.novelty >= 0 && s.novelty < 0.34 && <span className="badge v-skip">мало нового</span>}
        {showTopic && s.topic_name && <span className="muted">📁 {s.topic_name}</span>}
      </div>
    </button>
  );
}
