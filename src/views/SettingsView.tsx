import { useEffect, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, errText, Settings } from "../api";

export default function SettingsView() {
  const [s, setS] = useState<Settings | null>(null);
  const [msg, setMsg] = useState("");
  const [tools, setTools] = useState("");

  useEffect(() => {
    api.getSettings().then(setS).catch((e) => setMsg(errText(e)));
  }, []);

  if (!s) return <p className="muted">{msg || "Загрузка…"}</p>;

  const set = <K extends keyof Settings>(k: K, v: Settings[K]) => setS({ ...s, [k]: v });

  const save = async (e: React.FormEvent) => {
    e.preventDefault();
    try {
      setS(await api.saveSettings(s));
      setMsg("Сохранено");
      setTimeout(() => setMsg(""), 2000);
    } catch (e) {
      setMsg(errText(e));
    }
  };

  const check = async () => {
    setTools("Проверяю…");
    try {
      await api.saveSettings(s);
      const r = await api.checkTools();
      const line = (name: string, x: { Ok?: string; Err?: string }) => `${x.Ok != null ? "✓" : "✗"} ${name}: ${x.Ok ?? x.Err}`;
      setTools([line("yt-dlp", r.ytdlp), line("ffmpeg", r.ffmpeg), line("Whisper", r.whisper), line("Мост для браузера", r.bridge)].join("\n"));
    } catch (e) {
      setTools(errText(e));
    }
  };

  const copyToken = async () => {
    await navigator.clipboard.writeText(s.bridge_token);
    setMsg("Токен скопирован");
    setTimeout(() => setMsg(""), 2000);
  };

  const link = (url: string, text: string) => (
    <a href="#" onClick={(e) => (e.preventDefault(), openUrl(url))}>
      {text}
    </a>
  );

  return (
    <form className="page settings" onSubmit={save}>
      <h1>Настройки</h1>

      <section className="card">
        <h3>ИИ-провайдер</h3>
        <div className="seg">
          {(["gemini", "openrouter", "ollama"] as const).map((p) => (
            <button type="button" key={p} className={s.provider === p ? "on" : ""} onClick={() => set("provider", p)}>
              {p === "gemini" ? "Gemini" : p === "openrouter" ? "OpenRouter" : "Ollama (локально)"}
            </button>
          ))}
        </div>
        {s.provider === "gemini" && (
          <>
            <label>
              Ключ Gemini API ({link("https://aistudio.google.com/apikey", "получить бесплатно")})
              <input type="password" value={s.gemini_api_key} onChange={(e) => set("gemini_api_key", e.target.value)} />
            </label>
            <label>
              Модель
              <input list="gemini-models" value={s.gemini_model} onChange={(e) => set("gemini_model", e.target.value)} />
              <datalist id="gemini-models">
                <option value="gemini-3.5-flash-lite" />
                <option value="gemini-3.5-flash" />
                <option value="gemini-3.1-flash-lite" />
              </datalist>
            </label>
            <p className="muted">Gemini умеет смотреть YouTube-видео без субтитров. Из России доступен только через прокси.</p>
          </>
        )}
        {s.provider === "openrouter" && (
          <>
            <label>
              Ключ OpenRouter ({link("https://openrouter.ai/keys", "получить")})
              <input type="password" value={s.openrouter_api_key} onChange={(e) => set("openrouter_api_key", e.target.value)} />
            </label>
            <label>
              Модель ({link("https://openrouter.ai/collections/free-models", "бесплатные модели")})
              <input value={s.openrouter_model} onChange={(e) => set("openrouter_model", e.target.value)} />
            </label>
          </>
        )}
        {s.provider === "ollama" && (
          <>
            <label>
              Адрес Ollama
              <input value={s.ollama_url} onChange={(e) => set("ollama_url", e.target.value)} />
            </label>
            <label>
              Модель (сначала: <code>ollama pull {s.ollama_model}</code>)
              <input value={s.ollama_model} onChange={(e) => set("ollama_model", e.target.value)} />
            </label>
            <p className="muted">Полностью офлайн и бесплатно. Длинные материалы разбираются по частям, поэтому медленнее.</p>
          </>
        )}
        <label>
          Язык конспектов
          <input value={s.output_language} onChange={(e) => set("output_language", e.target.value)} />
        </label>
        <label>
          Глубина разбора
          <select value={s.depth} onChange={(e) => set("depth", e.target.value as Settings["depth"])}>
            <option value="brief">Кратко: только главное</option>
            <option value="normal">Обычно: объём выжимки растёт с длиной материала</option>
            <option value="deep">Подробно: в 1,6 раза больше фактов и карточек, длинное разбирается по частям</option>
          </select>
        </label>
      </section>

      <section className="card">
        <h3>Сеть и YouTube</h3>
        <label>
          Прокси для ИИ и YouTube (например, socks5://127.0.0.1:1080). Остальной трафик не затрагивается.
          <input value={s.proxy} onChange={(e) => set("proxy", e.target.value)} placeholder="не используется" />
        </label>
        <label>
          Путь к yt-dlp
          <input value={s.ytdlp_path} onChange={(e) => set("ytdlp_path", e.target.value)} />
        </label>
        <label>
          Языки субтитров по приоритету
          <input value={s.sub_langs} onChange={(e) => set("sub_langs", e.target.value)} />
        </label>
      </section>

      <section className="card">
        <h3>Браузер: отправка вкладок</h3>
        <p className="muted">
          Расширение лежит в папке <code>browser-extension</code> репозитория. Установка в Chrome, Edge или Яндекс Браузере: откройте
          страницу расширений, включите «Режим разработчика», нажмите «Загрузить распакованное» и выберите эту папку. Затем
          вставьте в расширение токен ниже.
        </p>
        <div className="row">
          <input readOnly value={s.bridge_token} />
          <button type="button" onClick={copyToken}>
            Копировать токен
          </button>
        </div>
        <label className="check">
          <input type="checkbox" checked={s.auto_process_tabs} onChange={(e) => set("auto_process_tabs", e.target.checked)} />
          Сразу разбирать присланные вкладки, минуя «Входящие» (тратит запросы к ИИ на каждую вкладку)
        </label>
      </section>

      <section className="card">
        <h3>Локальные видео курсов</h3>
        <div className="seg">
          <button type="button" className={s.transcriber === "gemini" ? "on" : ""} onClick={() => set("transcriber", "gemini")}>
            Расшифровка в Gemini
          </button>
          <button type="button" className={s.transcriber === "whisper" ? "on" : ""} onClick={() => set("transcriber", "whisper")}>
            Локальный Whisper (офлайн)
          </button>
        </div>
        <p className="muted">
          {s.transcriber === "gemini"
            ? "Звук сжимается до ~14 МБ в час и отправляется в Gemini. Быстро и не нагружает компьютер."
            : "Бесплатно и офлайн через whisper.cpp. Модель ggml-small (~500 МБ) — хороший баланс скорости и качества для русского."}
        </p>
        <label>
          Путь к ffmpeg (установка: <code>winget install --id Gyan.FFmpeg -e</code>)
          <input value={s.ffmpeg_path} onChange={(e) => set("ffmpeg_path", e.target.value)} />
        </label>
        {s.transcriber === "whisper" && (
          <>
            <label>
              Путь к whisper-cli ({link("https://github.com/ggml-org/whisper.cpp/releases", "скачать whisper.cpp")})
              <input value={s.whisper_cli_path} onChange={(e) => set("whisper_cli_path", e.target.value)} />
            </label>
            <label>
              Файл модели ({link("https://huggingface.co/ggerganov/whisper.cpp/tree/main", "скачать ggml-small.bin")})
              <input value={s.whisper_model_path} onChange={(e) => set("whisper_model_path", e.target.value)} placeholder="C:\\whisper\\ggml-small.bin" />
            </label>
          </>
        )}
      </section>

      <section className="card">
        <h3>Темы и «уже знаю»</h3>
        <label className="check">
          <input type="checkbox" checked={!s.manual_topics} onChange={(e) => set("manual_topics", !e.target.checked)} />
          ИИ сам раскладывает новые материалы по темам (иначе они попадают в открытую папку или в «Без темы»)
        </label>
        <label className="check">
          <input type="checkbox" checked={!s.topic_overview_manual} onChange={(e) => set("topic_overview_manual", !e.target.checked)} />
          Обновлять общий конспект темы после каждого нового материала
        </label>
        <label className="check">
          <input type="checkbox" checked={!s.embeddings_off} onChange={(e) => set("embeddings_off", !e.target.checked)} />
          Находить повторы по смыслу (эмбеддинги Gemini или Ollama) и прятать то, что вы уже знаете
        </label>
        {!s.embeddings_off && (
          <label>
            Строгость поиска повторов: {Math.round(s.dup_threshold * 100)}% похожести
            <input type="range" min={0.8} max={0.95} step={0.01} value={s.dup_threshold} onChange={(e) => set("dup_threshold", Number(e.target.value))} />
          </label>
        )}
        {s.provider === "ollama" && !s.embeddings_off && (
          <label>
            Модель эмбеддингов Ollama (сначала: <code>ollama pull {s.ollama_embed_model}</code>)
            <input value={s.ollama_embed_model} onChange={(e) => set("ollama_embed_model", e.target.value)} />
          </label>
        )}
        <label>
          Сколько материалов разбирать одновременно (после изменения перезапустите приложение)
          <input type="number" min={1} max={6} value={s.max_parallel} onChange={(e) => set("max_parallel", Number(e.target.value))} />
        </label>
      </section>

      <section className="card">
        <h3>Проверка</h3>
        <div className="row">
          <button type="button" onClick={check}>
            Проверить инструменты
          </button>
        </div>
        {tools && <pre className="tools">{tools}</pre>}
      </section>

      <section className="card">
        <h3>Obsidian</h3>
        <label>
          Папка хранилища (vault), полный путь
          <input value={s.obsidian_vault} onChange={(e) => set("obsidian_vault", e.target.value)} placeholder="C:\Users\…\Documents\MyVault" />
        </label>
        <label>
          Подпапка для конспектов
          <input value={s.obsidian_folder} onChange={(e) => set("obsidian_folder", e.target.value)} />
        </label>
        <p className="muted">Если хранилище указано, каждый новый конспект сохраняется туда автоматически.</p>
      </section>

      <section className="card">
        <h3>Повторения (FSRS)</h3>
        <label>
          Желаемая доля вспоминания: {Math.round(s.desired_retention * 100)}%
          <input
            type="range"
            min={0.8}
            max={0.95}
            step={0.01}
            value={s.desired_retention}
            onChange={(e) => set("desired_retention", Number(e.target.value))}
          />
        </label>
        <p className="muted">Выше означает чаще повторять, но лучше помнить. 90% — разумный баланс.</p>
        <label>
          Новых карточек в день
          <input
            type="number"
            min={1}
            max={200}
            value={s.new_cards_per_day}
            onChange={(e) => set("new_cards_per_day", Number(e.target.value))}
          />
        </label>
      </section>

      <div className="row sticky">
        <button className="primary" type="submit">
          Сохранить
        </button>
        <span className="muted">{msg}</span>
      </div>
    </form>
  );
}
