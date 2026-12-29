/**
 * Universal IPC / Dev-Bridge Transport Layer.
 *
 * Inside Tauri v2 Desktop: invokes native Rust commands directly (Zero-Token-in-WebView).
 * Inside a regular Browser (`npm run dev` + `cargo run -p evonet-dev-server`): seamlessly talks
 * to http://127.0.0.1:17420 for rapid UI development and QA without requiring WebKitGTK.
 */

import type {
  AppMode,
  AppStateSummary,
  ArtifactDownloadResult,
  BootstrapPayload,
  ChatMessage,
  ChatSession,
  ChatStreamEvent,
  DlpScanResult,
  DownloadProgressEvent,
  DpoFeedbackPayload,
  DpoFeedbackResult,
  DpoFlushResult,
  DpoOutboxStatus,
  EnterpriseConnectInfo,
  ExtractResponse,
  HardwareBundleResponse,
  LegalReviewResult,
  LocalDocument,
  OcrCapabilities,
  OcrResult,
  OfficeBridgeStatus,
  PqcPinStatus,
  PromptItem,
  QuickActionPreset,
  RagSearchHit,
  ShortcutCheckResult,
  SidecarStatus,
  StudioArtifactsPayload,
  UpdateCheckResult,
} from "./types";

const DEV_BRIDGE = "http://127.0.0.1:17420";
const DEV_TOKEN_SESSION_KEY = "evonet_dev_token";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function getDevBridgeToken(): string {
  if (typeof window === "undefined") return "";
  try {
    const hash = window.location.hash || "";
    const m = hash.match(/(?:^#|&)dev_token=([^&]+)/);
    if (m && m[1]) {
      const parsed = decodeURIComponent(m[1]).trim();
      if (parsed) {
        sessionStorage.setItem(DEV_TOKEN_SESSION_KEY, parsed);
        const cleaned = hash.replace(/(?:^#|&)dev_token=[^&]+/, "").replace(/^&/, "#");
        window.history.replaceState(null, "", window.location.pathname + window.location.search + (cleaned === "#" ? "" : cleaned));
        return parsed;
      }
    }
  } catch {
    // ignore storage/history errors
  }
  const winTok = (window as unknown as { __EVONET_DEV_TOKEN__?: string }).__EVONET_DEV_TOKEN__;
  if (typeof winTok === "string" && winTok.trim()) {
    return winTok.trim();
  }
  try {
    return (sessionStorage.getItem(DEV_TOKEN_SESSION_KEY) || "").trim();
  } catch {
    return "";
  }
}

function devAuthHeaders(): Record<string, string> {
  const tok = getDevBridgeToken();
  return tok ? { "X-EvoNet-Dev-Token": tok } : {};
}

async function tauriInvoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

async function httpJson<T>(path: string, init?: RequestInit): Promise<T> {
  const resp = await fetch(`${DEV_BRIDGE}${path}`, {
    ...init,
    headers: {
      "Content-Type": "application/json",
      ...devAuthHeaders(),
      ...(init?.headers || {}),
    },
  });
  const data = await resp.json().catch(() => ({}));
  if (!resp.ok) {
    throw new Error(data.error || data.detail || `HTTP ${resp.status}`);
  }
  return data as T;
}

export const bridge = {
  getAppState(): Promise<AppStateSummary> {
    return isTauriRuntime() ? tauriInvoke("get_app_state") : httpJson("/api/state");
  },

  switchMode(mode: AppMode): Promise<AppStateSummary> {
    return isTauriRuntime()
      ? tauriInvoke("switch_app_mode", { mode })
      : httpJson("/api/mode", { method: "POST", body: JSON.stringify({ mode }) });
  },

  selectTenant(tenantId: string | null): Promise<AppStateSummary> {
    return isTauriRuntime()
      ? tauriInvoke("select_enterprise_tenant", { tenantId })
      : httpJson("/api/tenant", { method: "POST", body: JSON.stringify({ tenant_id: tenantId }) });
  },

  getHardwareAndEngines(): Promise<HardwareBundleResponse> {
    return isTauriRuntime() ? tauriInvoke("get_hardware_and_engines") : httpJson("/api/hardware");
  },

  listSessions(): Promise<ChatSession[]> {
    return isTauriRuntime() ? tauriInvoke("list_sessions") : httpJson("/api/sessions");
  },

  createSession(title: string, model: string): Promise<ChatSession> {
    return isTauriRuntime()
      ? tauriInvoke("create_session", { title, model })
      : httpJson("/api/sessions", { method: "POST", body: JSON.stringify({ title, model }) });
  },

  deleteSession(sessionId: string): Promise<boolean> {
    return isTauriRuntime()
      ? tauriInvoke("delete_session", { sessionId })
      : httpJson<{ deleted: boolean }>(`/api/sessions/${sessionId}`, { method: "DELETE" }).then((r) => r.deleted);
  },

  getMessages(sessionId: string): Promise<ChatMessage[]> {
    return isTauriRuntime()
      ? tauriInvoke("get_session_messages", { sessionId })
      : httpJson(`/api/sessions/${sessionId}/messages`);
  },

  async streamChat(
    params: {
      streamId?: string;
      sessionId: string;
      message: string;
      runtime: string;
      model: string;
      enableRag: boolean;
      useMcpTools: boolean;
      signal?: AbortSignal;
    },
    onEvent: (ev: ChatStreamEvent) => void
  ): Promise<void> {
    const streamId = params.streamId || `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
    if (isTauriRuntime()) {
      const { listen } = await import("@tauri-apps/api/event");
      const unlisten = await listen<{ stream_id: string; event: ChatStreamEvent }>("chat:stream", (e) => {
        if (e.payload?.stream_id === streamId) {
          onEvent(e.payload.event);
        }
      });
      try {
        await tauriInvoke("send_chat_message", {
          streamId,
          sessionId: params.sessionId,
          message: params.message,
          runtime: params.runtime,
          model: params.model,
          enableRag: params.enableRag,
          useMcpTools: params.useMcpTools,
        });
      } finally {
        unlisten();
      }
      return;
    }

    let resp: Response;
    try {
      resp = await fetch(`${DEV_BRIDGE}/api/chat/stream`, {
        method: "POST",
        signal: params.signal,
        headers: {
          "Content-Type": "application/json",
          ...devAuthHeaders(),
        },
        body: JSON.stringify({
          stream_id: streamId,
          session_id: params.sessionId,
          message: params.message,
          runtime: params.runtime,
          model: params.model,
          enable_rag: params.enableRag,
          use_mcp_tools: params.useMcpTools,
        }),
      });
    } catch (e) {
      if (params.signal?.aborted) return;
      throw e;
    }
    if (!resp.ok || !resp.body) {
      throw new Error(`Stream error HTTP ${resp.status}`);
    }
    const reader = resp.body.getReader();
    const decoder = new TextDecoder();
    let buf = "";
    try {
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        buf += decoder.decode(value, { stream: true });
        const lines = buf.split("\n");
        buf = lines.pop() ?? "";
        for (const raw of lines) {
          const line = raw.trim();
          if (!line.startsWith("data:")) continue;
          const json = line.slice(5).trim();
          if (!json) continue;
          try {
            onEvent(JSON.parse(json) as ChatStreamEvent);
          } catch {
            // ignore keepalive frames
          }
        }
      }
    } catch (e) {
      if (params.signal?.aborted) return;
      throw e;
    }
  },

  cancelChatStream(streamId: string): Promise<boolean> {
    return isTauriRuntime()
      ? tauriInvoke("cancel_chat_stream", { streamId })
      : httpJson<{ cancelled: boolean }>("/api/chat/cancel", {
          method: "POST",
          body: JSON.stringify({ stream_id: streamId }),
        }).then((r) => r.cancelled);
  },

  async pickAndIngestLocalFiles(): Promise<LocalDocument[]> {
    if (!isTauriRuntime()) {
      throw new Error("Hãy nhập đường dẫn tệp cục bộ hoặc chạy trong ứng dụng Tauri Desktop để mở hộp thoại chọn tệp.");
    }
    const { open } = await import("@tauri-apps/plugin-dialog");
    const selected = await open({
      multiple: true,
      filters: [
        {
          name: "Tài liệu & Ảnh Scan OCR (PDF, Word, Excel, Ảnh)",
          extensions: ["pdf", "docx", "xlsx", "xls", "ods", "csv", "txt", "md", "png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff"],
        },
      ],
    });
    if (!selected) return [];
    const paths = Array.isArray(selected) ? selected : [selected];
    const results: LocalDocument[] = [];
    for (const p of paths) {
      if (typeof p === "string") {
        results.push(await this.ingestLocalFilePath(p));
      }
    }
    return results;
  },

  ingestLocalFilePath(path: string): Promise<LocalDocument> {
    return isTauriRuntime()
      ? tauriInvoke("ingest_local_file", { path })
      : httpJson("/api/documents/ingest-path", { method: "POST", body: JSON.stringify({ path }) });
  },

  listLocalDocuments(): Promise<LocalDocument[]> {
    return isTauriRuntime() ? tauriInvoke("list_local_documents") : httpJson("/api/documents");
  },

  deleteLocalDocument(docId: string): Promise<boolean> {
    return isTauriRuntime()
      ? tauriInvoke("delete_local_document", { docId })
      : httpJson<{ deleted: boolean }>(`/api/documents/${docId}`, { method: "DELETE" }).then((r) => r.deleted);
  },

  searchLocalRag(query: string, topK = 5): Promise<RagSearchHit[]> {
    return isTauriRuntime()
      ? tauriInvoke("search_local_rag", { query, topK })
      : httpJson("/api/rag/search", { method: "POST", body: JSON.stringify({ query, top_k: topK }) });
  },

  listPrompts(): Promise<PromptItem[]> {
    return isTauriRuntime() ? tauriInvoke("list_prompts") : httpJson("/api/prompts");
  },

  savePersonalPrompt(item: PromptItem): Promise<PromptItem> {
    return isTauriRuntime()
      ? tauriInvoke("save_personal_prompt", { item })
      : httpJson("/api/prompts", { method: "POST", body: JSON.stringify(item) });
  },

  scanDlpPreview(text: string, reversible = false): Promise<DlpScanResult> {
    return isTauriRuntime()
      ? tauriInvoke("scan_dlp_preview", { text, reversible })
      : httpJson("/api/dlp/scan", { method: "POST", body: JSON.stringify({ text, reversible }) });
  },

  getQuickPresets(activeApp: string): Promise<QuickActionPreset[]> {
    return isTauriRuntime()
      ? tauriInvoke("get_quick_presets", { activeApp })
      : httpJson(`/api/quickbar/presets?app=${encodeURIComponent(activeApp)}`);
  },

  async applyQuickResult(text: string, mode: "replace" | "insert_below" | "copy_only"): Promise<void> {
    if (isTauriRuntime()) {
      await tauriInvoke("quickbar_apply_result", { text, mode });
    } else if (navigator.clipboard) {
      await navigator.clipboard.writeText(text);
    }
  },

  async hideQuickbar(): Promise<void> {
    if (isTauriRuntime()) {
      await tauriInvoke("quickbar_hide");
    }
  },

  updateShortcut(shortcut: string): Promise<ShortcutCheckResult> {
    return isTauriRuntime()
      ? tauriInvoke("update_global_shortcut", { shortcut })
      : httpJson("/api/settings/shortcut", { method: "POST", body: JSON.stringify({ shortcut }) });
  },

  enterpriseConnectInfo(serverUrl: string): Promise<EnterpriseConnectInfo> {
    return isTauriRuntime()
      ? tauriInvoke("enterprise_connect_info", { serverUrl })
      : httpJson(`/api/enterprise/connect-info?server_url=${encodeURIComponent(serverUrl)}`);
  },

  enterpriseLoginPassword(
    serverUrl: string,
    username: string,
    password: string,
    totpCode?: string
  ): Promise<BootstrapPayload> {
    return isTauriRuntime()
      ? tauriInvoke("enterprise_login_password", {
          serverUrl,
          username,
          password,
          totpCode: totpCode || null,
        })
      : httpJson("/api/enterprise/login", {
          method: "POST",
          body: JSON.stringify({
            server_url: serverUrl,
            username,
            password,
            totp_code: totpCode || null,
          }),
        });
  },

  enterpriseLoginOidc(serverUrl: string): Promise<BootstrapPayload> {
    if (!isTauriRuntime()) {
      return Promise.reject(new Error("1-Click OIDC Loopback SSO yêu cầu chạy trong ứng dụng EvoNet Desktop (Tauri)."));
    }
    return tauriInvoke("enterprise_login_oidc", { serverUrl });
  },

  enterpriseCompleteOidcHandoff(handoffCode: string): Promise<BootstrapPayload> {
    if (!isTauriRuntime()) {
      return Promise.reject(new Error("OIDC Deep-Link Callback yêu cầu chạy trong ứng dụng EvoNet Desktop (Tauri)."));
    }
    return tauriInvoke("enterprise_complete_oidc_handoff", { handoffCode });
  },

  enterpriseBootstrap(): Promise<BootstrapPayload> {
    return isTauriRuntime() ? tauriInvoke("enterprise_get_bootstrap") : httpJson("/api/enterprise/bootstrap");
  },

  enterpriseDisconnect(wipeCache = true): Promise<AppStateSummary> {
    return isTauriRuntime()
      ? tauriInvoke("enterprise_disconnect", { wipeCache })
      : httpJson("/api/enterprise/disconnect", { method: "POST", body: JSON.stringify({ wipe_cache: wipeCache }) });
  },

  decideMcpApproval(approvalId: string, approve: boolean, reason = ""): Promise<unknown> {
    if (!isTauriRuntime()) {
      return Promise.reject(new Error("Phê duyệt MCP HITL yêu cầu kết nối Enterprise Tauri."));
    }
    return tauriInvoke("enterprise_decide_mcp_approval", { approvalId, approve, reason });
  },

  submitDpoFeedback(messageId: string | null, payload: DpoFeedbackPayload): Promise<DpoFeedbackResult> {
    return isTauriRuntime()
      ? tauriInvoke("submit_dpo_feedback", { messageId, payload })
      : httpJson("/api/feedback", {
          method: "POST",
          body: JSON.stringify({ message_id: messageId, ...payload }),
        });
  },

  enterpriseListArtifacts(): Promise<StudioArtifactsPayload> {
    return isTauriRuntime()
      ? tauriInvoke("enterprise_list_artifacts")
      : httpJson("/api/enterprise/artifacts");
  },

  enterpriseSyncOnnxBundle(presetId: string): Promise<ArtifactDownloadResult> {
    return isTauriRuntime()
      ? tauriInvoke("enterprise_sync_onnx_bundle", { presetId })
      : httpJson("/api/enterprise/artifacts/sync-onnx", {
          method: "POST",
          body: JSON.stringify({ artifact_id: presetId }),
        });
  },

  async enterpriseDownloadGgufModel(
    artifactId: string,
    onProgress?: (ev: DownloadProgressEvent) => void
  ): Promise<DownloadProgressEvent> {
    if (isTauriRuntime()) {
      const { listen } = await import("@tauri-apps/api/event");
      const downloadId = `ent-gguf-${Date.now()}`;
      const unlisten = await listen<DownloadProgressEvent>("download:progress", (e) => {
        if (e.payload?.download_id === downloadId && onProgress) {
          onProgress(e.payload);
        }
      });
      try {
        return await tauriInvoke<DownloadProgressEvent>("enterprise_download_gguf_model", {
          artifactId,
          downloadId,
        });
      } finally {
        unlisten();
      }
    }
    return httpJson("/api/enterprise/artifacts/download-gguf", {
      method: "POST",
      body: JSON.stringify({ artifact_id: artifactId }),
    });
  },

  sidecarStartLlama(modelPath: string, ctxSize = 4096, gpuLayers = -1): Promise<SidecarStatus> {
    return isTauriRuntime()
      ? tauriInvoke("sidecar_start_llama", { modelPath, ctxSize, gpuLayers })
      : httpJson("/api/sidecar/start", {
          method: "POST",
          body: JSON.stringify({ model_path: modelPath, ctx_size: ctxSize, gpu_layers: gpuLayers }),
        });
  },

  sidecarStopLlama(): Promise<SidecarStatus> {
    return isTauriRuntime()
      ? tauriInvoke("sidecar_stop_llama")
      : httpJson("/api/sidecar/stop", { method: "POST" });
  },

  downloadOnnxPreset(presetId: string): Promise<HardwareBundleResponse["embedding_status"]> {
    return isTauriRuntime()
      ? tauriInvoke("download_onnx_embedding_preset", { presetId })
      : httpJson("/api/embeddings/download", {
          method: "POST",
          body: JSON.stringify({ preset_id: presetId }),
        });
  },

  reviewVnContract(params: {
    text?: string;
    filePath?: string;
    contractType?: string;
  }): Promise<LegalReviewResult> {
    return isTauriRuntime()
      ? tauriInvoke("solution_review_vn_contract", {
          text: params.text || null,
          filePath: params.filePath || null,
          contractType: params.contractType || "tu_dong",
        })
      : httpJson("/api/solutions/legal-review", {
          method: "POST",
          body: JSON.stringify({
            text: params.text || null,
            file_path: params.filePath || null,
            contract_type: params.contractType || "tu_dong",
          }),
        });
  },

  extractVnDocument(params: {
    text?: string;
    filePath?: string;
    preset?: string;
  }): Promise<ExtractResponse> {
    return isTauriRuntime()
      ? tauriInvoke("solution_extract_vn_document", {
          text: params.text || null,
          filePath: params.filePath || null,
          preset: params.preset || "hoa_don",
        })
      : httpJson("/api/solutions/extract", {
          method: "POST",
          body: JSON.stringify({
            text: params.text || null,
            file_path: params.filePath || null,
            preset: params.preset || "hoa_don",
          }),
        });
  },

  // ------------------------------------------------------------------
  // Wave 2: 1-Click Model Hub, Vietnamese OCR & Signed Auto-Updater
  // ------------------------------------------------------------------
  async pickSolutionFile(): Promise<string | null> {
    if (!isTauriRuntime()) {
      throw new Error("Hãy nhập đường dẫn tệp cục bộ hoặc chạy trong ứng dụng Tauri Desktop để mở hộp thoại chọn tệp.");
    }
    const { open } = await import("@tauri-apps/plugin-dialog");
    const selected = await open({
      multiple: false,
      filters: [
        {
          name: "Hợp đồng, Hóa đơn & Ảnh Scan (PDF, Ảnh, Word, Excel)",
          extensions: ["pdf", "png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "docx", "xlsx", "xls", "txt"],
        },
      ],
    });
    if (!selected) return null;
    return Array.isArray(selected) ? (selected[0] ?? null) : selected;
  },

  listDownloadTasks(): Promise<DownloadProgressEvent[]> {
    return isTauriRuntime() ? tauriInvoke("list_download_tasks") : httpJson("/api/downloads");
  },

  cancelDownload(downloadId: string): Promise<boolean> {
    return isTauriRuntime()
      ? tauriInvoke("cancel_download_task", { downloadId })
      : httpJson<{ cancelled: boolean }>("/api/downloads/cancel", {
          method: "POST",
          body: JSON.stringify({ download_id: downloadId }),
        }).then((r) => r.cancelled);
  },

  async installLlamaServer(
    opts?: { customUrl?: string; expectedSha256?: string },
    onProgress?: (ev: DownloadProgressEvent) => void
  ): Promise<DownloadProgressEvent> {
    const downloadId = `llama-bin-${Date.now()}`;
    if (isTauriRuntime()) {
      const { listen } = await import("@tauri-apps/api/event");
      const unlisten = await listen<DownloadProgressEvent>("download:progress", (e) => {
        if (e.payload?.download_id === downloadId && onProgress) {
          onProgress(e.payload);
        }
      });
      try {
        return await tauriInvoke<DownloadProgressEvent>("install_llama_server_sidecar", {
          downloadId,
          customUrl: opts?.customUrl || null,
          expectedSha256: opts?.expectedSha256 || null,
        });
      } finally {
        unlisten();
      }
    }
    return httpJson("/api/model-hub/install-llama", {
      method: "POST",
      body: JSON.stringify({
        download_id: downloadId,
        custom_url: opts?.customUrl || null,
        expected_sha256: opts?.expectedSha256 || null,
      }),
    });
  },

  async downloadCuratedGguf(
    specId: string,
    opts?: { customUrl?: string; customFilename?: string; expectedSha256?: string },
    onProgress?: (ev: DownloadProgressEvent) => void
  ): Promise<DownloadProgressEvent> {
    const downloadId = `gguf-${specId}-${Date.now()}`;
    if (isTauriRuntime()) {
      const { listen } = await import("@tauri-apps/api/event");
      const unlisten = await listen<DownloadProgressEvent>("download:progress", (e) => {
        if (e.payload?.download_id === downloadId && onProgress) {
          onProgress(e.payload);
        }
      });
      try {
        return await tauriInvoke<DownloadProgressEvent>("download_curated_gguf", {
          specId,
          downloadId,
          customUrl: opts?.customUrl || null,
          customFilename: opts?.customFilename || null,
          expectedSha256: opts?.expectedSha256 || null,
        });
      } finally {
        unlisten();
      }
    }
    return httpJson("/api/model-hub/download-gguf", {
      method: "POST",
      body: JSON.stringify({
        spec_id: specId,
        download_id: downloadId,
        custom_url: opts?.customUrl || null,
        custom_filename: opts?.customFilename || null,
        expected_sha256: opts?.expectedSha256 || null,
      }),
    });
  },

  getOcrCapabilities(): Promise<OcrCapabilities> {
    return isTauriRuntime() ? tauriInvoke("get_ocr_capabilities") : httpJson("/api/ocr/capabilities");
  },

  ocrDocumentFile(path: string, preferredEngine?: string): Promise<OcrResult> {
    return isTauriRuntime()
      ? tauriInvoke("ocr_document_file", { path, preferredEngine: preferredEngine || null })
      : httpJson("/api/ocr/extract", {
          method: "POST",
          body: JSON.stringify({ path, preferred_engine: preferredEngine || null }),
        });
  },

  visionAnalyzeDocument(
    path: string,
    autoDeskew = true,
    maskVisualPii = false
  ): Promise<Record<string, unknown>> {
    return isTauriRuntime()
      ? tauriInvoke("vision_analyze_document", { path, autoDeskew, maskVisualPii })
      : httpJson("/api/vision/analyze", {
          method: "POST",
          body: JSON.stringify({ path, auto_deskew: autoDeskew, mask_visual_pii: maskVisualPii }),
        });
  },

  visionRedactImagePii(
    path: string,
    opts?: {
      maskFaces?: boolean;
      maskStamps?: boolean;
      maskSignatures?: boolean;
      maskQr?: boolean;
      method?: "pixelate" | "gaussian" | "box";
    }
  ): Promise<Record<string, unknown>> {
    const maskFaces = opts?.maskFaces ?? true;
    const maskStamps = opts?.maskStamps ?? true;
    const maskSignatures = opts?.maskSignatures ?? true;
    const maskQr = opts?.maskQr ?? false;
    const method = opts?.method ?? "pixelate";
    return isTauriRuntime()
      ? tauriInvoke("vision_redact_image_pii", {
          path,
          maskFaces,
          maskStamps,
          maskSignatures,
          maskQr,
          method,
        })
      : httpJson("/api/vision/redact-pii", {
          method: "POST",
          body: JSON.stringify({
            path,
            mask_faces: maskFaces,
            mask_stamps: maskStamps,
            mask_signatures: maskSignatures,
            mask_qr: maskQr,
            method,
          }),
        });
  },

  checkDesktopUpdate(): Promise<UpdateCheckResult> {
    return isTauriRuntime() ? tauriInvoke("check_desktop_update") : httpJson("/api/updater/check");
  },

  async installSignedUpdate(
    onProgress?: (p: { downloaded: number; total?: number | null; stage?: string }) => void,
    autoRestart = true
  ): Promise<{ updated: boolean; restarting?: boolean; version?: string; source?: string; message: string }> {
    if (!isTauriRuntime()) {
      throw new Error("Tự động cập nhật ký số chỉ chạy trong ứng dụng EvoNet Desktop (Tauri).");
    }
    const { listen } = await import("@tauri-apps/api/event");
    const unlisten = await listen<{ downloaded: number; total?: number | null; stage?: string }>("updater:progress", (e) => {
      if (e.payload && onProgress) onProgress(e.payload);
    });
    try {
      return await tauriInvoke("install_signed_update", { autoRestart });
    } finally {
      unlisten();
    }
  },

  getOfficeBridgeStatus(): Promise<OfficeBridgeStatus> {
    return isTauriRuntime()
      ? tauriInvoke("get_office_bridge_status")
      : httpJson("/api/office-bridge/status");
  },

  rotateOfficeBridgeToken(): Promise<OfficeBridgeStatus> {
    return isTauriRuntime()
      ? tauriInvoke("rotate_office_bridge_token")
      : httpJson("/api/office-bridge/rotate-token", { method: "POST" });
  },

  getPqcPinStatus(): Promise<PqcPinStatus> {
    return isTauriRuntime()
      ? tauriInvoke("get_pqc_pin_status")
      : httpJson("/api/security/pqc-pin");
  },

  resetPqcPin(): Promise<PqcPinStatus> {
    return isTauriRuntime()
      ? tauriInvoke("reset_pqc_pin")
      : httpJson("/api/security/pqc-pin/reset", { method: "POST" });
  },

  getDpoOutboxStatus(): Promise<DpoOutboxStatus> {
    return isTauriRuntime()
      ? tauriInvoke("get_dpo_outbox_status")
      : httpJson("/api/dpo/outbox");
  },

  retryDpoOutbox(): Promise<DpoFlushResult> {
    return isTauriRuntime()
      ? tauriInvoke("retry_dpo_outbox")
      : httpJson("/api/dpo/outbox/retry", { method: "POST" });
  },
};
