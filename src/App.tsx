import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, Skill, Topic } from "./api";
import Today from "./views/Today";
import Library from "./views/Library";
import Topics from "./views/Topics";
import Inbox from "./views/Inbox";
import News from "./views/News";
import Skills from "./views/Skills";
import SettingsView from "./views/SettingsView";

type Tab = "today" | "topics" | "library" | "inbox" | "news" | "skills" | "settings";

export default function App() {
  const [tab, setTab] = useState<Tab>("today");
  const [skills, setSkills] = useState<Skill[]>([]);
  const [topics, setTopics] = useState<Topic[]>([]);
  const [openTopic, setOpenTopic] = useState<number | null>(null);
  const [reviewTopic, setReviewTopic] = useState<number | null>(null);
  const [inboxCount, setInboxCount] = useState(0);

  const reloadSkills = useCallback(() => api.listSkills().then(setSkills).catch(() => {}), []);
  const reloadTopics = useCallback(() => api.listTopics().then(setTopics).catch(() => {}), []);
  const reloadInbox = useCallback(() => api.listInbox().then((l) => setInboxCount(l.length)).catch(() => {}), []);

  useEffect(() => {
    reloadSkills();
    reloadTopics();
    reloadInbox();
    const subs = [
      listen("source-updated", () => reloadTopics()),
      listen("topic-updated", () => reloadTopics()),
      listen("inbox-updated", () => reloadInbox()),
    ];
    return () => {
      subs.forEach((p) => p.then((f) => f()));
    };
  }, [reloadSkills, reloadTopics, reloadInbox]);

  const tabs: { id: Tab; label: string; badge?: number }[] = [
    { id: "today", label: "Сегодня" },
    { id: "topics", label: "Темы" },
    { id: "library", label: "Материалы" },
    { id: "inbox", label: "Входящие", badge: inboxCount },
    { id: "news", label: "Новости" },
    { id: "skills", label: "Навыки" },
    { id: "settings", label: "Настройки" },
  ];

  const goTopic = (id: number | null) => {
    setOpenTopic(id);
    setTab("topics");
  };

  return (
    <div className="app">
      <nav className="sidebar">
        <div className="brand">Learning&nbsp;Assistant</div>
        {tabs.map((t) => (
          <button
            key={t.id}
            className={tab === t.id ? "nav active" : "nav"}
            onClick={() => {
              setTab(t.id);
              if (t.id === "topics") setOpenTopic(null);
            }}
          >
            {t.label}
            {!!t.badge && <span className="nav-badge">{t.badge}</span>}
          </button>
        ))}
      </nav>
      <main className="content">
        {tab === "today" && (
          <Today
            onGoLibrary={() => setTab("library")}
            topicId={reviewTopic}
            topicName={topics.find((t) => t.id === reviewTopic)?.name ?? null}
            onClearTopic={() => setReviewTopic(null)}
          />
        )}
        {tab === "topics" && (
          <Topics
            skills={skills}
            topics={topics}
            reloadTopics={reloadTopics}
            open={openTopic}
            onOpen={setOpenTopic}
            onReview={(id) => {
              setReviewTopic(id);
              setTab("today");
            }}
          />
        )}
        {tab === "library" && <Library skills={skills} topics={topics} onOpenTopic={goTopic} focus={null} />}
        {tab === "inbox" && <Inbox skills={skills} onChanged={reloadInbox} />}
        {tab === "news" && <News skills={skills} onGoSkills={() => setTab("skills")} />}
        {tab === "skills" && <Skills skills={skills} onChange={reloadSkills} />}
        {tab === "settings" && <SettingsView />}
      </main>
    </div>
  );
}
