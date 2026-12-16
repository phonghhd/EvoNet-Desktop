(() => {
  const BASE = "http://127.0.0.1:17425";
  const STORAGE_KEY = "evonet_office_token";
  if (document.getElementById("evonet-zalo-fab")) return;

  const fab = document.createElement("div");
  fab.id = "evonet-zalo-fab";
  fab.style.cssText =
    "position:fixed;right:18px;bottom:84px;z-index:2147483640;display:flex;flex-direction:column;gap:6px;align-items:flex-end;font-family:system-ui,sans-serif;";

  const panel = document.createElement("div");
  panel.style.cssText =
    "display:none;width:320px;background:#0b1220;color:#e2e8f0;border:1px solid #334155;border-radius:12px;padding:10px;box-shadow:0 12px 30px rgba(0,0,0,0.45);";

  const statusLine = document.createElement("div");
  statusLine.style.cssText = "font-size:11.5px;color:#94a3b8;margin-bottom:6px;";
  statusLine.textContent = "🛡️ EvoNet Copilot (Zalo Work + DLP Nghị định 13)";

  const actionSel = document.createElement("select");
  actionSel.style.cssText =
    "width:100%;padding:6px 8px;border-radius:7px;background:#070d18;color:#e2e8f0;border:1px solid #334155;font-size:12px;margin-bottom:6px;";
  for (const [val, label] of [
    ["zalo_work_tra_loi", "💬 Trau chuốt trả lời Zalo Work chuyên nghiệp"],
    ["kiem_tra_nd13", "🛡️ Kiểm tra & Che PII Nghị định 13 trước khi gửi"],
    ["dich_chuyen_nganh", "🌐 Dịch Anh ↔ Việt nhanh"],
    ["tom_tat_bien_ban", "📝 Tóm tắt thành gạch đầu dòng"],
  ]) {
    const opt = document.createElement("option");
    opt.value = val;
    opt.textContent = label;
    actionSel.appendChild(opt);
  }

  const outBox = document.createElement("div");
  outBox.style.cssText =
    "display:none;white-space:pre-wrap;font-size:12px;background:#070d18;border:1px solid #334155;border-radius:7px;padding:8px;max-height:170px;overflow:auto;margin-top:6px;";

  const btnRow = document.createElement("div");
  btnRow.style.cssText = "display:flex;gap:6px;margin-top:6px;";

  const runBtn = document.createElement("button");
  runBtn.textContent = "✨ Xử lý ô nhập Zalo";
  runBtn.style.cssText =
    "flex:1;background:#7c3aed;color:#fff;border:none;border-radius:7px;padding:7px;font-weight:600;font-size:12px;cursor:pointer;";

  const applyBtn = document.createElement("button");
  applyBtn.textContent = "📥 Dán lại";
  applyBtn.style.cssText =
    "display:none;background:#10b981;color:#052e16;border:none;border-radius:7px;padding:7px 10px;font-weight:600;font-size:12px;cursor:pointer;";

  btnRow.append(runBtn, applyBtn);
  panel.append(statusLine, actionSel, btnRow, outBox);

  const toggleBtn = document.createElement("button");
  toggleBtn.textContent = "🛡️ EvoNet";
  toggleBtn.style.cssText =
    "background:linear-gradient(135deg,#7c3aed,#2563eb);color:#fff;border:none;border-radius:99px;padding:8px 14px;font-weight:700;font-size:12.5px;cursor:pointer;box-shadow:0 6px 18px rgba(124,58,237,0.45);";
  toggleBtn.onclick = () => {
    panel.style.display = panel.style.display === "none" ? "block" : "none";
  };

  fab.append(panel, toggleBtn);
  document.body.appendChild(fab);

  function findZaloComposer() {
    return (
      document.querySelector("#richInput") ||
      document.querySelector('[contenteditable="true"][data-translate-placeholder]') ||
      document.querySelector('[contenteditable="true"]')
    );
  }

  function getStoredToken() {
    return new Promise((resolve) => {
      if (typeof chrome !== "undefined" && chrome.storage?.local) {
        chrome.storage.local.get([STORAGE_KEY], (r) => resolve((r[STORAGE_KEY] || "").trim()));
      } else {
        resolve("");
      }
    });
  }

  let lastResult = "";
  runBtn.onclick = async () => {
    const composer = findZaloComposer();
    const rawText = (composer?.innerText || window.getSelection()?.toString() || "").trim();
    if (!rawText) {
      statusLine.textContent = "⚠️ Hãy gõ tin nhắn vào ô chat Zalo Work hoặc bôi đen đoạn cần xử lý.";
      return;
    }
    const token = await getStoredToken();
    if (!token) {
      statusLine.textContent = "⚠️ Bấm biểu tượng tiện ích EvoNet trên thanh Chrome để dán Office Bridge Token.";
      return;
    }
    runBtn.disabled = true;
    statusLine.textContent = "Đang xử lý qua EvoNet Desktop cục bộ...";
    try {
      const resp = await fetch(`${BASE}/v1/office/transform`, {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "X-EvoNet-Office-Token": token,
        },
        body: JSON.stringify({
          app: "zalo_work",
          action: actionSel.value,
          text: rawText,
          preserve_formatting: true,
          mask_pii: true,
        }),
      });
      const data = await resp.json().catch(() => ({}));
      if (!resp.ok) throw new Error(data.error || `HTTP ${resp.status}`);
      lastResult = data.result_text || "";
      outBox.style.display = "block";
      outBox.textContent = lastResult;
      applyBtn.style.display = "inline-block";
      statusLine.textContent = data.dlp_masked
        ? `🛡️ Đã che ${data.dlp_matches} dữ liệu cá nhân NĐ13 (${data.mode})`
        : `✓ Hoàn tất (${data.mode === "enterprise" ? "🏢 Doanh nghiệp" : "💻 Offline"})`;
    } catch (e) {
      statusLine.textContent = `❌ ${e.message}`;
    } finally {
      runBtn.disabled = false;
    }
  };

  applyBtn.onclick = () => {
    if (!lastResult) return;
    const composer = findZaloComposer();
    if (composer) {
      composer.focus();
      document.execCommand("selectAll", false, null);
      document.execCommand("insertText", false, lastResult);
    } else {
      navigator.clipboard.writeText(lastResult);
    }
  };
})();
