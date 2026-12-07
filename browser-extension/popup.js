const $ = (id) => document.getElementById(id);
let tabs = [];

function status(text, cls = "muted") {
  $("status").className = cls;
  $("status").textContent = text;
}

async function render() {
  const all = $("all").checked;
  tabs = (await chrome.tabs.query(all ? {} : { currentWindow: true })).filter((t) => t.url);
  const list = $("list");
  list.textContent = "";
  for (const t of tabs) {
    const ok = isLearnable(t.url);
    const label = document.createElement("label");
    label.className = "tab" + (ok ? "" : " off");
    const cb = document.createElement("input");
    cb.type = "checkbox";
    cb.checked = ok;
    cb.dataset.id = String(t.id);
    const span = document.createElement("span");
    span.textContent = (t.url.includes("youtube.com") ? "▶ " : "") + (t.title || t.url);
    span.title = t.url;
    label.append(cb, span);
    list.append(label);
  }
  updateButton();
}

function selected() {
  const ids = [...document.querySelectorAll("#list input:checked")].map((c) => Number(c.dataset.id));
  return tabs.filter((t) => ids.includes(t.id));
}

function updateButton() {
  const n = selected().length;
  $("send").textContent = n ? `Отправить ${n}` : "Ничего не выбрано";
  $("send").disabled = n === 0;
}

async function init() {
  const token = await getToken();
  $("setup").classList.toggle("hidden", !!token);
  $("main").classList.toggle("hidden", !token);
  $("token").value = token;
  if (token) await render();
  try {
    await fetch(`${API}/ping`);
  } catch {
    status("Приложение не запущено: откройте Learning Assistant.", "err");
  }
}

$("save").onclick = async () => {
  await chrome.storage.local.set({ token: $("token").value.trim() });
  status("Токен сохранён", "ok");
  init();
};
$("settings").onclick = () => {
  $("setup").classList.toggle("hidden");
};
$("all").onchange = render;
$("list").onchange = updateButton;
$("toggle").onclick = (e) => {
  e.preventDefault();
  const boxes = [...document.querySelectorAll("#list input")];
  const anyOff = boxes.some((b) => !b.checked);
  boxes.forEach((b) => (b.checked = anyOff));
  updateButton();
};
$("send").onclick = async () => {
  const chosen = selected();
  status("Отправляю…");
  try {
    const r = await sendTabs(chosen);
    status(`Добавлено: ${r.added}. Пропущено (уже были или служебные): ${r.skipped}.`, "ok");
  } catch (e) {
    status(e.message, "err");
  }
};

init();
