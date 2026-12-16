(() => {
  const BASE = "http://127.0.0.1:17425";
  const TOK_KEY = "evonet_office_bridge_token";
  let detectedHost = "word";
  let lastResultText = "";
  let lastResultParagraphs = [];

  const $ = (id) => document.getElementById(id);
  const getTok = () => ($("bridge-token").value || localStorage.getItem(TOK_KEY) || "").trim();

  async function api(path, body) {
    const res = await fetch(`${BASE}${path}`, {
      method: body ? "POST" : "GET",
      headers: {
        "Content-Type": "application/json",
        "X-EvoNet-Office-Token": getTok(),
      },
      body: body ? JSON.stringify(body) : undefined,
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
    return data;
  }

  async function checkHealth() {
    try {
      const h = await fetch(`${BASE}/v1/office/health`).then((r) => r.json());
      $("health-line").textContent = `✓ Đã nối EvoNet Desktop v${h.version} (${h.mode === "enterprise" ? "🏢 Doanh nghiệp PQC" : "💻 Cá nhân Offline"} • DLP NĐ13: ${h.dlp_enabled ? "Bật" : "Tắt"})`;
    } catch {
      $("health-line").textContent = "⚠️ Chưa phát hiện EvoNet Desktop đang chạy trên 127.0.0.1:17425.";
    }
  }

  async function readHostSelection() {
    if (typeof Office !== "undefined" && Office.context) {
      if (Office.context.host === Office.HostType.Word && typeof Word !== "undefined") {
        return Word.run(async (ctx) => {
          const sel = ctx.document.getSelection();
          const paras = sel.paragraphs;
          paras.load("text");
          await ctx.sync();
          const lines = paras.items.map((p) => p.text).filter((t) => t.trim().length > 0);
          return lines.join("\n");
        });
      }
      if (Office.context.host === Office.HostType.Outlook && Office.context.mailbox?.item?.body) {
        return new Promise((resolve, reject) => {
          Office.context.mailbox.item.body.getAsync(Office.CoercionType.Text, (r) => {
            if (r.status === Office.AsyncResultStatus.Succeeded) resolve(r.value || "");
            else reject(new Error(r.error?.message || "Không đọc được nội dung Outlook"));
          });
        });
      }
    }
    return $("src-text").value;
  }

  async function applyPreservingFormat() {
    if (!lastResultText) return;
    if (typeof Office !== "undefined" && Office.context) {
      if (Office.context.host === Office.HostType.Word && typeof Word !== "undefined") {
        await Word.run(async (ctx) => {
          const sel = ctx.document.getSelection();
          const paras = sel.paragraphs;
          paras.load("text");
          await ctx.sync();
          // Preserve paragraph-level Vietnamese administrative styles (Heading, Alignment, Font, Spacing)
          if (paras.items.length > 0 && lastResultParagraphs.length === paras.items.length) {
            for (let i = 0; i < paras.items.length; i++) {
              paras.items[i].insertText(lastResultParagraphs[i], Word.InsertLocation.replace);
            }
          } else {
            sel.insertText(lastResultText, Word.InsertLocation.replace);
          }
          await ctx.sync();
        });
        return;
      }
      if (Office.context.host === Office.HostType.Outlook && Office.context.mailbox?.item?.body) {
        await new Promise((resolve, reject) => {
          Office.context.mailbox.item.body.setSelectedDataAsync(
            lastResultText,
            { coercionType: Office.CoercionType.Text },
            (r) => (r.status === Office.AsyncResultStatus.Succeeded ? resolve() : reject(new Error(r.error?.message)))
          );
        });
        return;
      }
    }
    await navigator.clipboard.writeText(lastResultText);
  }

  function renderAlerts(alerts) {
    const box = $("alerts-box");
    box.innerHTML = "";
    for (const a of alerts || []) {
      const div = document.createElement("div");
      div.className = "alert";
      div.textContent = `[${String(a.severity || "medium").toUpperCase()}] ${a.title}: ${a.recommendation || ""}`;
      box.appendChild(div);
    }
  }

  function boot() {
    $("bridge-token").value = localStorage.getItem(TOK_KEY) || "";
    checkHealth();

    if (typeof Office !== "undefined" && Office.onReady) {
      Office.onReady((info) => {
        if (info.host === Office.HostType.Outlook) {
          detectedHost = "outlook";
          $("host-badge").textContent = "Outlook Add-in";
          $("preset-select").value = "email_chuyen_nghiep";
        } else if (info.host === Office.HostType.Word) {
          detectedHost = "word";
          $("host-badge").textContent = "MS Word Add-in";
        }
      });
    }

    $("btn-save-tok").onclick = () => {
      localStorage.setItem(TOK_KEY, $("bridge-token").value.trim());
      checkHealth();
    };
    $("btn-read").onclick = async () => {
      try {
        $("src-text").value = await readHostSelection();
      } catch (e) {
        alert(e.message);
      }
    };
    $("btn-run").onclick = async () => {
      const text = $("src-text").value.trim();
      if (!text) return;
      $("btn-run").disabled = true;
      try {
        const res = await api("/v1/office/transform", {
          app: detectedHost,
          action: $("preset-select").value,
          text,
          paragraphs: text.split(/\n+/).filter((s) => s.trim().length > 0),
          preserve_formatting: true,
          mask_pii: true,
        });
        lastResultText = res.result_text || "";
        lastResultParagraphs = res.result_paragraphs || [];
        $("result-card").style.display = "block";
        $("result-out").textContent = lastResultText;
        $("meta-chip").textContent = `${res.mode === "enterprise" ? "🏢 PQC" : "💻 Offline"}${res.dlp_masked ? ` • 🛡️ Che ${res.dlp_matches} PII` : ""}`;
        renderAlerts(res.legal_alerts);
      } catch (e) {
        alert(`Lỗi EvoNet Office Bridge: ${e.message}`);
      } finally {
        $("btn-run").disabled = false;
      }
    };
    $("btn-legal").onclick = async () => {
      const text = $("src-text").value.trim();
      if (!text) return;
      try {
        const res = await api("/v1/office/legal-check", { text, contract_type: "tu_dong" });
        $("result-card").style.display = "block";
        $("result-out").textContent = `${res.contract_type} — Điểm rủi ro: ${res.risk_score}/100\n${res.summary}`;
        lastResultText = res.summary || "";
        renderAlerts(res.alerts);
      } catch (e) {
        alert(`Lỗi soi hợp đồng: ${e.message}`);
      }
    };
    $("btn-apply").onclick = async () => {
      try {
        await applyPreservingFormat();
      } catch (e) {
        alert(e.message);
      }
    };
    $("btn-copy").onclick = () => navigator.clipboard.writeText(lastResultText);
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", boot);
  else boot();
})();
