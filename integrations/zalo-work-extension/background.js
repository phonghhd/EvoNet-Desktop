// MV3 Service Worker: strictly isolates `X-EvoNet-Office-Token` from the https://chat.zalo.me page DOM.
const BASE = "http://127.0.0.1:17425";
const STORAGE_KEY = "evonet_office_token";

async function getToken() {
  const res = await chrome.storage.local.get([STORAGE_KEY]);
  return String(res[STORAGE_KEY] || "").trim();
}

async function callOfficeBridge(path, payload, explicitToken) {
  const token = explicitToken !== undefined ? String(explicitToken).trim() : await getToken();
  if (!token) {
    throw new Error("Chưa cấu hình Office Bridge Token. Bấm biểu tượng tiện ích EvoNet để dán Token.");
  }
  const resp = await fetch(`${BASE}${path}`, {
    method: payload ? "POST" : "GET",
    headers: {
      "Content-Type": "application/json",
      "X-EvoNet-Office-Token": token,
    },
    body: payload ? JSON.stringify(payload) : undefined,
  });
  const data = await resp.json().catch(() => ({}));
  if (!resp.ok) {
    throw new Error(data.error || `HTTP ${resp.status}`);
  }
  return data;
}

chrome.runtime.onMessage.addListener((msg, sender, sendResponse) => {
  // Reject messages from outside this extension
  if (!sender || sender.id !== chrome.runtime.id || !msg || typeof msg.type !== "string") {
    return false;
  }

  (async () => {
    try {
      if (msg.type === "EVONET_VERIFY_TOKEN") {
        const token = String(msg.token || "").trim();
        await chrome.storage.local.set({ [STORAGE_KEY]: token });
        await callOfficeBridge("/v1/office/presets", null, token);
        sendResponse({ ok: true });
      } else if (msg.type === "EVONET_HAS_TOKEN") {
        const token = await getToken();
        sendResponse({ ok: true, configured: token.length > 0 });
      } else if (msg.type === "EVONET_DLP_CHECK") {
        const data = await callOfficeBridge("/v1/office/dlp-check", {
          text: String(msg.text || ""),
        });
        sendResponse({ ok: true, data });
      } else if (msg.type === "EVONET_TRANSFORM") {
        const data = await callOfficeBridge("/v1/office/transform", {
          app: "zalo_work",
          action: String(msg.action || "zalo_work_tra_loi"),
          text: String(msg.text || ""),
          preserve_formatting: true,
          mask_pii: true,
        });
        sendResponse({ ok: true, data });
      } else {
        sendResponse({ ok: false, error: "Unsupported message type" });
      }
    } catch (e) {
      sendResponse({ ok: false, error: e instanceof Error ? e.message : String(e) });
    }
  })();

  return true; // keep async message channel open
});
