const KEY = "evonet_office_token";
const tokEl = document.getElementById("tok");
const msgEl = document.getElementById("msg");

chrome.storage.local.get([KEY], (r) => {
  tokEl.value = r[KEY] || "";
});

document.getElementById("save").onclick = async () => {
  const token = tokEl.value.trim();
  await chrome.storage.local.set({ [KEY]: token });
  try {
    const res = await fetch("http://127.0.0.1:17425/v1/office/presets", {
      headers: { "X-EvoNet-Office-Token": token },
    });
    msgEl.textContent = res.ok
      ? "✓ Kết nối thành công EvoNet Desktop (127.0.0.1:17425)!"
      : `⚠️ Token chưa khớp (HTTP ${res.status})`;
  } catch {
    msgEl.textContent = "⚠️ Không thấy EvoNet Desktop đang chạy trên 127.0.0.1:17425.";
  }
};
