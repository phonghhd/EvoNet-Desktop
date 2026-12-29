import { useEffect, useRef, useState } from "preact/hooks";
import { EnterpriseConnectModal } from "../../components/EnterpriseConnectModal";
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
  HardwareBundleResponse,
  LocalDocument,
  OfficeBridgeStatus,
  PromptItem,
  StudioArtifactsPayload,
  UpdateCheckResult,
} from "../../lib/types";
import { ChatTab } from "./tabs/ChatTab";
import { DocumentsTab } from "./tabs/DocumentsTab";
import { ModelsTab } from "./tabs/ModelsTab";
import { PromptsTab } from "./tabs/PromptsTab";
import { SettingsTab } from "./tabs/SettingsTab";
import { Sidebar } from "./tabs/Sidebar";
import { SolutionsTab } from "./tabs/SolutionsTab";
import { TopBar } from "./tabs/TopBar";
import type { ActiveTab, LiveToolEvent, LocalRuntime, UpdateProgress } from "./tabs/tabTypes";
import { VisionTab } from "./tabs/VisionTab";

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
  const [runtime, setRuntime] = useState<LocalRuntime>("ollama");
  const [model, setModel] = useState("qwen2.5:7b");
  const [enterpriseModel, setEnterpriseModel] = useState("");
  const [enableRag, setEnableRag] = useState(true);
  const [useMcpTools, setUseMcpTools] = useState(false);
  const [streaming, setStreaming] = useState(false);
  const [streamDraft, setStreamDraft] = useState("");
  const [streamCitations, setStreamCitations] = useState<Citation[]>([]);
  const [liveTools, setLiveTools] = useState<LiveToolEvent[]>([]);
  const [pendingHitls, setPendingHitls] = useState<LiveToolEvent[]>([]);
  const [dlpBanner, setDlpBanner] = useState<DlpScanResult | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const activeStreamIdRef = useRef<string | null>(null);
  const streamAbortRef = useRef<AbortController | null>(null);

  // Shell & modal state
  const [showConnectModal, setShowConnectModal] = useState(false);
  const [connectPrefillUrl, setConnectPrefillUrl] = useState<string | undefined>(undefined);
  const [studioArtifacts, setStudioArtifacts] = useState<StudioArtifactsPayload | null>(null);
  const [theme, setTheme] = useState<"dark" | "light">(() => {
    try {
      return localStorage.getItem("evonet_desktop_theme") === "light" ? "light" : "dark";
    } catch {
      return "dark";
    }
  });
  const [draggingFile, setDraggingFile] = useState(false);
  const [activeDownloads, setActiveDownloads] = useState<Record<string, DownloadProgressEvent>>({});
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);
  const [updateInstalling, setUpdateInstalling] = useState(false);
  const [updateProgress, setUpdateProgress] = useState<UpdateProgress | null>(null);
  const [updateBannerDismissed, setUpdateBannerDismissed] = useState(false);
  const [officeBridge, setOfficeBridge] = useState<OfficeBridgeStatus | null>(null);

  const trackDownloadEvent = (ev: DownloadProgressEvent) =>
    setActiveDownloads((prev) => ({ ...prev, [ev.download_id]: ev }));

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    try {
      localStorage.setItem("evonet_desktop_theme", theme);
    } catch {
      // ignore storage errors
    }
  }, [theme]);

  function notify(msg: string) {
    setToast(msg);
    setTimeout(() => setToast((cur) => (cur === msg ? null : cur)), 4500);
  }

  async function runSilentUpdateCheck() {
    try {
      const info = await bridge.checkDesktopUpdate();
      setUpdateInfo(info);
      if (info.update_available) setUpdateBannerDismissed(false);
    } catch {
      // Offline / unreachable: fail quietly in background
    }
  }

  async function handleInstallUpdate() {
    setUpdateInstalling(true);
    setUpdateProgress({ downloaded: 0, total: null, stage: "downloading" });
    try {
      const res = await bridge.installSignedUpdate((p) => setUpdateProgress(p), true);
      notify(res.message);
      if (!res.updated) setUpdateProgress(null);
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
        setMessages(await bridge.getMessages(sessList[0].id));
      }
    } catch (e) {
      notify(`Đang chạy chế độ giao diện độc lập (${e instanceof Error ? e.message : String(e)})`);
    }
  }

  useEffect(() => {
    void refreshAll();
    const initialUpdateTimer = setTimeout(() => void runSilentUpdateCheck(), 3000);
    const periodicUpdateTimer = setInterval(() => void runSilentUpdateCheck(), 6 * 60 * 60 * 1000);

    if (!isTauriRuntime()) {
      return () => {
        clearTimeout(initialUpdateTimer);
        clearInterval(periodicUpdateTimer);
      };
    }
    const cleanup: Array<() => void> = [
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
      cleanup.push(await listen("enterprise:prompt_connect", () => setShowConnectModal(true)));
      cleanup.push(
        await listen<{ action: string; server_url?: string; handoff_code?: string }>(
          "deeplink:action",
          async (e) => {
            if (e.payload?.action === "connect_enterprise" && e.payload.server_url) {
              setConnectPrefillUrl(e.payload.server_url);
              setShowConnectModal(true);
              notify(`Nhận liên kết 1-Click tới ${e.payload.server_url}`);
            } else if (e.payload?.action === "oidc_callback" && e.payload.handoff_code) {
              try {
                const boot = await bridge.enterpriseCompleteOidcHandoff(e.payload.handoff_code);
                setBootstrap(boot);
                setShowConnectModal(false);
                await refreshAll();
                void runSilentUpdateCheck();
                notify(`✓ Đăng nhập SSO thành công vào ${boot.organization}!`);
              } catch (err) {
                notify(`Lỗi hoàn tất OIDC callback: ${err instanceof Error ? err.message : String(err)}`);
              }
            }
          }
        )
      );
      cleanup.push(await listen<{ paths?: string[] }>("tauri://drag-enter", () => setDraggingFile(true)));
      cleanup.push(await listen("tauri://drag-leave", () => setDraggingFile(false)));
      cleanup.push(
        await listen<{ paths?: string[] }>("tauri://drag-drop", async (e) => {
          setDraggingFile(false);
          let added = 0;
          for (const fp of e.payload?.paths || []) {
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

  // Keep Enterprise model selection synced with bootstrap.models while preserving user choice
  useEffect(() => {
    const models = bootstrap?.models || [];
    if (models.length === 0) return;
    if (!enterpriseModel || !models.some((m) => m.id === enterpriseModel)) {
      const def = models.find((m) => m.default) || models[0];
      setEnterpriseModel(def.id);
    }
  }, [bootstrap, enterpriseModel]);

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
      setPendingHitls([]);
      const [sessList, docList, promptList] = await Promise.all([
        bridge.listSessions(),
        bridge.listLocalDocuments(),
        bridge.listPrompts(),
      ]);
      setSessions(sessList);
      setDocs(docList);
      setPrompts(promptList);
      if (sessList.length > 0) {
        setActiveSessionId(sessList[0].id);
        setMessages(await bridge.getMessages(sessList[0].id));
      }
      notify(
        target === "enterprise"
          ? "🏢 Đã chuyển sang chế độ Doanh nghiệp (EvoNet-Studio)"
          : "💻 Đã chuyển sang chế độ Cá nhân (100% Offline)"
      );
    } catch (e) {
      notify(`Lỗi chuyển chế độ: ${e instanceof Error ? e.message : String(e)}`);
    }
  }

  async function selectSession(id: string) {
    setActiveSessionId(id);
    setPendingHitls([]);
    setMessages(await bridge.getMessages(id));
    setTab("chat");
  }

  async function handleNewSession() {
    const chosenModel =
      state?.mode === "enterprise"
        ? enterpriseModel || bootstrap?.models?.[0]?.id || "micro-core-edge"
        : model;
    const sess = await bridge.createSession("Cuộc trò chuyện mới", chosenModel);
    setSessions((prev) => [sess, ...prev]);
    setActiveSessionId(sess.id);
    setMessages([]);
    setPendingHitls([]);
    setTab("chat");
  }

  async function handleCancelStream() {
    const sid = activeStreamIdRef.current;
    streamAbortRef.current?.abort();
    if (sid) {
      await bridge.cancelChatStream(sid).catch(() => {});
    }
    notify("⏹ Đã dừng phản hồi AI.");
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
        ? enterpriseModel || bootstrap?.models?.[0]?.id || "micro-core-edge"
        : model;
    if (!sid) {
      const created = await bridge.createSession("Cuộc trò chuyện mới", chosenModel);
      sid = created.id;
      setActiveSessionId(sid);
      setSessions((prev) => [created, ...prev]);
    }

    const streamId = `stream-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
    const controller = new AbortController();
    activeStreamIdRef.current = streamId;
    streamAbortRef.current = controller;

    setInput("");
    setStreaming(true);
    setStreamDraft("");
    setStreamCitations([]);
    setLiveTools([]);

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
          streamId,
          sessionId: sid,
          message: text,
          runtime,
          model: chosenModel,
          enableRag,
          useMcpTools: state?.mode === "enterprise" && useMcpTools,
          signal: controller.signal,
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
            const hitlItem: LiveToolEvent = {
              kind: "hitl_pending",
              toolName: ev.tool_name,
              approvalId: ev.approval_id,
              reason: ev.reason,
              payload: ev.arguments,
            };
            setLiveTools((prev) => [...prev, hitlItem]);
            setPendingHitls((prev) =>
              prev.some((x) => x.approvalId && x.approvalId === ev.approval_id) ? prev : [...prev, hitlItem]
            );
          } else if (ev.type === "error") {
            notify(ev.message);
            if (ev.remote_wipe) {
              setBootstrap(null);
              void refreshAll();
            }
          }
        }
      );
      setMessages(await bridge.getMessages(sid));
      setSessions(await bridge.listSessions());
    } catch (e) {
      if (!controller.signal.aborted) {
        notify(`Lỗi phản hồi AI: ${e instanceof Error ? e.message : String(e)}`);
      }
    } finally {
      activeStreamIdRef.current = null;
      streamAbortRef.current = null;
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

  const isEnt = state?.mode === "enterprise";
  const activeTenantName =
    bootstrap?.tenants.find((t) => t.tenant_id === state?.active_tenant_id)?.name || null;

  return (
    <div class="desktop-shell">
      <Sidebar
        tab={tab}
        isEnt={isEnt}
        state={state}
        bootstrap={bootstrap}
        hwBundle={hwBundle}
        docsCount={docs.length}
        promptsCount={prompts.length}
        sessions={sessions}
        activeSessionId={activeSessionId}
        onSelectTab={setTab}
        onModeSwitch={handleModeSwitch}
        onNewSession={handleNewSession}
        onSelectSession={selectSession}
        onDeleteSession={handleDeleteSession}
        onOpenConnectModal={() => setShowConnectModal(true)}
      />

      <main class="stage">
        <TopBar
          isEnt={isEnt}
          state={state}
          bootstrap={bootstrap}
          hwBundle={hwBundle}
          docsCount={docs.length}
          runtime={runtime}
          model={model}
          enterpriseModel={enterpriseModel}
          enableRag={enableRag}
          useMcpTools={useMcpTools}
          toast={toast}
          theme={theme}
          draggingFile={draggingFile}
          updateInfo={updateInfo}
          updateInstalling={updateInstalling}
          updateProgress={updateProgress}
          updateBannerDismissed={updateBannerDismissed}
          onStateChange={setState}
          onRuntimeChange={setRuntime}
          onModelChange={setModel}
          onEnterpriseModelChange={setEnterpriseModel}
          onEnableRagChange={setEnableRag}
          onUseMcpToolsChange={setUseMcpTools}
          onThemeToggle={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
          onInstallUpdate={handleInstallUpdate}
          onDismissUpdateBanner={() => setUpdateBannerDismissed(true)}
          onSelectTab={setTab}
        />

        {tab === "chat" && (
          <ChatTab
            isEnt={isEnt}
            state={state}
            bootstrap={bootstrap}
            model={isEnt ? enterpriseModel || bootstrap?.models?.[0]?.id || "micro-core-edge" : model}
            messages={messages}
            prompts={prompts}
            input={input}
            streaming={streaming}
            streamDraft={streamDraft}
            streamCitations={streamCitations}
            liveTools={liveTools}
            pendingHitls={pendingHitls}
            dlpBanner={dlpBanner}
            onInputChange={setInput}
            onSend={handleSend}
            onCancelStream={handleCancelStream}
            onIngestDialog={handleIngestDialog}
            onSelectTab={setTab}
            onOpenConnectModal={() => setShowConnectModal(true)}
            onResolveHitl={(approvalId) =>
              setPendingHitls((prev) => prev.filter((x) => x.approvalId !== approvalId))
            }
            notify={notify}
          />
        )}

        {tab === "rag" && (
          <DocumentsTab
            docs={docs}
            isEnt={isEnt}
            activeTenantName={activeTenantName}
            draggingFile={draggingFile}
            onDocsChange={setDocs}
            onIngestDialog={handleIngestDialog}
            notify={notify}
          />
        )}

        {tab === "solutions" && (
          <SolutionsTab isEnt={isEnt} ocrCapabilities={hwBundle?.ocr_capabilities} notify={notify} />
        )}

        {tab === "vision" && (
          <VisionTab ocrCapabilities={hwBundle?.ocr_capabilities} notify={notify} />
        )}

        {tab === "prompts" && (
          <PromptsTab
            prompts={prompts}
            onPromptCreated={(saved) => setPrompts((prev) => [saved, ...prev])}
            onUsePrompt={(content) => {
              setInput(content);
              setTab("chat");
            }}
            notify={notify}
          />
        )}

        {tab === "models" && hwBundle && (
          <ModelsTab
            state={state}
            hwBundle={hwBundle}
            studioArtifacts={studioArtifacts}
            activeDownloads={activeDownloads}
            onHwBundleChange={setHwBundle}
            onStudioArtifactsChange={setStudioArtifacts}
            onTrackDownload={trackDownloadEvent}
            onSelectModel={(nextRuntime, nextModel, goChat) => {
              setRuntime(nextRuntime);
              setModel(nextModel);
              if (goChat) setTab("chat");
            }}
            notify={notify}
          />
        )}

        {tab === "settings" && (
          <SettingsTab
            state={state}
            theme={theme}
            officeBridge={officeBridge}
            updateInfo={updateInfo}
            updateInstalling={updateInstalling}
            updateProgress={updateProgress}
            onThemeToggle={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
            onStateChange={setState}
            onOfficeBridgeChange={setOfficeBridge}
            onUpdateInfoChange={setUpdateInfo}
            onInstallUpdate={handleInstallUpdate}
            onEnterpriseDisconnected={(nextState) => {
              setState(nextState);
              setBootstrap(null);
              setStudioArtifacts(null);
            }}
            onOpenConnectModal={() => setShowConnectModal(true)}
            notify={notify}
          />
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
