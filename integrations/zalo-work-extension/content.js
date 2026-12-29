(() => {
  // Zero token exposure in page DOM: all EvoNet Office Bridge calls are proxied via MV3 background.js!
  if (document.getElementById("evonet-zalo-fab")) return;

  const fab = document.createElement("div");
  fab.id = "evonet-zalo-fab";
  fab.style.cssText =
    "position:fixed;right:18px;bottom:84px;z-index:2147483640;display:flex;flex-direction:column;gap:6px;align-items:flex-end;font-family:system-ui,sans-serif;";

  const panel = document.createElement("div");
  panel.style.cssText =
    "display:none;width:330px;background:#0b1220;color:#e2e8f0;border:1px solid #334155;border-radius:12px;padding:10px;box-shadow:0 12px 30px rgba(0,0,0,0.45);";

  const statusLine = document.createElement("div");
  statusLine.style.cssText = "font-size:11.5px;color:#94a3b8;margin-bottom:6px;";
  statusLine.textContent = "🛡️ EvoNet Copilot (Zalo Work + Lá chắn DLP Nghị định 13)";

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

  function replaceComposerText(composer, text) {
    if (!composer) return;
    composer.focus();
    document.execCommand("selectAll", false, null);
    document.execCommand("insertText", false, text);
  }

  function sendBridgeMessage(payload) {
    return new Promise((resolve, reject) => {
      chrome.runtime.sendMessage(payload, (resp) => {
        if (chrome.runtime.lastError) {
          reject(new Error(chrome.runtime.lastError.message));
        } else if (!resp || !resp.ok) {
          reject(new Error(resp?.error || "Không kết nối được EvoNet Desktop"));
        } else {
          resolve(resp.data);
        }
      });
    });
  }

  // Fast synchronous Decree 13 pre-screen regex to intercept Enter/Send before Zalo transmits raw PII
  const QUICK_PII_RE =
    /(\b0(?:[\s.-]?\d){2}[\s.-]?[0-3](?:[\s.-]?\d){8}\b|\b(?:\+?84[\s.-]?|0)(?:3|5|7|8|9)\d[\s.-]?\d{3}[\s.-]?\d{4}\b|\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b|\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{16,}\b|-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----|\b(?:sk-[A-Za-z0-9_-]{20,}|ghp_[A-Za-z0-9]{30,}|AKIA[0-9A-Z]{16})\b|(?:stk|số tài khoản|so tai khoan|mst|mã số thuế)[:\s#-]*\d{8,19})/i;

  let lastResult = "";
  let dlpBypassText = "";
  let dlpChecking = false;

  async function precheckAndInterceptSend(ev, composer) {
    const rawText = (composer?.innerText || "").trim();
    if (!rawText || rawText === dlpBypassText || dlpChecking) return;
    if (!QUICK_PII_RE.test(rawText)) return;

    // Synchronously hold the Enter/Send event while EvoNet Rust Edge DLP verifies Decree 13 policy
    ev.preventDefault();
    ev.stopPropagation();
    ev.stopImmediatePropagation();
    dlpChecking = true;
    panel.style.display = "block";
    statusLine.textContent = "🛡️ Đang quét DLP Nghị định 13 trước khi gửi Zalo...";
    try {
      const dlp = await sendBridgeMessage({ type: "EVONET_DLP_CHECK", text: rawText });
      if (dlp && dlp.has_violations) {
        lastResult = dlp.sanitized_text || rawText;
        outBox.style.display = "block";
        outBox.textContent = lastResult;
        applyBtn.style.display = "inline-block";
        applyBtn.textContent = "🛡️ Che PII & Dán lại";
        if (dlp.action === "block") {
          statusLine.textContent = `🚫 BỊ CHẶN DLP (${dlp.total_matches} mục mật) — Không được phép gửi nguyên văn!`;
        } else {
          dlpBypassText = "";
          statusLine.textContent = `⚠️ Phát hiện ${dlp.total_matches} PII NĐ13 (${(dlp.matches || []).map((m) => m.rule_name).join(", ")}). Bấm 'Che PII & Dán lại' trước khi gửi!`;
        }
      } else {
        dlpBypassText = rawText;
        statusLine.textContent = "✓ Không phát hiện vi phạm DLP — nhấn Enter lần nữa để gửi.";
      }
    } catch (e) {
      statusLine.textContent = `⚠️ Không kiểm tra được DLP (${e.message}) — kiểm tra kỹ PII trước khi gửi!`;
      dlpBypassText = rawText;
    } finally {
      dlpChecking = false;
    }
  }

  // Capture-phase Enter key interception on Zalo composer
  document.addEventListener(
    "keydown",
    (ev) => {
      if (ev.key !== "Enter" || ev.shiftKey || ev.ctrlKey || ev.metaKey || ev.isComposing) return;
      const composer = findZaloComposer();
      if (!composer) return;
      if (ev.target === composer || composer.contains(ev.target)) {
        void precheckAndInterceptSend(ev, composer);
      }
    },
    true
  );

  // Capture-phase Send button click interception
  document.addEventListener(
    "click",
    (ev) => {
      const target = ev.target instanceof Element ? ev.target.closest('[data-id="btn_Chat_Send"], .send-msg-btn, [title*="Gửi"], [title*="Send"]') : null;
      if (!target) return;
      const composer = findZaloComposer();
      if (composer) {
        void precheckAndInterceptSend(ev, composer);
      }
    },
    true
  );

  runBtn.onclick = async () => {
    const composer = findZaloComposer();
    const rawText = (composer?.innerText || window.getSelection()?.toString() || "").trim();
    if (!rawText) {
      statusLine.textContent = "⚠️ Hãy gõ tin nhắn vào ô chat Zalo Work hoặc bôi đen đoạn cần xử lý.";
      return;
    }
    runBtn.disabled = true;
    statusLine.textContent = "Đang xử lý qua EvoNet Desktop cục bộ...";
    try {
      const data = await sendBridgeMessage({
        type: "EVONET_TRANSFORM",
        action: actionSel.value,
        text: rawText,
      });
      lastResult = data.result_text || "";
      outBox.style.display = "block";
      outBox.textContent = lastResult;
      applyBtn.style.display = "inline-block";
      applyBtn.textContent = "📥 Dán lại";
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
      dlpBypassText = lastResult.trim();
      replaceComposerText(composer, lastResult);
      statusLine.textContent = "✓ Đã dán nội dung sạch PII vào ô nhập — bạn có thể nhấn Enter để gửi.";
    } else {
      navigator.clipboard.writeText(lastResult);
    }
  };
})();
