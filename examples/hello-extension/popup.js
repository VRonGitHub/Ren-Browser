async function show() {
  const { pages = 0 } = await chrome.storage.local.get("pages");
  document.getElementById("count").textContent = pages;
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  document.getElementById("tab").textContent = tab ? tab.title : "";
}
document.getElementById("reset").addEventListener("click", async () => {
  await chrome.storage.local.set({ pages: 0 });
  chrome.action.setBadgeText({ text: "" });
  show();
});
chrome.storage.onChanged.addListener(show);
show();
