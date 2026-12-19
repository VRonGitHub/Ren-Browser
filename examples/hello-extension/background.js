// Counts the pages the content script reported, shows the count on the toolbar badge.
chrome.runtime.onInstalled.addListener((details) => {
  console.log("Hello Ren installed:", details.reason);
  chrome.contextMenus.create({ id: "hello-selection", title: "Say hello to “%s”", contexts: ["selection"] });
  chrome.contextMenus.create({ id: "hello-page", title: "Hello Ren: count this page", contexts: ["page"] });
  chrome.action.setBadgeBackgroundColor({ color: "#7c5cff" });
});

async function bump(tab) {
  const { pages = 0 } = await chrome.storage.local.get("pages");
  const next = pages + 1;
  await chrome.storage.local.set({ pages: next, last: tab ? tab.url : null });
  chrome.action.setBadgeText({ text: String(next) });
  return next;
}

chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
  if (message && message.type === "hello") {
    bump(sender.tab).then((count) => sendResponse({ count, from: "background", tabId: sender.tab && sender.tab.id }));
    return true; // respond asynchronously
  }
});

chrome.contextMenus.onClicked.addListener((info, tab) => {
  if (info.menuItemId === "hello-page") bump(tab);
});
