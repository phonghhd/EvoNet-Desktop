//! Local HTTP/SSE Bridge (`127.0.0.1:17420`) exposing `evonet-core` for browser preview & E2E testing.

use axum::{
    extract::{Path, Query, Request, State},
    http::{HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Json, Response,
    },
    routing::{delete, get, post},
    Router,
};
use evonet_core::{
    types::{AppMode, DpoFeedbackPayload, PromptItem},
    EvoNetCore,
};
use futures_util::stream::Stream;
use serde::Deserialize;
use std::{convert::Infallible, path::PathBuf, sync::Arc};
use tokio::sync::mpsc;
use tower_http::cors::{AllowOrigin, Any, CorsLayer};

type SharedCore = Arc<EvoNetCore>;

fn err_json(code: StatusCode, msg: impl ToString) -> (StatusCode, Json<serde_json::Value>) {
    (code, Json(serde_json::json!({ "error": msg.to_string() })))
}

async fn get_state(State(core): State<SharedCore>) -> impl IntoResponse {
    Json(core.state_summary())
}

#[derive(Deserialize)]
struct ModeReq {
    mode: AppMode,
}

async fn post_mode(State(core): State<SharedCore>, Json(req): Json<ModeReq>) -> impl IntoResponse {
    match core.switch_mode(req.mode) {
        Ok(s) => (StatusCode::OK, Json(serde_json::to_value(s).unwrap())),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct TenantSelectReq {
    tenant_id: Option<String>,
}

async fn post_tenant(
    State(core): State<SharedCore>,
    Json(req): Json<TenantSelectReq>,
) -> impl IntoResponse {
    core.set_active_tenant(req.tenant_id);
    Json(core.state_summary())
}

async fn get_hardware(State(core): State<SharedCore>) -> impl IntoResponse {
    Json(serde_json::json!({
        "hardware": core.hardware_profile(),
        "models": core.local_model_catalog(),
        "gguf_catalog": core.curated_gguf_catalog(),
        "llama_binary_spec": core.llama_server_binary_spec(),
        "embeddings": core.embedding_presets(),
        "embedding_status": core.embedding_status(),
        "engines": core.engine_status().await,
        "sidecar": core.sidecar_status(),
        "ocr_capabilities": core.ocr_capabilities().await,
        "downloads": core.list_download_tasks()
    }))
}

async fn get_sessions(State(core): State<SharedCore>) -> impl IntoResponse {
    match core.list_sessions() {
        Ok(list) => (StatusCode::OK, Json(serde_json::to_value(list).unwrap())),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct CreateSessionReq {
    title: Option<String>,
    model: Option<String>,
}

async fn post_session(
    State(core): State<SharedCore>,
    Json(req): Json<CreateSessionReq>,
) -> impl IntoResponse {
    let title = req.title.unwrap_or_else(|| "Cuộc trò chuyện mới".to_string());
    let model = req.model.unwrap_or_else(|| "qwen2.5:7b".to_string());
    match core.create_session(&title, &model) {
        Ok(s) => (StatusCode::OK, Json(serde_json::to_value(s).unwrap())),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn delete_session(
    State(core): State<SharedCore>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match core.delete_session(&id) {
        Ok(ok) => (StatusCode::OK, Json(serde_json::json!({ "deleted": ok }))),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn get_messages(
    State(core): State<SharedCore>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match core.get_messages(&id) {
        Ok(list) => (StatusCode::OK, Json(serde_json::to_value(list).unwrap())),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct ChatStreamReq {
    session_id: String,
    message: String,
    runtime: Option<String>,
    model: Option<String>,
    enable_rag: Option<bool>,
    use_mcp_tools: Option<bool>,
}

async fn post_chat_stream(
    State(core): State<SharedCore>,
    Json(req): Json<ChatStreamReq>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let (tx, rx) = mpsc::channel(64);
    let core_bg = Arc::clone(&core);
    tokio::spawn(async move {
        let runtime = req.runtime.unwrap_or_else(|| "ollama".to_string());
        let model = req.model.unwrap_or_else(|| "qwen2.5:7b".to_string());
        let enable_rag = req.enable_rag.unwrap_or(true);
        let use_mcp = req.use_mcp_tools.unwrap_or(false);
        if let Err(e) = core_bg
            .send_chat_stream(
                &req.session_id,
                &req.message,
                &runtime,
                &model,
                enable_rag,
                use_mcp,
                tx.clone(),
            )
            .await
        {
            let _ = tx
                .send(evonet_core::types::ChatStreamEvent::Error {
                    message: e.to_string(),
                    remote_wipe: matches!(
                        e,
                        evonet_core::CoreError::Enterprise(
                            evonet_core::enterprise::EnterpriseError::RemoteWipeTriggered
                        )
                    ),
                })
                .await;
        }
    });

    let stream = async_stream_from_rx(rx);
    Sse::new(stream).keep_alive(KeepAlive::default())
}

fn async_stream_from_rx(
    rx: mpsc::Receiver<evonet_core::types::ChatStreamEvent>,
) -> impl Stream<Item = Result<Event, Infallible>> {
    futures_util::stream::unfold(rx, |mut rx| async move {
        let ev = rx.recv().await?;
        let json = serde_json::to_string(&ev).unwrap_or_else(|_| "{}".to_string());
        Some((Ok(Event::default().data(json)), rx))
    })
}

async fn get_documents(State(core): State<SharedCore>) -> impl IntoResponse {
    match core.list_local_documents() {
        Ok(docs) => (StatusCode::OK, Json(serde_json::to_value(docs).unwrap())),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct IngestPathReq {
    path: String,
}

async fn post_ingest_path(
    State(core): State<SharedCore>,
    Json(req): Json<IngestPathReq>,
) -> impl IntoResponse {
    let raw_path = PathBuf::from(&req.path);
    let ext = raw_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let allowed_ext = matches!(
        ext.as_str(),
        "pdf" | "docx" | "xlsx" | "xls" | "ods" | "csv" | "txt" | "md"
            | "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tif" | "tiff"
    );
    if !allowed_ext {
        return err_json(
            StatusCode::BAD_REQUEST,
            "Chỉ cho phép nạp tài liệu/ảnh hợp lệ (.pdf, .docx, .xlsx, .xls, .csv, .txt, .md, .png, .jpg, .webp, .tiff).",
        );
    }
    if raw_path
        .components()
        .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
    {
        return err_json(
            StatusCode::FORBIDDEN,
            "Từ chối nạp tệp ẩn hoặc đường dẫn nhạy cảm (.ssh/.env/...).",
        );
    }
    match core.ingest_local_file(&raw_path).await {
        Ok(doc) => (StatusCode::OK, Json(serde_json::to_value(doc).unwrap())),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

async fn delete_document(
    State(core): State<SharedCore>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match core.delete_local_document(&id) {
        Ok(ok) => (StatusCode::OK, Json(serde_json::json!({ "deleted": ok }))),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct RagQueryReq {
    query: String,
    top_k: Option<usize>,
}

async fn post_rag_search(
    State(core): State<SharedCore>,
    Json(req): Json<RagQueryReq>,
) -> impl IntoResponse {
    match core
        .search_local_rag(&req.query, req.top_k.unwrap_or(5))
        .await
    {
        Ok(hits) => (StatusCode::OK, Json(serde_json::to_value(hits).unwrap())),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn get_prompts(State(core): State<SharedCore>) -> impl IntoResponse {
    match core.list_prompts() {
        Ok(list) => (StatusCode::OK, Json(serde_json::to_value(list).unwrap())),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn post_prompt(
    State(core): State<SharedCore>,
    Json(item): Json<PromptItem>,
) -> impl IntoResponse {
    match core.save_personal_prompt(&item) {
        Ok(saved) => (StatusCode::OK, Json(serde_json::to_value(saved).unwrap())),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct DlpScanReq {
    text: String,
    reversible: Option<bool>,
}

async fn post_dlp_scan(
    State(core): State<SharedCore>,
    Json(req): Json<DlpScanReq>,
) -> impl IntoResponse {
    Json(core.scan_dlp_preview(&req.text, req.reversible.unwrap_or(false)))
}

#[derive(Deserialize)]
struct QuickQuery {
    app: Option<String>,
}

async fn get_quick_presets(
    State(core): State<SharedCore>,
    Query(q): Query<QuickQuery>,
) -> impl IntoResponse {
    Json(core.quick_presets(q.app.as_deref().unwrap_or("")))
}

#[derive(Deserialize)]
struct ConnectInfoQuery {
    server_url: String,
}

async fn get_enterprise_info(
    State(core): State<SharedCore>,
    Query(q): Query<ConnectInfoQuery>,
) -> impl IntoResponse {
    match core.enterprise.fetch_connect_info(&q.server_url).await {
        Ok(info) => (StatusCode::OK, Json(serde_json::to_value(info).unwrap())),
        Err(e) => err_json(StatusCode::BAD_GATEWAY, e),
    }
}

#[derive(Deserialize)]
struct EntLoginReq {
    server_url: String,
    username: String,
    password: String,
    totp_code: Option<String>,
}

async fn post_enterprise_login(
    State(core): State<SharedCore>,
    Json(req): Json<EntLoginReq>,
) -> impl IntoResponse {
    match core
        .connect_enterprise_password(
            &req.server_url,
            &req.username,
            &req.password,
            req.totp_code.as_deref(),
        )
        .await
    {
        Ok(boot) => (StatusCode::OK, Json(serde_json::to_value(boot).unwrap())),
        Err(e) => err_json(StatusCode::UNAUTHORIZED, e),
    }
}

async fn get_enterprise_bootstrap(State(core): State<SharedCore>) -> impl IntoResponse {
    if let Some(boot) = core.enterprise.cached_bootstrap() {
        return (StatusCode::OK, Json(serde_json::to_value(boot).unwrap()));
    }
    match core.enterprise.bootstrap(&core.dlp).await {
        Ok(boot) => (StatusCode::OK, Json(serde_json::to_value(boot).unwrap())),
        Err(e) => err_json(StatusCode::UNAUTHORIZED, e),
    }
}

#[derive(Deserialize)]
struct DisconnectReq {
    wipe_cache: Option<bool>,
}

async fn post_enterprise_disconnect(
    State(core): State<SharedCore>,
    Json(req): Json<DisconnectReq>,
) -> impl IntoResponse {
    match core
        .disconnect_enterprise(req.wipe_cache.unwrap_or(true))
        .await
    {
        Ok(s) => (StatusCode::OK, Json(serde_json::to_value(s).unwrap())),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct FeedbackSubmitReq {
    message_id: Option<String>,
    #[serde(flatten)]
    payload: DpoFeedbackPayload,
}

async fn post_feedback(
    State(core): State<SharedCore>,
    Json(req): Json<FeedbackSubmitReq>,
) -> impl IntoResponse {
    match core
        .submit_dpo_feedback(req.message_id.as_deref(), req.payload)
        .await
    {
        Ok(res) => (StatusCode::OK, Json(serde_json::to_value(res).unwrap())),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct ShortcutReq {
    shortcut: String,
}

async fn post_shortcut(
    State(core): State<SharedCore>,
    Json(req): Json<ShortcutReq>,
) -> impl IntoResponse {
    match core.set_shortcut(&req.shortcut) {
        Ok(res) => (StatusCode::OK, Json(serde_json::to_value(res).unwrap())),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

async fn get_enterprise_artifacts(State(core): State<SharedCore>) -> impl IntoResponse {
    match core.list_studio_artifacts().await {
        Ok(res) => (StatusCode::OK, Json(serde_json::to_value(res).unwrap())),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct ArtifactSyncReq {
    artifact_id: String,
}

async fn post_sync_onnx(
    State(core): State<SharedCore>,
    Json(req): Json<ArtifactSyncReq>,
) -> impl IntoResponse {
    match core.sync_onnx_from_studio(&req.artifact_id).await {
        Ok(res) => (StatusCode::OK, Json(serde_json::to_value(res).unwrap())),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

async fn post_download_gguf(
    State(core): State<SharedCore>,
    Json(req): Json<ArtifactSyncReq>,
) -> impl IntoResponse {
    match core
        .download_gguf_from_studio_with_progress(None, &req.artifact_id, None)
        .await
    {
        Ok(res) => (StatusCode::OK, Json(serde_json::to_value(res).unwrap())),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

async fn get_downloads(State(core): State<SharedCore>) -> impl IntoResponse {
    Json(core.list_download_tasks())
}

#[derive(Deserialize)]
struct CancelDownloadReq {
    download_id: String,
}

async fn post_cancel_download(
    State(core): State<SharedCore>,
    Json(req): Json<CancelDownloadReq>,
) -> impl IntoResponse {
    Json(serde_json::json!({ "cancelled": core.cancel_download(&req.download_id) }))
}

#[derive(Deserialize)]
struct InstallLlamaReq {
    download_id: Option<String>,
    custom_url: Option<String>,
    expected_sha256: Option<String>,
}

async fn post_install_llama(
    State(core): State<SharedCore>,
    Json(req): Json<InstallLlamaReq>,
) -> impl IntoResponse {
    match core
        .install_llama_server_sidecar(
            req.download_id,
            req.custom_url.as_deref(),
            req.expected_sha256.as_deref(),
            None,
        )
        .await
    {
        Ok(res) => (StatusCode::OK, Json(serde_json::to_value(res).unwrap())),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct CuratedGgufDownloadReq {
    spec_id: String,
    download_id: Option<String>,
    custom_url: Option<String>,
    custom_filename: Option<String>,
    expected_sha256: Option<String>,
}

async fn post_download_curated_gguf(
    State(core): State<SharedCore>,
    Json(req): Json<CuratedGgufDownloadReq>,
) -> impl IntoResponse {
    match core
        .download_curated_gguf(
            req.download_id,
            &req.spec_id,
            req.custom_url.as_deref(),
            req.custom_filename.as_deref(),
            req.expected_sha256.as_deref(),
            None,
        )
        .await
    {
        Ok(res) => (StatusCode::OK, Json(serde_json::to_value(res).unwrap())),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

async fn get_ocr_caps(State(core): State<SharedCore>) -> impl IntoResponse {
    Json(core.ocr_capabilities().await)
}

#[derive(Deserialize)]
struct OcrFileReq {
    path: String,
    preferred_engine: Option<String>,
}

async fn post_ocr_extract(
    State(core): State<SharedCore>,
    Json(req): Json<OcrFileReq>,
) -> impl IntoResponse {
    let raw_path = PathBuf::from(&req.path);
    if raw_path
        .components()
        .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
    {
        return err_json(StatusCode::FORBIDDEN, "Từ chối đọc tệp ẩn hoặc đường dẫn nhạy cảm.");
    }
    match core
        .ocr_document_file(&raw_path, req.preferred_engine.as_deref())
        .await
    {
        Ok(res) => (StatusCode::OK, Json(serde_json::to_value(res).unwrap())),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct VisionAnalyzeReq {
    path: String,
    auto_deskew: Option<bool>,
    mask_visual_pii: Option<bool>,
}

async fn post_vision_analyze(
    State(core): State<SharedCore>,
    Json(req): Json<VisionAnalyzeReq>,
) -> impl IntoResponse {
    let raw_path = PathBuf::from(&req.path);
    if raw_path
        .components()
        .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
    {
        return err_json(StatusCode::FORBIDDEN, "Từ chối đọc tệp ẩn hoặc đường dẫn nhạy cảm.");
    }
    match core
        .vision_analyze_document(
            &raw_path,
            req.auto_deskew.unwrap_or(true),
            req.mask_visual_pii.unwrap_or(false),
        )
        .await
    {
        Ok(res) => (StatusCode::OK, Json(res)),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct VisionRedactReq {
    path: String,
    mask_faces: Option<bool>,
    mask_stamps: Option<bool>,
    mask_signatures: Option<bool>,
    mask_qr: Option<bool>,
    method: Option<String>,
}

async fn post_vision_redact_pii(
    State(core): State<SharedCore>,
    Json(req): Json<VisionRedactReq>,
) -> impl IntoResponse {
    let raw_path = PathBuf::from(&req.path);
    if raw_path
        .components()
        .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
    {
        return err_json(StatusCode::FORBIDDEN, "Từ chối đọc tệp ẩn hoặc đường dẫn nhạy cảm.");
    }
    match core
        .vision_redact_image_pii(
            &raw_path,
            req.mask_faces.unwrap_or(true),
            req.mask_stamps.unwrap_or(true),
            req.mask_signatures.unwrap_or(true),
            req.mask_qr.unwrap_or(false),
            req.method.as_deref().unwrap_or("pixelate"),
        )
        .await
    {
        Ok(res) => (StatusCode::OK, Json(res)),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

async fn get_updater_check(State(core): State<SharedCore>) -> impl IntoResponse {
    Json(core.check_desktop_update(false).await)
}

async fn get_office_bridge(State(core): State<SharedCore>) -> impl IntoResponse {
    Json(core.office_bridge_status())
}

async fn post_office_bridge_rotate(State(core): State<SharedCore>) -> impl IntoResponse {
    match core.rotate_office_bridge_token() {
        Ok(st) => (StatusCode::OK, Json(serde_json::to_value(st).unwrap())),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct SidecarStartReq {
    model_path: String,
    ctx_size: Option<u32>,
    gpu_layers: Option<i32>,
}

async fn post_sidecar_start(
    State(core): State<SharedCore>,
    Json(req): Json<SidecarStartReq>,
) -> impl IntoResponse {
    match core.start_llama_sidecar(
        &PathBuf::from(&req.model_path),
        req.ctx_size.unwrap_or(4096),
        req.gpu_layers.unwrap_or(-1),
    ) {
        Ok(st) => (StatusCode::OK, Json(serde_json::to_value(st).unwrap())),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

async fn post_sidecar_stop(State(core): State<SharedCore>) -> impl IntoResponse {
    Json(core.stop_llama_sidecar())
}

#[derive(Deserialize)]
struct OnnxDownloadReq {
    preset_id: String,
}

async fn post_onnx_download(
    State(core): State<SharedCore>,
    Json(req): Json<OnnxDownloadReq>,
) -> impl IntoResponse {
    match core.download_onnx_preset(&req.preset_id).await {
        Ok(st) => (StatusCode::OK, Json(serde_json::to_value(st).unwrap())),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct LegalReviewInputReq {
    text: Option<String>,
    file_path: Option<String>,
    contract_type: Option<String>,
}

async fn post_solution_legal(
    State(core): State<SharedCore>,
    Json(req): Json<LegalReviewInputReq>,
) -> impl IntoResponse {
    let fp = req.file_path.as_deref().filter(|s| !s.trim().is_empty()).map(PathBuf::from);
    match core
        .review_vn_contract(
            req.text.as_deref(),
            fp.as_deref(),
            req.contract_type.as_deref().unwrap_or("tu_dong"),
        )
        .await
    {
        Ok(res) => (StatusCode::OK, Json(serde_json::to_value(res).unwrap())),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct ExtractInputReq {
    text: Option<String>,
    file_path: Option<String>,
    preset: Option<String>,
}

async fn post_solution_extract(
    State(core): State<SharedCore>,
    Json(req): Json<ExtractInputReq>,
) -> impl IntoResponse {
    let fp = req.file_path.as_deref().filter(|s| !s.trim().is_empty()).map(PathBuf::from);
    match core
        .extract_vn_structured(
            req.text.as_deref(),
            fp.as_deref(),
            req.preset.as_deref().unwrap_or("hoa_don"),
        )
        .await
    {
        Ok(rec) => {
            let csv = core.export_extracted_csv(std::slice::from_ref(&rec));
            (StatusCode::OK, Json(serde_json::json!({ "record": rec, "csv": csv })))
        }
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

const ALLOWED_LOCAL_ORIGINS: &[&str] = &[
    "http://localhost:1420",
    "http://127.0.0.1:1420",
    "http://localhost:5173",
    "http://127.0.0.1:5173",
];

use std::sync::OnceLock;

static EFFECTIVE_DEV_TOKEN: OnceLock<Option<String>> = OnceLock::new();

fn ct_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn resolve_dev_token() -> Option<String> {
    if std::env::var("EVONET_DEV_NO_AUTH")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
    {
        return None;
    }
    if let Ok(tok) = std::env::var("EVONET_DEV_TOKEN") {
        let trimmed = tok.trim().to_string();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
    }
    // Fail-closed: generate a random per-session dev token so local processes cannot hijack the dev bridge unauthenticated
    let generated = format!("evn_dev_{}", evonet_core::generate_random_hex_token(24));
    eprintln!(
        "[EvoNet Dev Bridge] EVONET_DEV_TOKEN unset -> generated ephemeral token: {} (set EVONET_DEV_TOKEN or EVONET_DEV_NO_AUTH=1 to customize)",
        generated
    );
    Some(generated)
}

async fn localhost_csrf_and_token_guard(req: Request, next: Next) -> Response {
    if req.method() == Method::OPTIONS {
        return next.run(req).await;
    }
    // 0. DNS rebinding protection: Host MUST be localhost / 127.0.0.1 / [::1]
    if let Some(host_hdr) = req.headers().get("host").and_then(|v| v.to_str().ok()) {
        let h = host_hdr.trim().to_ascii_lowercase();
        let host_only = h
            .strip_prefix('[')
            .and_then(|s| s.split(']').next())
            .unwrap_or_else(|| h.split(':').next().unwrap_or(""));
        if !matches!(host_only, "127.0.0.1" | "localhost" | "::1") {
            return err_json(StatusCode::FORBIDDEN, "Rejected non-loopback Host header (DNS rebinding protection).").into_response();
        }
    }
    // 1. Block cross-site drive-by browser requests to 127.0.0.1:17420
    if let Some(sfs) = req.headers().get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
        if sfs.eq_ignore_ascii_case("cross-site") {
            return err_json(StatusCode::FORBIDDEN, "Cross-site requests to EvoNet Dev Bridge are blocked.").into_response();
        }
    }
    if let Some(origin) = req.headers().get("origin").and_then(|v| v.to_str().ok()) {
        if !ALLOWED_LOCAL_ORIGINS.iter().any(|o| o.eq_ignore_ascii_case(origin.trim())) {
            return err_json(StatusCode::FORBIDDEN, "Disallowed Origin for EvoNet Dev Bridge.").into_response();
        }
    }
    // 2. Enforce constant-time X-EvoNet-Dev-Token authentication
    if let Some(expected_tok) = EFFECTIVE_DEV_TOKEN.get_or_init(resolve_dev_token) {
        let got = req
            .headers()
            .get("x-evonet-dev-token")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim())
            .unwrap_or("");
        if !ct_eq_bytes(got.as_bytes(), expected_tok.as_bytes()) {
            return err_json(StatusCode::UNAUTHORIZED, "Missing or invalid X-EvoNet-Dev-Token.").into_response();
        }
    }
    next.run(req).await
}

#[tokio::main]
async fn main() {
    let core = Arc::new(EvoNetCore::new(None).expect("failed to initialize EvoNetCore"));
    let _ = evonet_core::office_bridge::spawn_office_bridge_server(
        Arc::clone(&core),
        evonet_core::office_bridge::DEFAULT_OFFICE_BRIDGE_PORT,
    )
    .await;
    let allowed_origins: Vec<HeaderValue> = ALLOWED_LOCAL_ORIGINS
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(allowed_origins))
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE, Method::OPTIONS])
        .allow_headers(Any);

    let app = Router::new()
        .route("/api/state", get(get_state))
        .route("/api/mode", post(post_mode))
        .route("/api/tenant", post(post_tenant))
        .route("/api/hardware", get(get_hardware))
        .route("/api/sessions", get(get_sessions).post(post_session))
        .route("/api/sessions/{id}", delete(delete_session))
        .route("/api/sessions/{id}/messages", get(get_messages))
        .route("/api/chat/stream", post(post_chat_stream))
        .route("/api/documents", get(get_documents))
        .route("/api/documents/ingest-path", post(post_ingest_path))
        .route("/api/documents/{id}", delete(delete_document))
        .route("/api/rag/search", post(post_rag_search))
        .route("/api/prompts", get(get_prompts).post(post_prompt))
        .route("/api/dlp/scan", post(post_dlp_scan))
        .route("/api/quickbar/presets", get(get_quick_presets))
        .route("/api/settings/shortcut", post(post_shortcut))
        .route("/api/enterprise/connect-info", get(get_enterprise_info))
        .route("/api/enterprise/login", post(post_enterprise_login))
        .route("/api/enterprise/bootstrap", get(get_enterprise_bootstrap))
        .route("/api/enterprise/artifacts", get(get_enterprise_artifacts))
        .route("/api/enterprise/artifacts/sync-onnx", post(post_sync_onnx))
        .route("/api/enterprise/artifacts/download-gguf", post(post_download_gguf))
        .route("/api/downloads", get(get_downloads))
        .route("/api/downloads/cancel", post(post_cancel_download))
        .route("/api/model-hub/install-llama", post(post_install_llama))
        .route("/api/model-hub/download-gguf", post(post_download_curated_gguf))
        .route("/api/ocr/capabilities", get(get_ocr_caps))
        .route("/api/ocr/extract", post(post_ocr_extract))
        .route("/api/vision/analyze", post(post_vision_analyze))
        .route("/api/vision/redact-pii", post(post_vision_redact_pii))
        .route("/api/updater/check", get(get_updater_check))
        .route("/api/office-bridge/status", get(get_office_bridge))
        .route("/api/office-bridge/rotate-token", post(post_office_bridge_rotate))
        .route("/api/sidecar/start", post(post_sidecar_start))
        .route("/api/sidecar/stop", post(post_sidecar_stop))
        .route("/api/embeddings/download", post(post_onnx_download))
        .route("/api/solutions/legal-review", post(post_solution_legal))
        .route("/api/solutions/extract", post(post_solution_extract))
        .route("/api/enterprise/disconnect", post(post_enterprise_disconnect))
        .route("/api/feedback", post(post_feedback))
        .layer(middleware::from_fn(localhost_csrf_and_token_guard))
        .layer(cors)
        .with_state(core);

    let addr = "127.0.0.1:17420";
    println!("EvoNet Desktop Dev Bridge listening on http://{} (strict localhost CORS + CSRF guard)", addr);
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}
