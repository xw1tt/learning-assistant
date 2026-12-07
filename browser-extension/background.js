if (typeof importScripts === "function") importScripts("common.js");

function badge(text, color) {
  chrome.action.setBadgeBackgroundColor({ color });
  chrome.action.setBadgeText({ text });
  setTimeout(() => chrome.action.setBadgeText({ text: "" }), 2500);
}

async function sendOne(url, title) {
  try {
    const r = await sendTabs([{ url, title }]);
    badge(r.added ? "✓" : "=", r.added ? "#2f9e66" : "#888");
  } catch (e) {
    badge("!", "#d64545");
    console.warn(e);
  }
}

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.create({ id: "send-page", title: "Отправить страницу в Learning Assistant", contexts: ["page"] });
  chrome.contextMenus.create({ id: "send-link", title: "Отправить ссылку в Learning Assistant", contexts: ["link"] });
});

chrome.contextMenus.onClicked.addListener((info, tab) => {
  if (info.menuItemId === "send-link" && info.linkUrl) sendOne(info.linkUrl, info.selectionText || "");
  else if (tab?.url) sendOne(tab.url, tab.title);
});

chrome.commands.onCommand.addListener(async (cmd) => {
  if (cmd !== "send-current") return;
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  if (tab?.url) sendOne(tab.url, tab.title);
});
