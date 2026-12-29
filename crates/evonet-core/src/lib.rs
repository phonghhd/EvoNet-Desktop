//! `evonet-core` — Unified Rust engine facade for EvoNet Desktop.
//!
//! Coordinates Dual-Profile storage (Personal Offline vs Enterprise 1-Click), Pure-Rust Local RAG
//! (PDF/DOCX/XLSX + ONNX `bge-m3`/`e5` + Hybrid FTS5+Vector RRF), Rust Decree 13 Edge DLP,
//! Multi-Accelerator Local LLM HAL, Quick Copilot presets, and EvoNet-Studio Enterprise sync.

pub mod dlp;
pub mod embeddings;
pub mod engines;
pub mod enterprise;
pub mod mdm;
pub mod model_hub;
pub mod ocr;
pub mod office_bridge;
pub mod parsers;
pub mod pqc;
pub mod quickbar;
pub mod sidecar;
pub mod solutions;
pub mod storage;
pub mod types;
pub mod updater;
pub mod vn_text;

use crate::dlp::EdgeDlpEngine;
use crate::embeddings::{embedding_catalog, EmbeddingBundleStatus, LocalEmbedder};
use crate::engines::{
    curated_local_models, detect_hardware_profile, probe_local_engines,
    stream_local_chat_with_cancel, LocalChatMessage, LocalRuntimeConfig,
};
use crate::enterprise::{
    EnterpriseChatOptions, EnterpriseClient, EnterpriseError, LoginResponse, TokenVault,
};
use crate::mdm::{load_mdm_policy, MdmPolicy};
use crate::model_hub::{
    curated_gguf_catalog, llama_server_binary_spec_for_host, DownloadManager, DownloadVerifyPolicy,
};
use crate::ocr::{detect_ocr_capabilities, is_ocr_image_extension, ocr_file_offline};
use crate::parsers::{parse_document, ParsedDocument};
use crate::quickbar::{check_shortcut_conflict, presets_for_app};
use crate::sidecar::ManagedSidecarManager;
use crate::solutions::{
    extract_vn_document_offline, records_to_utf8_bom_csv, review_contract_offline,
};
use crate::storage::{ProfileStorage, StorageError};
use crate::types::*;
use crate::updater::check_desktop_update_with_pins as run_update_check_with_pins;
use crate::vn_text::chunk_vietnamese_sections;
use std::path::{Component, Path, PathBuf};

/// Strictly validate a single path segment (blocks `..`, `/`, `\`, `:`, control chars, NUL).
fn sanitize_single_path_component(raw: &str, field: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.contains('\0')
        || trimmed.chars().any(|c| c.is_control())
    {
        return Err(CoreError::Message(format!(
            "Tên tệp/thư mục '{}' không hợp lệ (chặn path traversal).",
            field
        )));
    }
    let mut comps = Path::new(trimmed).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(trimmed.to_string()),
        _ => Err(CoreError::Message(format!(
            "Tên tệp/thư mục '{}' không hợp lệ (chặn path traversal).",
            field
        ))),
    }
}

/// Strictly validate a relative sub-path (only Normal components, no `..`, absolute roots, drive prefixes, or backslashes).
fn sanitize_relative_subpath(raw: &str, field: &str) -> Result<PathBuf, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.contains('\0')
        || trimmed.chars().any(|c| c.is_control())
    {
        return Err(CoreError::Message(format!(
            "Đường dẫn tương đối '{}' không hợp lệ (chặn path traversal).",
            field
        )));
    }
    let mut out = PathBuf::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => out.push(seg),
            _ => {
                return Err(CoreError::Message(format!(
                    "Đường dẫn tương đối '{}' chứa thành phần cấm (chặn path traversal).",
                    field
                )));
            }
        }
    }
    if out.as_os_str().is_empty() {
        return Err(CoreError::Message(format!("Đường dẫn '{}' bị rỗng.", field)));
    }
    Ok(out)
}

fn validate_custom_https_and_sha256(url: &str, expected_sha256: Option<&str>) -> Result<String, CoreError> {
    let u = url.trim();
    if !u.starts_with("https://") {
        return Err(CoreError::Message(
            "URL tải tùy chỉnh bắt buộc dùng HTTPS (https://) để bảo vệ chuỗi cung ứng.".to_string(),
        ));
    }
    let sha = expected_sha256
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| {
            CoreError::Message(
                "URL tải tùy chỉnh bắt buộc cung cấp mã SHA-256 (64 ký tự hex) để kiểm toàn vẹn (fail-closed)."
                    .to_string(),
            )
        })?;
    Ok(sha)
}
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, RwLock,
};
use thiserror::Error;
use tokio::sync::mpsc;

#[derive(Debug, Clone)]
struct OfficeBridgeRuntimeState {
    running: bool,
    port: u16,
    tls_enabled: bool,
    tls_cert_path: Option<String>,
}

impl Default for OfficeBridgeRuntimeState {
    fn default() -> Self {
        Self {
            running: false,
            port: office_bridge::DEFAULT_OFFICE_BRIDGE_PORT,
            tls_enabled: false,
            tls_cert_path: None,
        }
    }
}

/// Parameters for `EvoNetCore::send_chat_stream_with_cancel`.
pub struct ChatStreamRequest<'a> {
    pub session_id: &'a str,
    pub user_message: &'a str,
    pub runtime: &'a str,
    pub model: &'a str,
    pub enable_rag: bool,
    pub use_mcp_tools: bool,
}

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("{0}")]
    Storage(#[from] StorageError),
    #[error("{0}")]
    Parse(#[from] parsers::ParseError),
    #[error("{0}")]
    Embed(#[from] embeddings::EmbedError),
    #[error("{0}")]
    Engine(#[from] engines::EngineError),
    #[error("{0}")]
    Enterprise(#[from] EnterpriseError),
    #[error("{0}")]
    Message(String),
}

pub struct EvoNetCore {
    data_root: PathBuf,
    mode: RwLock<AppMode>,
    active_tenant_id: RwLock<Option<String>>,
    shortcut: RwLock<String>,
    personal_storage: ProfileStorage,
    enterprise_storage: RwLock<Option<ProfileStorage>>,
    pub dlp: EdgeDlpEngine,
    embedder: RwLock<Arc<LocalEmbedder>>,
    runtime_cfg: RwLock<LocalRuntimeConfig>,
    pub sidecar: ManagedSidecarManager,
    pub downloads: DownloadManager,
    pub enterprise: EnterpriseClient,
    mdm_policy: Option<MdmPolicy>,
    office_bridge_token: RwLock<String>,
    office_bridge_state: RwLock<OfficeBridgeRuntimeState>,
    active_streams: RwLock<HashMap<String, Arc<AtomicBool>>>,
}

fn urls_same_origin(a: &str, b: &str) -> bool {
    let Ok(ua) = url::Url::parse(a) else {
        return false;
    };
    let Ok(ub) = url::Url::parse(b) else {
        return false;
    };
    ua.origin().ascii_serialization().eq_ignore_ascii_case(&ub.origin().ascii_serialization())
}

impl EvoNetCore {
    pub fn new(data_root: Option<PathBuf>) -> Result<Self, CoreError> {
        Self::new_with_mdm_policy(data_root, load_mdm_policy())
    }

    pub fn new_with_mdm_policy(
        data_root: Option<PathBuf>,
        mdm_policy: Option<MdmPolicy>,
    ) -> Result<Self, CoreError> {
        let root = data_root.unwrap_or_else(|| {
            dirs::data_local_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join("evonet-desktop")
        });
        std::fs::create_dir_all(&root).map_err(StorageError::from)?;

        let personal = ProfileStorage::open_personal(&root)?;
        let hw = detect_hardware_profile();
        let saved_embed = personal
            .get_setting("embedding_preset")
            .unwrap_or_else(|| hw.recommended_embedding_preset.clone());
        let saved_shortcut = personal
            .get_setting("global_shortcut")
            .unwrap_or_else(|| "Alt+Space".to_string());
        let device_id = match personal.get_setting("desktop_device_id") {
            Some(existing) if !existing.trim().is_empty() => existing,
            _ => {
                let new_id = format!("evonet-{}", uuid::Uuid::new_v4());
                let _ = personal.set_setting("desktop_device_id", &new_id);
                new_id
            }
        };
        let hostname = sysinfo::System::host_name().unwrap_or_else(|| "EvoNet-Workstation".to_string());
        let device_identity = DeviceIdentity {
            device_id,
            hostname,
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            desktop_version: env!("CARGO_PKG_VERSION").to_string(),
        };
        let runtime_cfg = LocalRuntimeConfig::new(&root);
        let embedder = Arc::new(LocalEmbedder::with_data_root(
            root.clone(),
            root.join("models"),
            &saved_embed,
            runtime_cfg.ollama_url.clone(),
        ));
        let vault = Arc::new(TokenVault::default());
        let enterprise = EnterpriseClient::new(vault, device_identity);
        let sidecar = ManagedSidecarManager::new(root.clone());
        let downloads = DownloadManager::new();
        let office_tok = match personal.get_setting("office_bridge_token") {
            Some(existing) if existing.len() >= 24 => existing,
            _ => {
                let mut raw = [0u8; 24];
                rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut raw);
                let generated = format!("evn_office_{}", hex::encode(raw));
                let _ = personal.set_setting("office_bridge_token", &generated);
                generated
            }
        };

        // Apply OS-level Enterprise MDM policy.json (if deployed by IT) BEFORE restoring/connecting!
        let mut mdm_norm_server: Option<String> = None;
        if let Some(ref mp) = mdm_policy {
            if let Some(ref srv) = mp.server_url {
                if let Ok(norm_mdm) = enterprise.set_server_url(srv) {
                    if let Some(ref ed_pub) = mp.pqc_ed25519_pub_hex {
                        let ml_fp = mp.pqc_mldsa65_fingerprint.as_deref().unwrap_or("");
                        enterprise.pin_server_pqc_keys(&norm_mdm, ed_pub, ml_fp);
                    }
                    mdm_norm_server = Some(norm_mdm);
                }
            }
        }

        // Restore last Enterprise server URL & persisted TOFU/MDM PQC pin (token remains in OS Keychain)
        let mut ent_store = None;
        let restore_candidate = if let Some(ref mdm_srv) = mdm_norm_server {
            Some(mdm_srv.clone())
        } else {
            personal.get_setting("last_enterprise_server")
        };
        if let Some(last_srv) = restore_candidate {
            if let Ok(norm) = enterprise.set_server_url(&last_srv) {
                // Only apply persisted TOFU pin if MDM didn't already pin an authoritative key for this server
                if enterprise.get_pinned_pqc_keys(&norm).is_none() {
                    let pin_key = format!("pqc_pin:{}", storage::org_profile_hash(&norm));
                    if let Some(saved_pin) = personal.get_setting(&pin_key) {
                        if let Some((ed_pub, ml_fp)) = saved_pin.split_once('|') {
                            enterprise.pin_server_pqc_keys(&norm, ed_pub, ml_fp);
                        }
                    }
                }
                if enterprise.has_active_session() {
                    ent_store = ProfileStorage::open_enterprise(&root, &norm).ok();
                }
            }
        }

        // P0-12: When MDM disables Personal mode (`allow_personal_mode == Some(false)`),
        // boot directly into `AppMode::Enterprise`!
        let initial_mode = if mdm_policy
            .as_ref()
            .and_then(|m| m.allow_personal_mode)
            == Some(false)
        {
            AppMode::Enterprise
        } else {
            AppMode::Personal
        };

        Ok(Self {
            data_root: root,
            mode: RwLock::new(initial_mode),
            active_tenant_id: RwLock::new(None),
            shortcut: RwLock::new(saved_shortcut),
            personal_storage: personal,
            enterprise_storage: RwLock::new(ent_store),
            dlp: EdgeDlpEngine::default(),
            embedder: RwLock::new(embedder),
            runtime_cfg: RwLock::new(runtime_cfg),
            sidecar,
            downloads,
            enterprise,
            mdm_policy,
            office_bridge_token: RwLock::new(office_tok),
            office_bridge_state: RwLock::new(OfficeBridgeRuntimeState::default()),
            active_streams: RwLock::new(HashMap::new()),
        })
    }

    fn reapply_mdm_pins(&self) {
        if let Some(ref mp) = self.mdm_policy {
            if let Some(ref srv) = mp.server_url {
                if let Ok(norm_mdm) = self.enterprise.set_server_url(srv) {
                    if let Some(ref ed_pub) = mp.pqc_ed25519_pub_hex {
                        let ml_fp = mp.pqc_mldsa65_fingerprint.as_deref().unwrap_or("");
                        self.enterprise.pin_server_pqc_keys(&norm_mdm, ed_pub, ml_fp);
                    }
                }
            }
        }
    }

    /// Enforce MDM `server_url` origin restriction (if deployed by IT).
    pub fn enforce_mdm_server_origin(&self, raw_server_url: &str) -> Result<String, CoreError> {
        let norm_target = enterprise::normalize_server_url(raw_server_url)?;
        if let Some(mdm_srv) = self.mdm_policy.as_ref().and_then(|m| m.server_url.as_deref()) {
            let norm_mdm = enterprise::normalize_server_url(mdm_srv)?;
            if !urls_same_origin(&norm_target, &norm_mdm) {
                return Err(CoreError::Message(format!(
                    "Chính sách MDM Doanh nghiệp khóa máy chủ đích '{}' — từ chối kết nối tới '{}'.",
                    norm_mdm, norm_target
                )));
            }
        }
        Ok(norm_target)
    }

    pub fn data_root(&self) -> &Path {
        &self.data_root
    }

    pub fn current_mode(&self) -> AppMode {
        self.mode.read().map(|m| *m).unwrap_or(AppMode::Personal)
    }

    pub fn mdm_policy(&self) -> Option<&MdmPolicy> {
        self.mdm_policy.as_ref()
    }

    /// Maximum offline seconds allowed for an Enterprise session before forcing re-verification/wipe.
    pub fn enterprise_max_offline_secs(&self) -> u64 {
        if let Some(h) = self.mdm_policy.as_ref().and_then(|m| m.max_offline_hours) {
            return h.saturating_mul(3600);
        }
        if let Ok(raw) = std::env::var("EVONET_MAX_OFFLINE_HOURS") {
            if let Ok(h) = raw.trim().parse::<u64>() {
                return h.clamp(1, 24 * 30).saturating_mul(3600);
            }
        }
        24 * 3600
    }

    fn record_enterprise_verified_now(&self) {
        let now = chrono::Utc::now().timestamp().max(0);
        let _ = self
            .personal_storage
            .set_setting("enterprise_last_verified_epoch", &now.to_string());
    }

    /// P0-12 Fail-Closed Offline TTL check:
    /// Returns `true` whenever an Enterprise profile is connected/configured and
    /// `enterprise_last_verified_epoch` is missing, corrupted/unencrypted, tampered, or older than max TTL!
    pub fn is_enterprise_offline_expired(&self) -> bool {
        let has_enterprise_profile = self.enterprise.has_active_session()
            || self.enterprise.server_url().is_some()
            || self
                .enterprise_storage
                .read()
                .map(|g| g.is_some())
                .unwrap_or(false)
            || self
                .personal_storage
                .get_setting("last_enterprise_server")
                .is_some();
        if !has_enterprise_profile {
            return false;
        }
        let Some(raw) = self
            .personal_storage
            .get_setting("enterprise_last_verified_epoch")
        else {
            // Fail-closed: missing or tampered/stripped `enc:v1:` epoch!
            return true;
        };
        let Ok(last_ts) = raw.trim().parse::<i64>() else {
            return true;
        };
        if last_ts <= 0 {
            return true;
        }
        let now = chrono::Utc::now().timestamp();
        if last_ts > now + 300 {
            // Reject future-dated / clock-rollback tampering
            return true;
        }
        let elapsed = now.saturating_sub(last_ts).max(0) as u64;
        elapsed > self.enterprise_max_offline_secs()
    }

    fn has_active_enterprise_state(&self) -> bool {
        self.enterprise.has_active_session()
            || self
                .enterprise_storage
                .read()
                .map(|g| g.is_some())
                .unwrap_or(false)
    }

    /// Enforce offline TTL fail-closed across Enterprise data access & operations.
    pub fn enforce_enterprise_offline_ttl(&self) -> Result<(), CoreError> {
        if self.current_mode() == AppMode::Enterprise
            && self.has_active_enterprise_state()
            && self.is_enterprise_offline_expired()
        {
            let _ = self.perform_remote_wipe();
            return Err(CoreError::Enterprise(EnterpriseError::RemoteWipeTriggered));
        }
        Ok(())
    }

    /// Active heartbeat to verify Enterprise session status & enforce Remote Wipe / Offline TTL.
    /// Returns `Ok(true)` if session is healthy (or not in Enterprise), `Ok(false)` if wiped/invalidated/expired.
    pub async fn enterprise_heartbeat(&self) -> Result<bool, CoreError> {
        if !self.enterprise.has_active_session() {
            return Ok(true);
        }
        match self.enterprise.refresh_session().await {
            Ok(_) => {
                self.record_enterprise_verified_now();
                let _ = self.flush_dpo_outbox().await;
                Ok(true)
            }
            Err(EnterpriseError::RemoteWipeTriggered) => {
                let _ = self.perform_remote_wipe();
                Ok(false)
            }
            Err(EnterpriseError::Auth(401, _)) => {
                // P0-12: Treat HTTP 401 as immediate session invalidation (clear token & drop active session)
                self.enterprise.clear_local_session();
                self.reapply_mdm_pins();
                if self
                    .mdm_policy
                    .as_ref()
                    .and_then(|m| m.allow_personal_mode)
                    != Some(false)
                {
                    if let Ok(mut m) = self.mode.write() {
                        *m = AppMode::Personal;
                    }
                }
                self.set_active_tenant(None);
                Ok(false)
            }
            Err(_) => {
                // Server unreachable or transient error: enforce mandatory offline TTL so stolen/revoked
                // devices cannot stay offline forever with cached Enterprise data.
                if self.is_enterprise_offline_expired() {
                    let _ = self.perform_remote_wipe();
                    return Ok(false);
                }
                Ok(true)
            }
        }
    }

    pub fn switch_mode(&self, mode: AppMode) -> Result<AppStateSummary, CoreError> {
        if mode == AppMode::Enterprise {
            if !self.enterprise.has_active_session() {
                return Err(CoreError::Enterprise(EnterpriseError::NotConnected));
            }
            if self.is_enterprise_offline_expired() {
                let _ = self.perform_remote_wipe();
                return Err(CoreError::Enterprise(EnterpriseError::RemoteWipeTriggered));
            }
        }
        if mode == AppMode::Personal {
            if self
                .mdm_policy
                .as_ref()
                .and_then(|m| m.allow_personal_mode)
                == Some(false)
            {
                return Err(CoreError::Message(
                    "Quản trị viên Doanh nghiệp đã khóa chế độ Cá nhân trên máy trạm này (MDM policy.json)."
                        .to_string(),
                ));
            }
            if let Some(boot) = self.enterprise.cached_bootstrap() {
                if !boot.desktop_policy.allow_personal_mode {
                    return Err(CoreError::Message(
                        "Quản trị viên Doanh nghiệp đã khóa chế độ Cá nhân trên máy trạm này (Desktop Policy)."
                            .to_string(),
                    ));
                }
            }
        }
        if let Ok(mut g) = self.mode.write() {
            *g = mode;
        }
        Ok(self.state_summary())
    }

    pub fn set_active_tenant(&self, tenant_id: Option<String>) {
        if let Ok(mut g) = self.active_tenant_id.write() {
            *g = tenant_id.filter(|s| !s.trim().is_empty());
        }
    }

    pub fn set_shortcut(&self, shortcut: &str) -> Result<ShortcutCheckResult, CoreError> {
        let trimmed = shortcut.trim();
        if trimmed.is_empty() {
            return Err(CoreError::Message("Phím tắt không được để trống.".to_string()));
        }
        self.personal_storage.set_setting("global_shortcut", trimmed)?;
        if let Ok(mut g) = self.shortcut.write() {
            *g = trimmed.to_string();
        }
        Ok(check_shortcut_conflict(trimmed, std::env::consts::OS))
    }

    pub fn state_summary(&self) -> AppStateSummary {
        let mode = self.current_mode();
        let boot = self.enterprise.cached_bootstrap();
        let pol = self.dlp.get_policy();
        let pending_dpo = self
            .enterprise_storage
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.count_pending_dpo_outbox()))
            .unwrap_or(0);
        let active_profile_id = if mode == AppMode::Enterprise {
            self.enterprise_storage
                .read()
                .ok()
                .and_then(|g| g.as_ref().map(|s| s.profile_id().to_string()))
                .unwrap_or_else(|| "enterprise".to_string())
        } else {
            self.personal_storage.profile_id().to_string()
        };

        let dpol = boot
            .as_ref()
            .map(|b| b.desktop_policy.clone())
            .unwrap_or_default();
        let mdm_allow_personal = self
            .mdm_policy
            .as_ref()
            .and_then(|m| m.allow_personal_mode)
            .unwrap_or(true);
        let allow_personal_mode = mdm_allow_personal && dpol.allow_personal_mode;
        let pqc_doc = self.enterprise.cached_pqc_doc();
        let pqc_status = PqcSecurityStatus {
            local_vault_aes256_gcm: true,
            fips_203_mlkem768_ready: true,
            fips_204_mldsa65_ready: true,
            enterprise_pqc_e2ee_active: pqc_doc.as_ref().map(|d| d.enabled).unwrap_or(false),
            studio_kem_fingerprint: pqc_doc
                .as_ref()
                .and_then(|d| d.kem.as_ref())
                .map(|k| k.fingerprint_sha256.clone()),
            studio_mldsa65_fingerprint: pqc_doc
                .as_ref()
                .and_then(|d| d.signing_public_key.as_ref())
                .map(|s| s.mldsa65_fingerprint_sha256.clone()),
        };

        AppStateSummary {
            mode,
            active_profile_id,
            device_id: self.enterprise.device_identity().device_id.clone(),
            enterprise_connected: self.enterprise.has_active_session(),
            enterprise_server_url: self.enterprise.server_url(),
            enterprise_organization: boot.as_ref().map(|b| b.organization.clone()),
            enterprise_username: boot.as_ref().map(|b| b.profile.username.clone()),
            enterprise_role: boot.as_ref().map(|b| b.profile.role.clone()),
            active_tenant_id: self.active_tenant_id.read().ok().and_then(|g| g.clone()),
            dlp_enabled: pol.enabled,
            dlp_default_action: pol.default_action,
            allow_personal_mode,
            allow_local_fallback: dpol.allow_local_fallback,
            mdm_enforced: self.mdm_policy.is_some(),
            pending_dpo_outbox: pending_dpo,
            shortcut: self
                .shortcut
                .read()
                .map(|s| s.clone())
                .unwrap_or_else(|_| "Alt+Space".to_string()),
            pqc: pqc_status,
        }
    }

    fn with_active_storage<F, T>(&self, f: F) -> Result<T, CoreError>
    where
        F: FnOnce(&ProfileStorage) -> Result<T, StorageError>,
    {
        if self.current_mode() == AppMode::Enterprise {
            let guard = self.enterprise_storage.read().map_err(|_| {
                CoreError::Message("Lock poisoned on enterprise storage".to_string())
            })?;
            if let Some(ref store) = *guard {
                return Ok(f(store)?);
            }
            return Err(CoreError::Enterprise(EnterpriseError::NotConnected));
        }
        Ok(f(&self.personal_storage)?)
    }

    // ------------------------------------------------------------------
    // Hardware, Models & Embeddings
    // ------------------------------------------------------------------
    pub fn hardware_profile(&self) -> HardwareProfile {
        detect_hardware_profile()
    }

    pub fn local_model_catalog(&self) -> Vec<LocalModelSpec> {
        curated_local_models()
    }

    pub fn embedding_presets(&self) -> Vec<EmbeddingPresetSpec> {
        embedding_catalog()
    }

    pub fn embedding_status(&self) -> EmbeddingBundleStatus {
        self.embedder
            .read()
            .expect("embedder lock")
            .status()
    }

    pub async fn engine_status(&self) -> EngineStatus {
        let cfg = self.runtime_cfg.read().expect("runtime cfg lock").clone();
        let emb_status = self.embedding_status();
        probe_local_engines(&cfg, &emb_status.engine_kind, &emb_status.preset_id).await
    }

    // ------------------------------------------------------------------
    // Sessions, Messages & Prompts
    // ------------------------------------------------------------------
    pub fn create_session(&self, title: &str, model: &str) -> Result<ChatSession, CoreError> {
        self.enforce_enterprise_offline_ttl()?;
        let mode = self.current_mode();
        let tid = if mode == AppMode::Enterprise {
            self.active_tenant_id.read().ok().and_then(|g| g.clone())
        } else {
            None
        };
        self.with_active_storage(|s| s.create_session(title, mode, tid.as_deref(), model))
    }

    pub fn list_sessions(&self) -> Result<Vec<ChatSession>, CoreError> {
        self.enforce_enterprise_offline_ttl()?;
        if self.current_mode() == AppMode::Enterprise && !self.has_active_enterprise_state() {
            return Ok(Vec::new());
        }
        self.with_active_storage(|s| s.list_sessions(100))
    }

    pub fn get_messages(&self, session_id: &str) -> Result<Vec<ChatMessage>, CoreError> {
        self.enforce_enterprise_offline_ttl()?;
        if self.current_mode() == AppMode::Enterprise && !self.has_active_enterprise_state() {
            return Ok(Vec::new());
        }
        self.with_active_storage(|s| s.get_messages(session_id))
    }

    pub fn delete_session(&self, session_id: &str) -> Result<bool, CoreError> {
        self.enforce_enterprise_offline_ttl()?;
        self.with_active_storage(|s| s.delete_session(session_id))
    }

    pub fn list_prompts(&self) -> Result<Vec<PromptItem>, CoreError> {
        let mut all = self.personal_storage.list_personal_prompts()?;
        if self.current_mode() == AppMode::Enterprise {
            if let Some(boot) = self.enterprise.cached_bootstrap() {
                for p in boot.prompts {
                    all.push(PromptItem {
                        id: p.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        title: p
                            .get("title")
                            .or_else(|| p.get("name"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("Prompt doanh nghiệp")
                            .to_string(),
                        department: p
                            .get("department")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Doanh nghiệp")
                            .to_string(),
                        content: p
                            .get("content")
                            .or_else(|| p.get("prompt"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        tags: Vec::new(),
                        source: "enterprise".to_string(),
                    });
                }
            }
        }
        Ok(all)
    }

    pub fn save_personal_prompt(&self, item: &PromptItem) -> Result<PromptItem, CoreError> {
        Ok(self.personal_storage.upsert_personal_prompt(item)?)
    }

    // ------------------------------------------------------------------
    // Local Hybrid RAG (Dual-Profile Isolated: Personal vs Enterprise SQLite!)
    // ------------------------------------------------------------------
    pub async fn ingest_local_file(&self, path: &Path) -> Result<LocalDocument, CoreError> {
        self.enforce_enterprise_offline_ttl()?;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        let parsed: ParsedDocument = if is_ocr_image_extension(&ext) {
            let meta = std::fs::metadata(path)
                .map_err(|e| CoreError::Message(format!("Không đọc được ảnh '{}': {}", path.display(), e)))?;
            let ocr_res = self.ocr_document_file(path, None).await?;
            if ocr_res.text.trim().is_empty() {
                return Err(CoreError::Message(
                    "OCR không nhận diện được chữ trong tệp ảnh này.".to_string(),
                ));
            }
            ParsedDocument {
                file_name: ocr_res.source_name,
                file_type: format!("image_ocr:{}", ext),
                size_bytes: meta.len(),
                sections: vec![(format!("OCR ({})", ocr_res.engine), ocr_res.text)],
                page_or_sheet_count: ocr_res.pages_processed.max(1),
                needs_ocr: false,
                legacy_font_converted: false,
            }
        } else {
            let mut doc_parsed = parse_document(path)?;
            // Auto-run Vietnamese OCR on scanned/image-only PDFs when an OCR engine is available
            if doc_parsed.needs_ocr && ext == "pdf" {
                if let Ok(ocr_res) = self.ocr_document_file(path, None).await {
                    if !ocr_res.text.trim().is_empty() {
                        doc_parsed.sections = vec![(format!("PDF Scan OCR ({})", ocr_res.engine), ocr_res.text)];
                        doc_parsed.needs_ocr = false;
                    }
                }
            }
            doc_parsed
        };

        let chunks = chunk_vietnamese_sections(&parsed.sections, 900, 120);
        if chunks.is_empty() {
            return Err(CoreError::Message(
                "Không trích xuất được đoạn văn bản nào từ tài liệu này.".to_string(),
            ));
        }

        // Reuse cached `self.embedder` (preserves loaded ONNX Runtime session across calls!)
        let local_emb = Arc::clone(&*self.embedder.read().expect("embedder lock"));

        let mut vectors = Vec::with_capacity(chunks.len());
        for c in &chunks {
            vectors.push(local_emb.embed_passage(&c.text).await?);
        }

        let doc = self.with_active_storage(|store| {
            store.store_document_with_chunks(
                &parsed.file_name,
                &parsed.file_type,
                parsed.size_bytes,
                parsed.page_or_sheet_count,
                parsed.needs_ocr,
                parsed.legacy_font_converted,
                &chunks,
                &vectors,
            )
        })?;
        Ok(doc)
    }

    pub fn list_local_documents(&self) -> Result<Vec<LocalDocument>, CoreError> {
        self.enforce_enterprise_offline_ttl()?;
        if self.current_mode() == AppMode::Enterprise && !self.has_active_enterprise_state() {
            return Ok(Vec::new());
        }
        self.with_active_storage(|s| s.list_documents())
    }

    pub fn delete_local_document(&self, doc_id: &str) -> Result<bool, CoreError> {
        self.enforce_enterprise_offline_ttl()?;
        self.with_active_storage(|s| s.delete_document(doc_id))
    }

    pub async fn search_local_rag(&self, query: &str, top_k: usize) -> Result<Vec<RagSearchHit>, CoreError> {
        self.enforce_enterprise_offline_ttl()?;
        if self.current_mode() == AppMode::Enterprise && !self.has_active_enterprise_state() {
            return Ok(Vec::new());
        }
        let local_emb = Arc::clone(&*self.embedder.read().expect("embedder lock"));
        let q_vec = local_emb.embed_query(query).await?;
        self.with_active_storage(|s| s.hybrid_search(query, &q_vec, top_k))
    }

    // ------------------------------------------------------------------
    // Unified Chat Orchestrator (Personal Offline RAG vs Enterprise Studio)
    // ------------------------------------------------------------------
    pub fn register_stream_cancel(&self, stream_id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut map) = self.active_streams.write() {
            map.insert(stream_id.to_string(), Arc::clone(&flag));
        }
        flag
    }

    pub fn cancel_chat_stream(&self, stream_id: &str) -> bool {
        if let Ok(map) = self.active_streams.read() {
            if let Some(flag) = map.get(stream_id) {
                flag.store(true, Ordering::SeqCst);
                return true;
            }
        }
        false
    }

    pub fn clear_stream_cancel(&self, stream_id: &str) {
        if let Ok(mut map) = self.active_streams.write() {
            map.remove(stream_id);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn send_chat_stream(
        &self,
        session_id: &str,
        user_message: &str,
        runtime: &str,
        model: &str,
        enable_rag: bool,
        use_mcp_tools: bool,
        tx: mpsc::Sender<ChatStreamEvent>,
    ) -> Result<ChatMessage, CoreError> {
        self.send_chat_stream_with_cancel(
            ChatStreamRequest {
                session_id,
                user_message,
                runtime,
                model,
                enable_rag,
                use_mcp_tools,
            },
            tx,
            None,
        )
        .await
    }

    pub async fn send_chat_stream_with_cancel(
        &self,
        req: ChatStreamRequest<'_>,
        tx: mpsc::Sender<ChatStreamEvent>,
        cancel: Option<Arc<AtomicBool>>,
    ) -> Result<ChatMessage, CoreError> {
        let ChatStreamRequest {
            session_id,
            user_message,
            runtime,
            model,
            enable_rag,
            use_mcp_tools,
        } = req;
        let mode = self.current_mode();

        if mode == AppMode::Enterprise {
            if self.is_enterprise_offline_expired() {
                let _ = self.perform_remote_wipe();
                let _ = tx
                    .send(ChatStreamEvent::Error {
                        message: "Phiên Doanh nghiệp đã quá hạn hoạt động ngoại tuyến (Offline TTL) — dữ liệu doanh nghiệp cục bộ đã bị xóa theo chính sách Zero-Trust.".to_string(),
                        remote_wipe: true,
                    })
                    .await;
                return Err(CoreError::Enterprise(EnterpriseError::RemoteWipeTriggered));
            }
            let dlp_preview = self.dlp.scan_and_mask(user_message, false);
            // P0: NEVER store raw unmasked blocked secrets in SQLite messages or plaintext sessions.title!
            if dlp_preview.action == "block" {
                let cats: Vec<String> = dlp_preview.matches.iter().map(|m| m.rule_name.clone()).collect();
                let _ = tx
                    .send(ChatStreamEvent::DlpStatus {
                        action: dlp_preview.action.clone(),
                        masked_count: dlp_preview.total_matches,
                        categories: cats,
                    })
                    .await;
                let err_msg = "🛡️ Bị chặn bởi chính sách DLP Doanh nghiệp (Nghị định 13/2023/NĐ-CP). Nội dung chứa thông tin mật không được phép lưu hoặc gửi.".to_string();
                let _ = tx
                    .send(ChatStreamEvent::Error {
                        message: err_msg.clone(),
                        remote_wipe: false,
                    })
                    .await;
                return Err(CoreError::Enterprise(EnterpriseError::Server(400, err_msg)));
            }
            let stored_user_text = if dlp_preview.action == "mask" {
                dlp_preview.sanitized_text.clone()
            } else {
                user_message.to_string()
            };
            self.with_active_storage(|s| {
                s.append_message(
                    session_id,
                    "user",
                    &stored_user_text,
                    None,
                    &[],
                    Some(&dlp_preview.action),
                    dlp_preview.total_matches,
                )
            })?;

            let tid = self.active_tenant_id.read().ok().and_then(|g| g.clone());
            let prev_msgs = self.get_messages(session_id)?;
            let history: Vec<serde_json::Value> = prev_msgs
                .iter()
                .rev()
                .skip(1)
                .take(12)
                .rev()
                .map(|m| serde_json::json!({ "role": m.role, "content": m.content }))
                .collect();

            // Intercept Enterprise RAG citations while forwarding all SSE events transparently
            let (inner_tx, mut inner_rx) = mpsc::channel::<ChatStreamEvent>(64);
            let fwd_tx = tx.clone();
            let citation_collector = tokio::spawn(async move {
                let mut collected: Vec<Citation> = Vec::new();
                while let Some(ev) = inner_rx.recv().await {
                    if let ChatStreamEvent::Citations { ref citations } = ev {
                        collected.extend(citations.iter().cloned());
                    }
                    let _ = fwd_tx.send(ev).await;
                }
                collected
            });

            let stream_res = if use_mcp_tools {
                self.enterprise
                    .stream_mcp_tool_chat_with_cancel(
                        user_message,
                        tid.as_deref(),
                        &self.dlp,
                        inner_tx,
                        cancel.clone(),
                    )
                    .await
            } else {
                self.enterprise
                    .stream_enterprise_chat_with_options(
                        user_message,
                        &history,
                        EnterpriseChatOptions {
                            tenant_id: tid.as_deref(),
                            system_prompt: None,
                            model: if model.trim().is_empty() {
                                None
                            } else {
                                Some(model)
                            },
                            enable_rag,
                            cancel: cancel.clone(),
                        },
                        &self.dlp,
                        inner_tx,
                    )
                    .await
            };
            let captured_citations = citation_collector.await.unwrap_or_default();

            match stream_res {
                Ok(reply) => {
                    let was_cancelled = cancel
                        .as_deref()
                        .map(|f| f.load(Ordering::SeqCst))
                        .unwrap_or(false);
                    if was_cancelled && reply.trim().is_empty() {
                        return Ok(ChatMessage {
                            id: format!("cancelled-{}", uuid::Uuid::new_v4()),
                            session_id: session_id.to_string(),
                            role: "assistant".to_string(),
                            content: String::new(),
                            model: Some(model.to_string()),
                            citations: captured_citations,
                            dlp_action: Some(dlp_preview.action),
                            dlp_masked_count: dlp_preview.total_matches,
                            rating: None,
                            corrected_answer: None,
                            created_at: chrono::Utc::now().to_rfc3339(),
                        });
                    }
                    let msg = self.with_active_storage(|s| {
                        s.append_message(
                            session_id,
                            "assistant",
                            &reply,
                            Some(model),
                            &captured_citations,
                            Some(&dlp_preview.action),
                            dlp_preview.total_matches,
                        )
                    })?;
                    return Ok(msg);
                }
                Err(EnterpriseError::RemoteWipeTriggered) => {
                    self.perform_remote_wipe()?;
                    let _ = tx
                        .send(ChatStreamEvent::Error {
                            message: "Tài khoản đã bị khóa — đã xóa sạch dữ liệu doanh nghiệp cục bộ (Remote Wipe).".to_string(),
                            remote_wipe: true,
                        })
                        .await;
                    return Err(CoreError::Enterprise(EnterpriseError::RemoteWipeTriggered));
                }
                Err(e) => return Err(CoreError::Enterprise(e)),
            }
        }

        // Personal 100% Offline Mode
        self.personal_storage.append_message(
            session_id,
            "user",
            user_message,
            None,
            &[],
            None,
            0,
        )?;

        let mut citations = Vec::new();
        let mut rag_block = String::new();
        if enable_rag {
            let hits = self.search_local_rag(user_message, 4).await?;
            if !hits.is_empty() {
                rag_block.push_str("Ngữ cảnh trích xuất từ tài liệu nội bộ trên máy (hãy ưu tiên dùng để trả lời và trích dẫn [1], [2]...):\n");
                for (i, h) in hits.iter().enumerate() {
                    let idx = i + 1;
                    rag_block.push_str(&format!(
                        "[{}] ({} — {}):\n{}\n---\n",
                        idx, h.doc_name, h.location, h.text
                    ));
                    citations.push(Citation {
                        index: idx,
                        doc_id: h.doc_id.clone(),
                        doc_name: h.doc_name.clone(),
                        location: h.location.clone(),
                        score: h.rrf_score,
                        text: h.text.clone(),
                    });
                }
                let _ = tx
                    .send(ChatStreamEvent::Citations {
                        citations: citations.clone(),
                    })
                    .await;
            }
        }

        let prev = self.personal_storage.get_messages(session_id)?;
        let mut llm_messages = vec![LocalChatMessage {
            role: "system".to_string(),
            content: if rag_block.is_empty() {
                "Bạn là EvoNet Desktop Copilot, trợ lý AI tối ưu sâu cho tiếng Việt chạy 100% offline. Trả lời rõ ràng, chính xác, tự nhiên bằng tiếng Việt.".to_string()
            } else {
                format!(
                    "Bạn là EvoNet Desktop Copilot chạy 100% offline. Trả lời chính xác bằng tiếng Việt dựa trên ngữ cảnh tài liệu dưới đây và trích dẫn nguồn dạng [1], [2].\n\n{}",
                    rag_block
                )
            },
        }];

        for m in prev.iter().rev().take(10).rev() {
            llm_messages.push(LocalChatMessage {
                role: m.role.clone(),
                content: m.content.clone(),
            });
        }

        let cfg = self.runtime_config_snapshot();
        if runtime == "llama_cpp" {
            self.sidecar.touch_activity();
        }
        let reply = stream_local_chat_with_cancel(
            &cfg,
            runtime,
            model,
            &llm_messages,
            0.5,
            tx,
            cancel.clone(),
        )
        .await?;
        let was_cancelled = cancel
            .as_deref()
            .map(|f| f.load(Ordering::SeqCst))
            .unwrap_or(false);
        if was_cancelled && reply.trim().is_empty() {
            return Ok(ChatMessage {
                id: format!("cancelled-{}", uuid::Uuid::new_v4()),
                session_id: session_id.to_string(),
                role: "assistant".to_string(),
                content: String::new(),
                model: Some(model.to_string()),
                citations,
                dlp_action: None,
                dlp_masked_count: 0,
                rating: None,
                corrected_answer: None,
                created_at: chrono::Utc::now().to_rfc3339(),
            });
        }
        let assistant_msg = self.personal_storage.append_message(
            session_id,
            "assistant",
            &reply,
            Some(model),
            &citations,
            None,
            0,
        )?;
        Ok(assistant_msg)
    }

    // ------------------------------------------------------------------
    // Enterprise 1-Click Connect, DPO Flywheel & Remote Wipe
    // ------------------------------------------------------------------
    pub async fn connect_enterprise_password(
        &self,
        server_url: &str,
        username: &str,
        password: &str,
        totp_code: Option<&str>,
    ) -> Result<BootstrapPayload, CoreError> {
        let norm_srv = self.enforce_mdm_server_origin(server_url)?;
        let _login: LoginResponse = self
            .enterprise
            .login_password(&norm_srv, username, password, totp_code)
            .await?;
        self.finalize_enterprise_connect(&norm_srv).await
    }

    pub async fn finalize_enterprise_connect(&self, server_url: &str) -> Result<BootstrapPayload, CoreError> {
        let checked_norm = self.enforce_mdm_server_origin(server_url)?;
        let norm = self.enterprise.set_server_url(&checked_norm)?;
        self.personal_storage
            .set_setting("last_enterprise_server", &norm)?;

        // P0-12: Authoritative MDM PQC pin ALWAYS wins and MUST NEVER be overwritten by TOFU `saved_pin`!
        let mdm_pin = self.mdm_policy.as_ref().and_then(|mp| {
            let ed = mp.pqc_ed25519_pub_hex.as_deref()?;
            let matches_srv = mp
                .server_url
                .as_deref()
                .map(|s| {
                    enterprise::normalize_server_url(s)
                        .map(|n| urls_same_origin(&n, &norm))
                        .unwrap_or(false)
                })
                .unwrap_or(true);
            if matches_srv {
                Some((ed, mp.pqc_mldsa65_fingerprint.as_deref().unwrap_or("")))
            } else {
                None
            }
        });

        let pin_key = format!("pqc_pin:{}", storage::org_profile_hash(&norm));
        if let Some((ed_pub, ml_fp)) = mdm_pin {
            self.enterprise.pin_server_pqc_keys(&norm, ed_pub, ml_fp);
        } else if self.enterprise.get_pinned_pqc_keys(&norm).is_none() {
            if let Some(saved_pin) = self.personal_storage.get_setting(&pin_key) {
                if let Some((ed_pub, ml_fp)) = saved_pin.split_once('|') {
                    self.enterprise.pin_server_pqc_keys(&norm, ed_pub, ml_fp);
                }
            }
        }

        let ent_store = ProfileStorage::open_enterprise(&self.data_root, &norm)?;
        if let Ok(mut g) = self.enterprise_storage.write() {
            *g = Some(ent_store);
        }

        let boot = match self.enterprise.bootstrap(&self.dlp).await {
            Ok(b) => b,
            Err(EnterpriseError::RemoteWipeTriggered) => {
                self.perform_remote_wipe()?;
                return Err(CoreError::Enterprise(EnterpriseError::RemoteWipeTriggered));
            }
            Err(e) => return Err(CoreError::Enterprise(e)),
        };

        // Persist newly learned TOFU PQC key pin to survive app restarts (never clobbering MDM pin)
        if mdm_pin.is_none() {
            if let Some((ed_pub, ml_fp)) = self.enterprise.get_pinned_pqc_keys(&norm) {
                let _ = self
                    .personal_storage
                    .set_setting(&pin_key, &format!("{}|{}", ed_pub, ml_fp));
            }
        }
        self.record_enterprise_verified_now();

        if let Some(first_t) = boot.tenants.first() {
            self.set_active_tenant(Some(first_t.tenant_id.clone()));
        }
        if let Ok(mut m) = self.mode.write() {
            *m = AppMode::Enterprise;
        }
        // Flush any queued offline DPO corrections automatically on reconnect!
        let _ = self.flush_dpo_outbox().await;
        Ok(boot)
    }

    pub async fn disconnect_enterprise(&self, wipe_cache: bool) -> Result<AppStateSummary, CoreError> {
        let srv = self.enterprise.server_url();
        let _ = self.enterprise.logout().await;
        if wipe_cache {
            // Stop any managed llama-server that might hold corporate fine-tuned GGUF weights in RAM
            let _ = self.sidecar.stop_llama_server();
        }
        if self
            .mdm_policy
            .as_ref()
            .and_then(|m| m.allow_personal_mode)
            != Some(false)
        {
            if let Ok(mut m) = self.mode.write() {
                *m = AppMode::Personal;
            }
        }
        self.set_active_tenant(None);
        if wipe_cache {
            if let Ok(mut g) = self.enterprise_storage.write() {
                *g = None;
            }
            let _ = self
                .personal_storage
                .delete_setting("enterprise_last_verified_epoch");
            let ent_gguf_dir = self.data_root.join("models").join("enterprise_gguf");
            if ent_gguf_dir.exists() {
                let _ = std::fs::remove_dir_all(&ent_gguf_dir);
            }
            if let Some(s) = srv {
                let _ = ProfileStorage::remote_wipe_enterprise_profile(&self.data_root, &s);
            }
        }
        self.reapply_mdm_pins();
        Ok(self.state_summary())
    }

    pub fn perform_remote_wipe(&self) -> Result<(), CoreError> {
        let srv = self.enterprise.server_url();
        // 1. Stop any running managed llama-server that might be serving corporate fine-tuned GGUF weights
        let _ = self.sidecar.stop_llama_server();
        // 2. Switch back to Personal mode (unless MDM locks Personal mode), clear Enterprise session, Keychain token & PQC KEM cache
        if self
            .mdm_policy
            .as_ref()
            .and_then(|m| m.allow_personal_mode)
            != Some(false)
        {
            if let Ok(mut m) = self.mode.write() {
                *m = AppMode::Personal;
            }
        }
        self.set_active_tenant(None);
        self.enterprise.clear_local_session();
        if let Ok(mut g) = self.enterprise_storage.write() {
            *g = None;
        }
        let _ = self.personal_storage.delete_setting("last_enterprise_server");
        let _ = self
            .personal_storage
            .delete_setting("enterprise_last_verified_epoch");
        // 3. Wipe corporate fine-tuned GGUF weights downloaded from Enterprise Studio
        let ent_gguf_dir = self.data_root.join("models").join("enterprise_gguf");
        if ent_gguf_dir.exists() {
            let _ = std::fs::remove_dir_all(&ent_gguf_dir);
        }
        // 4. Cryptographically erase ALL Enterprise SQLite profiles & DEKs under `profiles/enterprise/`!
        if let Some(s) = srv {
            let pin_key = format!("pqc_pin:{}", storage::org_profile_hash(&s));
            let _ = self.personal_storage.delete_setting(&pin_key);
            let _ = ProfileStorage::remote_wipe_enterprise_profile(&self.data_root, &s);
        }
        if let Ok(wiped_hashes) = ProfileStorage::remote_wipe_all_enterprise_profiles(&self.data_root) {
            for h in wiped_hashes {
                let _ = self
                    .personal_storage
                    .delete_setting(&format!("pqc_pin:{}", h));
            }
        }
        // Re-anchor authoritative MDM pins & server URL for future login attempts
        self.reapply_mdm_pins();
        Ok(())
    }

    /// Submit 👍/👎 + employee correction for DPO training (automatically queues offline if Studio is unreachable!).
    pub async fn submit_dpo_feedback(
        &self,
        message_id: Option<&str>,
        payload: DpoFeedbackPayload,
    ) -> Result<DpoFeedbackResult, CoreError> {
        if let Some(mid) = message_id {
            let _ = self.with_active_storage(|s| {
                s.update_message_feedback(mid, &payload.rating, payload.corrected_answer.as_deref())
            });
        }

        // Always sanitize with Rust Decree 13 DLP before storing or sending!
        let sanitized_payload = DpoFeedbackPayload {
            prompt: self.dlp.scan_and_mask(&payload.prompt, false).sanitized_text,
            response: self.dlp.scan_and_mask(&payload.response, false).sanitized_text,
            rating: payload.rating.clone(),
            corrected_answer: payload
                .corrected_answer
                .as_deref()
                .map(|c| self.dlp.scan_and_mask(c, false).sanitized_text),
            model: payload.model.clone(),
            tenant_id: payload.tenant_id.clone(),
            source: payload.source.clone(),
        };

        if self.current_mode() != AppMode::Enterprise {
            return Ok(DpoFeedbackResult {
                delivered: false,
                queued_offline: false,
                dpo_recorded: false,
                dlp_sanitized: true,
                pqc_e2ee_decrypted: false,
                message: "Đã lưu đánh giá cục bộ trong hồ sơ Cá nhân (AES-256-GCM).".to_string(),
            });
        }

        self.enforce_enterprise_offline_ttl()?;

        match self
            .enterprise
            .submit_dpo_feedback(&sanitized_payload, &self.dlp)
            .await
        {
            Ok(res) => Ok(res),
            Err(EnterpriseError::RemoteWipeTriggered) => {
                self.perform_remote_wipe()?;
                Err(CoreError::Enterprise(EnterpriseError::RemoteWipeTriggered))
            }
            // P0-11: PQC fail-closed (422) or permanent 4xx validation/policy errors MUST NOT be masked as offline queue!
            Err(e @ EnterpriseError::Server(400..=499, _)) => Err(CoreError::Enterprise(e)),
            Err(_) => {
                // Offline resilience (network/5xx): queue sanitized DPO record in Enterprise SQLite outbox
                if let Ok(g) = self.enterprise_storage.read() {
                    if let Some(ref store) = *g {
                        store.enqueue_dpo_feedback(&sanitized_payload)?;
                    }
                }
                Ok(DpoFeedbackResult {
                    delivered: false,
                    queued_offline: true,
                    dpo_recorded: sanitized_payload.corrected_answer.is_some(),
                    dlp_sanitized: true,
                    pqc_e2ee_decrypted: false,
                    message: "Mất kết nối Studio — đã xếp hàng phản hồi DPO (mã hóa AES-256-GCM + đã che PII) và sẽ tự động đồng bộ qua kênh PQC khi có mạng.".to_string(),
                })
            }
        }
    }

    pub async fn flush_dpo_outbox(&self) -> usize {
        self.flush_dpo_outbox_detailed().await.flushed
    }

    pub async fn flush_dpo_outbox_detailed(&self) -> DpoFlushResult {
        const MAX_DPO_ATTEMPTS: u32 = 5;
        let items = match self.enterprise_storage.read() {
            Ok(g) => g
                .as_ref()
                .and_then(|s| s.list_pending_dpo_outbox_with_attempts().ok())
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        let mut flushed = 0usize;
        let mut last_error: Option<String> = None;
        for (id, payload, attempts) in items {
            if attempts >= MAX_DPO_ATTEMPTS {
                // Drop exhausted poison-pill item so newer DPO items aren't starved
                if let Ok(g) = self.enterprise_storage.read() {
                    if let Some(ref store) = *g {
                        let _ = store.remove_dpo_outbox_item(&id);
                    }
                }
                continue;
            }
            match self
                .enterprise
                .submit_dpo_feedback(&payload, &self.dlp)
                .await
            {
                Ok(_) => {
                    if let Ok(g) = self.enterprise_storage.read() {
                        if let Some(ref store) = *g {
                            let _ = store.remove_dpo_outbox_item(&id);
                            flushed += 1;
                        }
                    }
                }
                Err(EnterpriseError::RemoteWipeTriggered) => {
                    let _ = self.perform_remote_wipe();
                    last_error = Some(EnterpriseError::RemoteWipeTriggered.to_string());
                    break;
                }
                Err(EnterpriseError::Server(400 | 422, msg)) => {
                    // Permanent validation / policy / PQC rejection -> drop poison-pill and continue flushing!
                    last_error = Some(msg);
                    if let Ok(g) = self.enterprise_storage.read() {
                        if let Some(ref store) = *g {
                            let _ = store.remove_dpo_outbox_item(&id);
                        }
                    }
                    continue;
                }
                Err(EnterpriseError::Auth(401, msg)) => {
                    // Session expired -> wait for re-auth
                    last_error = Some(format!("Phiên xác thực hết hạn (401): {}", msg));
                    break;
                }
                Err(err) => {
                    // Transient network / 5xx error -> increment attempts, record last_error, drop if exhausted, pause flush
                    let err_msg = err.to_string();
                    last_error = Some(err_msg.clone());
                    if let Ok(g) = self.enterprise_storage.read() {
                        if let Some(ref store) = *g {
                            if let Ok(next_attempts) =
                                store.increment_dpo_outbox_attempts_with_error(&id, Some(&err_msg))
                            {
                                if next_attempts >= MAX_DPO_ATTEMPTS {
                                    let _ = store.remove_dpo_outbox_item(&id);
                                }
                            }
                        }
                    }
                    break;
                }
            }
        }
        let remaining = self
            .enterprise_storage
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.count_pending_dpo_outbox()))
            .unwrap_or(0);
        DpoFlushResult {
            flushed,
            remaining,
            error: last_error,
        }
    }

    pub fn dpo_outbox_status(&self) -> DpoOutboxStatus {
        match self.enterprise_storage.read() {
            Ok(g) => {
                if let Some(ref store) = *g {
                    let items = store.list_dpo_outbox_summaries().unwrap_or_default();
                    let pending_count = store.count_pending_dpo_outbox();
                    DpoOutboxStatus {
                        pending_count,
                        items,
                    }
                } else {
                    DpoOutboxStatus {
                        pending_count: 0,
                        items: Vec::new(),
                    }
                }
            }
            Err(_) => DpoOutboxStatus {
                pending_count: 0,
                items: Vec::new(),
            },
        }
    }

    pub async fn retry_dpo_outbox(&self) -> Result<DpoFlushResult, CoreError> {
        if self.current_mode() == AppMode::Enterprise {
            self.enforce_enterprise_offline_ttl()?;
        }
        Ok(self.flush_dpo_outbox_detailed().await)
    }

    fn mdm_pqc_pin_for_server(&self, norm_srv: Option<&str>) -> Option<(String, String)> {
        let mp = self.mdm_policy.as_ref()?;
        let ed = mp.pqc_ed25519_pub_hex.as_ref()?.clone();
        let ml = mp.pqc_mldsa65_fingerprint.clone().unwrap_or_default();
        if let (Some(target), Some(mdm_srv)) = (norm_srv, mp.server_url.as_deref()) {
            let matches = enterprise::normalize_server_url(mdm_srv)
                .map(|n| urls_same_origin(&n, target))
                .unwrap_or(false);
            if !matches {
                return None;
            }
        }
        Some((ed, ml))
    }

    /// Inspect current PQC Key Pin status (`"mdm" | "tofu" | "none"`), fingerprints, and whether user reset is permitted.
    pub fn pqc_pin_status(&self) -> PqcPinStatus {
        let raw_server = self
            .enterprise
            .server_url()
            .or_else(|| self.mdm_policy.as_ref().and_then(|m| m.server_url.clone()))
            .or_else(|| self.personal_storage.get_setting("last_enterprise_server"));
        let norm_server = raw_server
            .as_deref()
            .map(|s| enterprise::normalize_server_url(s).unwrap_or_else(|_| s.to_string()));

        if let Some((ed, ml)) = self.mdm_pqc_pin_for_server(norm_server.as_deref()) {
            return PqcPinStatus {
                server_url: norm_server,
                pinned: true,
                source: "mdm".to_string(),
                mdm_locked: true,
                ed25519_fingerprint: (!ed.is_empty()).then_some(ed),
                mldsa65_fingerprint: (!ml.is_empty()).then_some(ml),
                can_reset: false,
            };
        }

        if let Some(ref srv) = norm_server {
            let mem_pin = self.enterprise.get_pinned_pqc_keys(srv);
            let persisted_pin = self
                .personal_storage
                .get_setting(&format!("pqc_pin:{}", storage::org_profile_hash(srv)))
                .and_then(|raw| {
                    raw.split_once('|')
                        .map(|(e, m)| (e.to_string(), m.to_string()))
                });
            if let Some((ed, ml)) = mem_pin.or(persisted_pin) {
                return PqcPinStatus {
                    server_url: Some(srv.clone()),
                    pinned: true,
                    source: "tofu".to_string(),
                    mdm_locked: false,
                    ed25519_fingerprint: (!ed.is_empty()).then_some(ed),
                    mldsa65_fingerprint: (!ml.is_empty()).then_some(ml),
                    can_reset: true,
                };
            }
        }

        PqcPinStatus {
            server_url: norm_server,
            pinned: false,
            source: "none".to_string(),
            mdm_locked: false,
            ed25519_fingerprint: None,
            mldsa65_fingerprint: None,
            can_reset: false,
        }
    }

    /// Explicitly reset a locally learned TOFU PQC key pin (e.g. after planned Studio key rotation).
    /// FAIL-CLOSED: refuses to reset or override an IT MDM-locked pin!
    pub fn reset_pqc_pin(&self) -> Result<PqcPinStatus, CoreError> {
        let status = self.pqc_pin_status();
        if status.mdm_locked
            || self
                .mdm_policy
                .as_ref()
                .and_then(|m| m.pqc_ed25519_pub_hex.as_ref())
                .is_some()
        {
            return Err(CoreError::Message(
                "Chính sách MDM Doanh nghiệp đang khóa PQC Pin — từ chối đặt lại khóa ghim của Quản trị viên IT."
                    .to_string(),
            ));
        }
        if let Some(ref srv) = status.server_url {
            self.personal_storage.clear_tofu_pqc_pin(srv)?;
            self.enterprise.clear_pqc_pin_and_cache(srv);
        }
        Ok(self.pqc_pin_status())
    }

    // ------------------------------------------------------------------
    // P0: Air-Gapped Corporate GGUF & ONNX Embedding Sync from Studio
    // ------------------------------------------------------------------
    pub async fn list_studio_artifacts(&self) -> Result<StudioArtifactsPayload, CoreError> {
        self.enforce_enterprise_offline_ttl()?;
        match self.enterprise.fetch_studio_artifacts().await {
            Ok(p) => Ok(p),
            Err(EnterpriseError::RemoteWipeTriggered) => {
                self.perform_remote_wipe()?;
                Err(CoreError::Enterprise(EnterpriseError::RemoteWipeTriggered))
            }
            Err(e) => Err(CoreError::Enterprise(e)),
        }
    }

    /// Download an Air-Gapped ONNX embedding bundle (e.g. `bge-m3-int8` or `multilingual-e5-small-int8`)
    /// directly from EvoNet-Studio (zero HuggingFace internet access required) with SHA-256 verification.
    pub async fn sync_onnx_from_studio(&self, preset_id: &str) -> Result<ArtifactDownloadResult, CoreError> {
        let catalog = self.list_studio_artifacts().await?;
        let bundle = catalog
            .onnx_bundles
            .into_iter()
            .find(|b| b.id == preset_id)
            .ok_or_else(|| {
                CoreError::Message(format!(
                    "Không tìm thấy gói ONNX '{}' trên máy chủ EvoNet-Studio.",
                    preset_id
                ))
            })?;

        let safe_bundle_id = sanitize_single_path_component(&bundle.id, "bundle.id")?;
        let dest_dir = self.data_root.join("models").join("embeddings").join(&safe_bundle_id);
        let mut total_bytes = 0u64;
        let mut all_verified = true;
        let mut all_pqc_verified = !bundle.files.is_empty();
        for f in &bundle.files {
            let safe_rel = sanitize_relative_subpath(&f.rel_path, "rel_path")?;
            let dest_file = dest_dir.join(&safe_rel);
            let (written, verified, pqc_ok) = match self
                .enterprise
                .download_studio_artifact_verified(
                    "onnx",
                    &bundle.id,
                    Some(&f.rel_path),
                    &dest_file,
                    Some(&f.sha256),
                )
                .await
            {
                Ok(v) => v,
                Err(EnterpriseError::RemoteWipeTriggered) => {
                    self.perform_remote_wipe()?;
                    return Err(CoreError::Enterprise(EnterpriseError::RemoteWipeTriggered));
                }
                Err(e) => return Err(CoreError::Enterprise(e)),
            };
            total_bytes += written;
            all_verified &= verified;
            all_pqc_verified &= pqc_ok;
        }

        // Activate this preset in LocalEmbedder immediately
        let ollama_url = self.runtime_cfg.read().expect("cfg").ollama_url.clone();
        if let Ok(mut emb) = self.embedder.write() {
            *emb = Arc::new(LocalEmbedder::with_data_root(
                self.data_root.clone(),
                self.data_root.join("models"),
                &bundle.id,
                ollama_url,
            ));
        }
        let _ = self.personal_storage.set_setting("embedding_preset", &bundle.id);

        Ok(ArtifactDownloadResult {
            kind: "onnx".to_string(),
            artifact_id: bundle.id,
            local_path: dest_dir.display().to_string(),
            bytes_written: total_bytes,
            sha256_verified: all_verified,
            pqc_signature_verified: all_pqc_verified,
        })
    }

    /// Download a corporate fine-tuned GGUF model (e.g. `@production`) from EvoNet-Studio for Hybrid Offline Failover.
    pub async fn download_gguf_from_studio(&self, artifact_id: &str) -> Result<ArtifactDownloadResult, CoreError> {
        let catalog = self.list_studio_artifacts().await?;
        if !catalog.allow_local_fallback {
            return Err(CoreError::Message(
                "Quản trị viên đã tắt quyền tải model nội bộ chạy offline (allow_local_fallback=false).".to_string(),
            ));
        }
        let item = catalog
            .gguf_models
            .into_iter()
            .find(|g| g.id == artifact_id || g.name == artifact_id)
            .ok_or_else(|| {
                CoreError::Message(format!(
                    "Không tìm thấy model GGUF '{}' trên EvoNet-Studio.",
                    artifact_id
                ))
            })?;

        let safe_name = sanitize_single_path_component(&item.name, "gguf.name")?;
        let dest = self
            .data_root
            .join("models")
            .join("enterprise_gguf")
            .join(&safe_name);
        let (written, verified, pqc_ok) = match self
            .enterprise
            .download_studio_artifact_verified(
                "gguf",
                &item.id,
                None,
                &dest,
                Some(&item.sha256),
            )
            .await
        {
            Ok(v) => v,
            Err(EnterpriseError::RemoteWipeTriggered) => {
                self.perform_remote_wipe()?;
                return Err(CoreError::Enterprise(EnterpriseError::RemoteWipeTriggered));
            }
            Err(e) => return Err(CoreError::Enterprise(e)),
        };

        Ok(ArtifactDownloadResult {
            kind: "gguf".to_string(),
            artifact_id: item.id,
            local_path: dest.display().to_string(),
            bytes_written: written,
            sha256_verified: verified,
            pqc_signature_verified: pqc_ok,
        })
    }

    /// Verify bi-directional Post-Quantum Hybrid E2EE tunnel (`X25519 + ML-KEM-768 + AES-256-GCM`) with Studio.
    pub async fn pqc_tunnel_ping(&self, nonce: &str) -> Result<serde_json::Value, CoreError> {
        self.enterprise
            .pqc_tunnel_call("ping", serde_json::json!({ "nonce": nonce }))
            .await
            .map_err(CoreError::Enterprise)
    }

    // ------------------------------------------------------------------
    // P2: Managed Sidecar Lifecycle (`llama-server`), ONNX Public Download & VN Solutions
    // ------------------------------------------------------------------
    pub fn sidecar_status(&self) -> SidecarStatus {
        self.sidecar.status()
    }

    pub fn start_llama_sidecar(
        &self,
        model_path: &Path,
        ctx_size: u32,
        gpu_layers: i32,
    ) -> Result<SidecarStatus, CoreError> {
        let port = 18081u16;
        self.sidecar
            .start_llama_server(model_path, port, ctx_size, gpu_layers)
            .map_err(CoreError::Message)
    }

    pub fn stop_llama_sidecar(&self) -> SidecarStatus {
        self.sidecar.stop_llama_server()
    }

    pub async fn download_onnx_preset(&self, preset_id: &str) -> Result<EmbeddingBundleStatus, CoreError> {
        let ollama_url = self.runtime_cfg.read().expect("cfg").ollama_url.clone();
        let emb = Arc::new(LocalEmbedder::with_data_root(
            self.data_root.clone(),
            self.data_root.join("models"),
            preset_id,
            ollama_url,
        ));
        let status = emb.download_preset_bundle(None).await?;
        if let Ok(mut g) = self.embedder.write() {
            *g = emb;
        }
        let _ = self.personal_storage.set_setting("embedding_preset", preset_id);
        Ok(status)
    }

    /// Read text from a local file (`.pdf`, `.docx`, `.xlsx`, `.txt`, or image `.png`/`.jpg`/`.webp`),
    /// automatically triggering Vietnamese OCR for images and scanned PDFs.
    async fn read_solution_file_text(&self, fp: &Path) -> Result<(String, String, bool, Option<String>), CoreError> {
        let ext = fp
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if is_ocr_image_extension(&ext) {
            let ocr_res = self.ocr_document_file(fp, None).await?;
            return Ok((ocr_res.source_name, ocr_res.text, true, Some(ocr_res.engine)));
        }
        let parsed = parse_document(fp)?;
        if parsed.needs_ocr && ext == "pdf" {
            if let Ok(ocr_res) = self.ocr_document_file(fp, None).await {
                if !ocr_res.text.trim().is_empty() {
                    return Ok((parsed.file_name, ocr_res.text, true, Some(ocr_res.engine)));
                }
            }
        }
        let joined = parsed
            .sections
            .into_iter()
            .map(|(_, s)| s)
            .collect::<Vec<_>>()
            .join("\n\n");
        Ok((parsed.file_name, joined, false, None))
    }

    /// Review a Vietnamese contract (from pasted text or local `.docx`/`.pdf`/`.txt`/image scan).
    /// Uses `EvoNet-Studio Enterprise` when connected in Enterprise mode, or pure-Rust Legal Auditor 100% offline!
    pub async fn review_vn_contract(
        &self,
        text: Option<&str>,
        file_path: Option<&Path>,
        contract_type: &str,
    ) -> Result<LegalReviewResult, CoreError> {
        self.enforce_enterprise_offline_ttl()?;
        let (content, ocr_used, ocr_engine) = if let Some(fp) = file_path {
            let (_name, txt, used, eng) = self.read_solution_file_text(fp).await?;
            (txt, used, eng)
        } else {
            (text.unwrap_or("").trim().to_string(), false, None)
        };
        if content.is_empty() {
            return Err(CoreError::Message("Vui lòng nhập nội dung hoặc chọn tệp hợp đồng (Word/PDF/Ảnh scan).".to_string()));
        }

        if self.current_mode() == AppMode::Enterprise {
            let dlp_res = self.dlp.scan_and_mask(&content, false);
            if dlp_res.action == "block" {
                return Err(CoreError::Enterprise(EnterpriseError::Server(
                    400,
                    "🛡️ Bị chặn bởi chính sách DLP Doanh nghiệp: hợp đồng chứa thông tin mật cấm gửi tới Studio.".to_string(),
                )));
            }
            let send_content = if dlp_res.action == "mask" {
                dlp_res.sanitized_text.as_str()
            } else {
                content.as_str()
            };
            match self
                .enterprise
                .review_legal_via_studio(send_content, None, contract_type)
                .await
            {
                Err(EnterpriseError::RemoteWipeTriggered) => {
                    self.perform_remote_wipe()?;
                    return Err(CoreError::Enterprise(EnterpriseError::RemoteWipeTriggered));
                }
                Ok(studio_res) => {
                let alerts: Vec<LegalRiskAlert> = studio_res
                    .get("alerts")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .map(|a| LegalRiskAlert {
                                severity: a
                                    .get("severity")
                                    .or_else(|| a.get("muc_do"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("medium")
                                    .to_ascii_lowercase(),
                                title: a
                                    .get("title")
                                    .or_else(|| a.get("rule"))
                                    .or_else(|| a.get("category"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("Cảnh báo pháp lý")
                                    .to_string(),
                                clause_excerpt: a
                                    .get("excerpt")
                                    .or_else(|| a.get("clause"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                                recommendation: a
                                    .get("recommendation")
                                    .or_else(|| a.get("suggestion"))
                                    .or_else(|| a.get("message"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let alerts_count = studio_res
                    .get("alerts_count")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as usize)
                    .unwrap_or(alerts.len());
                let ctype = studio_res
                    .get("contract_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or(contract_type)
                    .to_string();
                return Ok(LegalReviewResult {
                    contract_type: ctype,
                    alerts_count,
                    risk_score: ((alerts_count as u32) * 18).min(100),
                    summary: studio_res
                        .get("summary")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| format!("EvoNet-Studio Enterprise phát hiện {} cảnh báo rủi ro.", alerts_count)),
                    alerts,
                    source: "enterprise_studio".to_string(),
                    ocr_used,
                    ocr_engine,
                });
                }
                Err(_) => {}
            }
        }

        let mut res = review_contract_offline(&content, contract_type);
        res.ocr_used = ocr_used;
        res.ocr_engine = ocr_engine;
        Ok(res)
    }

    /// Extract structured fields from Vietnamese VAT invoices or contracts (from text, `.pdf`, `.xlsx`, `.docx`, or scanned image).
    pub async fn extract_vn_structured(
        &self,
        text: Option<&str>,
        file_path: Option<&Path>,
        preset: &str,
    ) -> Result<ExtractedRecord, CoreError> {
        self.enforce_enterprise_offline_ttl()?;
        let (source_name, content, ocr_used, ocr_engine) = if let Some(fp) = file_path {
            self.read_solution_file_text(fp).await?
        } else {
            ("van_ban_truc_tiep.txt".to_string(), text.unwrap_or("").trim().to_string(), false, None)
        };
        if content.is_empty() {
            return Err(CoreError::Message("Vui lòng nhập văn bản hoặc chọn tệp hóa đơn / ảnh chụp / PDF scan.".to_string()));
        }

        if self.current_mode() == AppMode::Enterprise {
            let dlp_res = self.dlp.scan_and_mask(&content, false);
            if dlp_res.action == "block" {
                return Err(CoreError::Enterprise(EnterpriseError::Server(
                    400,
                    "🛡️ Bị chặn bởi chính sách DLP Doanh nghiệp: tài liệu chứa thông tin mật cấm gửi tới Studio.".to_string(),
                )));
            }
            let send_content = if dlp_res.action == "mask" {
                dlp_res.sanitized_text.as_str()
            } else {
                content.as_str()
            };
            match self.enterprise.extract_via_studio(send_content, preset).await {
                Err(EnterpriseError::RemoteWipeTriggered) => {
                    self.perform_remote_wipe()?;
                    return Err(CoreError::Enterprise(EnterpriseError::RemoteWipeTriggered));
                }
                Ok(studio_res) => {
                if let Some(first) = studio_res
                    .get("records")
                    .and_then(|v| v.as_array())
                    .and_then(|arr| arr.first())
                {
                    let mut fields = std::collections::BTreeMap::new();
                    let obj_src = first.get("fields").unwrap_or(first);
                    if let Some(map) = obj_src.as_object() {
                        for (k, v) in map {
                            if k == "source" || k == "preset" {
                                continue;
                            }
                            let val_s = match v {
                                serde_json::Value::String(s) => s.clone(),
                                serde_json::Value::Null => continue,
                                other => other.to_string(),
                            };
                            if !val_s.trim().is_empty() {
                                fields.insert(k.clone(), val_s);
                            }
                        }
                    }
                    if !fields.is_empty() {
                        return Ok(ExtractedRecord {
                            source: source_name,
                            preset: preset.to_string(),
                            fields,
                            ocr_used,
                            ocr_engine,
                        });
                    }
                }
                }
                Err(_) => {}
            }
        }

        let mut rec = extract_vn_document_offline(&content, preset, &source_name);
        rec.ocr_used = ocr_used;
        rec.ocr_engine = ocr_engine;
        Ok(rec)
    }

    pub fn export_extracted_csv(&self, records: &[ExtractedRecord]) -> String {
        records_to_utf8_bom_csv(records)
    }

    // ------------------------------------------------------------------
    // Wave 2: 1-Click Model Hub (llama-server + Vietnamese GGUF),
    // Vietnamese OCR & Signed Auto-Updater
    // ------------------------------------------------------------------
    pub fn curated_gguf_catalog(&self) -> Vec<CuratedGgufSpec> {
        curated_gguf_catalog()
    }

    pub fn llama_server_binary_spec(&self) -> LlamaServerBinarySpec {
        let hw = detect_hardware_profile();
        llama_server_binary_spec_for_host(&hw)
    }

    pub fn list_download_tasks(&self) -> Vec<DownloadProgressEvent> {
        self.downloads.list_tasks()
    }

    pub fn cancel_download(&self, download_id: &str) -> bool {
        self.downloads.cancel_download(download_id)
    }

    /// 1-Click install official or custom `llama-server` binary into `<data_root>/sidecars/bin/` with progress + SHA-256 verification.
    pub async fn install_llama_server_sidecar(
        &self,
        download_id: Option<String>,
        custom_url: Option<&str>,
        expected_sha256: Option<&str>,
        progress_tx: Option<mpsc::Sender<DownloadProgressEvent>>,
    ) -> Result<DownloadProgressEvent, CoreError> {
        let mut spec = self.llama_server_binary_spec();
        let mut require_sha = spec.expected_sha256.is_some();
        let mut eff_sha = expected_sha256
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| spec.expected_sha256.clone());
        if let Some(u) = custom_url.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            let validated_sha = validate_custom_https_and_sha256(u, expected_sha256)?;
            spec.download_url = u.to_string();
            if u.ends_with(".tar.gz") || u.ends_with(".tgz") {
                spec.archive_format = "tar.gz".to_string();
            }
            eff_sha = Some(validated_sha);
            require_sha = true;
        }
        let policy = DownloadVerifyPolicy {
            expected_sha256: eff_sha,
            require_sha256: require_sha,
            ..Default::default()
        };
        let bin_dir = self.sidecar.sidecar_bin_dir();
        self.downloads
            .install_llama_server_from_archive(download_id, &spec, &bin_dir, &policy, progress_tx)
            .await
            .map_err(CoreError::Message)
    }

    /// 1-Click download a curated Vietnamese GGUF model (or custom URL) with live progress bar + SHA-256 verification.
    pub async fn download_curated_gguf(
        &self,
        download_id: Option<String>,
        spec_id: &str,
        custom_url: Option<&str>,
        custom_filename: Option<&str>,
        expected_sha256: Option<&str>,
        progress_tx: Option<mpsc::Sender<DownloadProgressEvent>>,
    ) -> Result<DownloadProgressEvent, CoreError> {
        let (item_id, label, url, filename, default_sha, require_sha) = if let Some(u) =
            custom_url.map(|s| s.trim()).filter(|s| !s.is_empty())
        {
            let validated_sha = validate_custom_https_and_sha256(u, expected_sha256)?;
            let fname = custom_filename
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    u.rsplit('/')
                        .next()
                        .unwrap_or("custom-model.gguf")
                        .split('?')
                        .next()
                        .unwrap_or("custom-model.gguf")
                        .to_string()
                });
            let safe_fname = sanitize_single_path_component(&fname, "custom_filename")?;
            if !safe_fname.to_ascii_lowercase().ends_with(".gguf") {
                return Err(CoreError::Message("Tên tệp GGUF không hợp lệ (phải kết thúc bằng .gguf).".to_string()));
            }
            (spec_id.to_string(), safe_fname.clone(), u.to_string(), safe_fname, Some(validated_sha), true)
        } else {
            let spec = curated_gguf_catalog()
                .into_iter()
                .find(|m| m.id == spec_id || m.filename == spec_id)
                .ok_or_else(|| CoreError::Message(format!("Không tìm thấy model '{}' trong danh mục GGUF Tiếng Việt.", spec_id)))?;
            let req_sha = spec.expected_sha256.is_some();
            (spec.id, spec.name, spec.download_url, spec.filename, spec.expected_sha256, req_sha)
        };

        let dest = self.data_root.join("models").join("gguf").join(&filename);
        let policy = DownloadVerifyPolicy {
            expected_sha256: expected_sha256
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or(default_sha),
            require_sha256: require_sha,
            ..Default::default()
        };
        self.downloads
            .download_file_verified(
                download_id,
                &item_id,
                "gguf",
                &label,
                &url,
                &[],
                &dest,
                &policy,
                progress_tx,
            )
            .await
            .map_err(CoreError::Message)
    }

    /// Stream an Enterprise Studio internal GGUF model with live progress bar + mandatory SHA-256 & PQC ML-DSA-65 verification.
    pub async fn download_gguf_from_studio_with_progress(
        &self,
        download_id: Option<String>,
        artifact_id: &str,
        progress_tx: Option<mpsc::Sender<DownloadProgressEvent>>,
    ) -> Result<DownloadProgressEvent, CoreError> {
        let catalog = self.list_studio_artifacts().await?;
        if !catalog.allow_local_fallback {
            return Err(CoreError::Message(
                "Quản trị viên đã tắt quyền tải model nội bộ chạy offline (allow_local_fallback=false).".to_string(),
            ));
        }
        let item = catalog
            .gguf_models
            .into_iter()
            .find(|g| g.id == artifact_id || g.name == artifact_id)
            .ok_or_else(|| {
                CoreError::Message(format!(
                    "Không tìm thấy model GGUF '{}' trên EvoNet-Studio.",
                    artifact_id
                ))
            })?;

        let safe_name = sanitize_single_path_component(&item.name, "gguf.name")?;
        let (url, headers) = self
            .enterprise
            .artifact_download_request_spec("gguf", &item.id, None)?;
        let dest = self
            .data_root
            .join("models")
            .join("enterprise_gguf")
            .join(&safe_name);

        // P0: Always anchor PQC verification to verified/pinned Studio keys (NEVER trust untrusted catalog.pqc_signing_public_key!)
        let trusted_pk = self
            .enterprise
            .cached_pqc_doc()
            .and_then(|d| d.signing_public_key);
        let (ed_pub, ml_pub, require_pqc) = match trusted_pk {
            Some(pk) => (Some(pk.ed25519_pub), Some(pk.mldsa65_pub), true),
            None => (None, None, item.pqc_signature.is_some()),
        };

        let policy = DownloadVerifyPolicy {
            expected_sha256: Some(item.sha256.clone()),
            require_sha256: true,
            pqc_signature: item.pqc_signature.clone(),
            expected_ed25519_pub_hex: ed_pub,
            expected_mldsa65_pub_b64: ml_pub,
            require_pqc_signature: require_pqc,
        };

        self.downloads
            .download_file_verified(
                download_id,
                &item.id,
                "enterprise_gguf",
                &format!("🏢 {}", item.name),
                &url,
                &headers,
                &dest,
                &policy,
                progress_tx,
            )
            .await
            .map_err(CoreError::Message)
    }

    pub async fn ocr_capabilities(&self) -> OcrCapabilities {
        let ollama_url = self.runtime_cfg.read().expect("cfg").ollama_url.clone();
        let ent_connected = self.current_mode() == AppMode::Enterprise && self.enterprise.has_active_session();
        detect_ocr_capabilities(&self.sidecar.sidecar_bin_dir(), &ollama_url, ent_connected).await
    }

    /// Stage 3 Edge Vision: Analyze a scanned document image via EvoNet-Studio (`/api/vision/analyze`)
    /// with strict P0 image extension allowlist & Enterprise Remote-Wipe enforcement.
    pub async fn vision_analyze_document(
        &self,
        path: &Path,
        auto_deskew: bool,
        mask_visual_pii: bool,
    ) -> Result<serde_json::Value, CoreError> {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if !is_ocr_image_extension(&ext) {
            return Err(CoreError::Message(format!(
                "Định dạng '.{}' không được phép gửi tới Edge Vision (chỉ hỗ trợ ảnh PNG/JPG/WEBP/BMP/TIFF).",
                ext
            )));
        }
        if !self.enterprise.has_active_session() {
            return Err(CoreError::Message(
                "Cần kết nối EvoNet-Studio Enterprise để chạy Edge Vision phân tích tài liệu & bố cục.".to_string(),
            ));
        }
        match self
            .enterprise
            .analyze_document_vision_via_studio(path, auto_deskew, mask_visual_pii)
            .await
        {
            Ok(v) => Ok(v),
            Err(EnterpriseError::RemoteWipeTriggered) => {
                self.perform_remote_wipe()?;
                Err(CoreError::Enterprise(EnterpriseError::RemoteWipeTriggered))
            }
            Err(e) => Err(CoreError::Enterprise(e)),
        }
    }

    /// Stage 3 Edge Vision: Redact visual PII (faces, official red stamps, blue signatures, QR codes)
    /// under Decree 13/2023/ND-CP via EvoNet-Studio (`/api/vision/redact-pii`).
    pub async fn vision_redact_image_pii(
        &self,
        path: &Path,
        mask_faces: bool,
        mask_stamps: bool,
        mask_signatures: bool,
        mask_qr: bool,
        method: &str,
    ) -> Result<serde_json::Value, CoreError> {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if !is_ocr_image_extension(&ext) {
            return Err(CoreError::Message(format!(
                "Định dạng '.{}' không được phép gửi tới Lá chắn Che PII Ảnh (chỉ hỗ trợ ảnh PNG/JPG/WEBP/BMP/TIFF).",
                ext
            )));
        }
        if !self.enterprise.has_active_session() {
            return Err(CoreError::Message(
                "Cần kết nối EvoNet-Studio Enterprise để chạy Lá chắn Che PII Hình Ảnh (NĐ 13).".to_string(),
            ));
        }
        let clean_method = match method {
            "gaussian" => "gaussian",
            "box" => "box",
            _ => "pixelate",
        };
        match self
            .enterprise
            .redact_image_pii_via_studio(path, mask_faces, mask_stamps, mask_signatures, mask_qr, clean_method)
            .await
        {
            Ok(v) => Ok(v),
            Err(EnterpriseError::RemoteWipeTriggered) => {
                self.perform_remote_wipe()?;
                Err(CoreError::Enterprise(EnterpriseError::RemoteWipeTriggered))
            }
            Err(e) => Err(CoreError::Enterprise(e)),
        }
    }

    /// Run Vietnamese OCR on a scanned PDF or image (Tier 1 Tesseract offline -> Tier 2 Ollama Vision LLM -> Tier 3 Enterprise Studio OCR).
    pub async fn ocr_document_file(
        &self,
        path: &Path,
        preferred_engine: Option<&str>,
    ) -> Result<OcrResult, CoreError> {
        let ollama_url = self.runtime_cfg.read().expect("cfg").ollama_url.clone();
        let bin_dir = self.sidecar.sidecar_bin_dir();
        let ent_connected = self.current_mode() == AppMode::Enterprise && self.enterprise.has_active_session();

        // P0: Enforce strict OCR file extension allowlist BEFORE any Enterprise Studio upload branch (blocks arbitrary file exfil like ~/.ssh/id_rsa!)
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if ext != "pdf" && !is_ocr_image_extension(&ext) {
            return Err(CoreError::Message(format!(
                "Định dạng '.{}' không được phép gửi tới OCR (chỉ hỗ trợ PDF và ảnh PNG/JPG/WEBP/BMP/TIFF).",
                ext
            )));
        }

        let pref = preferred_engine.unwrap_or("auto");
        if pref == "enterprise_studio" {
            if !ent_connected {
                return Err(CoreError::Message("Chưa kết nối EvoNet-Studio Enterprise để chạy Studio OCR.".to_string()));
            }
            return match self.enterprise.ocr_file_via_studio(path, true).await {
                Ok(v) => Ok(v),
                Err(EnterpriseError::RemoteWipeTriggered) => {
                    self.perform_remote_wipe()?;
                    Err(CoreError::Enterprise(EnterpriseError::RemoteWipeTriggered))
                }
                Err(e) => Err(CoreError::Enterprise(e)),
            };
        }

        // Try local offline OCR first (100% private on device)
        match ocr_file_offline(path, &bin_dir, &ollama_url, Some(pref), 12).await {
            Ok(mut res) => {
                // Apply client-side Decree 13 DLP preview in Enterprise mode
                if self.current_mode() == AppMode::Enterprise && !res.text.is_empty() {
                    let dlp = self.dlp.scan_and_mask(&res.text, false);
                    if dlp.action == "mask" && dlp.total_matches > 0 {
                        res.text = dlp.sanitized_text;
                        res.char_count = res.text.chars().count();
                        res.dlp_masked = true;
                        res.dlp_matches = dlp.total_matches;
                    }
                }
                Ok(res)
            }
            Err(local_err) => {
                // Graceful fallback to Enterprise Studio OCR when connected in Enterprise mode
                if ent_connected && pref == "auto" {
                    return match self.enterprise.ocr_file_via_studio(path, true).await {
                        Ok(v) => Ok(v),
                        Err(EnterpriseError::RemoteWipeTriggered) => {
                            self.perform_remote_wipe()?;
                            Err(CoreError::Enterprise(EnterpriseError::RemoteWipeTriggered))
                        }
                        Err(e) => Err(CoreError::Enterprise(e)),
                    };
                }
                Err(CoreError::Message(local_err))
            }
        }
    }

    /// Check for signed EvoNet Desktop updates from Enterprise Air-Gapped Mirror or official EvoNet Portal (with PQC ML-DSA-65 verification).
    pub async fn check_desktop_update(&self, signing_ready: bool) -> UpdateCheckResult {
        let ent_url = if self.current_mode() == AppMode::Enterprise {
            self.enterprise.server_url()
        } else {
            None
        };
        let pinned_ent = ent_url
            .as_deref()
            .and_then(|u| self.enterprise.get_pinned_pqc_keys(u));
        let pinned_refs = pinned_ent
            .as_ref()
            .map(|(ed, fp)| (ed.as_str(), fp.as_str()));
        run_update_check_with_pins(None, ent_url.as_deref(), pinned_refs, signing_ready).await
    }

    // ------------------------------------------------------------------
    // Wave 3: Direct MS Word / Outlook / Zalo Work Local Office Bridge
    // ------------------------------------------------------------------
    pub fn runtime_config_snapshot(&self) -> LocalRuntimeConfig {
        let mut cfg = self.runtime_cfg.read().expect("cfg").clone();
        cfg.llama_server_api_key = self.sidecar.current_api_key();
        cfg
    }

    pub fn office_bridge_token(&self) -> String {
        self.office_bridge_token
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn rotate_office_bridge_token(&self) -> Result<OfficeBridgeStatus, CoreError> {
        let mut raw = [0u8; 24];
        rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut raw);
        let new_tok = format!("evn_office_{}", hex::encode(raw));
        self.personal_storage
            .set_setting("office_bridge_token", &new_tok)?;
        if let Ok(mut g) = self.office_bridge_token.write() {
            *g = new_tok;
        }
        Ok(self.office_bridge_status())
    }

    pub fn set_office_bridge_running(&self, running: bool, port: u16) {
        self.set_office_bridge_runtime(running, port, false, None);
    }

    pub fn set_office_bridge_runtime(
        &self,
        running: bool,
        port: u16,
        tls_enabled: bool,
        tls_cert_path: Option<String>,
    ) {
        if let Ok(mut g) = self.office_bridge_state.write() {
            *g = OfficeBridgeRuntimeState {
                running,
                port,
                tls_enabled,
                tls_cert_path,
            };
        }
    }

    pub fn office_bridge_status(&self) -> OfficeBridgeStatus {
        let st = self
            .office_bridge_state
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();
        let scheme = if st.tls_enabled { "https" } else { "http" };
        let bind_url = format!("{}://127.0.0.1:{}", scheme, st.port);
        OfficeBridgeStatus {
            running: st.running,
            taskpane_url: format!("{}/addin/taskpane.html", bind_url),
            manifest_url: format!("{}/addin/manifest.xml", bind_url),
            bind_url,
            token: self.office_bridge_token(),
            tls_enabled: st.tls_enabled,
            tls_cert_path: st.tls_cert_path,
            supported_apps: vec![
                "Microsoft Word (Office.js Add-in)".to_string(),
                "Microsoft Outlook (Office.js Add-in + DLP NĐ13)".to_string(),
                "Zalo Work (Chrome/Edge/Cốc Cốc Extension)".to_string(),
            ],
        }
    }

    // ------------------------------------------------------------------
    // Quick Bar helpers
    // ------------------------------------------------------------------
    pub fn quick_presets(&self, active_app: &str) -> Vec<QuickActionPreset> {
        presets_for_app(active_app)
    }

    pub fn scan_dlp_preview(&self, text: &str, reversible: bool) -> DlpScanResult {
        self.dlp.scan_and_mask(text, reversible)
    }
}

pub fn generate_random_hex_token(byte_len: usize) -> String {
    let mut raw = vec![0u8; byte_len.clamp(16, 64)];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut raw);
    hex::encode(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;

    #[tokio::test]
    async fn test_end_to_end_personal_rag_ingestion_and_search() {
        let tmp = TempDir::new().unwrap();
        let core = EvoNetCore::new(Some(tmp.path().to_path_buf())).unwrap();

        let doc_path = tmp.path().join("QuyCheCongTy.txt");
        let mut f = std::fs::File::create(&doc_path).unwrap();
        writeln!(
            f,
            "Điều 1. Chính sách làm việc từ xa\nNhân viên EvoNet được đăng ký làm việc từ xa tối đa 2 ngày mỗi tuần.\n\nĐiều 2. Bảo mật thông tin\nNghiêm cấm gửi số CCCD khách hàng ra ngoài phạm vi hệ thống nội bộ."
        )
        .unwrap();

        let doc = core.ingest_local_file(&doc_path).await.unwrap();
        assert_eq!(doc.name, "QuyCheCongTy.txt");
        assert!(doc.chunk_count >= 1);

        // Search without Vietnamese diacritics
        let hits = core.search_local_rag("lam viec tu xa may ngay", 3).await.unwrap();
        assert!(!hits.is_empty());
        assert!(hits[0].text.contains("2 ngày mỗi tuần"));
    }

    #[tokio::test]
    async fn test_p0_security_path_traversal_dlp_vault_office_and_enterprise_guards() {
        let tmp = TempDir::new().unwrap();
        let core = EvoNetCore::new(Some(tmp.path().to_path_buf())).unwrap();

        // 1. Path traversal sanitization rejects .., /, \, drive letters
        assert!(sanitize_single_path_component("../../.bashrc", "name").is_err());
        assert!(sanitize_single_path_component("a/b.gguf", "name").is_err());
        assert!(sanitize_single_path_component("C:\\evil.gguf", "name").is_err());
        assert!(sanitize_single_path_component("valid-model.gguf", "name").is_ok());
        assert!(sanitize_relative_subpath("../escape.onnx", "rel").is_err());
        assert!(sanitize_relative_subpath("/etc/passwd", "rel").is_err());
        assert!(sanitize_relative_subpath("onnx/model.onnx", "rel").is_ok());

        // 2. Custom URL downloads require HTTPS + 64-char SHA-256
        assert!(validate_custom_https_and_sha256("http://evil.example/llama.zip", Some(&"a".repeat(64))).is_err());
        assert!(validate_custom_https_and_sha256("https://mirror.example/llama.zip", None).is_err());
        assert!(validate_custom_https_and_sha256("https://mirror.example/llama.zip", Some(&"a".repeat(64))).is_ok());

        // 3. Enterprise URL requires HTTPS for public remote hosts, allows LAN/loopback HTTP
        assert!(enterprise::normalize_server_url("http://studio.public-corp.com").is_err());
        assert!(enterprise::normalize_server_url("https://studio.public-corp.com").is_ok());
        assert!(enterprise::normalize_server_url("http://127.0.0.1:17869").is_ok());
        assert!(enterprise::normalize_server_url("http://192.168.1.50:8080").is_ok());

        // 4. DLP catches zero-width & fullwidth CCCD/API-key evasion
        let zws_cccd = "Số CCCD: 001\u{200B}092\u{200C}012345 và fullwidth ００１０９２０１２３４５";
        let dlp_res = core.scan_dlp_preview(zws_cccd, false);
        assert!(dlp_res.total_matches >= 2);
        assert!(!dlp_res.sanitized_text.contains("001092012345"));

        // 5. OCR rejects non-image/non-PDF files (blocks arbitrary file upload like ~/.ssh/id_rsa)
        let fake_key = tmp.path().join("id_rsa");
        std::fs::write(&fake_key, "PRIVATE KEY").unwrap();
        let ocr_err = core.ocr_document_file(&fake_key, Some("enterprise_studio")).await;
        assert!(ocr_err.is_err());

        // 6. Office Bridge rejects Origin: null and wildcard chrome-extension://
        assert!(!office_bridge::is_allowed_office_origin("null"));
        assert!(!office_bridge::is_allowed_office_origin("chrome-extension://malicious-ext-id"));
        assert!(office_bridge::is_allowed_office_origin("https://chat.zalo.me"));

        // 7. Vault encrypts sessions.title, messages.citations_json, documents.name & office_bridge_token on disk
        let sess = core.create_session("Hợp đồng M&A mật 500 tỷ", "qwen2.5:7b").unwrap();
        let cit = vec![Citation {
            index: 1,
            doc_id: "d1".to_string(),
            doc_name: "BaoCaoTaiChinhMat.pdf".to_string(),
            location: "Trang 1".to_string(),
            text: "Lợi nhuận bí mật 999 tỷ".to_string(),
            score: 0.9,
        }];
        core.personal_storage
            .append_message(&sess.id, "assistant", "Nội dung mật", None, &cit, None, 0)
            .unwrap();
        let db_bytes = std::fs::read(core.personal_storage.db_path()).unwrap();
        let db_lossy = String::from_utf8_lossy(&db_bytes);
        assert!(!db_lossy.contains("Hợp đồng M&A mật 500 tỷ"));
        assert!(!db_lossy.contains("Lợi nhuận bí mật 999 tỷ"));
        assert!(!db_lossy.contains(&core.office_bridge_token()));

        // 8. LocalVaultCipher fails closed if evonet.db exists without recoverable DEK
        let vault_dir = tmp.path().join("existing_vault");
        std::fs::create_dir_all(&vault_dir).unwrap();
        std::fs::write(vault_dir.join("evonet.db"), b"SQLite format 3\0").unwrap();
        let dek_err = pqc::LocalVaultCipher::open_or_create(&vault_dir, "unit_test_missing_dek_profile");
        assert!(dek_err.is_err());
    }

    #[tokio::test]
    async fn test_p1_mdm_policy_prepinning_personal_lock_and_offline_ttl_wipe() {
        let tmp = TempDir::new().unwrap();
        let mdm_file = tmp.path().join("mdm_policy.json");
        let pin_ed = "ab".repeat(32);
        let pin_ml = "cd".repeat(8);
        std::fs::write(
            &mdm_file,
            serde_json::json!({
                "server_url": "https://studio.corp.vn",
                "pqc_ed25519_pub_hex": pin_ed,
                "pqc_mldsa65_fingerprint": pin_ml,
                "allow_personal_mode": false,
                "max_offline_hours": 4
            })
            .to_string(),
        )
        .unwrap();

        let parsed_mdm = mdm::load_mdm_policy_from_path(&mdm_file);
        assert!(parsed_mdm.is_some());
        let core = EvoNetCore::new_with_mdm_policy(Some(tmp.path().join("core_data")), parsed_mdm).unwrap();

        // 1. MDM PQC pin is pre-loaded before any network traffic!
        let pinned = core
            .enterprise
            .get_pinned_pqc_keys("https://studio.corp.vn")
            .expect("MDM PQC pin must be preloaded");
        assert_eq!(pinned.0, pin_ed);
        assert_eq!(pinned.1, pin_ml);

        // 2. MDM allow_personal_mode = false boots directly into Enterprise & exposes allow_personal_mode=false!
        assert_eq!(core.current_mode(), AppMode::Enterprise);
        assert!(!core.state_summary().allow_personal_mode);
        let sw_err = core.switch_mode(AppMode::Personal);
        assert!(sw_err.is_err());
        assert_eq!(core.enterprise_max_offline_secs(), 4 * 3600);

        // 2B. MDM server_url rejects connecting to a different origin!
        assert!(core.enforce_mdm_server_origin("https://evil.attacker.example").is_err());
        assert!(core.enforce_mdm_server_origin("https://studio.corp.vn").is_ok());

        // 3. Offline TTL is fail-closed (`true`) when epoch is missing or corrupted!
        assert!(
            core.is_enterprise_offline_expired(),
            "Missing enterprise_last_verified_epoch MUST fail closed (expired=true)"
        );
        core.personal_storage
            .set_setting("enterprise_last_verified_epoch", "not_a_number")
            .unwrap();
        assert!(
            core.is_enterprise_offline_expired(),
            "Corrupted enterprise_last_verified_epoch MUST fail closed (expired=true)"
        );

        // Fresh valid timestamp within TTL -> NOT expired
        let fresh_ts = chrono::Utc::now().timestamp();
        core.personal_storage
            .set_setting("enterprise_last_verified_epoch", &fresh_ts.to_string())
            .unwrap();
        assert!(!core.is_enterprise_offline_expired());

        // 4. Stale enterprise_last_verified_epoch (> max_offline_secs) triggers offline expiration
        let stale_ts = chrono::Utc::now().timestamp() - (6 * 3600);
        core.personal_storage
            .set_setting("enterprise_last_verified_epoch", &stale_ts.to_string())
            .unwrap();
        assert!(core.is_enterprise_offline_expired());

        // 5. perform_remote_wipe wipes ALL directories under profiles/enterprise/!
        let extra_org_dir = core.data_root().join("profiles").join("enterprise").join("deadbeef12345678");
        std::fs::create_dir_all(&extra_org_dir).unwrap();
        std::fs::write(extra_org_dir.join("evonet.db"), b"LEGACY_CORP_DATA").unwrap();
        core.perform_remote_wipe().unwrap();
        assert!(!extra_org_dir.exists(), "All enterprise profile dirs must be wiped");
        // MDM pin & Enterprise lock must still remain enforced after wipe!
        assert_eq!(core.current_mode(), AppMode::Enterprise);
        assert_eq!(
            core.enterprise.get_pinned_pqc_keys("https://studio.corp.vn"),
            Some((pin_ed, pin_ml))
        );
    }

    #[tokio::test]
    async fn test_wave4_pqc_pin_mdm_lock_vs_tofu_reset_dpo_outbox_and_stream_cancel() {
        let tmp = TempDir::new().unwrap();

        // 1. MDM-locked PQC Pin MUST reject reset_pqc_pin (fail-closed) & expose mdm_enforced=true
        let mdm_pol = MdmPolicy {
            server_url: Some("https://studio.corp.vn".to_string()),
            pqc_ed25519_pub_hex: Some("11".repeat(32)),
            pqc_mldsa65_fingerprint: Some("22".repeat(8)),
            allow_personal_mode: Some(false),
            ..Default::default()
        };
        let mdm_core =
            EvoNetCore::new_with_mdm_policy(Some(tmp.path().join("mdm_core")), Some(mdm_pol)).unwrap();
        assert!(mdm_core.state_summary().mdm_enforced);
        let mdm_pin = mdm_core.pqc_pin_status();
        assert!(mdm_pin.pinned);
        assert_eq!(mdm_pin.source, "mdm");
        assert!(mdm_pin.mdm_locked);
        assert!(!mdm_pin.can_reset);
        assert_eq!(mdm_pin.ed25519_fingerprint.as_deref(), Some("11".repeat(32).as_str()));
        assert_eq!(mdm_pin.mldsa65_fingerprint.as_deref(), Some("22".repeat(8).as_str()));
        let reset_err = mdm_core.reset_pqc_pin().unwrap_err();
        assert!(reset_err.to_string().contains("MDM"));
        // Pin MUST remain intact after rejected reset
        assert_eq!(
            mdm_core.enterprise.get_pinned_pqc_keys("https://studio.corp.vn"),
            Some(("11".repeat(32), "22".repeat(8)))
        );

        // 2. TOFU PQC Pin inspection & explicit reset clears BOTH in-memory and SQLite persisted pin!
        let tofu_core =
            EvoNetCore::new_with_mdm_policy(Some(tmp.path().join("tofu_core")), None).unwrap();
        assert!(!tofu_core.state_summary().mdm_enforced);
        let srv = "https://tofu.corp.vn";
        tofu_core.enterprise.set_server_url(srv).unwrap();
        tofu_core.enterprise.pin_server_pqc_keys(srv, &"aa".repeat(32), &"bb".repeat(8));
        let pin_key = format!("pqc_pin:{}", storage::org_profile_hash(srv));
        tofu_core
            .personal_storage
            .set_setting(&pin_key, &format!("{}|{}", "aa".repeat(32), "bb".repeat(8)))
            .unwrap();

        let tofu_st = tofu_core.pqc_pin_status();
        assert!(tofu_st.pinned);
        assert_eq!(tofu_st.source, "tofu");
        assert!(!tofu_st.mdm_locked);
        assert!(tofu_st.can_reset);

        let after_reset = tofu_core.reset_pqc_pin().unwrap();
        assert!(!after_reset.pinned);
        assert_eq!(after_reset.source, "none");
        assert!(!after_reset.can_reset);
        assert!(tofu_core.enterprise.get_pinned_pqc_keys(srv).is_none());
        assert!(tofu_core.personal_storage.get_setting(&pin_key).is_none());

        // 3. DPO Outbox status viewer + retry records error when offline
        let ent_store = ProfileStorage::open_enterprise(tofu_core.data_root(), srv).unwrap();
        ent_store
            .enqueue_dpo_feedback(&DpoFeedbackPayload {
                prompt: "Hỏi chính sách nghỉ phép".to_string(),
                response: "Trả lời cũ".to_string(),
                rating: "down".to_string(),
                corrected_answer: Some("Trả lời chuẩn 12 ngày/năm".to_string()),
                model: "micro-core-edge".to_string(),
                tenant_id: Some("hr".to_string()),
                source: "desktop_chat".to_string(),
            })
            .unwrap();
        *tofu_core.enterprise_storage.write().unwrap() = Some(ent_store);
        let outbox = tofu_core.dpo_outbox_status();
        assert_eq!(outbox.pending_count, 1);
        assert_eq!(outbox.items.len(), 1);
        assert_eq!(outbox.items[0].rating, "down");
        assert_eq!(outbox.items[0].model, "micro-core-edge");
        assert_eq!(outbox.items[0].attempts, 0);

        let flush_res = tofu_core.retry_dpo_outbox().await.unwrap();
        assert_eq!(flush_res.flushed, 0);
        assert_eq!(flush_res.remaining, 1);
        assert!(flush_res.error.is_some());
        let outbox_after = tofu_core.dpo_outbox_status();
        assert_eq!(outbox_after.items[0].attempts, 1);
        assert!(outbox_after.items[0].last_error.is_some());

        // 4. Chat stream cancel token lifecycle + cooperative cancellation
        let flag = tofu_core.register_stream_cancel("stream-test-1");
        assert!(!flag.load(Ordering::SeqCst));
        assert!(tofu_core.cancel_chat_stream("stream-test-1"));
        assert!(flag.load(Ordering::SeqCst));
        assert!(!tofu_core.cancel_chat_stream("stream-nonexistent"));
        tofu_core.clear_stream_cancel("stream-test-1");
        assert!(!tofu_core.cancel_chat_stream("stream-test-1"));

        // Verify pre-cancelled send_chat_stream_with_cancel stops immediately without calling Ollama
        let sess = tofu_core.create_session("Cancel Test", "qwen2.5:7b").unwrap();
        let (tx, mut rx) = mpsc::channel(16);
        let pre_cancelled = Arc::new(AtomicBool::new(true));
        let cancelled_msg = tofu_core
            .send_chat_stream_with_cancel(
                ChatStreamRequest {
                    session_id: &sess.id,
                    user_message: "Xin chào",
                    runtime: "ollama",
                    model: "qwen2.5:7b",
                    enable_rag: false,
                    use_mcp_tools: false,
                },
                tx,
                Some(pre_cancelled),
            )
            .await
            .expect("Pre-cancelled stream should exit cleanly without error");
        assert!(cancelled_msg.content.is_empty());
        let mut saw_done = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, ChatStreamEvent::Done { .. }) {
                saw_done = true;
            }
        }
        assert!(saw_done, "Cancelled stream must emit Done event");
    }
}
