import { invoke } from "@tauri-apps/api/core";

export type Provider = "gemini" | "openrouter" | "ollama";

export interface Settings {
  provider: Provider;
  gemini_api_key: string;
  gemini_model: string;
  openrouter_api_key: string;
  openrouter_model: string;
  ollama_url: string;
  ollama_model: string;
  ollama_embed_model: string;
  proxy: string;
  ytdlp_path: string;
  sub_langs: string;
  obsidian_vault: string;
  obsidian_folder: string;
  output_language: string;
  desired_retention: number;
  new_cards_per_day: number;
  max_parallel: number;
  topic_overview_manual: boolean;
  manual_topics: boolean;
  embeddings_off: boolean;
  dup_threshold: number;
  auto_process_tabs: boolean;
  bridge_token: string;
  transcriber: "gemini" | "whisper";
  ffmpeg_path: string;
  whisper_cli_path: string;
  whisper_model_path: string;
  depth: "brief" | "normal" | "deep";
}

export interface Skill {
  id: number;
  name: string;
  level: string;
  goal: string;
  feeds: string;
  created_at: string;
}

export interface Topic {
  id: number;
  parent_id: number | null;
  /** Имена папок от корня до этой темы */
  path: string[];
  skill_id: number | null;
  skill_name: string | null;
  name: string;
  overview: string;
  overview_at: string;
  note_path: string;
  created_at: string;
  source_count: number;
  fact_count: number;
  card_count: number;
  minutes: number;
  last_added: string;
}

export interface Fact {
  id: number;
  text: string;
  importance: string;
  known: boolean;
  source_id: number;
}

export interface Chapter {
  title: string;
  verdict: "read" | "skim" | "skip";
  reason: string;
}

export type SourceKind = "youtube" | "article" | "text" | "book" | "video";

export interface SourceItem {
  id: number;
  skill_id: number | null;
  skill_name: string | null;
  topic_id: number | null;
  topic_name: string | null;
  kind: SourceKind;
  url: string;
  title: string;
  duration_sec: number;
  status: "processing" | "done" | "error";
  verdict: "" | "watch" | "skim" | "skip";
  novelty: number;
  created_at: string;
}

export interface Source extends SourceItem {
  content_chars: number;
  error: string;
  summary: string;
  verdict_reason: string;
  facts: Fact[];
  chapters: Chapter[];
  note_path: string;
  file_path: string;
  card_count: number;
  topic_path: string[];
}

export interface TopicDetail {
  topic: Topic;
  sources: SourceItem[];
  facts: Fact[];
  due_cards: number;
}

export interface QueueCard {
  id: number;
  source_id: number | null;
  source_title: string | null;
  skill_name: string | null;
  topic_name: string | null;
  question: string;
  answer: string;
  due: string;
  intervals: [number, number, number, number];
}

export interface Stats {
  sources_done: number;
  topics: number;
  cards_total: number;
  due_now: number;
  reviews_today: number;
  streak_days: number;
  video_minutes: number;
  saved_minutes: number;
  skipped_sources: number;
  known_facts: number;
  inbox: number;
  retention_30d: number | null;
}

export interface InboxItem {
  id: number;
  url: string;
  title: string;
  origin: string;
  added_at: string;
}

export interface NewsItem {
  id: number;
  skill_id: number | null;
  skill_name: string | null;
  feed: string;
  url: string;
  title: string;
  snippet: string;
  published: string;
  relevance: number;
  reason: string;
}

type R<T> = { Ok?: T; Err?: string };

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<Settings>("save_settings", { settings }),
  checkTools: () => invoke<{ ytdlp: R<string>; ffmpeg: R<string>; whisper: R<string>; bridge: R<string> }>("check_tools"),
  bridgeInfo: () => invoke<{ port: number; token: string; error: string | null }>("bridge_info"),

  listSkills: () => invoke<Skill[]>("list_skills"),
  saveSkill: (skill: { id: number | null; name: string; level: string; goal: string; feeds: string }) =>
    invoke<number>("save_skill", { skill }),
  deleteSkill: (id: number) => invoke<void>("delete_skill", { id }),

  listTopics: () => invoke<Topic[]>("list_topics"),
  getTopic: (id: number) => invoke<TopicDetail | null>("get_topic", { id }),
  createTopic: (name: string, skillId: number | null, parentId: number | null = null) =>
    invoke<number>("create_topic", { name, skillId, parentId }),
  renameFolder: (id: number, name: string) => invoke<void>("rename_folder", { id, name }),
  moveTopic: (id: number, parentId: number | null) => invoke<void>("move_topic", { id, parentId }),
  moveSources: (ids: number[], topicId: number | null) => invoke<void>("move_sources", { ids, topicId }),
  renameTopic: (id: number, name: string, skillId: number | null) => invoke<void>("rename_topic", { id, name, skillId }),
  mergeTopics: (from: number, into: number) => invoke<void>("merge_topics", { from, into }),
  deleteTopic: (id: number) => invoke<void>("delete_topic", { id }),
  refreshTopicOverview: (id: number) => invoke<void>("refresh_topic_overview", { id }),
  exportTopic: (id: number) => invoke<string>("export_topic", { id }),

  listSources: (topicId: number | null = null) => invoke<SourceItem[]>("list_sources", { topicId }),
  getSource: (id: number) => invoke<Source | null>("get_source", { id }),
  deleteSource: (id: number) => invoke<void>("delete_source", { id }),
  addUrl: (url: string, skillId: number | null, topicId: number | null = null) =>
    invoke<number[]>("add_url", { url, skillId, topicId }),
  addText: (title: string, text: string, url: string, skillId: number | null, topicId: number | null = null) =>
    invoke<number>("add_text", { title, text, url, skillId, topicId }),
  addFiles: (paths: string[], skillId: number | null, topicId: number | null = null) =>
    invoke<number[]>("add_files", { paths, skillId, topicId }),
  addCourseFolder: (path: string, skillId: number | null, topicId: number | null = null) =>
    invoke<number[]>("add_course_folder", { path, skillId, topicId }),
  retrySource: (id: number) => invoke<void>("retry_source", { id }),
  retryFailed: () => invoke<number>("retry_failed"),
  setSourceTopic: (id: number, topicId: number | null, newTopic: string | null) =>
    invoke<void>("set_source_topic", { id, topicId, newTopic }),
  exportToObsidian: (id: number) => invoke<string>("export_to_obsidian", { id }),

  listInbox: () => invoke<InboxItem[]>("list_inbox"),
  processInbox: (ids: number[], skillId: number | null) => invoke<number>("process_inbox", { ids, skillId }),
  hideInbox: (ids: number[]) => invoke<void>("hide_inbox", { ids }),

  listNews: (minRelevance: number) => invoke<NewsItem[]>("list_news", { minRelevance }),
  refreshNews: () => invoke<{ added: number; errors: string[] }>("refresh_news"),
  newsAction: (id: number, action: "add" | "hide") => invoke<void>("news_action", { id, action }),

  reviewQueue: (topicId: number | null = null) =>
    invoke<{ cards: QueueCard[]; new_left_today: number }>("review_queue", { topicId }),
  reviewCard: (id: number, rating: 1 | 2 | 3 | 4) => invoke<void>("review_card", { id, rating }),
  updateCard: (id: number, question: string, answer: string, suspended: boolean) =>
    invoke<void>("update_card", { id, question, answer, suspended }),

  stats: () => invoke<Stats>("stats"),
};

export function errText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}

export function fmtInterval(sec: number): string {
  if (sec < 60) return "<1 мин";
  if (sec < 3600) return `${Math.round(sec / 60)} мин`;
  if (sec < 86400) return `${Math.round(sec / 3600)} ч`;
  const d = sec / 86400;
  if (d < 30) return `${Math.round(d)} д`;
  if (d < 365) return `${Math.round(d / 30)} мес`;
  return `${(d / 365).toFixed(1)} г`;
}

export function fmtMinutes(min: number): string {
  if (min < 60) return `${min} мин`;
  const h = Math.floor(min / 60);
  const m = min % 60;
  return m ? `${h} ч ${m} мин` : `${h} ч`;
}

export const KIND_ICON: Record<SourceKind, string> = {
  youtube: "▶",
  article: "📰",
  text: "📝",
  book: "📚",
  video: "🎬",
};

export const VERDICT: Record<string, { label: string; cls: string }> = {
  watch: { label: "Смотреть целиком", cls: "v-watch" },
  skim: { label: "Хватит конспекта", cls: "v-skim" },
  skip: { label: "Можно пропустить", cls: "v-skip" },
  read: { label: "Читать", cls: "v-watch" },
};
