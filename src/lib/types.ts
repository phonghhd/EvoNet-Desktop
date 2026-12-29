export type AppMode = "personal" | "enterprise";

export interface PqcSecurityStatus {
  local_vault_aes256_gcm: boolean;
  fips_203_mlkem768_ready: boolean;
  fips_204_mldsa65_ready: boolean;
  enterprise_pqc_e2ee_active: boolean;
  studio_kem_fingerprint: string | null;
  studio_mldsa65_fingerprint: string | null;
}

export interface AppStateSummary {
  mode: AppMode;
  active_profile_id: string;
  device_id: string;
  enterprise_connected: boolean;
  enterprise_server_url: string | null;
  enterprise_organization: string | null;
  enterprise_username: string | null;
  enterprise_role: string | null;
  active_tenant_id: string | null;
  dlp_enabled: boolean;
  dlp_default_action: string;
  allow_personal_mode: boolean;
  allow_local_fallback: boolean;
  mdm_enforced?: boolean;
  pending_dpo_outbox: number;
  shortcut: string;
  pqc?: PqcSecurityStatus;
}

export interface PqcPinStatus {
  server_url: string | null;
  pinned: boolean;
  source: "mdm" | "tofu" | "none" | string;
  mdm_locked: boolean;
  ed25519_fingerprint: string | null;
  mldsa65_fingerprint: string | null;
  can_reset: boolean;
}

export interface DpoOutboxItemSummary {
  id: number;
  created_at: string;
  rating: string;
  model: string;
  attempts: number;
  last_error: string | null;
}

export interface DpoOutboxStatus {
  pending_count: number;
  items: DpoOutboxItemSummary[];
}

export interface DpoFlushResult {
  flushed: number;
  remaining: number;
  error: string | null;
}

export interface Citation {
  index: number;
  doc_id: string;
  doc_name: string;
  location: string;
  score: number;
  text: string;
}

export interface ChatSession {
  id: string;
  title: string;
  mode: AppMode;
  tenant_id: string | null;
  model: string;
  created_at: string;
  updated_at: string;
  message_count: number;
}

export interface ChatMessage {
  id: string;
  session_id: string;
  role: "user" | "assistant" | "system";
  content: string;
  model: string | null;
  citations: Citation[];
  dlp_action: string | null;
  dlp_masked_count: number;
  rating: "up" | "down" | null;
  corrected_answer: string | null;
  created_at: string;
}

export interface LocalDocument {
  id: string;
  name: string;
  file_type: string;
  size_bytes: number;
  chunk_count: number;
  page_or_sheet_count: number;
  needs_ocr: boolean;
  legacy_font_converted: boolean;
  created_at: string;
}

export interface RagSearchHit {
  chunk_id: string;
  doc_id: string;
  doc_name: string;
  location: string;
  text: string;
  bm25_rank: number | null;
  vector_rank: number | null;
  rrf_score: number;
}

export interface DlpMatchItem {
  category: string;
  rule_name: string;
  action: string;
  count: number;
  placeholder: string;
}

export interface DlpScanResult {
  has_violations: boolean;
  action: string;
  total_matches: number;
  sanitized_text: string;
  matches: DlpMatchItem[];
}

export interface HardwareProfile {
  os: string;
  arch: string;
  cpu_brand: string;
  cpu_cores: number;
  total_ram_gb: number;
  available_ram_gb: number;
  accelerator: string;
  gpu_name: string | null;
  recommended_runtime: string;
  recommended_llm_tier: string;
  recommended_embedding_preset: string;
}

export interface LocalModelSpec {
  id: string;
  name: string;
  runtime: string;
  quantization: string;
  size_gb: number;
  min_ram_gb: number;
  vietnamese_score: string;
  supports_vision: boolean;
  recommended: boolean;
  description: string;
}

export interface EmbeddingPresetSpec {
  id: string;
  name: string;
  repo_id: string;
  dim: number;
  size_mb: number;
  recommended: boolean;
  description: string;
}

export interface EngineStatus {
  ollama_running: boolean;
  ollama_url: string;
  ollama_models: string[];
  llama_server_running: boolean;
  llama_server_url: string;
  mlx_server_running: boolean;
  mlx_server_url: string;
  active_embedding_engine: string;
  active_embedding_preset: string;
}

export interface CuratedGgufSpec {
  id: string;
  name: string;
  filename: string;
  quantization: string;
  size_gb: number;
  min_ram_gb: number;
  vietnamese_score: string;
  supports_vision: boolean;
  recommended: boolean;
  download_url: string;
  expected_sha256?: string | null;
  description: string;
}

export interface LlamaServerBinarySpec {
  id: string;
  platform_label: string;
  os: string;
  arch: string;
  accelerator: string;
  version_tag: string;
  archive_format: string;
  download_url: string;
  expected_sha256?: string | null;
  binary_name: string;
  size_mb_approx: number;
}

export interface DownloadProgressEvent {
  download_id: string;
  item_id: string;
  kind: string;
  label: string;
  downloaded_bytes: number;
  total_bytes?: number | null;
  percent: number;
  speed_mbps: number;
  status: string;
  local_path?: string | null;
  sha256_hex?: string | null;
  sha256_verified: boolean;
  pqc_verified: boolean;
  error?: string | null;
}

export interface OcrCapabilities {
  tesseract_installed: boolean;
  tesseract_path: string | null;
  tesseract_vie_available: boolean;
  pdftoppm_available: boolean;
  vision_llm_models: string[];
  enterprise_studio_ocr_available: boolean;
  preferred_engine: string;
  install_hint: string;
}

export interface OcrResult {
  source_name: string;
  engine: string;
  pages_processed: number;
  text: string;
  char_count: number;
  dlp_masked: boolean;
  dlp_matches: number;
}

export interface UpdateCheckResult {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  source: string;
  target: string;
  notes: string;
  pub_date: string | null;
  download_url: string | null;
  signature: string | null;
  sha256: string | null;
  pqc_verified: boolean;
  signing_ready: boolean;
}

export interface OfficeBridgeStatus {
  running: boolean;
  bind_url: string;
  token: string;
  taskpane_url: string;
  manifest_url: string;
  tls_enabled?: boolean;
  tls_cert_path?: string | null;
  supported_apps: string[];
}

export interface HardwareBundleResponse {
  hardware: HardwareProfile;
  models: LocalModelSpec[];
  gguf_catalog?: CuratedGgufSpec[];
  llama_binary_spec?: LlamaServerBinarySpec;
  embeddings: EmbeddingPresetSpec[];
  embedding_status: {
    preset_id: string;
    engine_kind: string;
    bundle_dir: string;
    onnx_present: boolean;
    tokenizer_present: boolean;
    onnx_dylib_found?: boolean;
    onnx_dylib_path?: string | null;
    dim: number;
  };
  engines: EngineStatus;
  sidecar?: SidecarStatus;
  ocr_capabilities?: OcrCapabilities;
  downloads?: DownloadProgressEvent[];
}

export interface LocalGgufFile {
  name: string;
  path: string;
  source: string;
  size_bytes: number;
}

export interface SidecarStatus {
  binary_installed: boolean;
  binary_path: string | null;
  running: boolean;
  pid: number | null;
  port: number;
  active_model_name: string | null;
  active_model_path: string | null;
  uptime_secs: number;
  idle_secs: number;
  local_gguf_files: LocalGgufFile[];
}

export interface LegalRiskAlert {
  severity: "high" | "medium" | "low" | string;
  title: string;
  clause_excerpt: string;
  recommendation: string;
}

export interface LegalReviewResult {
  contract_type: string;
  alerts_count: number;
  risk_score: number;
  summary: string;
  alerts: LegalRiskAlert[];
  source: string;
  ocr_used?: boolean;
  ocr_engine?: string | null;
}

export interface ExtractedRecord {
  source: string;
  preset: string;
  fields: Record<string, string>;
  ocr_used?: boolean;
  ocr_engine?: string | null;
}

export interface ExtractResponse {
  record: ExtractedRecord;
  csv: string;
}

export interface EnterpriseConnectInfo {
  studio: string;
  edition: string;
  license_valid: boolean;
  organization: string;
  vietnamese_ai_version: string;
  oidc_enabled: boolean;
  oidc_provider_preset: string;
  oidc_provider_label: string;
  mfa_supported: boolean;
  deep_link_scheme: string;
  min_desktop_version: string;
}

export interface TenantInfo {
  tenant_id: string;
  name: string;
  tier: string;
}

export interface PromptItem {
  id: string;
  title: string;
  department: string;
  content: string;
  tags: string[];
  source: string;
}

export interface BootstrapPayload {
  edition: string;
  organization: string;
  vietnamese_ai_version: string;
  profile: {
    username: string;
    role: string;
    mfa_enabled: boolean;
  };
  tenants: TenantInfo[];
  dlp_policy: {
    enabled: boolean;
    default_action: string;
    custom_rules: Array<{ id: string; name: string; action: string }>;
  };
  prompts: Array<Record<string, unknown>>;
  mcp_tools: Array<Record<string, unknown>>;
  models: Array<{ id: string; name?: string | null; provider: string; default: boolean }>;
  desktop_policy: {
    enforce_client_dlp: boolean;
    allow_local_fallback: boolean;
    allow_personal_mode?: boolean;
    remote_wipe_on_revoke: boolean;
    min_desktop_version?: string;
    session_ttl_sec: number;
  };
}

export interface StudioGgufArtifact {
  id: string;
  name: string;
  rel_path: string;
  size_bytes: number;
  sha256: string;
  is_production: boolean;
  updated_at: string;
}

export interface StudioOnnxArtifact {
  id: string;
  name: string;
  total_bytes: number;
  files: Array<{ rel_path: string; size_bytes: number; sha256: string }>;
}

export interface StudioArtifactsPayload {
  allow_local_fallback: boolean;
  gguf_models: StudioGgufArtifact[];
  onnx_bundles: StudioOnnxArtifact[];
}

export interface ArtifactDownloadResult {
  kind: string;
  artifact_id: string;
  local_path: string;
  bytes_written: number;
  sha256_verified: boolean;
  pqc_signature_verified?: boolean;
}

export interface DpoFeedbackPayload {
  prompt: string;
  response: string;
  rating: "up" | "down";
  corrected_answer?: string;
  model: string;
  tenant_id?: string | null;
  source: "desktop_chat" | "desktop_quickbar";
}

export interface DpoFeedbackResult {
  delivered: boolean;
  queued_offline: boolean;
  dpo_recorded: boolean;
  dlp_sanitized: boolean;
  pqc_e2ee_decrypted?: boolean;
  message: string;
}

export interface QuickActionPreset {
  id: string;
  label: string;
  icon: string;
  app_contexts: string[];
  system_instruction: string;
}

export interface ShortcutCheckResult {
  shortcut: string;
  has_conflict_warning: boolean;
  warning_message: string | null;
  recommended_alternative: string | null;
}

export type ChatStreamEvent =
  | { type: "dlp_status"; action: string; masked_count: number; categories: string[] }
  | { type: "citations"; citations: Citation[] }
  | { type: "token"; delta: string }
  | { type: "tool_call"; tool_name: string; arguments: Record<string, unknown> }
  | { type: "tool_result"; tool_name: string; status: string; output: unknown }
  | { type: "hitl_pending"; approval_id: string; tool_name: string; arguments: Record<string, unknown>; reason: string }
  | { type: "done"; full_text: string; model: string; trace_id?: string | null }
  | { type: "error"; message: string; remote_wipe: boolean };
