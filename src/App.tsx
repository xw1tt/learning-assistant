import { useEffect, useState } from "react";
import { api, Skill } from "./api";
import Today from "./views/Today";
import Library from "./views/Library";
import Skills from "./views/Skills";
import SettingsView from "./views/SettingsView";

type Tab = "today" | "library" | "skills" | "settings";

const TABS: { id: Tab; label: string }[] = [
  { id: "today", label: "Сегодня" },
  { id: "library", label: "Материалы" },
  { id: "skills", label: "Навыки" },
  { id: "settings", label: "Настройки" },
];

export default function App() {
  const [tab, setTab] = useState<Tab>("today");
  const [skills, setSkills] = useState<Skill[]>([]);

  const reloadSkills = () => api.listSkills().then(setSkills).catch(() => {});
  useEffect(() => {
    reloadSkills();
  }, []);

  return (
    <div className="app">
      <nav className="sidebar">
        <div className="brand">Learning&nbsp;Assistant</div>
        {TABS.map((t) => (
          <button key={t.id} className={tab === t.id ? "nav active" : "nav"} onClick={() => setTab(t.id)}>
            {t.label}
          </button>
        ))}
      </nav>
      <main className="content">
        {tab === "today" && <Today onGoLibrary={() => setTab("library")} />}
        {tab === "library" && <Library skills={skills} />}
        {tab === "skills" && <Skills skills={skills} onChange={reloadSkills} />}
        {tab === "settings" && <SettingsView />}
      </main>
    </div>
  );
}
