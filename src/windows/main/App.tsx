import { useEffect, useRef, useState } from "preact/hooks";
import { DpoFeedbackBar } from "../../components/DpoFeedbackBar";
import { EnterpriseConnectModal } from "../../components/EnterpriseConnectModal";
import { MarkdownView } from "../../components/MarkdownView";
import { bridge, isTauriRuntime } from "../../lib/bridge";
import type {
  AppMode,
  AppStateSummary,
  BootstrapPayload,
  ChatMessage,
  ChatSession,
  Citation,
  DlpScanResult,
  DownloadProgressEvent,
  ExtractResponse,
  HardwareBundleResponse,
  LegalReviewResult,
  LocalDocument,
  OcrResult,
  OfficeBridgeStatus,
  PromptItem,
  RagSearchHit,
  ShortcutCheckResult,
  StudioArtifactsPayload,
  UpdateCheckResult,
} from "../../lib/types";

type ActiveTab = "chat" | "rag" | "solutions" | "prompts" | "models" | "settings";

interface LiveToolEvent {
  kind: "tool_call" | "tool_result" | "hitl_pending";
  toolName: string;
  approvalId?: string;
  status?: string;
  reason?: string;
  payload: unknown;
}

export function App() {
  const [tab, setTab] = useState<ActiveTab>("chat");
  const [state, setState] = useState<AppStateSummary | null>(null);
  const [bootstrap, setBootstrap] = useState<BootstrapPayload | null>(null);
  const [hwBundle, setHwBundle] = useState<HardwareBundleResponse | null>(null);
  const [sessions, setSessions] = useState<ChatSession[]>([]);
  const [activeSessionId, setActiveSessionId] = useState<string | null>(null);
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [docs, setDocs] = useState<LocalDocument[]>([]);
  const [prompts, setPrompts] = useState<PromptItem[]>([]);

  // Composer & streaming state
  const [input, setInput] = useState("");
  const [runtime, setRuntime] = useState<"ollama" | "llama_cpp" | "apple_mlx">("ollama");
  const [model, setModel] = useState("qwen2.5:7b");
  const [enableRag, setEnableRag] = useState(true);
  const [useMcpTools, setUseMcpTools] = useState(false);
  const [streaming, setStreaming] = useState(false);
  const [streamDraft, setStreamDraft] = useState("");
  const [streamCitations, setStreamCitations] = useState<Citation[]>([]);
  const [liveTools, setLiveTools] = useState<LiveToolEvent[]>([]);
  const [dlpBanner, setDlpBanner] = useState<DlpScanResult | null>(null);
  const [activeCitation, setActiveCitation] = useState<Citation | null>(null);
  const [toast, setToast] = useState<string | null>(null);

  // Modals & panel states
  const [showConnectModal, setShowConnectModal] = useState(false);
  const [connectPrefillUrl, setConnectPrefillUrl] = useState<string | undefined>(undefined);
  const [manualFilePath, setManualFilePath] = useState("");
  const [ragQuery, setRagQuery] = useState("");
  const [ragHits, setRagHits] = useState<RagSearchHit[]>([]);
  const [newPromptTitle, setNewPromptTitle] = useState("");
  const [newPromptDept, setNewPromptDept] = useState("Cá nhân");
  const [newPromptContent, setNewPromptContent] = useState("");
  const [shortcutInput, setShortcutInput] = useState("Alt+Space");
  const [shortcutCheck, setShortcutCheck] = useState<ShortcutCheckResult | null>(null);
  const [dlpSandboxText, setDlpSandboxText] = useState("");
  const [dlpSandboxRes, setDlpSandboxRes] = useState<DlpScanResult | null>(null);
  const [studioArtifacts, setStudioArtifacts] = useState<StudioArtifactsPayload | null>(null);
  const [artifactBusyId, setArtifactBusyId] = useState<string | null>(null);
  const [theme, setTheme] = useState<"dark" | "light">(() => {
    try {
      return localStorage.getItem("evonet_desktop_theme") === "light" ? "light" : "dark";
    } catch {
      return "dark";
    }
  });
  const [draggingFile, setDraggingFile] = useState(false);

  // P2: Vietnamese Solutions (Legal Contract Review & VAT Invoice Extractor)
  const [legalText, setLegalText] = useState("");
  const [legalFilePath, setLegalFilePath] = useState("");
  const [legalType, setLegalType] = useState("tu_dong");
  const [legalBusy, setLegalBusy] = useState(false);
  const [legalResult, setLegalResult] = useState<LegalReviewResult | null>(null);

  const [extractText, setExtractText] = useState("");
  const [extractFilePath, setExtractFilePath] = useState("");
  const [extractPreset, setExtractPreset] = useState("hoa_don");
  const [extractBusy, setExtractBusy] = useState(false);
  const [extractResult, setExtractResult] = useState<ExtractResponse | null>(null);

  // Wave 2: Model Hub Live Downloads, Vietnamese OCR & Signed Auto-Updater
  const [activeDownloads, setActiveDownloads] = useState<Record<string, DownloadProgressEvent>>({});
  const [ocrBusy, setOcrBusy] = useState(false);
  const [ocrLastResult, setOcrLastResult] = useState<OcrResult | null>(null);
  const [visionFilePath, setVisionFilePath] = useState("");
  const [visionMethod, setVisionMethod] = useState<"pixelate" | "gaussian" | "box">("pixelate");
  const [visionBusy, setVisionBusy] = useState(false);
  const [visionSummary, setVisionSummary] = useState("");
  const [visionRedactedB64, setVisionRedactedB64] = useState("");
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);
  const [updateBusy, setUpdateBusy] = useState(false);
  const [updateInstalling, setUpdateInstalling] = useState(false);
  const [updateProgress, setUpdateProgress] = useState<{ downloaded: number; total?: number | null; stage?: string } | null>(null);
  const [updateBannerDismissed, setUpdateBannerDismissed] = useState(false);
  const [officeBridge, setOfficeBridge] = useState<OfficeBridgeStatus | null>(null);
  const chatEndRef = useRef<HTMLDivElement>(null);

  function trackDownloadEvent(ev: DownloadProgressEvent) {
    setActiveDownloads((prev) => ({ ...prev, [ev.download_id]: ev }));
  }

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    try {
      localStorage.setItem("evonet_desktop_theme", theme);
    } catch {}
  }, [theme]);

  function notify(msg: string) {
    setToast(msg);
    setTimeout(() => setToast((cur) => (cur === msg ? null : cur)), 4500);
  }

  async function runSilentUpdateCheck() {
    try {
      const info = await bridge.checkDesktopUpdate();
      setUpdateInfo(info);
      if (info.update_available) {
        setUpdateBannerDismissed(false);
      }
    } catch {
      // Offline / unreachable: fail quietly in background
    }
  }

  async function handleInstallUpdate() {
    setUpdateInstalling(true);
    setUpdateProgress({ downloaded: 0, total: null, stage: "downloading" });
    try {
      const res = await bridge.installSignedUpdate((p) => {
        setUpdateProgress(p);
      }, true);
      notify(res.message);
      if (!res.updated) {
        setUpdateProgress(null);
      }
    } catch (e) {
      setUpdateProgress(null);
      notify(e instanceof Error ? e.message : String(e));
    } finally {
      setUpdateInstalling(false);
    }
  }

  async function refreshAll() {
    try {
      const [st, hw, sessList, docList, promptList] = await Promise.all([
        bridge.getAppState(),
        bridge.getHardwareAndEngines(),
        bridge.listSessions(),
        bridge.listLocalDocuments(),
        bridge.listPrompts(),
      ]);
      setState(st);
      setShortcutInput(st.shortcut);
      setHwBundle(hw);
      setSessions(sessList);
      setDocs(docList);
      setPrompts(promptList);
      bridge.getOfficeBridgeStatus().then(setOfficeBridge).catch(() => {});

      if (hw.engines.ollama_models.length > 0 && st.mode === "personal") {
        setModel(hw.engines.ollama_models[0]);
      }
      if (st.enterprise_connected) {
        bridge.enterpriseBootstrap().then(setBootstrap).catch(() => {});
        bridge.enterpriseListArtifacts().then(setStudioArtifacts).catch(() => setStudioArtifacts(null));
      } else {
        setStudioArtifacts(null);
      }
      if (sessList.length > 0 && !activeSessionId) {
        setActiveSessionId(sessList[0].id);
        const msgs = await bridge.getMessages(sessList[0].id);
        setMessages(msgs);
      }
    } catch (e) {
      notify(`Đang chạy chế độ giao diện độc lập (${e instanceof Error ? e.message : String(e)})`);
    }
  }

  useEffect(() => {
    void refreshAll();
    const initialUpdateTimer = setTimeout(() => {
      void runSilentUpdateCheck();
    }, 3000);
    const periodicUpdateTimer = setInterval(() => {
      void runSilentUpdateCheck();
    }, 6 * 60 * 60 * 1000);

    if (!isTauriRuntime()) {
      return () => {
        clearTimeout(initialUpdateTimer);
        clearInterval(periodicUpdateTimer);
      };
    }
    let cleanup: Array<() => void> = [
      () => clearTimeout(initialUpdateTimer),
      () => clearInterval(periodicUpdateTimer),
    ];
    (async () => {
      const { listen } = await import("@tauri-apps/api/event");
      cleanup.push(
        await listen<AppStateSummary>("state:changed", (e) => {
          setState(e.payload);
          void refreshAll();
        })
      );
      cleanup.push(
        await listen("enterprise:prompt_connect", () => {
          setShowConnectModal(true);
        })
      );
      cleanup.push(
        await listen<{ action: string; server_url?: string }>("deeplink:action", (e) => {
          if (e.payload?.action === "connect_enterprise" && e.payload.server_url) {
            setConnectPrefillUrl(e.payload.server_url);
            setShowConnectModal(true);
            notify(`Nhận liên kết 1-Click tới ${e.payload.server_url}`);
          }
        })
      );
      cleanup.push(
        await listen<{ paths?: string[] }>("tauri://drag-enter", () => setDraggingFile(true))
      );
      cleanup.push(
        await listen("tauri://drag-leave", () => setDraggingFile(false))
      );
      cleanup.push(
        await listen<{ paths?: string[] }>("tauri://drag-drop", async (e) => {
          setDraggingFile(false);
          const dropped = e.payload?.paths || [];
          let added = 0;
          for (const fp of dropped) {
            try {
              await bridge.ingestLocalFilePath(fp);
              added++;
            } catch (err) {
              notify(`Không nạp được tệp: ${err instanceof Error ? err.message : String(err)}`);
            }
          }
          if (added > 0) {
            setDocs(await bridge.listLocalDocuments());
            notify(`✓ Đã kéo thả & nạp ${added} tài liệu vào RAG cục bộ!`);
          }
        })
      );
    })();
    return () => cleanup.forEach((fn) => fn());
  }, []);

  useEffect(() => {
    chatEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [messages, streamDraft]);

  // Live Rust Edge DLP check when composing in Enterprise mode
  useEffect(() => {
    if (state?.mode !== "enterprise" || !input.trim()) {
      setDlpBanner(null);
      return;
    }
    const timer = setTimeout(() => {
      bridge.scanDlpPreview(input, false).then(setDlpBanner).catch(() => {});
    }, 180);
    return () => clearTimeout(timer);
  }, [input, state?.mode]);

  async function handleModeSwitch(target: AppMode) {
    if (target === "enterprise" && !state?.enterprise_connected) {
      setShowConnectModal(true);
      return;
    }
    try {
      const next = await bridge.switchMode(target);
      setState(next);
      setActiveSessionId(null);
      setMessages([]);
      const [sessList, promptList] = await Promise.all([bridge.listSessions(), bridge.listPrompts()]);
      setSessions(sessList);
      setPrompts(promptList);
      if (sessList.length > 0) {
        setActiveSessionId(sessList[0].id);
        setMessages(await bridge.getMessages(sessList[0].id));
      }
      notify(target === "enterprise" ? "🏢 Đã chuyển sang chế độ Doanh nghiệp (EvoNet-Studio)" : "💻 Đã chuyển sang chế độ Cá nhân (100% Offline)");
    } catch (e) {
      notify(`Lỗi chuyển chế độ: ${e instanceof Error ? e.message : String(e)}`);
    }
  }

  async function selectSession(id: string) {
    setActiveSessionId(id);
    setMessages(await bridge.getMessages(id));
    setTab("chat");
  }

  async function handleNewSession() {
    const chosenModel =
      state?.mode === "enterprise"
        ? bootstrap?.models?.[0]?.id || "micro-core-edge"
        : model;
    const sess = await bridge.createSession("Cuộc trò chuyện mới", chosenModel);
    setSessions((prev) => [sess, ...prev]);
    setActiveSessionId(sess.id);
    setMessages([]);
    setTab("chat");
  }

  async function handleDeleteSession(id: string, ev: Event) {
    ev.stopPropagation();
    await bridge.deleteSession(id);
    setSessions((prev) => prev.filter((s) => s.id !== id));
    if (activeSessionId === id) {
      setActiveSessionId(null);
      setMessages([]);
    }
  }

  async function handleSend(customPrompt?: string) {
    const text = (customPrompt ?? input).trim();
    if (!text || streaming) return;

    let sid = activeSessionId;
    const chosenModel =
      state?.mode === "enterprise"
        ? bootstrap?.models?.[0]?.id || "micro-core-edge"
        : model;
    if (!sid) {
      const created = await bridge.createSession("Cuộc trò chuyện mới", chosenModel);
      sid = created.id;
      setActiveSessionId(sid);
      setSessions((prev) => [created, ...prev]);
    }

    setInput("");
    setStreaming(true);
    setStreamDraft("");
    setStreamCitations([]);
    setLiveTools([]);

    // Optimistic user bubble
    const optimisticUser: ChatMessage = {
      id: `tmp-${Date.now()}`,
      session_id: sid,
      role: "user",
      content: dlpBanner?.action === "mask" ? dlpBanner.sanitized_text : text,
      model: null,
      citations: [],
      dlp_action: dlpBanner?.action || null,
      dlp_masked_count: dlpBanner?.total_matches || 0,
      rating: null,
      corrected_answer: null,
      created_at: new Date().toISOString(),
    };
    setMessages((prev) => [...prev, optimisticUser]);

    try {
      await bridge.streamChat(
        {
          sessionId: sid,
          message: text,
          runtime,
          model: chosenModel,
          enableRag,
          useMcpTools: state?.mode === "enterprise" && useMcpTools,
        },
        (ev) => {
          if (ev.type === "token") {
            setStreamDraft((cur) => cur + ev.delta);
          } else if (ev.type === "citations") {
            setStreamCitations(ev.citations);
          } else if (ev.type === "tool_call") {
            setLiveTools((prev) => [...prev, { kind: "tool_call", toolName: ev.tool_name, payload: ev.arguments }]);
          } else if (ev.type === "tool_result") {
            setLiveTools((prev) => [...prev, { kind: "tool_result", toolName: ev.tool_name, status: ev.status, payload: ev.output }]);
          } else if (ev.type === "hitl_pending") {
            setLiveTools((prev) => [
              ...prev,
              {
                kind: "hitl_pending",
                toolName: ev.tool_name,
                approvalId: ev.approval_id,
                reason: ev.reason,
                payload: ev.arguments,
              },
            ]);
          } else if (ev.type === "error") {
            notify(ev.message);
            if (ev.remote_wipe) {
              setBootstrap(null);
              void refreshAll();
            }
          }
        }
      );
      const syncedMsgs = await bridge.getMessages(sid);
      setMessages(syncedMsgs);
      setSessions(await bridge.listSessions());
    } catch (e) {
      notify(`Lỗi phản hồi AI: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setStreaming(false);
      setStreamDraft("");
    }
  }

  async function handleIngestDialog() {
    try {
      const added = await bridge.pickAndIngestLocalFiles();
      if (added.length > 0) {
        setDocs(await bridge.listLocalDocuments());
        notify(`✓ Đã nạp ${added.length} tài liệu vào kho RAG cục bộ!`);
      }
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e));
    }
  }

  async function handleIngestManualPath() {
    if (!manualFilePath.trim()) return;
    try {
      const doc = await bridge.ingestLocalFilePath(manualFilePath.trim());
      setDocs((prev) => [doc, ...prev]);
      setManualFilePath("");
      notify(`✓ Đã nạp "${doc.name}" (${doc.chunk_count} đoạn) thành công!`);
    } catch (e) {
      notify(`Lỗi nạp tệp: ${e instanceof Error ? e.message : String(e)}`);
    }
  }

  async function handleRagSearch() {
    if (!ragQuery.trim()) return;
    const hits = await bridge.searchLocalRag(ragQuery.trim(), 5);
    setRagHits(hits);
  }

  async function handleCreatePrompt(ev: Event) {
    ev.preventDefault();
    if (!newPromptTitle.trim() || !newPromptContent.trim()) return;
    const saved = await bridge.savePersonalPrompt({
      id: "",
      title: newPromptTitle.trim(),
      department: newPromptDept.trim() || "Cá nhân",
      content: newPromptContent.trim(),
      tags: [],
      source: "personal",
    });
    setPrompts((prev) => [saved, ...prev]);
    setNewPromptTitle("");
    setNewPromptContent("");
    notify("✓ Đã lưu Prompt vào thư viện cá nhân!");
  }

  async function handleSaveShortcut() {
    try {
      const res = await bridge.updateShortcut(shortcutInput);
      setShortcutCheck(res);
      setState(await bridge.getAppState());
      notify(`✓ Đã cập nhật phím tắt toàn hệ thống: ${res.shortcut}`);
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e));
    }
  }

  // Slash command `/` autocomplete filtering
  const slashMatches =
    input.startsWith("/") && input.length >= 1
      ? prompts.filter((p) => {
          const q = input.slice(1).toLowerCase();
          return !q || p.title.toLowerCase().includes(q) || p.department.toLowerCase().includes(q);
        })
      : [];

  const isEnt = state?.mode === "enterprise";

  return (
    <div class="desktop-shell">
      {/* LEFT SIDEBAR */}
      <aside class="rail">
        <div class="brand-row">
          <div class="brand-badge">EN</div>
          <div>
            <div class="brand-title">EvoNet Desktop</div>
            <div class="brand-sub">Vietnamese AI Copilot • &lt;15MB</div>
          </div>
        </div>

        <div class="mode-switch">
          <button
            class={`mode-btn ${!isEnt ? "active" : ""}`}
            onClick={() => void handleModeSwitch("personal")}
          >
            💻 Cá nhân
          </button>
          <button
            class={`mode-btn ${isEnt ? "active-ent" : ""}`}
            onClick={() => void handleModeSwitch("enterprise")}
          >
            🏢 Doanh nghiệp
          </button>
        </div>

        <nav class="nav-list">
          <button class={`nav-item ${tab === "chat" ? "active" : ""}`} onClick={() => setTab("chat")}>
            <span>💬</span> Chat Copilot
          </button>
          <button class={`nav-item ${tab === "rag" ? "active" : ""}`} onClick={() => setTab("rag")}>
            <span>📄</span> Tài liệu RAG
            <span class="nav-badge">{docs.length}</span>
          </button>
          <button class={`nav-item ${tab === "solutions" ? "active" : ""}`} onClick={() => setTab("solutions")}>
            <span>⚖️</span> Giải pháp VN
          </button>
          <button class={`nav-item ${tab === "prompts" ? "active" : ""}`} onClick={() => setTab("prompts")}>
            <span>⚡</span> Thư viện Prompt
            <span class="nav-badge">{prompts.length}</span>
          </button>
          <button class={`nav-item ${tab === "models" ? "active" : ""}`} onClick={() => setTab("models")}>
            <span>🧠</span> Mô hình &amp; HAL
          </button>
          <button class={`nav-item ${tab === "settings" ? "active" : ""}`} onClick={() => setTab("settings")}>
            <span>🛡️</span> Phím tắt &amp; Bảo mật
          </button>
        </nav>

        <div class="sessions-section">
          <div class="section-hdr">
            <span>Lịch sử ({isEnt ? "Doanh nghiệp" : "Cá nhân"})</span>
            <button class="btn btn-sm btn-primary" onClick={() => void handleNewSession()}>+ Mới</button>
          </div>
          <div class="sessions-scroll">
            {sessions.map((s) => (
              <div
                key={s.id}
                class={`session-row ${activeSessionId === s.id ? "active" : ""}`}
                onClick={() => void selectSession(s.id)}
              >
                <span class="session-title">{s.title}</span>
                <button class="icon-btn-xs" title="Xóa" onClick={(e) => void handleDeleteSession(s.id, e)}>✕</button>
              </div>
            ))}
            {sessions.length === 0 && (
              <div style="font-size:12px;color:var(--text-muted);padding:10px 6px;">
                Chưa có cuộc trò chuyện nào.
              </div>
            )}
          </div>
        </div>

        <div class="rail-footer">
          {isEnt && bootstrap ? (
            <div class="status-pill">
              <span class="led led-ok" />
              <div style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">
                <strong style="color:var(--text);">{bootstrap.organization}</strong>
                <div style="font-size:10.5px;">{bootstrap.profile.username} ({bootstrap.profile.role})</div>
              </div>
            </div>
          ) : (
            <button class="btn btn-ok" style="width:100%;" onClick={() => setShowConnectModal(true)}>
              🏢 Nối 1-Click EvoNet-Studio
            </button>
          )}
          <div class="status-pill">
            <span class={`led ${hwBundle?.engines.ollama_running || hwBundle?.engines.llama_server_running || hwBundle?.engines.mlx_server_running ? "led-ok" : "led-warn"}`} />
            <span>Quick Bar: <strong>{state?.shortcut || "Alt+Space"}</strong></span>
          </div>
          <div
            class="status-pill"
            title={
              state?.pqc?.enterprise_pqc_e2ee_active
                ? `Vault cục bộ AES-256-GCM • PQC E2EE X25519/ML-KEM-768 (DPO Feedback & PQC Tunnel, FP: ${state.pqc.studio_kem_fingerprint || ""}) • Chữ ký artifact Ed25519/ML-DSA-65 • Chat/RAG qua TLS`
                : "Kho dữ liệu cục bộ mã hóa AES-256-GCM • Sẵn sàng NIST FIPS 203/204 PQC"
            }
          >
            <span class="led led-ok" />
            <span>
              {state?.pqc?.enterprise_pqc_e2ee_active
                ? "🛡️ Vault AES-256 • PQC Tunnel/Sig"
                : "🔒 Vault AES-256 + PQC"}
            </span>
          </div>
        </div>
      </aside>

      {/* MAIN STAGE */}
      <main class="stage">
        {draggingFile && (
          <div class="drag-overlay">
            <div style="font-size:32px;">📄</div>
            <strong>Thả tệp PDF / Word (.docx) / Excel (.xlsx) vào đây</strong>
            <span style="font-size:12.5px;color:#cbd5e1;">Tự động phân tích thuần Rust &amp; nạp vào kho RAG 100% Offline</span>
          </div>
        )}
        {/* TOP CONTEXT BAR */}
        <header class="topbar">
          {isEnt ? (
            <>
              <span class="chip chip-ok">🏢 {bootstrap?.organization || "EvoNet Enterprise"}</span>
              <select
                class="select"
                style="padding:5px 9px;font-size:12px;"
                value={state?.active_tenant_id || ""}
                onChange={async (e) => {
                  const val = (e.target as HTMLSelectElement).value || null;
                  setState(await bridge.selectTenant(val));
                }}
              >
                <option value="">Kho RAG Toàn công ty</option>
                {(bootstrap?.tenants || []).map((t) => (
                  <option key={t.tenant_id} value={t.tenant_id}>
                    📁 Phòng ban: {t.name}
                  </option>
                ))}
              </select>
              <label class="chip" style="cursor:pointer;">
                <input
                  type="checkbox"
                  checked={useMcpTools}
                  onChange={(e) => setUseMcpTools((e.target as HTMLInputElement).checked)}
                />
                🔧 MCP Tools ({bootstrap?.mcp_tools?.length || 0})
              </label>
              <span class="chip chip-ok">🛡️ DLP Nghị định 13: Bật</span>
              {(state?.pending_dpo_outbox || 0) > 0 && (
                <span class="chip chip-warn">⏳ {state?.pending_dpo_outbox} DPO chờ đồng bộ</span>
              )}
            </>
          ) : (
            <>
              <span class="chip chip-violet">💻 100% Offline • Bảo mật trên máy</span>
              <select
                class="select"
                style="padding:5px 9px;font-size:12px;"
                value={runtime}
                onChange={(e) => setRuntime((e.target as HTMLSelectElement).value as "ollama" | "llama_cpp" | "apple_mlx")}
              >
                <option value="ollama">Ollama Local {hwBundle?.engines.ollama_running ? "●" : "○"}</option>
                <option value="llama_cpp">llama.cpp Sidecar {hwBundle?.engines.llama_server_running ? "●" : "○"}</option>
                <option value="apple_mlx">Apple MLX (M1–M4) {hwBundle?.engines.mlx_server_running ? "●" : "○"}</option>
              </select>
              <input
                class="input"
                style="padding:5px 9px;font-size:12px;width:190px;"
                value={model}
                onInput={(e) => setModel((e.target as HTMLInputElement).value)}
                placeholder="Tên mô hình (vd: qwen2.5:7b)"
              />
              <label class="chip" style="cursor:pointer;">
                <input
                  type="checkbox"
                  checked={enableRag}
                  onChange={(e) => setEnableRag((e.target as HTMLInputElement).checked)}
                />
                📄 Hỏi đáp tài liệu cục bộ ({docs.length})
              </label>
            </>
          )}
          {toast && (
            <span class="chip chip-violet" style="margin-left:auto;">{toast}</span>
          )}
          <button
            class="btn btn-sm"
            style={toast ? "" : "margin-left:auto;"}
            title="Chuyển giao diện Sáng / Tối (đồng bộ EvoNet-Studio)"
            onClick={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
          >
            {theme === "dark" ? "☀️ Sáng" : "🌙 Tối"}
          </button>
        </header>

        {/* IN-PLACE AUTO-UPDATE BANNER (Public Portal & Internal Enterprise LAN Mirror) */}
        {updateInfo?.update_available && !updateBannerDismissed && (
          <div
            style="display:flex;align-items:center;gap:10px;flex-wrap:wrap;padding:8px 14px;background:rgba(16,185,129,0.12);border-bottom:1px solid rgba(16,185,129,0.35);font-size:12.5px;"
          >
            <span class="chip chip-ok">
              🔔 Có bản mới v{updateInfo.latest_version}
            </span>
            <span class="chip chip-violet">
              {updateInfo.source === "enterprise_mirror"
                ? "🏢 Mirror Nội bộ LAN"
                : "🌐 EvoNet Portal"}
            </span>
            {updateInfo.pqc_verified && (
              <span class="chip chip-ok">🛡️ PQC ML-DSA-65 ✓</span>
            )}
            <span style="color:var(--text-muted);flex:1;min-width:180px;">
              {updateInstalling
                ? updateProgress?.stage === "installing"
                  ? "Đang xác minh chữ ký số & vá tại chỗ, chuẩn bị khởi động lại..."
                  : updateProgress?.total
                    ? `Đang tải bản vá ký số: ${Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))}% (${(updateProgress.downloaded / 1048576).toFixed(1)} / ${(updateProgress.total / 1048576).toFixed(1)} MB)`
                    : `Đang tải bản vá ký số (${((updateProgress?.downloaded || 0) / 1048576).toFixed(1)} MB)...`
                : `Đang chạy v${updateInfo.current_version} — hỗ trợ cập nhật tại chỗ không cần tải lại bộ cài.`}
            </span>
            {isTauriRuntime() ? (
              <button
                class="btn btn-sm btn-ok"
                disabled={updateInstalling}
                onClick={() => void handleInstallUpdate()}
              >
                {updateInstalling
                  ? "⏳ Đang cập nhật..."
                  : `⬆️ Cập nhật v${updateInfo.latest_version} & Khởi động lại`}
              </button>
            ) : (
              <button
                class="btn btn-sm btn-primary"
                onClick={() => setTab("settings")}
              >
                Xem chi tiết bản mới
              </button>
            )}
            <button
              class="icon-btn-xs"
              title="Ẩn thông báo này"
              onClick={() => setUpdateBannerDismissed(true)}
            >
              ✕
            </button>
          </div>
        )}

        {/* TAB 1: CHAT COPILOT */}
        {tab === "chat" && (
          <>
            <div class="chat-scroll">
              {messages.length === 0 && !streaming && (
                <div class="welcome-card">
                  <h2>
                    {isEnt
                      ? `Xin chào ${bootstrap?.profile.username || "bạn"} — Trợ lý AI Doanh nghiệp`
                      : "EvoNet Desktop — AI Copilot Tiếng Việt 100% Offline"}
                  </h2>
                  <p style="color:var(--text-muted);font-size:13px;">
                    {isEnt
                      ? "Đã đồng bộ kho RAG phòng ban, Thư viện Prompt công ty, MCP Tools và lá chắn DLP Nghị định 13."
                      : "Kéo thả PDF/Word/Excel hỏi đáp tức thì không cần Internet, hoặc nhấn phím tắt toàn hệ thống ngay trong Word, Outlook, Zalo."}
                  </p>
                  <div class="welcome-grid">
                    <button
                      class="starter-btn"
                      onClick={() => void handleSend("Tóm tắt các điểm chính trong tài liệu tôi vừa nạp và trích dẫn nguồn.")}
                    >
                      <strong>📄 Hỏi đáp PDF / Word / Excel</strong>
                      <div style="font-size:12px;color:var(--text-muted);margin-top:3px;">
                        Tìm kiếm Hybrid FTS5 + ONNX bge-m3/e5 có trích dẫn trang/sheet.
                      </div>
                    </button>
                    <button
                      class="starter-btn"
                      onClick={() => void handleSend("Soạn công văn đề xuất triển khai hệ thống AI nội bộ theo chuẩn Nghị định 30/2020/NĐ-CP.")}
                    >
                      <strong>🏛️ Soạn Công văn chuẩn Việt Nam</strong>
                      <div style="font-size:12px;color:var(--text-muted);margin-top:3px;">
                        Đúng thể thức hành chính, văn phong trang trọng, chuẩn dấu NFC.
                      </div>
                    </button>
                    <button
                      class="starter-btn"
                      onClick={() => setTab("rag")}
                    >
                      <strong>📥 Nạp tài liệu mới ngay</strong>
                      <div style="font-size:12px;color:var(--text-muted);margin-top:3px;">
                        Hỗ trợ PDF (tự chuyển TCVN3), DOCX bảng biểu, XLSX nhiều sheet.
                      </div>
                    </button>
                    <button
                      class="starter-btn"
                      onClick={() => setShowConnectModal(true)}
                    >
                      <strong>🏢 Nối 1-Click EvoNet-Studio Enterprise</strong>
                      <div style="font-size:12px;color:var(--text-muted);margin-top:3px;">
                        SSO công ty, kho RAG phòng ban, MCP Tools &amp; dữ liệu DPO thật.
                      </div>
                    </button>
                  </div>
                </div>
              )}

              {messages.map((m, idx) => {
                const prevUserPrompt =
                  m.role === "assistant"
                    ? [...messages.slice(0, idx)].reverse().find((x) => x.role === "user")?.content || ""
                    : "";
                return (
                  <div key={m.id} class={`msg-wrap ${m.role}`}>
                    <div class="msg-meta">
                      <span>{m.role === "user" ? "Bạn" : `EvoNet AI (${m.model || model})`}</span>
                      {m.dlp_masked_count > 0 && (
                        <span class="chip chip-warn" style="padding:1px 7px;font-size:10.5px;">
                          🛡️ Đã che {m.dlp_masked_count} PII (NĐ 13)
                        </span>
                      )}
                    </div>
                    <div class="msg-bubble">
                      {m.role === "assistant" ? <MarkdownView content={m.content} /> : m.content}
                      {m.citations.length > 0 && (
                        <div class="citations-row">
                          {m.citations.map((c) => (
                            <button
                              key={`${m.id}-${c.index}`}
                              class="cite-pill"
                              onClick={() => setActiveCitation(c)}
                            >
                              [{c.index}] {c.doc_name} • {c.location}
                            </button>
                          ))}
                        </div>
                      )}
                      {m.role === "assistant" && (
                        <DpoFeedbackBar
                          messageId={m.id}
                          prompt={prevUserPrompt}
                          response={m.content}
                          model={m.model || model}
                          mode={state?.mode || "personal"}
                          tenantId={state?.active_tenant_id || null}
                          source="desktop_chat"
                          initialRating={m.rating}
                        />
                      )}
                    </div>
                  </div>
                );
              })}

              {streaming && (
                <div class="msg-wrap assistant">
                  <div class="msg-meta">EvoNet AI • Đang phản hồi...</div>
                  <div class="msg-bubble">
                    {liveTools.map((t, i) => (
                      <div key={i} class="tool-card">
                        <strong>
                          {t.kind === "hitl_pending"
                            ? `⚠️ Chờ phê duyệt HITL: ${t.toolName}`
                            : t.kind === "tool_call"
                              ? `🔧 Đang gọi MCP Tool: ${t.toolName}`
                              : `✓ Kết quả MCP Tool: ${t.toolName} (${t.status})`}
                        </strong>
                        {t.reason && <div style="margin-top:4px;color:var(--text-muted);">{t.reason}</div>}
                        {t.kind === "hitl_pending" && t.approvalId && (
                          <div style="display:flex;gap:8px;margin-top:8px;">
                            <button
                              class="btn btn-sm btn-ok"
                              onClick={() =>
                                bridge
                                  .decideMcpApproval(t.approvalId!, true, "Approved from EvoNet Desktop")
                                  .then(() => notify("✓ Đã phê duyệt MCP Tool!"))
                                  .catch((e) => notify(String(e)))
                              }
                            >
                              ✓ Phê duyệt
                            </button>
                            <button
                              class="btn btn-sm btn-danger"
                              onClick={() =>
                                bridge
                                  .decideMcpApproval(t.approvalId!, false, "Rejected from EvoNet Desktop")
                                  .then(() => notify("Đã từ chối MCP Tool."))
                                  .catch((e) => notify(String(e)))
                              }
                            >
                              ✕ Từ chối
                            </button>
                          </div>
                        )}
                      </div>
                    ))}
                    <div style="margin-top:6px;">
                      {streamDraft ? <MarkdownView content={`${streamDraft} ▍`} /> : "▍"}
                    </div>
                    {streamCitations.length > 0 && (
                      <div class="citations-row">
                        {streamCitations.map((c) => (
                          <button key={c.index} class="cite-pill" onClick={() => setActiveCitation(c)}>
                            [{c.index}] {c.doc_name} • {c.location}
                          </button>
                        ))}
                      </div>
                    )}
                  </div>
                </div>
              )}
              <div ref={chatEndRef} />
            </div>

            {activeCitation && (
              <div class="modal-backdrop" onClick={() => setActiveCitation(null)}>
                <div class="modal-card" onClick={(e) => e.stopPropagation()}>
                  <div style="display:flex;justify-content:space-between;align-items:center;">
                    <h3>📖 Nguồn [{activeCitation.index}] — {activeCitation.doc_name}</h3>
                    <button class="icon-btn-xs" onClick={() => setActiveCitation(null)}>✕</button>
                  </div>
                  <div class="chip chip-violet">{activeCitation.location} • Điểm RRF: {activeCitation.score.toFixed(4)}</div>
                  <div class="card" style="max-height:300px;overflow:auto;white-space:pre-wrap;font-size:13px;">
                    {activeCitation.text}
                  </div>
                </div>
              </div>
            )}

            {/* SLASH PROMPT AUTOCOMPLETE */}
            {slashMatches.length > 0 && (
              <div class="slash-menu">
                <div style="font-size:11px;color:var(--text-muted);padding:4px 8px;">
                  ⚡ Thư viện Prompt (chọn để chèn nhanh)
                </div>
                {slashMatches.slice(0, 8).map((p) => (
                  <button
                    key={p.id}
                    class="slash-item"
                    onClick={() => setInput(p.content)}
                  >
                    <div>
                      <strong>/{p.title}</strong>
                      <div style="font-size:11.5px;color:var(--text-muted);">{p.content.slice(0, 80)}...</div>
                    </div>
                    <span class="chip">{p.department}</span>
                  </button>
                ))}
              </div>
            )}

            {/* COMPOSER */}
            <div class="composer-area">
              <div class="composer-box">
                {dlpBanner?.has_violations && (
                  <div class={`chip ${dlpBanner.action === "block" ? "chip-danger" : "chip-warn"}`} style="border-radius:9px;padding:6px 10px;">
                    🛡️ DLP Nghị định 13 ({dlpBanner.action.toUpperCase()}): Phát hiện {dlpBanner.total_matches} mục ({dlpBanner.matches.map((m) => m.rule_name).join(", ")}).
                  </div>
                )}
                <div class="composer-row">
                  <button class="btn" title="Nạp PDF / Word / Excel vào RAG cục bộ" onClick={() => void (isTauriRuntime() ? handleIngestDialog() : setTab("rag"))}>
                    📎
                  </button>
                  <textarea
                    class="textarea composer-input"
                    placeholder="Nhập câu hỏi tiếng Việt... (Gõ '/' để gọi nhanh Thư viện Prompt, Enter để gửi)"
                    value={input}
                    onInput={(e) => setInput((e.target as HTMLTextAreaElement).value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && !e.shiftKey) {
                        e.preventDefault();
                        void handleSend();
                      }
                    }}
                  />
                  <button class="btn btn-primary" disabled={streaming || !input.trim()} onClick={() => void handleSend()}>
                    {streaming ? "Đang gửi..." : "Gửi ➤"}
                  </button>
                </div>
              </div>
            </div>
          </>
        )}

        {/* TAB 2: LOCAL RAG DOCUMENTS */}
        {tab === "rag" && (
          <div class="panel-scroll">
            <div class="panel-inner">
              <div class="dropzone">
                <h3>📄 Kho Tài liệu RAG Cục bộ (100% Offline • Pure Rust)</h3>
                <p style="font-size:12.5px;color:var(--text-muted);margin:6px 0 12px;">
                  Hỗ trợ <strong>PDF</strong> (tự chuyển font cũ TCVN3 + phát hiện PDF scan), <strong>Word (.docx)</strong> giữ bảng biểu, <strong>Excel (.xlsx/.xls)</strong> &amp; CSV — tìm kiếm Hybrid FTS5 tiếng Việt không dấu + ONNX Dense Vector RRF.
                </p>
                <div style="display:flex;gap:8px;justify-content:center;flex-wrap:wrap;">
                  {isTauriRuntime() && (
                    <button class="btn btn-primary" onClick={() => void handleIngestDialog()}>
                      📂 Chọn tệp PDF / Word / Excel
                    </button>
                  )}
                  <input
                    class="input"
                    style="width:360px;"
                    placeholder="Hoặc dán đường dẫn tệp cục bộ (/path/to/HopDong.docx)"
                    value={manualFilePath}
                    onInput={(e) => setManualFilePath((e.target as HTMLInputElement).value)}
                  />
                  <button class="btn btn-ok" onClick={() => void handleIngestManualPath()}>
                    + Nạp vào RAG
                  </button>
                </div>
              </div>

              <div class="card">
                <h3>🔍 Thử tìm kiếm Hybrid Search (FTS5 + Vector RRF)</h3>
                <div style="display:flex;gap:8px;margin-bottom:10px;">
                  <input
                    class="input"
                    style="flex:1;"
                    placeholder="Thử gõ tiếng Việt có dấu hoặc không dấu (vd: nghi dinh 13 bao ve du lieu)..."
                    value={ragQuery}
                    onInput={(e) => setRagQuery((e.target as HTMLInputElement).value)}
                    onKeyDown={(e) => e.key === "Enter" && void handleRagSearch()}
                  />
                  <button class="btn btn-primary" onClick={() => void handleRagSearch()}>Tìm kiếm</button>
                </div>
                {ragHits.map((h) => (
                  <div key={h.chunk_id} class="card" style="margin-top:8px;padding:10px;">
                    <div style="display:flex;gap:8px;align-items:center;margin-bottom:4px;font-size:12px;">
                      <strong>{h.doc_name}</strong>
                      <span class="chip chip-violet">{h.location}</span>
                      <span style="color:var(--text-muted);margin-left:auto;">
                        RRF {h.rrf_score.toFixed(4)} {h.bm25_rank ? `• BM25 #${h.bm25_rank}` : ""} {h.vector_rank ? `• Vector #${h.vector_rank}` : ""}
                      </span>
                    </div>
                    <div style="font-size:12.5px;white-space:pre-wrap;">{h.text}</div>
                  </div>
                ))}
              </div>

              <div class="card">
                <h3>📚 Danh sách tài liệu đã nạp ({docs.length})</h3>
                {docs.length === 0 ? (
                  <p style="color:var(--text-muted);font-size:13px;">Chưa có tài liệu nào trong hồ sơ Cá nhân.</p>
                ) : (
                  <div style="display:flex;flex-direction:column;gap:8px;">
                    {docs.map((d) => (
                      <div key={d.id} style="display:flex;align-items:center;gap:10px;padding:10px;border-radius:10px;background:rgba(9,14,26,0.55);border:1px solid var(--border);">
                        <span class="chip chip-violet">{d.file_type.toUpperCase()}</span>
                        <div style="flex:1;">
                          <strong>{d.name}</strong>
                          <div style="font-size:11.5px;color:var(--text-muted);">
                            {d.chunk_count} đoạn • {d.page_or_sheet_count} trang/sheet • {(d.size_bytes / 1024).toFixed(1)} KB
                            {d.legacy_font_converted && " • ✓ Đã tự động chuyển TCVN3→Unicode"}
                            {d.needs_ocr && " • ⚠️ Nghi PDF scan (khuyến nghị Vision/OCR)"}
                          </div>
                        </div>
                        <button
                          class="btn btn-sm btn-danger"
                          onClick={async () => {
                            await bridge.deleteLocalDocument(d.id);
                            setDocs((prev) => prev.filter((x) => x.id !== d.id));
                          }}
                        >
                          Xóa
                        </button>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            </div>
          </div>
        )}

        {/* TAB 2B: VIETNAMESE SPECIALIZED SOLUTIONS (LEGAL AUDIT, VAT EXTRACTOR & OCR) */}
        {tab === "solutions" && (
          <div class="panel-scroll">
            <div class="panel-inner">
              <div class="card" style="padding:11px 14px;">
                <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">
                  <strong>📷 Trạng thái OCR Tiếng Việt (PDF Scan &amp; Ảnh Hóa đơn / Hợp đồng)</strong>
                  <div style="display:flex;gap:6px;flex-wrap:wrap;">
                    <span class={`chip ${hwBundle?.ocr_capabilities?.tesseract_installed ? "chip-ok" : ""}`}>
                      {hwBundle?.ocr_capabilities?.tesseract_installed
                        ? hwBundle.ocr_capabilities.tesseract_vie_available
                          ? "✓ Tesseract Offline (vie+eng)"
                          : "✓ Tesseract (eng)"
                        : "Chưa có Tesseract"}
                    </span>
                    <span class={`chip ${(hwBundle?.ocr_capabilities?.vision_llm_models?.length || 0) > 0 ? "chip-ok" : ""}`}>
                      Vision LLM: {hwBundle?.ocr_capabilities?.vision_llm_models?.length || 0}
                    </span>
                    {hwBundle?.ocr_capabilities?.enterprise_studio_ocr_available && (
                      <span class="chip chip-violet">🏢 Studio OCR + DLP NĐ13</span>
                    )}
                  </div>
                </div>
                {hwBundle?.ocr_capabilities?.preferred_engine === "none" && (
                  <div style="font-size:11.5px;color:var(--text-muted);margin-top:6px;">
                    Gợi ý cài OCR 100% offline: <code>{hwBundle.ocr_capabilities.install_hint}</code>
                  </div>
                )}
                {ocrLastResult && (
                  <div style="font-size:11.5px;color:var(--ok);margin-top:6px;">
                    ✓ OCR gần nhất: <strong>{ocrLastResult.source_name}</strong> ({ocrLastResult.pages_processed} trang • {ocrLastResult.char_count} ký tự • {ocrLastResult.engine}
                    {ocrLastResult.dlp_masked ? ` • 🛡️ Đã che ${ocrLastResult.dlp_matches} PII NĐ13` : ""})
                  </div>
                )}
              </div>

              <div class="card">
                <h3>👁️ Edge Vision: Che PII Hình Ảnh (NĐ 13/2023) &amp; Phân tích Bố cục Tài liệu</h3>
                <p style="font-size:12.5px;color:var(--text-muted);margin-bottom:10px;">
                  Tự động nhận diện <strong>dấu đỏ hành chính, chữ ký mực xanh, bảng biểu, khuôn mặt</strong> và che mờ PII theo Nghị định 13 qua EvoNet-Studio Enterprise (kết nối có Bearer + Remote-Wipe).
                </p>
                <div style="display:flex;gap:8px;margin-bottom:8px;flex-wrap:wrap;align-items:center;">
                  <input
                    class="input"
                    style="flex:1;min-width:220px;"
                    placeholder="Đường dẫn ảnh CCCD / hợp đồng (.png / .jpg / .webp)"
                    value={visionFilePath}
                    onInput={(e) => setVisionFilePath((e.target as HTMLInputElement).value)}
                  />
                  {isTauriRuntime() && (
                    <button
                      class="btn btn-sm"
                      onClick={async () => {
                        try {
                          const picked = await bridge.pickSolutionFile();
                          if (picked) setVisionFilePath(picked);
                        } catch (e) {
                          notify(e instanceof Error ? e.message : String(e));
                        }
                      }}
                    >
                      📂 Chọn ảnh
                    </button>
                  )}
                  <select
                    class="select"
                    value={visionMethod}
                    onChange={(e) => setVisionMethod((e.target as HTMLSelectElement).value as "pixelate" | "gaussian" | "box")}
                  >
                    <option value="pixelate">Pixelate (Mosaic)</option>
                    <option value="gaussian">Gaussian Blur</option>
                    <option value="box">Che đen (Box)</option>
                  </select>
                  <button
                    class="btn btn-sm"
                    disabled={visionBusy || !visionFilePath.trim()}
                    onClick={async () => {
                      setVisionBusy(true);
                      try {
                        const res = await bridge.visionAnalyzeDocument(visionFilePath.trim(), true, true);
                        const stamp = res.co_dau_do ? "Có dấu đỏ" : "Không dấu đỏ";
                        const sig = res.co_chu_ky_xanh ? "Có chữ ký xanh" : "Không chữ ký xanh";
                        const msg = `✓ Phân tích xong (${res.filename || "ảnh"}): Góc ${res.goc_nghieng_do ?? 0}° • ${stamp} • ${sig} • ${res.so_bang ?? 0} bảng • ${res.so_dong_bfs ?? 0} dòng`;
                        setVisionSummary(msg);
                        notify(msg);
                      } catch (e) {
                        notify(`Lỗi Edge Vision: ${e instanceof Error ? e.message : String(e)}`);
                      } finally {
                        setVisionBusy(false);
                      }
                    }}
                  >
                    🔍 Phân tích Bố cục
                  </button>
                  <button
                    class="btn btn-sm btn-primary"
                    disabled={visionBusy || !visionFilePath.trim()}
                    onClick={async () => {
                      setVisionBusy(true);
                      try {
                        const res = await bridge.visionRedactImagePii(visionFilePath.trim(), {
                          maskFaces: true,
                          maskStamps: true,
                          maskSignatures: true,
                          maskQr: false,
                          method: visionMethod,
                        });
                        const bc = (res.bao_cao as Record<string, unknown>) || {};
                        const b64 = typeof res.image_png_b64 === "string" ? res.image_png_b64 : "";
                        setVisionRedactedB64(b64);
                        const msg = `🛡️ Đã che ${bc.tong_so_vung_da_che ?? 0} vùng PII (${bc.tieu_chuan || "NĐ 13/2023"} • ${bc.thoi_gian_ms ?? 0} ms)`;
                        setVisionSummary(msg);
                        notify(msg);
                      } catch (e) {
                        notify(`Lỗi Che PII Ảnh: ${e instanceof Error ? e.message : String(e)}`);
                      } finally {
                        setVisionBusy(false);
                      }
                    }}
                  >
                    🛡️ Che PII NĐ 13
                  </button>
                </div>
                {visionSummary && (
                  <div style="font-size:12px;color:var(--ok);margin-top:6px;">{visionSummary}</div>
                )}
                {visionRedactedB64 && (
                  <div style="margin-top:8px;display:flex;align-items:flex-start;gap:10px;flex-wrap:wrap;">
                    <img
                      src={`data:image/png;base64,${visionRedactedB64}`}
                      alt="Ảnh đã che PII NĐ 13"
                      style="max-width:280px;max-height:200px;border-radius:8px;border:1px solid var(--border);"
                    />
                    <a
                      class="btn btn-sm"
                      href={`data:image/png;base64,${visionRedactedB64}`}
                      download="evonet_redacted_nd13.png"
                      style="text-decoration:none;"
                    >
                      ⬇️ Tải ảnh đã che (.png)
                    </a>
                  </div>
                )}
              </div>

              <div class="card">
                <h3>⚖️ Rà soát Rủi ro Hợp đồng Pháp lý Việt Nam ({isEnt ? "EvoNet-Studio Enterprise" : "Pure-Rust 100% Offline"})</h3>
                <p style="font-size:12.5px;color:var(--text-muted);margin-bottom:10px;">
                  Tự động rà soát phạt vi phạm &gt; 8% (Luật Thương mại 2005), đơn phương chấm dứt, trách nhiệm bồi thường, thiếu điều khoản Bảo vệ Dữ liệu Cá nhân (Nghị định 13/2023/NĐ-CP) — hỗ trợ cả <strong>PDF Scan &amp; Ảnh chụp hợp đồng</strong> qua OCR tiếng Việt.
                </p>
                <div style="display:flex;gap:8px;margin-bottom:8px;flex-wrap:wrap;">
                  <select class="select" value={legalType} onChange={(e) => setLegalType((e.target as HTMLSelectElement).value)}>
                    <option value="tu_dong">Tự động nhận diện loại hợp đồng</option>
                    <option value="Hợp đồng Cung cấp Dịch vụ / CNTT">Hợp đồng Dịch vụ / CNTT</option>
                    <option value="Hợp đồng Mua bán hàng hóa">Hợp đồng Mua bán</option>
                    <option value="Hợp đồng Lao động">Hợp đồng Lao động</option>
                    <option value="Hợp đồng Thuê mặt bằng / Tài sản">Hợp đồng Thuê mặt bằng</option>
                  </select>
                  <input
                    class="input"
                    style="flex:1;min-width:220px;"
                    placeholder="Đường dẫn tệp (.docx / .pdf / PDF scan / .png / .jpg) hoặc dán nội dung bên dưới"
                    value={legalFilePath}
                    onInput={(e) => setLegalFilePath((e.target as HTMLInputElement).value)}
                  />
                  {isTauriRuntime() && (
                    <button
                      class="btn btn-sm"
                      onClick={async () => {
                        try {
                          const picked = await bridge.pickSolutionFile();
                          if (picked) setLegalFilePath(picked);
                        } catch (e) {
                          notify(e instanceof Error ? e.message : String(e));
                        }
                      }}
                    >
                      📂 Chọn file / Ảnh
                    </button>
                  )}
                  <button
                    class="btn btn-sm"
                    disabled={ocrBusy || !legalFilePath.trim()}
                    onClick={async () => {
                      setOcrBusy(true);
                      try {
                        const res = await bridge.ocrDocumentFile(legalFilePath.trim());
                        setOcrLastResult(res);
                        setLegalText(res.text);
                        notify(`✓ OCR xong ${res.source_name} (${res.char_count} ký tự bằng ${res.engine})`);
                      } catch (e) {
                        notify(`Lỗi OCR: ${e instanceof Error ? e.message : String(e)}`);
                      } finally {
                        setOcrBusy(false);
                      }
                    }}
                  >
                    {ocrBusy ? "Đang OCR..." : "📷 OCR Ảnh/PDF Scan"}
                  </button>
                </div>
                <textarea
                  class="textarea"
                  style="width:100%;margin-bottom:8px;"
                  rows={4}
                  placeholder="Hoặc dán điều khoản hợp đồng đối tác tại đây để kiểm tra tức thì..."
                  value={legalText}
                  onInput={(e) => setLegalText((e.target as HTMLTextAreaElement).value)}
                />
                <div style="display:flex;gap:8px;align-items:center;">
                  <button
                    class="btn btn-primary"
                    disabled={legalBusy}
                    onClick={async () => {
                      setLegalBusy(true);
                      try {
                        const res = await bridge.reviewVnContract({
                          text: legalText || undefined,
                          filePath: legalFilePath || undefined,
                          contractType: legalType,
                        });
                        setLegalResult(res);
                      } catch (e) {
                        notify(`Lỗi rà soát hợp đồng: ${e instanceof Error ? e.message : String(e)}`);
                      } finally {
                        setLegalBusy(false);
                      }
                    }}
                  >
                    {legalBusy ? "Đang rà soát..." : "⚖️ Rà soát Hợp đồng ngay"}
                  </button>
                </div>

                {legalResult && (
                  <div style="margin-top:12px;display:flex;flex-direction:column;gap:8px;">
                    <div style="display:flex;gap:8px;flex-wrap:wrap;align-items:center;">
                      <span class="chip chip-violet">{legalResult.contract_type}</span>
                      <span class={`chip ${legalResult.risk_score >= 50 ? "chip-danger" : legalResult.risk_score >= 20 ? "chip-warn" : "chip-ok"}`}>
                        Điểm rủi ro: {legalResult.risk_score}/100 ({legalResult.alerts_count} cảnh báo)
                      </span>
                      <span class="chip">Nguồn: {legalResult.source}</span>
                      {legalResult.ocr_used && (
                        <span class="chip chip-ok">📷 OCR: {legalResult.ocr_engine || "auto"}</span>
                      )}
                    </div>
                    <div style="font-size:13px;font-weight:600;">{legalResult.summary}</div>
                    {legalResult.alerts.map((a, i) => (
                      <div key={i} class="card" style="padding:10px;border-left:3px solid var(--warn);">
                        <div style="display:flex;gap:8px;align-items:center;margin-bottom:4px;">
                          <span class={`chip ${a.severity === "high" ? "chip-danger" : a.severity === "medium" ? "chip-warn" : "chip-violet"}`}>
                            {a.severity.toUpperCase()}
                          </span>
                          <strong>{a.title}</strong>
                        </div>
                        {a.clause_excerpt && (
                          <div style="font-size:12px;color:var(--text-muted);font-style:italic;margin-bottom:4px;">
                            Trích dẫn: "{a.clause_excerpt}"
                          </div>
                        )}
                        <div style="font-size:12.5px;">💡 <strong>Khuyến nghị:</strong> {a.recommendation}</div>
                      </div>
                    ))}
                  </div>
                )}
              </div>

              <div class="card">
                <h3>🧾 Bóc tách Hóa đơn VAT &amp; Chứng từ Việt Nam → Excel CSV (UTF-8 BOM)</h3>
                <div style="display:flex;gap:8px;margin-bottom:8px;flex-wrap:wrap;">
                  <select class="select" value={extractPreset} onChange={(e) => setExtractPreset((e.target as HTMLSelectElement).value)}>
                    <option value="hoa_don">🧾 Hóa đơn GTGT / VAT</option>
                    <option value="hop_dong">📑 Thông tin Hợp đồng</option>
                  </select>
                  <input
                    class="input"
                    style="flex:1;min-width:220px;"
                    placeholder="Đường dẫn tệp PDF / PDF scan / Ảnh hóa đơn (.png/.jpg) / Excel / Word"
                    value={extractFilePath}
                    onInput={(e) => setExtractFilePath((e.target as HTMLInputElement).value)}
                  />
                  {isTauriRuntime() && (
                    <button
                      class="btn btn-sm"
                      onClick={async () => {
                        try {
                          const picked = await bridge.pickSolutionFile();
                          if (picked) setExtractFilePath(picked);
                        } catch (e) {
                          notify(e instanceof Error ? e.message : String(e));
                        }
                      }}
                    >
                      📂 Chọn ảnh / PDF
                    </button>
                  )}
                  <button
                    class="btn btn-sm"
                    disabled={ocrBusy || !extractFilePath.trim()}
                    onClick={async () => {
                      setOcrBusy(true);
                      try {
                        const res = await bridge.ocrDocumentFile(extractFilePath.trim());
                        setOcrLastResult(res);
                        setExtractText(res.text);
                        notify(`✓ OCR xong hóa đơn/chứng từ ${res.source_name} (${res.engine})`);
                      } catch (e) {
                        notify(`Lỗi OCR: ${e instanceof Error ? e.message : String(e)}`);
                      } finally {
                        setOcrBusy(false);
                      }
                    }}
                  >
                    {ocrBusy ? "Đang OCR..." : "📷 OCR Đọc ảnh"}
                  </button>
                </div>
                <textarea
                  class="textarea"
                  style="width:100%;margin-bottom:8px;"
                  rows={4}
                  placeholder="Dán nội dung Hóa đơn GTGT / Chứng từ tại đây..."
                  value={extractText}
                  onInput={(e) => setExtractText((e.target as HTMLTextAreaElement).value)}
                />
                <div style="display:flex;gap:8px;align-items:center;flex-wrap:wrap;">
                  <button
                    class="btn btn-ok"
                    disabled={extractBusy}
                    onClick={async () => {
                      setExtractBusy(true);
                      try {
                        const res = await bridge.extractVnDocument({
                          text: extractText || undefined,
                          filePath: extractFilePath || undefined,
                          preset: extractPreset,
                        });
                        setExtractResult(res);
                      } catch (e) {
                        notify(`Lỗi bóc tách: ${e instanceof Error ? e.message : String(e)}`);
                      } finally {
                        setExtractBusy(false);
                      }
                    }}
                  >
                    {extractBusy ? "Đang bóc tách..." : "🧾 Bóc tách Dữ liệu"}
                  </button>
                  {extractResult && (
                    <button
                      class="btn btn-primary btn-sm"
                      onClick={() => {
                        const blob = new Blob([extractResult.csv], { type: "text/csv;charset=utf-8;" });
                        const url = URL.createObjectURL(blob);
                        const a = document.createElement("a");
                        a.href = url;
                        a.download = `evonet_${extractPreset}.csv`;
                        document.body.appendChild(a);
                        a.click();
                        a.remove();
                        URL.revokeObjectURL(url);
                        notify("✓ Đã xuất tệp CSV chuẩn Excel tiếng Việt (UTF-8 BOM)!");
                      }}
                    >
                      ⬇️ Xuất CSV mở bằng Excel
                    </button>
                  )}
                </div>

                {extractResult && (
                  <div class="md-table-wrap" style="margin-top:10px;">
                    {extractResult.record.ocr_used && (
                      <div style="margin-bottom:6px;">
                        <span class="chip chip-ok">📷 Đã tự động OCR ({extractResult.record.ocr_engine || "auto"})</span>
                      </div>
                    )}
                    <table class="md-table">
                      <thead>
                        <tr>
                          <th>Trường dữ liệu</th>
                          <th>Giá trị bóc tách</th>
                        </tr>
                      </thead>
                      <tbody>
                        {Object.entries(extractResult.record.fields).map(([k, v]) => (
                          <tr key={k}>
                            <td><code>{k}</code></td>
                            <td><strong>{v}</strong></td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </div>
            </div>
          </div>
        )}

        {/* TAB 3: PROMPT LIBRARY */}
        {tab === "prompts" && (
          <div class="panel-scroll">
            <div class="panel-inner">
              <form class="card" onSubmit={(e) => void handleCreatePrompt(e)} style="display:flex;flex-direction:column;gap:8px;">
                <h3>➕ Tạo Prompt Cá nhân mới (gọi bằng dấu '/' trong ô chat)</h3>
                <div class="grid-2">
                  <input class="input" placeholder="Tiêu đề Prompt (vd: Tóm tắt hợp đồng lao động)" value={newPromptTitle} onInput={(e) => setNewPromptTitle((e.target as HTMLInputElement).value)} required />
                  <input class="input" placeholder="Nhóm / Phòng ban (vd: Pháp chế, HR, Cá nhân)" value={newPromptDept} onInput={(e) => setNewPromptDept((e.target as HTMLInputElement).value)} />
                </div>
                <textarea class="textarea" rows={3} placeholder="Nội dung mẫu prompt..." value={newPromptContent} onInput={(e) => setNewPromptContent((e.target as HTMLTextAreaElement).value)} required />
                <div style="display:flex;justify-content:flex-end;">
                  <button type="submit" class="btn btn-primary">Lưu Prompt</button>
                </div>
              </form>

              <div class="grid-2">
                {prompts.map((p) => (
                  <div key={p.id} class="card" style="display:flex;flex-direction:column;gap:8px;">
                    <div style="display:flex;justify-content:space-between;align-items:center;">
                      <strong>{p.title}</strong>
                      <span class={`chip ${p.source === "enterprise" ? "chip-ok" : "chip-violet"}`}>
                        {p.source === "enterprise" ? `🏢 ${p.department}` : p.department}
                      </span>
                    </div>
                    <p style="font-size:12.5px;color:var(--text-muted);white-space:pre-wrap;flex:1;">{p.content}</p>
                    <button
                      class="btn btn-sm btn-primary"
                      onClick={() => {
                        setInput(p.content);
                        setTab("chat");
                      }}
                    >
                      ⚡ Dùng ngay trong Chat
                    </button>
                  </div>
                ))}
              </div>
            </div>
          </div>
        )}

        {/* TAB 4: MODELS & HARDWARE HAL */}
        {tab === "models" && hwBundle && (
          <div class="panel-scroll">
            <div class="panel-inner">
              <div class="card">
                <h3>⚡ Multi-Accelerator HAL (Tự động nhận diện phần cứng)</h3>
                <div class="grid-3" style="margin-top:10px;">
                  <div class="card" style="padding:10px;">
                    <div style="font-size:11.5px;color:var(--text-muted);">Hệ thống &amp; CPU</div>
                    <strong>{hwBundle.hardware.os.toUpperCase()} • {hwBundle.hardware.arch}</strong>
                    <div style="font-size:12px;color:var(--text-muted);">{hwBundle.hardware.cpu_cores} nhân • {hwBundle.hardware.total_ram_gb} GB RAM</div>
                  </div>
                  <div class="card" style="padding:10px;">
                    <div style="font-size:11.5px;color:var(--text-muted);">Bộ tăng tốc AI</div>
                    <strong>{hwBundle.hardware.accelerator}</strong>
                    <div style="font-size:12px;color:var(--text-muted);">{hwBundle.hardware.gpu_name || "CPU AVX2 / NEON"}</div>
                  </div>
                  <div class="card" style="padding:10px;">
                    <div style="font-size:11.5px;color:var(--text-muted);">Khuyến nghị tối ưu</div>
                    <strong>{hwBundle.hardware.recommended_llm_tier}</strong>
                    <div style="font-size:12px;color:var(--text-muted);">Embedding: {hwBundle.hardware.recommended_embedding_preset}</div>
                  </div>
                </div>
                <div style="display:flex;gap:8px;margin-top:12px;flex-wrap:wrap;">
                  <span class={`chip ${hwBundle.engines.ollama_running ? "chip-ok" : "chip-warn"}`}>
                    Ollama ({hwBundle.engines.ollama_models.length} models)
                  </span>
                  <span class={`chip ${hwBundle.engines.llama_server_running ? "chip-ok" : ""}`}>
                    llama.cpp Sidecar
                  </span>
                  <span class={`chip ${hwBundle.engines.mlx_server_running ? "chip-ok" : ""}`}>
                    Apple MLX Server
                  </span>
                  <span class="chip chip-violet">
                    ONNX Embedding: {hwBundle.embedding_status.preset_id} ({hwBundle.embedding_status.engine_kind})
                  </span>
                </div>
              </div>

              {state?.enterprise_connected && (
                <div class="card">
                  <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">
                    <h3>🏢 Kho Model Nội Bộ &amp; ONNX Air-Gapped (Từ EvoNet-Studio)</h3>
                    <button
                      class="btn btn-sm"
                      onClick={() =>
                        bridge
                          .enterpriseListArtifacts()
                          .then((a) => {
                            setStudioArtifacts(a);
                            notify("✓ Đã đồng bộ danh sách Model & ONNX từ EvoNet-Studio.");
                          })
                          .catch((e) => notify(e instanceof Error ? e.message : String(e)))
                      }
                    >
                      🔄 Làm mới từ Studio
                    </button>
                  </div>
                  <p style="font-size:12.5px;color:var(--text-muted);margin:4px 0 10px;">
                    Tải trực tiếp mô hình GGUF <code>@production</code> công ty đã fine-tune bằng <code>vietnamese-ai</code> (chạy Hybrid Offline Failover) và gói ONNX <code>bge-m3</code> / <code>e5-small</code> có kiểm tra <strong>SHA-256</strong> mà không cần truy cập HuggingFace.
                  </p>

                  {!studioArtifacts ? (
                    <p style="font-size:12.5px;color:var(--text-muted);">Đang kiểm tra kho artifact của EvoNet-Studio...</p>
                  ) : (
                    <div class="grid-2">
                      <div class="card" style="padding:11px;">
                        <strong style="font-size:13px;">🧠 Model GGUF Nội Bộ ({studioArtifacts.gguf_models.length})</strong>
                        {!studioArtifacts.allow_local_fallback ? (
                          <div class="chip chip-warn" style="margin-top:8px;border-radius:8px;">
                            🔒 Admin đã tắt quyền tải GGUF chạy offline (allow_local_fallback = false).
                          </div>
                        ) : studioArtifacts.gguf_models.length === 0 ? (
                          <p style="font-size:12px;color:var(--text-muted);margin-top:6px;">
                            Chưa có tệp .gguf nào trong thư mục outputs của Studio.
                          </p>
                        ) : (
                          <div style="display:flex;flex-direction:column;gap:7px;margin-top:8px;">
                            {studioArtifacts.gguf_models.map((g) => (
                              <div key={g.id} style="display:flex;align-items:center;gap:8px;padding:7px 9px;border-radius:8px;background:rgba(9,14,26,0.55);border:1px solid var(--border);">
                                <div style="flex:1;min-width:0;">
                                  <div style="font-weight:600;font-size:12.5px;overflow:hidden;text-overflow:ellipsis;">
                                    {g.name} {g.is_production && <span class="chip chip-ok" style="font-size:10px;padding:1px 6px;">@production</span>}
                                  </div>
                                  <div style="font-size:11px;color:var(--text-muted);">
                                    {(g.size_bytes / (1024 * 1024)).toFixed(1)} MB • SHA256: {g.sha256.slice(0, 10)}…
                                  </div>
                                </div>
                                <button
                                  class="btn btn-sm btn-primary"
                                  disabled={artifactBusyId === g.id}
                                  onClick={async () => {
                                    setArtifactBusyId(g.id);
                                    try {
                                      const res = await bridge.enterpriseDownloadGgufModel(g.id, trackDownloadEvent);
                                      trackDownloadEvent(res);
                                      setHwBundle(await bridge.getHardwareAndEngines());
                                      notify(
                                        `✓ Đã tải ${g.name} (${res.sha256_verified ? "SHA-256 ✓" : "ok"}${res.pqc_verified ? " • PQC ML-DSA-65 ✓" : ""})`
                                      );
                                    } catch (e) {
                                      notify(`Lỗi tải GGUF: ${e instanceof Error ? e.message : String(e)}`);
                                    } finally {
                                      setArtifactBusyId(null);
                                    }
                                  }}
                                >
                                  {artifactBusyId === g.id ? "Đang tải..." : "⬇️ Tải Offline"}
                                </button>
                              </div>
                            ))}
                          </div>
                        )}
                      </div>

                      <div class="card" style="padding:11px;">
                        <strong style="font-size:13px;">🧬 Gói ONNX Embedding Air-Gapped ({studioArtifacts.onnx_bundles.length})</strong>
                        {studioArtifacts.onnx_bundles.length === 0 ? (
                          <p style="font-size:12px;color:var(--text-muted);margin-top:6px;">
                            Chưa có gói ONNX trong <code>data/models/embeddings/</code> của Studio.
                          </p>
                        ) : (
                          <div style="display:flex;flex-direction:column;gap:7px;margin-top:8px;">
                            {studioArtifacts.onnx_bundles.map((o) => (
                              <div key={o.id} style="display:flex;align-items:center;gap:8px;padding:7px 9px;border-radius:8px;background:rgba(9,14,26,0.55);border:1px solid var(--border);">
                                <div style="flex:1;">
                                  <div style="font-weight:600;font-size:12.5px;">{o.name}</div>
                                  <div style="font-size:11px;color:var(--text-muted);">
                                    {(o.total_bytes / (1024 * 1024)).toFixed(1)} MB • {o.files.length} tệp (SHA-256)
                                  </div>
                                </div>
                                <button
                                  class="btn btn-sm btn-ok"
                                  disabled={artifactBusyId === o.id}
                                  onClick={async () => {
                                    setArtifactBusyId(o.id);
                                    try {
                                      const res = await bridge.enterpriseSyncOnnxBundle(o.id);
                                      setHwBundle(await bridge.getHardwareAndEngines());
                                      notify(`✓ Đã đồng bộ ONNX Air-Gapped '${o.id}' (${res.sha256_verified ? "SHA-256 khớp" : "ok"})!`);
                                    } catch (e) {
                                      notify(`Lỗi đồng bộ ONNX: ${e instanceof Error ? e.message : String(e)}`);
                                    } finally {
                                      setArtifactBusyId(null);
                                    }
                                  }}
                                >
                                  {artifactBusyId === o.id ? "Đang đồng bộ..." : "⬇️ Đồng bộ ONNX"}
                                </button>
                              </div>
                            ))}
                          </div>
                        )}
                      </div>
                    </div>
                  )}
                </div>
              )}

              {Object.values(activeDownloads).length > 0 && (
                <div class="card">
                  <h3>⬇️ Tiến trình Tải xuống &amp; Xác minh SHA-256 / PQC ML-DSA-65</h3>
                  <div style="display:flex;flex-direction:column;gap:8px;margin-top:8px;">
                    {Object.values(activeDownloads).map((dl) => (
                      <div key={dl.download_id} style="padding:9px 11px;border-radius:9px;background:rgba(9,14,26,0.55);border:1px solid var(--border);display:flex;flex-direction:column;gap:5px;">
                        <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;font-size:12.5px;">
                          <strong>{dl.label}</strong>
                          <div style="display:flex;gap:6px;align-items:center;">
                            <span class={`chip ${dl.status === "completed" ? "chip-ok" : dl.status === "failed" || dl.status === "cancelled" ? "chip-danger" : "chip-violet"}`}>
                              {dl.status === "downloading"
                                ? `${dl.percent.toFixed(1)}% • ${dl.speed_mbps.toFixed(1)} MB/s`
                                : dl.status.toUpperCase()}
                            </span>
                            {dl.sha256_verified && <span class="chip chip-ok">SHA-256 ✓</span>}
                            {dl.pqc_verified && <span class="chip chip-ok">ML-DSA-65 ✓</span>}
                            {(dl.status === "starting" || dl.status === "downloading") && (
                              <button class="btn btn-sm btn-danger" onClick={() => void bridge.cancelDownload(dl.download_id)}>
                                ✕ Hủy
                              </button>
                            )}
                          </div>
                        </div>
                        <div style="height:6px;border-radius:4px;background:rgba(255,255,255,0.08);overflow:hidden;">
                          <div style={`height:100%;width:${Math.min(100, Math.max(0, dl.percent))}%;background:var(--accent);transition:width 0.15s;`} />
                        </div>
                        <div style="font-size:11px;color:var(--text-muted);">
                          {(dl.downloaded_bytes / (1024 * 1024)).toFixed(1)} MB
                          {dl.total_bytes ? ` / ${(dl.total_bytes / (1024 * 1024)).toFixed(1)} MB` : ""}
                          {dl.sha256_hex ? ` • SHA256: ${dl.sha256_hex.slice(0, 14)}…` : ""}
                          {dl.error ? ` • ⚠️ ${dl.error}` : ""}
                        </div>
                      </div>
                    ))}
                  </div>
                </div>
              )}

              <div class="card">
                <h3>⚙️ Quản lý Managed Sidecar (<code>llama-server</code>) &amp; Tải ONNX Embedding Cục bộ</h3>
                <p style="font-size:12.5px;color:var(--text-muted);margin-bottom:10px;">
                  Cài đặt 1-Click <code>llama-server</code> + tải model GGUF Tiếng Việt có thanh tiến trình và kiểm tra <strong>SHA-256 / ML-DSA-65</strong> (tự giải phóng RAM sau 10 phút không hoạt động).
                </p>
                <div class="grid-2">
                  <div class="card" style="padding:11px;display:flex;flex-direction:column;gap:8px;">
                    <div style="display:flex;justify-content:space-between;align-items:center;">
                      <strong>🚀 Managed llama-server</strong>
                      <span class={`chip ${hwBundle.sidecar?.running ? "chip-ok" : hwBundle.sidecar?.binary_installed ? "chip-violet" : "chip-warn"}`}>
                        {hwBundle.sidecar?.running
                          ? `Đang chạy (PID ${hwBundle.sidecar.pid})`
                          : hwBundle.sidecar?.binary_installed
                            ? "Sẵn sàng"
                            : "Chưa cài llama-server"}
                      </span>
                    </div>
                    {!hwBundle.sidecar?.binary_installed && hwBundle.llama_binary_spec && (
                      <div style="display:flex;flex-direction:column;gap:6px;padding:8px;border-radius:8px;background:rgba(124,58,237,0.08);border:1px solid var(--border);">
                        <div style="font-size:11.5px;color:var(--text-muted);">
                          Gói chính thức: <strong>{hwBundle.llama_binary_spec.platform_label}</strong> (~{hwBundle.llama_binary_spec.size_mb_approx} MB • {hwBundle.llama_binary_spec.version_tag})
                        </div>
                        <button
                          class="btn btn-sm btn-primary"
                          style="align-self:flex-start;"
                          disabled={artifactBusyId === "llama-server"}
                          onClick={async () => {
                            setArtifactBusyId("llama-server");
                            try {
                              const ev = await bridge.installLlamaServer(undefined, trackDownloadEvent);
                              trackDownloadEvent(ev);
                              setHwBundle(await bridge.getHardwareAndEngines());
                              notify(`✓ Đã cài đặt xong llama-server tại ${ev.local_path}!`);
                            } catch (e) {
                              notify(`Lỗi cài llama-server: ${e instanceof Error ? e.message : String(e)}`);
                            } finally {
                              setArtifactBusyId(null);
                            }
                          }}
                        >
                          {artifactBusyId === "llama-server" ? "Đang tải & giải nén..." : "⬇️ Cài llama-server 1-Click"}
                        </button>
                      </div>
                    )}
                    {hwBundle.sidecar?.running ? (
                      <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;">
                        <span style="font-size:12px;">Model: <strong>{hwBundle.sidecar.active_model_name}</strong> (:{hwBundle.sidecar.port})</span>
                        <button
                          class="btn btn-sm btn-danger"
                          onClick={async () => {
                            await bridge.sidecarStopLlama();
                            setHwBundle(await bridge.getHardwareAndEngines());
                            notify("⏹ Đã dừng llama-server & giải phóng RAM/VRAM.");
                          }}
                        >
                          ⏹ Dừng &amp; Giải phóng RAM
                        </button>
                      </div>
                    ) : (hwBundle.sidecar?.local_gguf_files || []).length > 0 ? (
                      <div style="display:flex;flex-direction:column;gap:6px;">
                        {(hwBundle.sidecar?.local_gguf_files || []).map((f) => (
                          <div key={f.path} style="display:flex;align-items:center;gap:8px;font-size:12px;">
                            <span style="flex:1;overflow:hidden;text-overflow:ellipsis;">{f.name} ({f.source})</span>
                            <button
                              class="btn btn-sm btn-primary"
                              onClick={async () => {
                                try {
                                  await bridge.sidecarStartLlama(f.path);
                                  setRuntime("llama_cpp");
                                  setModel(f.name);
                                  setHwBundle(await bridge.getHardwareAndEngines());
                                  notify(`✓ Đã khởi chạy llama-server với ${f.name}!`);
                                } catch (e) {
                                  notify(e instanceof Error ? e.message : String(e));
                                }
                              }}
                            >
                              ▶ Khởi chạy
                            </button>
                          </div>
                        ))}
                      </div>
                    ) : (
                      <div style="font-size:12px;color:var(--text-muted);">
                        Chưa có file <code>.gguf</code> cục bộ. Hãy tải từ Kho Model Nội Bộ ở trên hoặc chép vào <code>models/gguf/</code>.
                      </div>
                    )}
                  </div>

                  <div class="card" style="padding:11px;display:flex;flex-direction:column;gap:8px;">
                    <strong>🧬 Tải Gói ONNX Embedding (Cá nhân 100% Offline)</strong>
                    {hwBundle.embeddings.map((emb) => (
                      <div key={emb.id} style="display:flex;align-items:center;gap:8px;font-size:12px;">
                        <div style="flex:1;">
                          <strong>{emb.id}</strong> ({emb.dim}d • {emb.size_mb} MB)
                        </div>
                        <button
                          class="btn btn-sm btn-ok"
                          disabled={artifactBusyId === emb.id}
                          onClick={async () => {
                            setArtifactBusyId(emb.id);
                            try {
                              await bridge.downloadOnnxPreset(emb.id);
                              setHwBundle(await bridge.getHardwareAndEngines());
                              notify(`✓ Đã tải gói ONNX ${emb.id} thành công!`);
                            } catch (e) {
                              notify(`Lỗi tải ONNX: ${e instanceof Error ? e.message : String(e)}`);
                            } finally {
                              setArtifactBusyId(null);
                            }
                          }}
                        >
                          {artifactBusyId === emb.id ? "Đang tải..." : "⬇️ Tải ONNX"}
                        </button>
                      </div>
                    ))}
                  </div>
                </div>
              </div>

              {(hwBundle.gguf_catalog || []).length > 0 && (
                <div class="card">
                  <h3>⬇️ Tải 1-Click Model GGUF Tiếng Việt (Chạy 100% Offline qua <code>llama-server</code>)</h3>
                  <p style="font-size:12px;color:var(--text-muted);margin:4px 0 10px;">
                    Hỗ trợ tải trực tiếp có thanh tiến trình, nối tiếp khi rớt mạng (HTTP Range) và kiểm tra mã băm <strong>SHA-256</strong> tự động.
                  </p>
                  <div class="grid-2">
                    {(hwBundle.gguf_catalog || []).map((g) => {
                      const localMatch = (hwBundle.sidecar?.local_gguf_files || []).find((f) => f.name === g.filename);
                      return (
                        <div key={g.id} class="card" style="padding:11px;display:flex;flex-direction:column;gap:6px;">
                          <div style="display:flex;justify-content:space-between;gap:6px;">
                            <strong style="font-size:12.5px;">{g.name}</strong>
                            <span class="chip chip-violet">{g.quantization}</span>
                          </div>
                          <div style="font-size:11.5px;color:var(--text-muted);">{g.description}</div>
                          <div style="display:flex;gap:6px;flex-wrap:wrap;font-size:11px;">
                            <span class="chip">{g.size_gb} GB</span>
                            <span class="chip">RAM ≥{g.min_ram_gb}GB</span>
                            <span class="chip chip-ok">TV: {g.vietnamese_score}</span>
                            {g.supports_vision && <span class="chip chip-violet">👁️ Vision/OCR</span>}
                          </div>
                          <div style="display:flex;gap:6px;margin-top:4px;flex-wrap:wrap;">
                            {localMatch ? (
                              <button
                                class="btn btn-sm btn-ok"
                                onClick={async () => {
                                  try {
                                    await bridge.sidecarStartLlama(localMatch.path);
                                    setRuntime("llama_cpp");
                                    setModel(localMatch.name);
                                    setHwBundle(await bridge.getHardwareAndEngines());
                                    setTab("chat");
                                    notify(`✓ Đã bật llama-server với ${localMatch.name}!`);
                                  } catch (e) {
                                    notify(e instanceof Error ? e.message : String(e));
                                  }
                                }}
                              >
                                ✓ Đã tải — ▶ Khởi chạy ngay
                              </button>
                            ) : (
                              <button
                                class="btn btn-sm btn-primary"
                                disabled={artifactBusyId === g.id}
                                onClick={async () => {
                                  setArtifactBusyId(g.id);
                                  try {
                                    const ev = await bridge.downloadCuratedGguf(g.id, undefined, trackDownloadEvent);
                                    trackDownloadEvent(ev);
                                    setHwBundle(await bridge.getHardwareAndEngines());
                                    notify(`✓ Đã tải xong ${g.filename} (SHA256: ${ev.sha256_hex?.slice(0, 12)}…)`);
                                  } catch (e) {
                                    notify(`Lỗi tải GGUF: ${e instanceof Error ? e.message : String(e)}`);
                                  } finally {
                                    setArtifactBusyId(null);
                                  }
                                }}
                              >
                                {artifactBusyId === g.id ? "Đang tải..." : "⬇️ Tải 1-Click (.gguf)"}
                              </button>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>
              )}

              <div class="card">
                <h3>🇻🇳 Danh mục Mô hình Tiếng Việt Offline (Tương thích EvoNet-Studio / vietnamese-ai)</h3>
                <div class="grid-2" style="margin-top:10px;">
                  {hwBundle.models.map((m) => (
                    <div key={m.id} class="card" style="padding:12px;display:flex;flex-direction:column;gap:6px;">
                      <div style="display:flex;justify-content:space-between;gap:6px;">
                        <strong>{m.name}</strong>
                        <span class="chip chip-violet">{m.quantization}</span>
                      </div>
                      <div style="font-size:12px;color:var(--text-muted);">{m.description}</div>
                      <div style="display:flex;gap:6px;flex-wrap:wrap;font-size:11.5px;">
                        <span class="chip">{m.size_gb} GB</span>
                        <span class="chip">RAM ≥{m.min_ram_gb}GB</span>
                        <span class="chip chip-ok">TV: {m.vietnamese_score}</span>
                      </div>
                      <button
                        class="btn btn-sm btn-primary"
                        style="margin-top:4px;align-self:flex-start;"
                        onClick={() => {
                          setRuntime(m.runtime as "ollama" | "llama_cpp" | "apple_mlx");
                          setModel(m.id);
                          setTab("chat");
                          notify(`Đã chọn mô hình ${m.id} (${m.runtime})`);
                        }}
                      >
                        Chọn mô hình này
                      </button>
                    </div>
                  ))}
                </div>
              </div>
            </div>
          </div>
        )}

        {/* TAB 5: SETTINGS, SHORTCUTS & DECREE 13 DLP */}
        {tab === "settings" && (
          <div class="panel-scroll">
            <div class="panel-inner">
              <div class="card">
                <h3>⌨️ Phím tắt Toàn hệ thống (Quick Copilot trong Word, Outlook, Zalo)</h3>
                <p style="font-size:12.5px;color:var(--text-muted);margin-bottom:10px;">
                  Cơ chế chèn văn bản sử dụng Clipboard chuẩn Unicode dựng sẵn (NFC) + khôi phục clipboard gốc, tương thích 100% với Unikey / EVKey / OpenKey.
                </p>
                <div style="display:flex;gap:8px;align-items:center;flex-wrap:wrap;">
                  <input
                    class="input"
                    value={shortcutInput}
                    onInput={(e) => setShortcutInput((e.target as HTMLInputElement).value)}
                  />
                  <button class="btn btn-primary" onClick={() => void handleSaveShortcut()}>Lưu phím tắt</button>
                  <button class="btn" onClick={() => setShortcutInput("Ctrl+Space")}>Đặt Ctrl+Space</button>
                  <button class="btn" onClick={() => setShortcutInput("Alt+Space")}>Đặt Alt+Space (Khuyến nghị)</button>
                </div>
                {shortcutCheck?.has_conflict_warning && (
                  <div class="chip chip-warn" style="margin-top:10px;border-radius:9px;padding:8px 10px;white-space:normal;">
                    ⚠️ {shortcutCheck.warning_message}
                  </div>
                )}
              </div>

              <div class="card">
                <h3>🛡️ Kiểm thử Lá chắn DLP Nghị định 13/2023/NĐ-CP (Rust Edge Engine &lt;2ms)</h3>
                <textarea
                  class="textarea"
                  style="width:100%;margin-bottom:8px;"
                  rows={3}
                  placeholder="Nhập hoặc dán văn bản cần kiểm tra nhận diện CCCD, SĐT, Email, Số tài khoản, MST theo Nghị định 13..."
                  value={dlpSandboxText}
                  onInput={(e) => setDlpSandboxText((e.target as HTMLTextAreaElement).value)}
                />
                <button
                  class="btn btn-primary"
                  disabled={!dlpSandboxText.trim()}
                  onClick={async () => setDlpSandboxRes(await bridge.scanDlpPreview(dlpSandboxText, false))}
                >
                  Chạy quét PII
                </button>
                {dlpSandboxRes && (
                  <div class="card" style="margin-top:10px;padding:11px;">
                    <div><strong>Hành động:</strong> {dlpSandboxRes.action.toUpperCase()} • <strong>Số mục phát hiện:</strong> {dlpSandboxRes.total_matches}</div>
                    <div style="margin-top:6px;color:var(--ok);font-family:monospace;">{dlpSandboxRes.sanitized_text}</div>
                  </div>
                )}
              </div>

              <div class="card">
                <h3>🧩 Tích hợp trực tiếp MS Word / Outlook / Zalo Work (Office Bridge Cục bộ)</h3>
                <p style="font-size:12.5px;color:var(--text-muted);margin-bottom:10px;">
                  Kết nối trực tiếp Add-in <strong>MS Word / Outlook</strong> (giữ nguyên định dạng hành chính Nghị định 30/2020/NĐ-CP &amp; rà soát hợp đồng) và tiện ích <strong>Zalo Work</strong> (chặn lộ PII Nghị định 13 trước khi gửi) qua cầu nối loopback an toàn.
                </p>
                <div style="display:flex;gap:8px;flex-wrap:wrap;align-items:center;margin-bottom:8px;">
                  <span class={`chip ${officeBridge?.running ? "chip-ok" : "chip-warn"}`}>
                    {officeBridge?.running ? `● Đang chạy (${officeBridge.bind_url})` : "○ Đang khởi động 127.0.0.1:17425"}
                  </span>
                  <span class="chip chip-violet">MS Word • Outlook • Zalo Work</span>
                </div>
                {officeBridge && (
                  <div style="display:flex;gap:8px;align-items:center;flex-wrap:wrap;margin-bottom:8px;">
                    <input class="input" type="password" style="flex:1;min-width:220px;" value={officeBridge.token} readOnly />
                    <button
                      class="btn btn-sm btn-primary"
                      onClick={() => {
                        navigator.clipboard.writeText(officeBridge.token);
                        notify("✓ Đã sao chép Office Bridge Token (dán vào Word Add-in hoặc Zalo Work Extension)!");
                      }}
                    >
                      📋 Sao chép Token
                    </button>
                    <button
                      class="btn btn-sm"
                      onClick={async () => {
                        try {
                          const fresh = await bridge.rotateOfficeBridgeToken();
                          setOfficeBridge(fresh);
                          notify("✓ Đã xoay vòng (rotate) Office Bridge Token mới!");
                        } catch (e) {
                          notify(e instanceof Error ? e.message : String(e));
                        }
                      }}
                    >
                      🔄 Xoay vòng Token
                    </button>
                  </div>
                )}
                <div style="font-size:11.5px;color:var(--text-muted);">
                  Word/Outlook Manifest: <code>integrations/office-addin/manifest.xml</code> (hoặc <code>{officeBridge?.manifest_url || "http://127.0.0.1:17425/addin/manifest.xml"}</code>) • Zalo Work: nạp thư mục <code>integrations/zalo-work-extension/</code> trong Chrome/Edge/Cốc Cốc.
                </div>
              </div>

              <div class="card">
                <h3>🔄 Cập nhật Ứng dụng Ký số (Auto-Updater ↔ EvoNet Portal)</h3>
                <p style="font-size:12.5px;color:var(--text-muted);margin-bottom:10px;">
                  Tự động xác minh chữ ký số <strong>Tauri Minisign</strong> &amp; hậu lượng tử <strong>PQC ML-DSA-65 (FIPS 204)</strong> trực tiếp từ EvoNet Portal (hoặc máy chủ Air-Gapped của EvoNet-Studio Enterprise).
                </p>
                <div style="display:flex;gap:8px;align-items:center;flex-wrap:wrap;">
                  <button
                    class="btn btn-primary"
                    disabled={updateBusy}
                    onClick={async () => {
                      setUpdateBusy(true);
                      try {
                        const info = await bridge.checkDesktopUpdate();
                        setUpdateInfo(info);
                        notify(
                          info.update_available
                            ? `🔔 Có phiên bản mới v${info.latest_version}!`
                            : `✓ Đang ở bản mới nhất (v${info.current_version}).`
                        );
                      } catch (e) {
                        notify(`Lỗi kiểm tra cập nhật: ${e instanceof Error ? e.message : String(e)}`);
                      } finally {
                        setUpdateBusy(false);
                      }
                    }}
                  >
                    {updateBusy ? "Đang kiểm tra Portal..." : "🔍 Kiểm tra bản cập nhật"}
                  </button>
                  {updateInfo?.update_available && isTauriRuntime() && (
                    <button
                      class="btn btn-ok"
                      disabled={updateInstalling}
                      onClick={() => void handleInstallUpdate()}
                    >
                      {updateInstalling
                        ? updateProgress?.stage === "installing"
                          ? "Đang vá tại chỗ & khởi động lại..."
                          : updateProgress?.total
                            ? `Đang tải ${Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))}%...`
                            : "Đang tải & xác minh chữ ký..."
                        : `⬆️ Cập nhật tại chỗ v${updateInfo.latest_version} & Khởi động lại`}
                    </button>
                  )}
                </div>
                {updateInstalling && updateProgress && (
                  <div style="margin-top:8px;">
                    <div style="height:6px;border-radius:4px;background:rgba(148,163,184,0.2);overflow:hidden;">
                      <div
                        style={`height:100%;background:var(--ok);transition:width 0.2s;width:${
                          updateProgress.stage === "installing"
                            ? 100
                            : updateProgress.total
                              ? Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))
                              : 30
                        }%;`}
                      />
                    </div>
                  </div>
                )}
                {updateInfo && (
                  <div class="card" style="margin-top:10px;padding:10px;font-size:12px;display:flex;flex-direction:column;gap:5px;">
                    <div style="display:flex;gap:6px;flex-wrap:wrap;align-items:center;">
                      <span class="chip">Hiện tại: v{updateInfo.current_version}</span>
                      <span class={`chip ${updateInfo.update_available ? "chip-warn" : "chip-ok"}`}>
                        Mới nhất: v{updateInfo.latest_version}
                      </span>
                      <span class="chip">Target: {updateInfo.target}</span>
                      {updateInfo.pqc_verified && <span class="chip chip-ok">🛡️ PQC ML-DSA-65 ✓</span>}
                      <span class={`chip ${updateInfo.signing_ready ? "chip-ok" : "chip-violet"}`}>
                        {updateInfo.signing_ready ? "🔐 Signed Release" : "Dev Build"}
                      </span>
                    </div>
                    <div style="color:var(--text-muted);">{updateInfo.notes}</div>
                    {updateInfo.sha256 && (
                      <div style="font-family:monospace;font-size:11px;color:var(--text-muted);">
                        SHA-256: {updateInfo.sha256}
                      </div>
                    )}
                  </div>
                )}
              </div>

              <div class="card">
                <h3>🔒 Cô lập Hồ sơ (Dual-Profile Isolation) &amp; Remote Wipe</h3>
                <p style="font-size:12.5px;color:var(--text-muted);margin-bottom:10px;">
                  Hồ sơ hiện tại: <strong>{state?.active_profile_id || "personal"}</strong> • Mã thiết bị (Device Registry): <code>{state?.device_id || "-"}</code>. Dữ liệu Cá nhân và Doanh nghiệp lưu ở 2 cơ sở dữ liệu tách biệt hoàn toàn.
                </p>
                {state?.enterprise_connected ? (
                  <button
                    class="btn btn-danger"
                    onClick={async () => {
                      setState(await bridge.enterpriseDisconnect(true));
                      setBootstrap(null);
                      notify("✓ Đã đăng xuất Doanh nghiệp và xóa sạch cache cục bộ (Remote Wipe).");
                    }}
                  >
                    🗑️ Đăng xuất Doanh nghiệp &amp; Xóa sạch Cache công ty
                  </button>
                ) : (
                  <div style="display:flex;gap:8px;flex-wrap:wrap;">
                    <button class="btn btn-ok" onClick={() => setShowConnectModal(true)}>
                      🏢 Kết nối EvoNet-Studio Enterprise
                    </button>
                    <a
                      href="https://evonet-studio-portal.founder-27e.workers.dev/account?trial=1&source=desktop"
                      target="_blank"
                      rel="noopener noreferrer"
                      class="btn"
                      style="text-decoration:none;"
                    >
                      🎁 Dùng thử Studio Enterprise 14 ngày (Portal)
                    </a>
                  </div>
                )}
              </div>
            </div>
          </div>
        )}
      </main>

      {showConnectModal && (
        <EnterpriseConnectModal
          initialServerUrl={connectPrefillUrl}
          onClose={() => setShowConnectModal(false)}
          onConnected={async (boot) => {
            setBootstrap(boot);
            setShowConnectModal(false);
            await refreshAll();
            void runSilentUpdateCheck();
            notify(`✓ Đã kết nối 1-Click vào ${boot.organization} (${boot.tenants.length} kho RAG phòng ban)`);
          }}
        />
      )}
    </div>
  );
}
