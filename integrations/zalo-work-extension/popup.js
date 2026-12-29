const KEY = "evonet_office_token";
const tokEl = document.getElementById("tok");
const msgEl = document.getElementById("msg");

chrome.storage.local.get([KEY], (r) => {
  tokEl.value = r[KEY] || "";
});

document.getElementById("save").onclick = async () => {
  const token = tokEl.value.trim();
  msgEl.textContent = "Đang kiểm tra kết nối qua MV3 background worker...";
  chrome.runtime.sendMessage({ type: "EVONET_VERIFY_TOKEN", token }, (resp) => {
    if (chrome.runtime.lastError) {
      msgEl.textContent = `⚠️ Lỗi tiện ích: ${chrome.runtime.lastError.message}`;
    } else if (resp && resp.ok) {
      msgEl.textContent = "✓ Kết nối thành công EvoNet Desktop (127.0.0.1:17425) — Token được cô lập trong Service Worker!";
    } else {
      msgEl.textContent = `⚠️ ${resp?.error || "Không thấy EvoNet Desktop hoặc Token chưa khớp."}`;
    }
  });
};
