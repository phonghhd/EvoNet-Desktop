import { useEffect, useState } from "preact/hooks";
import { DpoFeedbackBar } from "../../components/DpoFeedbackBar";
import { MarkdownView } from "../../components/MarkdownView";
import { bridge, isTauriRuntime } from "../../lib/bridge";
import type { AppStateSummary, DlpScanResult, QuickActionPreset } from "../../lib/types";

export function QuickBarApp() {
  const [state, setState] = useState<AppStateSummary | null>(null);
  const [activeRuntime, setActiveRuntime] = useState<string>("ollama");
  const [activeModel, setActiveModel] = useState<string>("qwen2.5:3b");
  const [activeApp, setActiveApp] = useState("Word / Email / Zalo");
  const [selectedText, setSelectedText] = useState("");
  const [customInstruction, setCustomInstruction] = useState("");
  const [presets, setPresets] = useState<QuickActionPreset[]>([]);
  const [dlpScan, setDlpScan] = useState<DlpScanResult | null>(null);
  const [result, setResult] = useState("");
  const [lastPrompt, setLastPrompt] = useState("");
  const [busy, setBusy] = useState(false);

  async function syncRuntimeAndState(overrideState?: AppStateSummary) {
    try {
      const st = overrideState ?? (await bridge.getAppState());
      setState(st);
      if (st.mode === "enterprise") {
        setActiveRuntime("studio");
        const boot = await bridge.enterpriseBootstrap().catch(() => null);
        const entModel =
          boot?.models?.find((m) => m.default)?.id ||
          boot?.models?.[0]?.id ||
          "micro-core-edge";
        setActiveModel(entModel);
        return;
      }
      const hw = await bridge.getHardwareAndEngines().catch(() => null);
      if (hw) {
        if (hw.engines.llama_server_running) {
          setActiveRuntime("llama_cpp");
          setActiveModel(hw.sidecar?.active_model_name || "local-gguf");
        } else if (hw.engines.ollama_running && hw.engines.ollama_models.length > 0) {
          setActiveRuntime("ollama");
          setActiveModel(hw.engines.ollama_models[0]);
        } else if (hw.engines.mlx_server_running) {
          setActiveRuntime("apple_mlx");
          setActiveModel("mlx-local");
        } else {
          setActiveRuntime(hw.hardware.recommended_runtime || "ollama");
          setActiveModel(hw.models[0]?.id || "qwen2.5:3b");
        }
      }
    } catch {
      // ignore offline probe error
    }
  }

  useEffect(() => {
    void syncRuntimeAndState();
    bridge.getQuickPresets("").then(setPresets).catch(() => {});

    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        void bridge.hideQuickbar();
      }
    };
    window.addEventListener("keydown", onKey);

    if (!isTauriRuntime()) {
      return () => window.removeEventListener("keydown", onKey);
    }

    const unlisteners: Array<() => void> = [];
    (async () => {
      const { listen } = await import("@tauri-apps/api/event");
      unlisteners.push(
        await listen<{ selected_text: string; active_app: string }>("quickbar:opened", (ev) => {
          const txt = ev.payload?.selected_text || "";
          const appName = ev.payload?.active_app || "Desktop";
          setSelectedText(txt);
          setActiveApp(appName);
          setResult("");
          void syncRuntimeAndState();
          bridge.getQuickPresets(appName).then(setPresets).catch(() => {});
          if (txt) {
            bridge.scanDlpPreview(txt, false).then(setDlpScan).catch(() => {});
          } else {
            setDlpScan(null);
          }
        })
      );
      unlisteners.push(
        await listen<AppStateSummary>("state:changed", (ev) => {
          void syncRuntimeAndState(ev.payload);
        })
      );
    })();

    return () => {
      window.removeEventListener("keydown", onKey);
      unlisteners.forEach((fn) => fn());
    };
  }, []);

  async function runAction(instruction: string) {
    const source = selectedText.trim();
    const combinedPrompt = source ? `${instruction}\n\n"""\n${source}\n"""` : instruction;
    if (!combinedPrompt.trim() || busy) return;

    setBusy(true);
    setResult("");
    setLastPrompt(combinedPrompt);
    try {
      const sess = await bridge.createSession("Quick Copilot", activeModel);
      await bridge.streamChat(
        {
          sessionId: sess.id,
          message: combinedPrompt,
          runtime: activeRuntime,
          model: activeModel,
          enableRag: false,
          useMcpTools: false,
        },
        (ev) => {
          if (ev.type === "token") {
            setResult((prev) => prev + ev.delta);
          } else if (ev.type === "error") {
            setResult(`⚠️ ${ev.message}`);
          }
        }
      );
    } catch (e) {
      setResult(`⚠️ Lỗi: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div class="qb-shell">
      <div class="qb-card">
        <div class="qb-header">
          <div class="brand-badge" style="width:26px;height:26px;font-size:11px;border-radius:7px;">EN</div>
          <strong style="font-size:13px;">EvoNet Quick Copilot</strong>
          <span class={`chip ${state?.mode === "enterprise" ? "chip-ok" : "chip-violet"}`} style="font-size:11px;padding:2px 8px;">
            {state?.mode === "enterprise" ? "🏢 Doanh nghiệp (DLP Bật)" : "💻 Offline"}
          </span>
          <span style="font-size:11px;color:var(--text-muted);margin-left:auto;">Ngữ cảnh: {activeApp}</span>
          <button class="icon-btn-xs" onClick={() => void bridge.hideQuickbar()}>Esc ✕</button>
        </div>

        <div class="qb-presets">
          {presets.map((p) => (
            <button
              key={p.id}
              class="btn btn-sm"
              style="white-space:nowrap;"
              disabled={busy}
              onClick={() => void runAction(p.system_instruction)}
            >
              {p.icon} {p.label}
            </button>
          ))}
        </div>

        <div class="qb-body">
          {dlpScan?.has_violations && state?.mode === "enterprise" && (
            <div class={`chip ${dlpScan.action === "block" ? "chip-danger" : "chip-warn"}`} style="border-radius:8px;padding:5px 9px;">
              🛡️ Nghị định 13: Phát hiện {dlpScan.total_matches} PII ({dlpScan.matches.map((m) => m.rule_name).join(", ")}) — tự động bảo vệ trước khi gửi.
            </div>
          )}

          <div style="display:flex;gap:6px;">
            <input
              class="input"
              style="flex:1;padding:7px 10px;"
              placeholder="Gõ yêu cầu nhanh (vd: Viết email từ chối khéo, dịch sang tiếng Nhật...) rồi Enter"
              value={customInstruction}
              onInput={(e) => setCustomInstruction((e.target as HTMLInputElement).value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && customInstruction.trim()) {
                  void runAction(customInstruction.trim());
                }
              }}
            />
            <button
              class="btn btn-primary btn-sm"
              disabled={busy || !customInstruction.trim()}
              onClick={() => void runAction(customInstruction.trim())}
            >
              Chạy ➤
            </button>
          </div>

          <textarea
            class="textarea"
            rows={2}
            placeholder="Văn bản bôi đen từ Word / Email / Zalo sẽ tự động xuất hiện tại đây..."
            value={selectedText}
            onInput={(e) => {
              const v = (e.target as HTMLTextAreaElement).value;
              setSelectedText(v);
              bridge.scanDlpPreview(v, false).then(setDlpScan).catch(() => {});
            }}
          />

          {(result || busy) && (
            <div class="card" style="padding:10px;font-size:13px;">
              {result ? <MarkdownView content={result} /> : "Đang xử lý... ▍"}
              {result && !busy && (
                <DpoFeedbackBar
                  messageId={null}
                  prompt={lastPrompt}
                  response={result}
                  model={activeModel}
                  mode={state?.mode || "personal"}
                  tenantId={state?.active_tenant_id || null}
                  source="desktop_quickbar"
                />
              )}
            </div>
          )}
        </div>

        <div class="qb-footer">
          <span style="font-size:11px;color:var(--text-muted);">
            ✓ Chèn UTF-8 NFC an toàn với Unikey / EVKey &amp; tự khôi phục Clipboard
          </span>
          <div style="display:flex;gap:6px;">
            <button
              class="btn btn-sm"
              disabled={!result}
              onClick={() => void bridge.applyQuickResult(result, "copy_only")}
            >
              📋 Sao chép
            </button>
            <button
              class="btn btn-sm"
              disabled={!result}
              onClick={() => void bridge.applyQuickResult(result, "insert_below")}
            >
              ⤵ Chèn bên dưới
            </button>
            <button
              class="btn btn-sm btn-primary"
              disabled={!result}
              onClick={() => void bridge.applyQuickResult(result, "replace")}
            >
              ✨ Thay thế vào App
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
