//! Tauri v2 IPC Commands bridging the Preact WebView to `evonet-core` (Zero-Token-in-WebView).

use crate::os_integration::{paste_result_and_restore, register_quickbar_shortcut, toggle_quickbar};
use evonet_core::{
    embeddings::EmbeddingBundleStatus,
    types::*,
    EvoNetCore,
};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::mpsc;

pub type SharedCore = Arc<EvoNetCore>;

const MAX_IPC_READ_BYTES: u64 = 50 * 1024 * 1024;

fn is_forbidden_path(path: &std::path::Path) -> bool {
    for comp in path.components() {
        if let std::path::Component::Normal(os_seg) = comp {
            let seg = os_seg.to_string_lossy();
            let low = seg.to_ascii_lowercase();
            // Block hidden dotfiles/dotdirs (.ssh, .aws, .docker, .env, .vault.dek, etc.) and local SQLite vault DBs
            if seg.starts_with('.')
                || matches!(
                    low.as_str(),
                    ".ssh" | ".aws" | ".docker" | ".gnupg" | ".kube" | ".vault.dek" | "evonet.db" | "evonet.db-wal" | "evonet.db-shm"
                )
            {
                return true;
            }
        }
    }
    let full_low = path.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    let blocked_prefixes = [
        "/etc/",
        "/proc/",
        "/sys/",
        "/dev/",
        "/boot/",
        "/root/",
        "/private/etc/",
        "/private/var/db/",
        "c:/windows/",
        "c:/programdata/evonet/",
    ];
    if blocked_prefixes.iter().any(|p| full_low.starts_with(p))
        || matches!(full_low.as_str(), "/etc" | "/proc" | "/sys" | "/dev" | "/root")
    {
        return true;
    }
    false
}

/// Strict IPC file confinement: blocks hidden dotfiles/system dirs (including via symlink targets),
/// enforces optional 50 MB cap, and optional required extension (e.g. `"gguf"`).
fn validate_ipc_file_path(
    raw: &str,
    max_bytes: Option<u64>,
    required_ext: Option<&str>,
) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err("Đường dẫn tệp không hợp lệ.".to_string());
    }
    let raw_path = PathBuf::from(trimmed);
    if is_forbidden_path(&raw_path) {
        return Err(
            "Từ chối truy cập tệp ẩn hoặc thư mục hệ thống nhạy cảm (.ssh, .aws, .docker, /etc, .vault.dek)."
                .to_string(),
        );
    }
    let canon = std::fs::canonicalize(&raw_path)
        .map_err(|e| format!("Không tìm thấy hoặc không đọc được tệp '{}': {}", trimmed, e))?;
    if is_forbidden_path(&canon) {
        return Err(
            "Từ chối truy cập tệp đích ẩn hoặc thư mục hệ thống nhạy cảm (chặn symlink escape)."
                .to_string(),
        );
    }
    let meta = std::fs::metadata(&canon)
        .map_err(|e| format!("Không kiểm tra được thông tin tệp: {}", e))?;
    if !meta.is_file() {
        return Err("Đường dẫn phải trỏ tới một tệp hợp lệ.".to_string());
    }
    if let Some(limit) = max_bytes {
        if meta.len() > limit {
            return Err(format!(
                "Tệp vượt quá giới hạn tối đa {} MB ({:.1} MB).",
                limit / (1024 * 1024),
                (meta.len() as f64) / (1024.0 * 1024.0)
            ));
        }
    }
    if let Some(req_ext) = required_ext {
        let got_ext = canon
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if got_ext != req_ext.to_ascii_lowercase() {
            return Err(format!(
                "Định dạng tệp không hợp lệ (bắt buộc phần mở rộng .{}).",
                req_ext
            ));
        }
    }
    Ok(canon)
}

#[tauri::command]
pub fn get_app_state(core: State<'_, SharedCore>) -> AppStateSummary {
    core.state_summary()
}

#[tauri::command]
pub fn switch_app_mode(core: State<'_, SharedCore>, mode: AppMode) -> Result<AppStateSummary, String> {
    core.switch_mode(mode).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn select_enterprise_tenant(
    core: State<'_, SharedCore>,
    tenant_id: Option<String>,
) -> AppStateSummary {
    core.set_active_tenant(tenant_id);
    core.state_summary()
}

#[tauri::command]
pub async fn get_hardware_and_engines(core: State<'_, SharedCore>) -> Result<serde_json::Value, String> {
    let engines = core.engine_status().await;
    let ocr_caps = core.ocr_capabilities().await;
    Ok(serde_json::json!({
        "hardware": core.hardware_profile(),
        "models": core.local_model_catalog(),
        "gguf_catalog": core.curated_gguf_catalog(),
        "llama_binary_spec": core.llama_server_binary_spec(),
        "embeddings": core.embedding_presets(),
        "embedding_status": core.embedding_status(),
        "engines": engines,
        "sidecar": core.sidecar_status(),
        "ocr_capabilities": ocr_caps,
        "downloads": core.list_download_tasks()
    }))
}

#[tauri::command]
pub fn list_sessions(core: State<'_, SharedCore>) -> Result<Vec<ChatSession>, String> {
    core.list_sessions().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn create_session(
    core: State<'_, SharedCore>,
    title: String,
    model: String,
) -> Result<ChatSession, String> {
    core.create_session(&title, &model).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_session(core: State<'_, SharedCore>, session_id: String) -> Result<bool, String> {
    core.delete_session(&session_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_session_messages(
    core: State<'_, SharedCore>,
    session_id: String,
) -> Result<Vec<ChatMessage>, String> {
    core.get_messages(&session_id).map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn send_chat_message(
    app: AppHandle,
    core: State<'_, SharedCore>,
    stream_id: String,
    session_id: String,
    message: String,
    runtime: String,
    model: String,
    enable_rag: bool,
    use_mcp_tools: bool,
) -> Result<ChatMessage, String> {
    let (tx, mut rx) = mpsc::channel::<ChatStreamEvent>(64);
    let cancel_flag = core.register_stream_cancel(&stream_id);
    let app_emit = app.clone();
    let sid = stream_id.clone();

    let emitter_task = tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            let _ = app_emit.emit(
                "chat:stream",
                serde_json::json!({ "stream_id": sid, "event": ev }),
            );
        }
    });

    let res = core
        .send_chat_stream_with_cancel(
            evonet_core::ChatStreamRequest {
                session_id: &session_id,
                user_message: &message,
                runtime: &runtime,
                model: &model,
                enable_rag,
                use_mcp_tools,
            },
            tx,
            Some(cancel_flag),
        )
        .await;
    core.clear_stream_cancel(&stream_id);

    let _ = emitter_task.await;
    res.map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cancel_chat_stream(core: State<'_, SharedCore>, stream_id: String) -> bool {
    core.cancel_chat_stream(&stream_id)
}

#[tauri::command]
pub async fn ingest_local_file(
    core: State<'_, SharedCore>,
    path: String,
) -> Result<LocalDocument, String> {
    let safe_path = validate_ipc_file_path(&path, Some(MAX_IPC_READ_BYTES), None)?;
    core.ingest_local_file(&safe_path)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_local_documents(core: State<'_, SharedCore>) -> Result<Vec<LocalDocument>, String> {
    core.list_local_documents().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_local_document(core: State<'_, SharedCore>, doc_id: String) -> Result<bool, String> {
    core.delete_local_document(&doc_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn search_local_rag(
    core: State<'_, SharedCore>,
    query: String,
    top_k: usize,
) -> Result<Vec<RagSearchHit>, String> {
    core.search_local_rag(&query, top_k)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_embedding_status(core: State<'_, SharedCore>) -> EmbeddingBundleStatus {
    core.embedding_status()
}

#[tauri::command]
pub fn list_prompts(core: State<'_, SharedCore>) -> Result<Vec<PromptItem>, String> {
    core.list_prompts().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_personal_prompt(
    core: State<'_, SharedCore>,
    item: PromptItem,
) -> Result<PromptItem, String> {
    core.save_personal_prompt(&item).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn scan_dlp_preview(
    core: State<'_, SharedCore>,
    text: String,
    reversible: bool,
) -> DlpScanResult {
    core.scan_dlp_preview(&text, reversible)
}

#[tauri::command]
pub fn get_quick_presets(
    core: State<'_, SharedCore>,
    active_app: String,
) -> Vec<QuickActionPreset> {
    core.quick_presets(&active_app)
}

#[tauri::command]
pub fn quickbar_apply_result(app: AppHandle, text: String, mode: String) -> Result<(), String> {
    paste_result_and_restore(&app, &text, &mode)
}

#[tauri::command]
pub fn quickbar_toggle(app: AppHandle) {
    toggle_quickbar(&app);
}

#[tauri::command]
pub fn quickbar_hide(app: AppHandle) {
    if let Some(win) = app.get_webview_window("quickbar") {
        let _ = win.hide();
    }
}

#[tauri::command]
pub fn update_global_shortcut(
    app: AppHandle,
    core: State<'_, SharedCore>,
    shortcut: String,
) -> Result<ShortcutCheckResult, String> {
    let check = core.set_shortcut(&shortcut).map_err(|e| e.to_string())?;
    register_quickbar_shortcut(&app, &shortcut)?;
    Ok(check)
}

#[tauri::command]
pub async fn enterprise_connect_info(
    core: State<'_, SharedCore>,
    server_url: String,
) -> Result<EnterpriseConnectInfo, String> {
    core.enterprise
        .fetch_connect_info(&server_url)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn enterprise_login_password(
    core: State<'_, SharedCore>,
    server_url: String,
    username: String,
    password: String,
    totp_code: Option<String>,
) -> Result<BootstrapPayload, String> {
    core.connect_enterprise_password(&server_url, &username, &password, totp_code.as_deref())
        .await
        .map_err(|e| e.to_string())
}

/// 1-Click OIDC SSO (RFC 8252 Loopback + PKCE S256 + CSRF state): opens system browser & awaits automatic handoff!
#[tauri::command]
pub async fn enterprise_login_oidc(
    app: AppHandle,
    core: State<'_, SharedCore>,
    server_url: String,
) -> Result<BootstrapPayload, String> {
    let safe_server = core
        .enforce_mdm_server_origin(&server_url)
        .map_err(|e| e.to_string())?;
    let (auth_url, handle, verifier) = core
        .enterprise
        .start_oidc_loopback_flow(&safe_server)
        .await
        .map_err(|e| e.to_string())?;

    app.opener()
        .open_url(auth_url, None::<&str>)
        .map_err(|e| format!("Không mở được trình duyệt đăng nhập SSO: {}", e))?;

    let handoff = handle
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;

    core.enterprise
        .exchange_oidc_handoff(&handoff, Some(&verifier))
        .await
        .map_err(|e| e.to_string())?;

    core.finalize_enterprise_connect(&safe_server)
        .await
        .map_err(|e| e.to_string())
}

/// Complete `evonet://auth/callback?ent_handoff=...` deep-link SSO handoff.
#[tauri::command]
pub async fn enterprise_complete_oidc_handoff(
    core: State<'_, SharedCore>,
    handoff_code: String,
) -> Result<BootstrapPayload, String> {
    let srv = core
        .enterprise
        .server_url()
        .or_else(|| core.mdm_policy().and_then(|m| m.server_url.clone()))
        .ok_or_else(|| {
            "Chưa thiết lập máy chủ EvoNet-Studio trước khi nhận OIDC deep-link callback.".to_string()
        })?;
    let safe_server = core
        .enforce_mdm_server_origin(&srv)
        .map_err(|e| e.to_string())?;
    core.enterprise
        .set_server_url(&safe_server)
        .map_err(|e| e.to_string())?;
    core.enterprise
        .exchange_oidc_handoff(&handoff_code, None)
        .await
        .map_err(|e| e.to_string())?;
    core.finalize_enterprise_connect(&safe_server)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn enterprise_get_bootstrap(
    core: State<'_, SharedCore>,
) -> Result<BootstrapPayload, String> {
    if let Some(b) = core.enterprise.cached_bootstrap() {
        return Ok(b);
    }
    core.enterprise
        .bootstrap(&core.dlp)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn enterprise_disconnect(
    core: State<'_, SharedCore>,
    wipe_cache: bool,
) -> Result<AppStateSummary, String> {
    core.disconnect_enterprise(wipe_cache)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn enterprise_decide_mcp_approval(
    core: State<'_, SharedCore>,
    approval_id: String,
    approve: bool,
    reason: String,
) -> Result<serde_json::Value, String> {
    core.enterprise
        .decide_mcp_approval(&approval_id, approve, &reason)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn submit_dpo_feedback(
    core: State<'_, SharedCore>,
    message_id: Option<String>,
    payload: DpoFeedbackPayload,
) -> Result<DpoFeedbackResult, String> {
    core.submit_dpo_feedback(message_id.as_deref(), payload)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn enterprise_list_artifacts(
    core: State<'_, SharedCore>,
) -> Result<StudioArtifactsPayload, String> {
    core.list_studio_artifacts()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn enterprise_sync_onnx_bundle(
    core: State<'_, SharedCore>,
    preset_id: String,
) -> Result<ArtifactDownloadResult, String> {
    core.sync_onnx_from_studio(&preset_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn enterprise_download_gguf_model(
    app: AppHandle,
    core: State<'_, SharedCore>,
    artifact_id: String,
    download_id: Option<String>,
) -> Result<DownloadProgressEvent, String> {
    let (tx, mut rx) = mpsc::channel::<DownloadProgressEvent>(32);
    let app_emit = app.clone();
    let emitter = tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            let _ = app_emit.emit("download:progress", ev);
        }
    });
    let res = core
        .download_gguf_from_studio_with_progress(download_id, &artifact_id, Some(tx))
        .await;
    let _ = emitter.await;
    res.map_err(|e| e.to_string())
}

#[tauri::command]
pub fn sidecar_start_llama(
    core: State<'_, SharedCore>,
    model_path: String,
    ctx_size: Option<u32>,
    gpu_layers: Option<i32>,
) -> Result<SidecarStatus, String> {
    let safe_model = validate_ipc_file_path(&model_path, None, Some("gguf"))?;
    core.start_llama_sidecar(
        &safe_model,
        ctx_size.unwrap_or(4096),
        gpu_layers.unwrap_or(-1),
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn sidecar_stop_llama(core: State<'_, SharedCore>) -> SidecarStatus {
    core.stop_llama_sidecar()
}

#[tauri::command]
pub async fn download_onnx_embedding_preset(
    core: State<'_, SharedCore>,
    preset_id: String,
) -> Result<EmbeddingBundleStatus, String> {
    core.download_onnx_preset(&preset_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn solution_review_vn_contract(
    core: State<'_, SharedCore>,
    text: Option<String>,
    file_path: Option<String>,
    contract_type: Option<String>,
) -> Result<LegalReviewResult, String> {
    let fp = match file_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => Some(validate_ipc_file_path(p, Some(MAX_IPC_READ_BYTES), None)?),
        None => None,
    };
    core.review_vn_contract(
        text.as_deref(),
        fp.as_deref(),
        contract_type.as_deref().unwrap_or("tu_dong"),
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn solution_extract_vn_document(
    core: State<'_, SharedCore>,
    text: Option<String>,
    file_path: Option<String>,
    preset: Option<String>,
) -> Result<serde_json::Value, String> {
    let fp = match file_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => Some(validate_ipc_file_path(p, Some(MAX_IPC_READ_BYTES), None)?),
        None => None,
    };
    let rec = core
        .extract_vn_structured(
            text.as_deref(),
            fp.as_deref(),
            preset.as_deref().unwrap_or("hoa_don"),
        )
        .await
        .map_err(|e| e.to_string())?;
    let csv = core.export_extracted_csv(std::slice::from_ref(&rec));
    Ok(serde_json::json!({ "record": rec, "csv": csv }))
}

// ------------------------------------------------------------------
// Wave 2 Commands: 1-Click Model Hub, Vietnamese OCR & Signed Updater
// ------------------------------------------------------------------

#[tauri::command]
pub fn list_download_tasks(core: State<'_, SharedCore>) -> Vec<DownloadProgressEvent> {
    core.list_download_tasks()
}

#[tauri::command]
pub fn cancel_download_task(core: State<'_, SharedCore>, download_id: String) -> bool {
    core.cancel_download(&download_id)
}

#[tauri::command]
pub async fn install_llama_server_sidecar(
    app: AppHandle,
    core: State<'_, SharedCore>,
    download_id: Option<String>,
    custom_url: Option<String>,
    expected_sha256: Option<String>,
) -> Result<DownloadProgressEvent, String> {
    let (tx, mut rx) = mpsc::channel::<DownloadProgressEvent>(32);
    let app_emit = app.clone();
    let emitter = tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            let _ = app_emit.emit("download:progress", ev);
        }
    });
    let res = core
        .install_llama_server_sidecar(
            download_id,
            custom_url.as_deref(),
            expected_sha256.as_deref(),
            Some(tx),
        )
        .await;
    let _ = emitter.await;
    res.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn download_curated_gguf(
    app: AppHandle,
    core: State<'_, SharedCore>,
    spec_id: String,
    download_id: Option<String>,
    custom_url: Option<String>,
    custom_filename: Option<String>,
    expected_sha256: Option<String>,
) -> Result<DownloadProgressEvent, String> {
    let (tx, mut rx) = mpsc::channel::<DownloadProgressEvent>(32);
    let app_emit = app.clone();
    let emitter = tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            let _ = app_emit.emit("download:progress", ev);
        }
    });
    let res = core
        .download_curated_gguf(
            download_id,
            &spec_id,
            custom_url.as_deref(),
            custom_filename.as_deref(),
            expected_sha256.as_deref(),
            Some(tx),
        )
        .await;
    let _ = emitter.await;
    res.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_ocr_capabilities(core: State<'_, SharedCore>) -> Result<OcrCapabilities, String> {
    Ok(core.ocr_capabilities().await)
}

#[tauri::command]
pub async fn ocr_document_file(
    core: State<'_, SharedCore>,
    path: String,
    preferred_engine: Option<String>,
) -> Result<OcrResult, String> {
    let safe_path = validate_ipc_file_path(&path, Some(MAX_IPC_READ_BYTES), None)?;
    core.ocr_document_file(&safe_path, preferred_engine.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn vision_analyze_document(
    core: State<'_, SharedCore>,
    path: String,
    auto_deskew: Option<bool>,
    mask_visual_pii: Option<bool>,
) -> Result<serde_json::Value, String> {
    let safe_path = validate_ipc_file_path(&path, Some(MAX_IPC_READ_BYTES), None)?;
    core.vision_analyze_document(
        &safe_path,
        auto_deskew.unwrap_or(true),
        mask_visual_pii.unwrap_or(false),
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn vision_redact_image_pii(
    core: State<'_, SharedCore>,
    path: String,
    mask_faces: Option<bool>,
    mask_stamps: Option<bool>,
    mask_signatures: Option<bool>,
    mask_qr: Option<bool>,
    method: Option<String>,
) -> Result<serde_json::Value, String> {
    let safe_path = validate_ipc_file_path(&path, Some(MAX_IPC_READ_BYTES), None)?;
    core.vision_redact_image_pii(
        &safe_path,
        mask_faces.unwrap_or(true),
        mask_stamps.unwrap_or(true),
        mask_signatures.unwrap_or(true),
        mask_qr.unwrap_or(false),
        method.as_deref().unwrap_or("pixelate"),
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn check_desktop_update(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<UpdateCheckResult, String> {
    use tauri_plugin_updater::UpdaterExt;
    let updater_configured = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|v| v.as_object())
        .is_some();
    let signing_ready = updater_configured && app.updater().is_ok();
    Ok(core.check_desktop_update(signing_ready).await)
}

#[tauri::command]
pub async fn install_signed_update(
    app: AppHandle,
    core: State<'_, SharedCore>,
    auto_restart: Option<bool>,
) -> Result<serde_json::Value, String> {
    use tauri_plugin_updater::UpdaterExt;
    if app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|v| v.as_object())
        .is_none()
    {
        return Err(
            "Bản build cục bộ này chưa nhúng khóa ký Auto-Updater (dùng bản phát hành ký số chính thức hoặc `npm run tauri:build:signed`)."
                .to_string(),
        );
    }

    // Build dynamic updater endpoints: prioritize corporate LAN mirror when connected in Enterprise mode,
    // then fall back to official EvoNet Portal. Both strictly enforce the embedded Minisign verify-only pubkey!
    let mut endpoints: Vec<tauri::Url> = Vec::new();
    let mut source_label = "EvoNet Portal";
    if core.current_mode() == AppMode::Enterprise {
        if let Some(ent_url) = core.enterprise.server_url().filter(|s| !s.trim().is_empty()) {
            let mirror = format!("{}/api/desktop/updates/latest.json", ent_url.trim_end_matches('/'));
            if let Ok(parsed) = tauri::Url::parse(&mirror) {
                endpoints.push(parsed);
                source_label = "Mirror Nội bộ EvoNet-Studio Enterprise";
            }
        }
    }
    let primary_portal_base = evonet_core::updater::resolve_portal_base_url(None);
    let primary_portal_ep = format!(
        "{}/api/desktop/update/{{{{target}}}}/{{{{current_version}}}}",
        primary_portal_base.trim_end_matches('/')
    );
    if let Ok(portal_ep) = tauri::Url::parse(&primary_portal_ep) {
        endpoints.push(portal_ep);
    }
    if primary_portal_base != evonet_core::updater::DEFAULT_PORTAL_BASE_URL {
        if let Ok(fallback_ep) = tauri::Url::parse(&format!(
            "{}/api/desktop/update/{{{{target}}}}/{{{{current_version}}}}",
            evonet_core::updater::DEFAULT_PORTAL_BASE_URL
        )) {
            endpoints.push(fallback_ep);
        }
    }

    let updater = if endpoints.is_empty() {
        app.updater()
    } else {
        app.updater_builder()
            .endpoints(endpoints)
            .and_then(|b| b.build())
    }
    .map_err(|e| {
        format!(
            "Bản build cục bộ này chưa nhúng khóa ký Auto-Updater (dùng bản phát hành ký số chính thức hoặc `npm run tauri:build:signed`): {}",
            e
        )
    })?;

    let Some(update) = updater
        .check()
        .await
        .map_err(|e| format!("Không kiểm tra được bản cập nhật ký số từ {}: {}", source_label, e))?
    else {
        return Ok(serde_json::json!({
            "updated": false,
            "restarting": false,
            "message": "EvoNet Desktop đã ở phiên bản mới nhất."
        }));
    };

    // P0-11: Verify PQC hybrid (`Ed25519 + ML-DSA-65`) manifest binding BEFORE downloading/installing
    // whenever PQC keys are pinned (Enterprise Studio PQC pin OR official EvoNet Portal)!
    let ent_pqc_pinned = core.current_mode() == AppMode::Enterprise
        && core
            .enterprise
            .server_url()
            .and_then(|u| core.enterprise.get_pinned_pqc_keys(&u))
            .is_some();
    let using_portal_pinned =
        evonet_core::updater::is_official_portal_origin(update.download_url.as_str());
    if ent_pqc_pinned || using_portal_pinned {
        let pqc_check = core.check_desktop_update(true).await;
        if !pqc_check.pqc_verified {
            return Err(
                "Từ chối cài đặt bản cập nhật: xác minh chữ ký hậu lượng tử PQC ML-DSA-65 thất bại hoặc thiếu manifest PQC đã ghim (fail-closed)."
                    .to_string(),
            );
        }
        if pqc_check.latest_version.trim().trim_start_matches(['v', 'V'])
            != update.version.trim().trim_start_matches(['v', 'V'])
        {
            return Err(format!(
                "Từ chối cài đặt bản cập nhật: phiên bản PQC đã ký (v{}) không khớp gói cập nhật (v{}).",
                pqc_check.latest_version, update.version
            ));
        }
        if let Some(ref verified_url) = pqc_check.download_url {
            if verified_url.trim() != update.download_url.as_str().trim() {
                return Err(
                    "Từ chối cài đặt bản cập nhật: URL tải gói cập nhật không khớp với URL đã ký hậu lượng tử PQC."
                        .to_string(),
                );
            }
        }
    }

    let version = update.version.clone();
    let app_emit = app.clone();
    let app_install = app.clone();
    let mut downloaded = 0u64;
    update
        .download_and_install(
            move |chunk_len, content_len| {
                downloaded += chunk_len as u64;
                let _ = app_emit.emit(
                    "updater:progress",
                    serde_json::json!({
                        "downloaded": downloaded,
                        "total": content_len,
                        "stage": "downloading"
                    }),
                );
            },
            move || {
                let _ = app_install.emit(
                    "updater:progress",
                    serde_json::json!({
                        "downloaded": 100,
                        "total": 100,
                        "stage": "installing"
                    }),
                );
            },
        )
        .await
        .map_err(|e| format!("Cập nhật ký số thất bại (đã hủy để bảo vệ toàn vẹn): {}", e))?;

    let should_restart = auto_restart.unwrap_or(true);
    if should_restart {
        let app_restart = app.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(550)).await;
            app_restart.restart();
        });
    }

    Ok(serde_json::json!({
        "updated": true,
        "restarting": should_restart,
        "version": version,
        "source": source_label,
        "message": if should_restart {
            format!("✓ Đã xác minh chữ ký số & vá tại chỗ lên EvoNet Desktop v{}. Ứng dụng đang tự khởi động lại...", version)
        } else {
            format!("✓ Đã xác minh chữ ký số & cài đặt EvoNet Desktop v{}. Hãy khởi động lại ứng dụng.", version)
        }
    }))
}

#[tauri::command]
pub fn get_office_bridge_status(core: State<'_, SharedCore>) -> OfficeBridgeStatus {
    core.office_bridge_status()
}

#[tauri::command]
pub fn rotate_office_bridge_token(core: State<'_, SharedCore>) -> Result<OfficeBridgeStatus, String> {
    core.rotate_office_bridge_token().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_pqc_pin_status(core: State<'_, SharedCore>) -> PqcPinStatus {
    core.pqc_pin_status()
}

#[tauri::command]
pub fn reset_pqc_pin(core: State<'_, SharedCore>) -> Result<PqcPinStatus, String> {
    core.reset_pqc_pin().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_dpo_outbox_status(core: State<'_, SharedCore>) -> DpoOutboxStatus {
    core.dpo_outbox_status()
}

#[tauri::command]
pub async fn retry_dpo_outbox(core: State<'_, SharedCore>) -> Result<DpoFlushResult, String> {
    core.retry_dpo_outbox().await.map_err(|e| e.to_string())
}
