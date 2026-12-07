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
  proxy: string;
  ytdlp_path: string;
  sub_langs: string;
  obsidian_vault: string;
  obsidian_folder: string;
  output_language: string;
  desired_retention: number;
  new_cards_per_day: number;
}

export interface Skill {
  id: number;
  name: string;
  level: string;
  goal: string;
  created_at: string;
}

export interface Fact {
  text: string;
  importance: string;
}

export interface Source {
  id: number;
  skill_id: number | null;
  skill_name: string | null;
  kind: "youtube" | "text";
  url: string;
  title: string;
  duration_sec: number;
  content_chars: number;
  status: "processing" | "done" | "error";
  error: string;
  summary: string;
  verdict: "" | "watch" | "skim" | "skip";
  verdict_reason: string;
  facts: Fact[];
  note_path: string;
  created_at: string;
  card_count: number;
}

export interface QueueCard {
  id: number;
  source_id: number | null;
  source_title: string | null;
  skill_name: string | null;
  question: string;
  answer: string;
  due: string;
  intervals: [number, number, number, number];
}

export interface Stats {
  sources_done: number;
  cards_total: number;
  due_now: number;
  reviews_today: number;
  streak_days: number;
  video_minutes: number;
  saved_minutes: number;
  skipped_sources: number;
  retention_30d: number | null;
}

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<Settings>("save_settings", { settings }),
  checkTools: () => invoke<{ ytdlp: { Ok?: string; Err?: string } }>("check_tools"),

  listSkills: () => invoke<Skill[]>("list_skills"),
  saveSkill: (skill: { id: number | null; name: string; level: string; goal: string }) =>
    invoke<number>("save_skill", { skill }),
  deleteSkill: (id: number) => invoke<void>("delete_skill", { id }),

  listSources: () => invoke<Source[]>("list_sources"),
  getSource: (id: number) => invoke<Source | null>("get_source", { id }),
  deleteSource: (id: number) => invoke<void>("delete_source", { id }),
  addYoutube: (url: string, skillId: number | null) => invoke<number>("add_youtube", { url, skillId }),
  addText: (title: string, text: string, url: string, skillId: number | null) =>
    invoke<number>("add_text", { title, text, url, skillId }),
  retrySource: (id: number) => invoke<void>("retry_source", { id }),
  exportToObsidian: (id: number) => invoke<string>("export_to_obsidian", { id }),

  reviewQueue: () => invoke<{ cards: QueueCard[]; new_left_today: number }>("review_queue"),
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
