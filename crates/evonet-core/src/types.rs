//! Shared domain types for EvoNet Desktop (Personal Offline & Enterprise 1-Click modes).

use crate::pqc::{PqcHybridEnvelope, PqcHybridPublicKeyBundle, ServerPqcKemDocument};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppMode {
    #[default]
    Personal,
    Enterprise,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PqcSecurityStatus {
    pub local_vault_aes256_gcm: bool,
    pub fips_203_mlkem768_ready: bool,
    pub fips_204_mldsa65_ready: bool,
    pub enterprise_pqc_e2ee_active: bool,
    pub studio_kem_fingerprint: Option<String>,
    pub studio_mldsa65_fingerprint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppStateSummary {
    pub mode: AppMode,
    pub active_profile_id: String,
    pub device_id: String,
    pub enterprise_connected: bool,
    pub enterprise_server_url: Option<String>,
    pub enterprise_organization: Option<String>,
    pub enterprise_username: Option<String>,
    pub enterprise_role: Option<String>,
    pub active_tenant_id: Option<String>,
    pub dlp_enabled: bool,
    pub dlp_default_action: String,
    pub allow_personal_mode: bool,
    pub allow_local_fallback: bool,
    pub mdm_enforced: bool,
    pub pending_dpo_outbox: usize,
    pub shortcut: String,
    pub pqc: PqcSecurityStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PqcPinStatus {
    pub server_url: Option<String>,
    pub pinned: bool,
    pub source: String, // "mdm" | "tofu" | "none"
    pub mdm_locked: bool,
    pub ed25519_fingerprint: Option<String>,
    pub mldsa65_fingerprint: Option<String>,
    pub can_reset: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DpoOutboxItemSummary {
    pub id: i64,
    pub created_at: String,
    pub rating: String,
    pub model: String,
    pub attempts: i64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DpoOutboxStatus {
    pub pending_count: usize,
    pub items: Vec<DpoOutboxItemSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DpoFlushResult {
    pub flushed: usize,
    pub remaining: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceIdentity {
    pub device_id: String,
    pub hostname: String,
    pub os: String,
    pub arch: String,
    pub desktop_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Citation {
    pub index: usize,
    pub doc_id: String,
    pub doc_name: String,
    pub location: String,
    pub score: f32,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatSession {
    pub id: String,
    pub title: String,
    pub mode: AppMode,
    pub tenant_id: Option<String>,
    pub model: String,
    pub created_at: String,
    pub updated_at: String,
    pub message_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub session_id: String,
    pub role: String, // "user" | "assistant" | "system"
    pub content: String,
    pub model: Option<String>,
    pub citations: Vec<Citation>,
    pub dlp_action: Option<String>,
    pub dlp_masked_count: usize,
    pub rating: Option<String>, // "up" | "down"
    pub corrected_answer: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalDocument {
    pub id: String,
    pub name: String,
    pub file_type: String,
    pub size_bytes: u64,
    pub chunk_count: usize,
    pub page_or_sheet_count: usize,
    pub needs_ocr: bool,
    pub legacy_font_converted: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RagSearchHit {
    pub chunk_id: String,
    pub doc_id: String,
    pub doc_name: String,
    pub location: String,
    pub text: String,
    pub bm25_rank: Option<usize>,
    pub vector_rank: Option<usize>,
    pub rrf_score: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DlpCustomRule {
    pub id: String,
    pub name: String,
    pub pattern: String,
    #[serde(default)]
    pub is_regex: bool,
    #[serde(default = "default_confidential_replacement")]
    pub replacement: String,
    #[serde(default = "default_mask_action")]
    pub action: String, // "allow" | "warn" | "mask" | "block"
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_confidential_replacement() -> String {
    "<CONFIDENTIAL>".to_string()
}

fn default_mask_action() -> String {
    "mask".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DlpBuiltinCategories {
    #[serde(default = "default_true")]
    pub email: bool,
    #[serde(default = "default_true")]
    pub ip_address: bool,
    #[serde(default = "default_true")]
    pub phone: bool,
    #[serde(default = "default_true")]
    pub person_name: bool,
    #[serde(default = "default_true")]
    pub cccd_bank_secrets: bool,
}

impl Default for DlpBuiltinCategories {
    fn default() -> Self {
        Self {
            email: true,
            ip_address: true,
            phone: true,
            person_name: true,
            cccd_bank_secrets: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DlpPolicy {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_mask_action")]
    pub default_action: String,
    #[serde(default)]
    pub builtin_categories: DlpBuiltinCategories,
    #[serde(default)]
    pub custom_rules: Vec<DlpCustomRule>,
}

impl Default for DlpPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            default_action: "mask".to_string(),
            builtin_categories: DlpBuiltinCategories::default(),
            custom_rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DlpMatchItem {
    pub category: String,
    pub rule_name: String,
    pub action: String,
    pub count: usize,
    pub placeholder: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DlpScanResult {
    pub has_violations: bool,
    pub action: String, // "allow" | "warn" | "mask" | "block"
    pub total_matches: usize,
    pub sanitized_text: String,
    pub matches: Vec<DlpMatchItem>,
    /// Optional reversible vault mapping token -> original value (stays 100% local in RAM).
    #[serde(skip_serializing_if = "HashMap::is_empty", default)]
    pub restore_vault: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareProfile {
    pub os: String,
    pub arch: String,
    pub cpu_brand: String,
    pub cpu_cores: usize,
    pub total_ram_gb: f64,
    pub available_ram_gb: f64,
    pub accelerator: String, // "apple_silicon" | "nvidia_cuda" | "amd_rocm" | "cpu_edge"
    pub gpu_name: Option<String>,
    pub recommended_runtime: String, // "apple_mlx" | "ollama" | "llama_cpp"
    pub recommended_llm_tier: String,
    pub recommended_embedding_preset: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalModelSpec {
    pub id: String,
    pub name: String,
    pub runtime: String, // "ollama" | "llama_cpp" | "apple_mlx"
    pub quantization: String,
    pub size_gb: f32,
    pub min_ram_gb: u32,
    pub vietnamese_score: String,
    pub supports_vision: bool,
    pub recommended: bool,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddingPresetSpec {
    pub id: String,
    pub name: String,
    pub repo_id: String,
    pub onnx_file: String,
    pub tokenizer_file: String,
    pub dim: usize,
    pub max_length: usize,
    pub pooling: String, // "mean" | "cls"
    pub query_prefix: String,
    pub passage_prefix: String,
    pub size_mb: u32,
    pub recommended: bool,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineStatus {
    pub ollama_running: bool,
    pub ollama_url: String,
    pub ollama_models: Vec<String>,
    pub llama_server_running: bool,
    pub llama_server_url: String,
    pub mlx_server_running: bool,
    pub mlx_server_url: String,
    pub active_embedding_engine: String,
    pub active_embedding_preset: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnterpriseConnectInfo {
    pub studio: String,
    pub edition: String,
    pub license_valid: bool,
    pub organization: String,
    pub vietnamese_ai_version: String,
    pub oidc_enabled: bool,
    pub oidc_provider_preset: String,
    pub oidc_provider_label: String,
    pub mfa_supported: bool,
    pub deep_link_scheme: String,
    pub min_desktop_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TenantInfo {
    pub tenant_id: String,
    pub name: String,
    pub tier: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub department: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub source: String, // "enterprise" | "personal"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpToolInfo {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub parameters: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnterpriseModelInfo {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    pub provider: String,
    #[serde(default)]
    pub default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesktopPolicy {
    #[serde(default = "default_true")]
    pub enforce_client_dlp: bool,
    #[serde(default = "default_true")]
    pub allow_local_fallback: bool,
    #[serde(default = "default_true")]
    pub allow_personal_mode: bool,
    #[serde(default = "default_true")]
    pub remote_wipe_on_revoke: bool,
    #[serde(default = "default_desktop_version")]
    pub min_desktop_version: String,
    #[serde(default)]
    pub allowed_models: Vec<String>,
    #[serde(default = "default_session_ttl")]
    pub session_ttl_sec: u64,
}

fn default_desktop_version() -> String {
    "0.1.0".to_string()
}

fn default_session_ttl() -> u64 {
    86400
}

impl Default for DesktopPolicy {
    fn default() -> Self {
        Self {
            enforce_client_dlp: true,
            allow_local_fallback: true,
            allow_personal_mode: true,
            remote_wipe_on_revoke: true,
            min_desktop_version: "0.1.0".to_string(),
            allowed_models: Vec::new(),
            session_ttl_sec: 86400,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioArtifactFile {
    pub rel_path: String,
    pub size_bytes: u64,
    pub sha256: String,
    #[serde(default)]
    pub pqc_signature: Option<PqcHybridEnvelope>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioGgufArtifact {
    pub id: String,
    pub name: String,
    pub rel_path: String,
    pub size_bytes: u64,
    pub sha256: String,
    #[serde(default)]
    pub pqc_signature: Option<PqcHybridEnvelope>,
    #[serde(default)]
    pub is_production: bool,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioOnnxArtifact {
    pub id: String,
    pub name: String,
    pub total_bytes: u64,
    pub files: Vec<StudioArtifactFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioArtifactsPayload {
    pub allow_local_fallback: bool,
    #[serde(default)]
    pub gguf_models: Vec<StudioGgufArtifact>,
    #[serde(default)]
    pub onnx_bundles: Vec<StudioOnnxArtifact>,
    #[serde(default)]
    pub pqc_signing_public_key: Option<PqcHybridPublicKeyBundle>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactDownloadResult {
    pub kind: String,
    pub artifact_id: String,
    pub local_path: String,
    pub bytes_written: u64,
    pub sha256_verified: bool,
    #[serde(default)]
    pub pqc_signature_verified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalGgufFile {
    pub name: String,
    pub path: String,
    pub source: String, // "enterprise" | "personal"
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SidecarStatus {
    pub binary_installed: bool,
    pub binary_path: Option<String>,
    pub running: bool,
    pub pid: Option<u32>,
    pub port: u16,
    pub active_model_name: Option<String>,
    pub active_model_path: Option<String>,
    pub uptime_secs: u64,
    pub idle_secs: u64,
    pub local_gguf_files: Vec<LocalGgufFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LegalRiskAlert {
    pub severity: String, // "high" | "medium" | "low"
    pub title: String,
    pub clause_excerpt: String,
    pub recommendation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LegalReviewResult {
    pub contract_type: String,
    pub alerts_count: usize,
    pub risk_score: u32,
    pub summary: String,
    pub alerts: Vec<LegalRiskAlert>,
    pub source: String, // "enterprise_studio" | "offline_rust"
    #[serde(default)]
    pub ocr_used: bool,
    #[serde(default)]
    pub ocr_engine: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedRecord {
    pub source: String,
    pub preset: String,
    pub fields: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub ocr_used: bool,
    #[serde(default)]
    pub ocr_engine: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnterpriseProfile {
    pub username: String,
    pub role: String,
    #[serde(default)]
    pub mfa_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootstrapPayload {
    pub edition: String,
    pub organization: String,
    pub vietnamese_ai_version: String,
    pub profile: EnterpriseProfile,
    #[serde(default)]
    pub tenants: Vec<TenantInfo>,
    #[serde(default)]
    pub dlp_policy: DlpPolicy,
    #[serde(default)]
    pub prompts: Vec<serde_json::Value>,
    #[serde(default)]
    pub mcp_tools: Vec<serde_json::Value>,
    #[serde(default)]
    pub models: Vec<EnterpriseModelInfo>,
    #[serde(default)]
    pub desktop_policy: DesktopPolicy,
    #[serde(default)]
    pub pqc: Option<ServerPqcKemDocument>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DpoFeedbackPayload {
    pub prompt: String,
    pub response: String,
    pub rating: String, // "up" | "down"
    pub corrected_answer: Option<String>,
    pub model: String,
    pub tenant_id: Option<String>,
    pub source: String, // "desktop_chat" | "desktop_quickbar"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DpoFeedbackResult {
    pub delivered: bool,
    pub queued_offline: bool,
    pub dpo_recorded: bool,
    pub dlp_sanitized: bool,
    #[serde(default)]
    pub pqc_e2ee_decrypted: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickActionPreset {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub app_contexts: Vec<String>,
    pub system_instruction: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShortcutCheckResult {
    pub shortcut: String,
    pub has_conflict_warning: bool,
    pub warning_message: Option<String>,
    pub recommended_alternative: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum DeepLinkAction {
    ConnectEnterprise { server_url: String },
    OidcCallback { handoff_code: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatStreamEvent {
    DlpStatus {
        action: String,
        masked_count: usize,
        categories: Vec<String>,
    },
    Citations {
        citations: Vec<Citation>,
    },
    Token {
        delta: String,
    },
    ToolCall {
        tool_name: String,
        arguments: serde_json::Value,
    },
    ToolResult {
        tool_name: String,
        status: String,
        output: serde_json::Value,
    },
    HitlPending {
        approval_id: String,
        tool_name: String,
        arguments: serde_json::Value,
        reason: String,
    },
    Done {
        full_text: String,
        model: String,
        trace_id: Option<String>,
    },
    Error {
        message: String,
        remote_wipe: bool,
    },
}

// ------------------------------------------------------------------
// Wave 2: 1-Click Model Hub (llama-server + Vietnamese GGUF),
// Vietnamese OCR (Scanned PDF & Invoices) & Signed Auto-Updater
// ------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CuratedGgufSpec {
    pub id: String,
    pub name: String,
    pub filename: String,
    pub quantization: String,
    pub size_gb: f32,
    pub min_ram_gb: u32,
    pub vietnamese_score: String,
    pub supports_vision: bool,
    pub recommended: bool,
    pub download_url: String,
    #[serde(default)]
    pub expected_sha256: Option<String>,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlamaServerBinarySpec {
    pub id: String,
    pub platform_label: String,
    pub os: String,
    pub arch: String,
    pub accelerator: String,
    pub version_tag: String,
    pub archive_format: String, // "zip" | "tar.gz"
    pub download_url: String,
    #[serde(default)]
    pub expected_sha256: Option<String>,
    pub binary_name: String,
    pub size_mb_approx: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OnnxRuntimeBinarySpec {
    pub id: String,
    pub platform_label: String,
    pub os: String,
    pub arch: String,
    pub version: String,
    pub archive_format: String, // "tgz" | "zip"
    pub download_url: String,
    #[serde(default)]
    pub expected_sha256: Option<String>,
    pub dylib_name: String,
    pub size_mb_approx: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadProgressEvent {
    pub download_id: String,
    pub item_id: String,
    pub kind: String, // "gguf" | "llama_server" | "enterprise_gguf" | "onnx"
    pub label: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: f32,
    pub speed_mbps: f32,
    pub status: String, // "starting" | "downloading" | "verifying" | "extracting" | "completed" | "cancelled" | "failed"
    #[serde(default)]
    pub local_path: Option<String>,
    #[serde(default)]
    pub sha256_hex: Option<String>,
    pub sha256_verified: bool,
    pub pqc_verified: bool,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrCapabilities {
    pub tesseract_installed: bool,
    pub tesseract_path: Option<String>,
    pub tesseract_vie_available: bool,
    pub pdftoppm_available: bool,
    pub vision_llm_models: Vec<String>,
    pub enterprise_studio_ocr_available: bool,
    pub preferred_engine: String, // "tesseract" | "vision_llm" | "enterprise_studio" | "none"
    pub install_hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrResult {
    pub source_name: String,
    pub engine: String,
    pub pages_processed: usize,
    pub text: String,
    pub char_count: usize,
    pub dlp_masked: bool,
    pub dlp_matches: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub source: String, // "portal" | "enterprise_mirror" | "up_to_date" | "unreachable"
    pub target: String,
    pub notes: String,
    pub pub_date: Option<String>,
    pub download_url: Option<String>,
    pub signature: Option<String>,
    pub sha256: Option<String>,
    pub pqc_verified: bool,
    pub signing_ready: bool,
}

// ------------------------------------------------------------------
// Wave 3: Direct MS Word / Outlook / Zalo Work Local Office Bridge
// ------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfficeBridgeStatus {
    pub running: bool,
    pub bind_url: String,
    pub token: String,
    pub taskpane_url: String,
    pub manifest_url: String,
    pub tls_enabled: bool,
    pub tls_cert_path: Option<String>,
    pub supported_apps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfficePreset {
    pub id: String,
    pub label: String,
    pub apps: Vec<String>,
    pub description: String,
    pub system_instruction: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfficeTransformRequest {
    #[serde(default = "default_office_app")]
    pub app: String, // "word" | "outlook" | "zalo_work"
    #[serde(default = "default_office_action")]
    pub action: String,
    pub text: String,
    #[serde(default)]
    pub paragraphs: Vec<String>,
    #[serde(default)]
    pub custom_instruction: Option<String>,
    #[serde(default = "default_true")]
    pub preserve_formatting: bool,
    #[serde(default = "default_true")]
    pub mask_pii: bool,
}

fn default_office_app() -> String {
    "word".to_string()
}

fn default_office_action() -> String {
    "hanh_chinh_nd30".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfficeTransformResponse {
    pub app: String,
    pub action: String,
    pub mode: String,
    pub model: String,
    pub result_text: String,
    pub result_paragraphs: Vec<String>,
    pub preserved_paragraph_count: bool,
    pub dlp_masked: bool,
    pub dlp_matches: usize,
    pub pqc_e2ee: bool,
    pub legal_alerts: Vec<LegalRiskAlert>,
}
