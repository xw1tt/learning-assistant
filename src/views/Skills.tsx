import { useState } from "react";
import { api, errText, Skill } from "../api";

const empty = { id: null as number | null, name: "", level: "", goal: "", feeds: "" };

export default function Skills({ skills, onChange }: { skills: Skill[]; onChange: () => void }) {
  const [form, setForm] = useState(empty);
  const [error, setError] = useState("");

  const save = async (e: React.FormEvent) => {
    e.preventDefault();
    setError("");
    try {
      await api.saveSkill(form);
      setForm(empty);
      onChange();
    } catch (e) {
      setError(errText(e));
    }
  };

  const remove = async (id: number) => {
    try {
      await api.deleteSkill(id);
      if (form.id === id) setForm(empty);
      onChange();
    } catch (e) {
      setError(errText(e));
    }
  };

  return (
    <div className="page">
      <h1>Навыки</h1>
      <p className="muted">
        Уровень и цель передаются ИИ: он отбрасывает то, что вы уже знаете, и оценивает, стоит ли тратить время на материал.
      </p>
      <form className="card" onSubmit={save}>
        <input placeholder="Навык, например: SQL" value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} required />
        <input
          placeholder="Текущий уровень, например: знаю SELECT и WHERE, JOIN путаю"
          value={form.level}
          onChange={(e) => setForm({ ...form, level: e.target.value })}
        />
        <textarea
          rows={2}
          placeholder="Цель, например: уверенно писать аналитические запросы с оконными функциями к марту"
          value={form.goal}
          onChange={(e) => setForm({ ...form, goal: e.target.value })}
        />
        <textarea
          rows={3}
          placeholder={"RSS-ленты для вкладки «Новости», по одной в строке (необязательно). Например:\nhttps://habr.com/ru/rss/hub/sql/articles/\nhttps://www.youtube.com/feeds/videos.xml?channel_id=…"}
          value={form.feeds}
          onChange={(e) => setForm({ ...form, feeds: e.target.value })}
        />
        <div className="row">
          <button className="primary" type="submit">
            {form.id ? "Сохранить" : "Добавить навык"}
          </button>
          {form.id && (
            <button type="button" onClick={() => setForm(empty)}>
              Отмена
            </button>
          )}
        </div>
        {error && <div className="error">{error}</div>}
      </form>

      <div className="skills">
        {skills.map((s) => (
          <div key={s.id} className="card skill">
            <h3>{s.name}</h3>
            {s.level && (
              <p>
                <span className="muted">Уровень:</span> {s.level}
              </p>
            )}
            {s.feeds.trim() && (
              <p>
                <span className="muted">Лент новостей:</span> {s.feeds.trim().split("\n").length}
              </p>
            )}
            {s.goal && (
              <p>
                <span className="muted">Цель:</span> {s.goal}
              </p>
            )}
            <div className="row">
              <button onClick={() => setForm({ id: s.id, name: s.name, level: s.level, goal: s.goal, feeds: s.feeds })}>Изменить</button>
              <button className="danger" onClick={() => remove(s.id)}>
                Удалить
              </button>
            </div>
          </div>
        ))}
      </div>
    </div>
  );
}
