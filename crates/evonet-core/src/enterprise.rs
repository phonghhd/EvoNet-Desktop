//! 1-Click EvoNet-Studio Enterprise Client:
//! - Rust-side networking proxy (`reqwest` + OS native root CA trust for self-signed corporate HTTPS)
//! - Zero-Token-in-WebView: tokens stored via OS Keychain (`os-keychain` feature) or isolated vault
//! - RFC 8252 Native OIDC SSO with PKCE S256 & local loopback listener (`http://127.0.0.1:<port>/callback`)
//! - 1-Click Bootstrap (`GET /api/desktop/bootstrap`), SSE Chat + Tenant RAG + MCP Tools + HITL Approval
//! - Client-Side Decree 13 DLP + DPO Feedback (`POST /api/enterprise/feedback`) with offline retry queue
//! - Remote Wipe detection (`403` + `X-EvoNet-Remote-Wipe: true`) & Deep Link (`evonet://connect?server=...`)

use crate::dlp::EdgeDlpEngine;
use crate::pqc::{
    pqc_seal_json, verify_pqc_hybrid_envelope, HybridKemKeypair, PqcE2eeEnvelope,
    PqcHybridEnvelope, ServerPqcKemDocument,
};
use crate::types::{
    BootstrapPayload, ChatStreamEvent, Citation, DeepLinkAction, DeviceIdentity,
    DpoFeedbackPayload, DpoFeedbackResult, EnterpriseConnectInfo, StudioArtifactsPayload,
};
use base64::engine::general_purpose::{STANDARD as B64_STD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use futures_util::StreamExt;
use rand::RngCore;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, RwLock,
};
use std::time::Duration;
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use url::Url;

#[derive(Debug, Error)]
pub enum EnterpriseError {
    #[error("Chưa kết nối tới EvoNet-Studio Enterprise.")]
    NotConnected,
    #[error("URL máy chủ không hợp lệ: {0}")]
    InvalidUrl(String),
    #[error("Tài khoản đã bị khóa bởi quản trị viên — đã kích hoạt Remote Wipe cục bộ.")]
    RemoteWipeTriggered,
    #[error("Yêu cầu mã xác thực 2 lớp (2FA TOTP).")]
    MfaRequired,
    #[error("Lỗi xác thực ({0}): {1}")]
    Auth(u16, String),
    #[error("Lỗi kết nối EvoNet-Studio: {0}")]
    Network(String),
    #[error("Lỗi phản hồi máy chủ ({0}): {1}")]
    Server(u16, String),
}

/// Token Vault abstraction: uses native OS Keychain when `os-keychain` feature is enabled (Tauri app),
/// or safe in-memory store for headless tests / dev server.
pub struct TokenVault {
    memory: RwLock<HashMap<String, String>>,
    service_name: String,
}

impl Default for TokenVault {
    fn default() -> Self {
        Self::new("vn.evonet.desktop")
    }
}

impl TokenVault {
    pub fn new(service_name: &str) -> Self {
        Self {
            memory: RwLock::new(HashMap::new()),
            service_name: service_name.to_string(),
        }
    }

    pub fn set_token(&self, account: &str, token: &str) {
        if let Ok(mut m) = self.memory.write() {
            m.insert(account.to_string(), token.to_string());
        }
        #[cfg(feature = "os-keychain")]
        if let Ok(entry) = keyring::Entry::new(&self.service_name, account) {
            let _ = entry.set_password(token);
        }
    }

    pub fn get_token(&self, account: &str) -> Option<String> {
        if let Ok(m) = self.memory.read() {
            if let Some(tok) = m.get(account) {
                return Some(tok.clone());
            }
        }
        #[cfg(feature = "os-keychain")]
        if let Ok(entry) = keyring::Entry::new(&self.service_name, account) {
            if let Ok(tok) = entry.get_password() {
                if let Ok(mut m) = self.memory.write() {
                    m.insert(account.to_string(), tok.clone());
                }
                return Some(tok);
            }
        }
        let _ = &self.service_name;
        None
    }

    pub fn delete_token(&self, account: &str) {
        if let Ok(mut m) = self.memory.write() {
            m.remove(account);
        }
        #[cfg(feature = "os-keychain")]
        if let Ok(entry) = keyring::Entry::new(&self.service_name, account) {
            let _ = entry.delete_credential();
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginResponse {
    pub access_token: String,
    pub token_type: String,
    pub username: String,
    pub role: String,
    #[serde(default)]
    pub mfa_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcFlowHandle {
    pub authorize_url: String,
    pub redirect_uri: String,
    pub code_verifier: String,
}

fn is_local_or_private_host(host: &str) -> bool {
    let h = host.trim().trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    if h == "localhost" || h.ends_with(".local") || h.ends_with(".internal") || h.ends_with(".lan") {
        return true;
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00
            }
        };
    }
    false
}

/// Strictly validate and normalize an Enterprise Studio server URL.
/// Enforces `https://` for remote/public hosts while allowing `http://` on loopback & RFC-1918 LAN servers.
pub fn normalize_server_url(raw: &str) -> Result<String, EnterpriseError> {
    let trimmed = raw.trim().trim_end_matches('/');
    let parsed = Url::parse(trimmed).map_err(|e| EnterpriseError::InvalidUrl(e.to_string()))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| EnterpriseError::InvalidUrl("Thiếu hostname".to_string()))?;
    match parsed.scheme() {
        "https" => {}
        "http" => {
            let allow_insecure = std::env::var("EVONET_ALLOW_INSECURE_HTTP")
                .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
                .unwrap_or(false);
            if !allow_insecure && !is_local_or_private_host(host) {
                return Err(EnterpriseError::InvalidUrl(format!(
                    "Kết nối máy chủ Enterprise từ xa '{}' bắt buộc dùng HTTPS (http:// chỉ cho phép trên localhost hoặc mạng nội bộ LAN).",
                    host
                )));
            }
        }
        other => {
            return Err(EnterpriseError::InvalidUrl(format!(
                "Chỉ hỗ trợ http/https (nhận được '{}')",
                other
            )));
        }
    }
    Ok(trimmed.to_string())
}

/// Parse and strictly validate `evonet://` deep links for 1-Click IT provisioning & OIDC callback.
pub fn parse_deep_link(raw_uri: &str) -> Result<DeepLinkAction, EnterpriseError> {
    let parsed = Url::parse(raw_uri.trim())
        .map_err(|e| EnterpriseError::InvalidUrl(format!("Deep link không hợp lệ: {}", e)))?;
    if parsed.scheme() != "evonet" {
        return Err(EnterpriseError::InvalidUrl(
            "Deep link phải bắt đầu bằng 'evonet://'".to_string(),
        ));
    }
    let host = parsed.host_str().unwrap_or("");
    let params: HashMap<String, String> = parsed.query_pairs().into_owned().collect();

    match host {
        "connect" => {
            let srv = params
                .get("server")
                .ok_or_else(|| EnterpriseError::InvalidUrl("Thiếu tham số ?server=".to_string()))?;
            let safe_srv = normalize_server_url(srv)?;
            Ok(DeepLinkAction::ConnectEnterprise {
                server_url: safe_srv,
            })
        }
        "auth" if parsed.path().trim_end_matches('/') == "/callback" => {
            let code = params
                .get("ent_handoff")
                .or_else(|| params.get("code"))
                .filter(|c| !c.trim().is_empty())
                .ok_or_else(|| {
                    EnterpriseError::InvalidUrl("Thiếu mã ent_handoff trong OIDC callback".to_string())
                })?;
            Ok(DeepLinkAction::OidcCallback {
                handoff_code: code.trim().to_string(),
            })
        }
        _ => Err(EnterpriseError::InvalidUrl(format!(
            "Hành động deep link không được hỗ trợ: {}",
            raw_uri
        ))),
    }
}

const MAX_STUDIO_UPLOAD_BYTES: u64 = 50 * 1024 * 1024;

fn ct_eq_str(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() || ab.is_empty() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn read_bounded_upload_file(file_path: &Path, label: &str) -> Result<Vec<u8>, EnterpriseError> {
    let meta = std::fs::metadata(file_path)
        .map_err(|e| EnterpriseError::Network(format!("Không đọc được {}: {}", label, e)))?;
    if !meta.is_file() {
        return Err(EnterpriseError::Server(
            400,
            format!("Đường dẫn {} không phải tệp hợp lệ.", label),
        ));
    }
    if meta.len() > MAX_STUDIO_UPLOAD_BYTES {
        return Err(EnterpriseError::Server(
            413,
            format!(
                "Tệp {} vượt quá giới hạn tối đa 50 MB ({:.1} MB).",
                label,
                (meta.len() as f64) / (1024.0 * 1024.0)
            ),
        ));
    }
    std::fs::read(file_path)
        .map_err(|e| EnterpriseError::Network(format!("Không đọc được {}: {}", label, e)))
}

/// Generate PKCE S256 `(code_verifier, code_challenge)` per RFC 7636.
pub fn generate_pkce_pair() -> (String, String) {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let digest = Sha256::digest(verifier.as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(digest);
    (verifier, challenge)
}

pub struct EnterpriseClient {
    http: reqwest::Client,
    vault: Arc<TokenVault>,
    device: DeviceIdentity,
    server_url: RwLock<Option<String>>,
    bootstrap_cache: RwLock<Option<BootstrapPayload>>,
    pqc_kem_cache: RwLock<Option<ServerPqcKemDocument>>,
    /// TOFU + MDM PQC Key Pinning: `normalized_server_url -> (ed25519_pub_hex, mldsa65_fingerprint_sha256)`
    pqc_pins: RwLock<HashMap<String, (String, String)>>,
}

impl EnterpriseClient {
    pub fn new(vault: Arc<TokenVault>, device: DeviceIdentity) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .expect("reqwest client build");
        Self {
            http,
            vault,
            device,
            server_url: RwLock::new(None),
            bootstrap_cache: RwLock::new(None),
            pqc_kem_cache: RwLock::new(None),
            pqc_pins: RwLock::new(HashMap::new()),
        }
    }

    pub fn cached_pqc_doc(&self) -> Option<ServerPqcKemDocument> {
        self.pqc_kem_cache.read().ok().and_then(|g| g.clone())
    }

    /// Pin an expected Studio PQC Hybrid identity (`ed25519_pub`, `mldsa65_fingerprint_sha256`) from MDM or persisted TOFU.
    pub fn pin_server_pqc_keys(&self, server_url: &str, ed25519_pub: &str, mldsa65_fingerprint: &str) {
        if let Ok(norm) = normalize_server_url(server_url) {
            if let Ok(mut pins) = self.pqc_pins.write() {
                pins.insert(
                    norm,
                    (
                        ed25519_pub.trim().to_ascii_lowercase(),
                        mldsa65_fingerprint.trim().to_ascii_lowercase(),
                    ),
                );
            }
        }
    }

    pub fn get_pinned_pqc_keys(&self, server_url: &str) -> Option<(String, String)> {
        let norm = normalize_server_url(server_url).ok()?;
        self.pqc_pins.read().ok()?.get(&norm).cloned()
    }

    pub fn clear_pqc_pin(&self, server_url: &str) {
        if let Ok(norm) = normalize_server_url(server_url) {
            if let Ok(mut pins) = self.pqc_pins.write() {
                pins.remove(&norm);
            }
        }
    }

    /// Clear both the in-memory TOFU PQC key pin and cached server PQC KEM document for `server_url`.
    pub fn clear_pqc_pin_and_cache(&self, server_url: &str) {
        self.clear_pqc_pin(server_url);
        if let Ok(mut cache) = self.pqc_kem_cache.write() {
            *cache = None;
        }
    }

    pub fn verify_and_cache_pqc_doc(
        &self,
        server_url: &str,
        doc: ServerPqcKemDocument,
    ) -> Result<bool, EnterpriseError> {
        let norm_srv = normalize_server_url(server_url).unwrap_or_else(|_| server_url.to_string());
        let existing_pin = self.pqc_pins.read().ok().and_then(|p| p.get(&norm_srv).cloned());
        if !doc.enabled {
            if existing_pin.is_some() {
                return Err(EnterpriseError::Server(
                    422,
                    format!(
                        "CẢNH BÁO HẠ CẤP PQC (Downgrade Attack): Máy chủ '{}' đã ghim khóa hậu lượng tử nhưng phản hồi enabled=false.",
                        norm_srv
                    ),
                ));
            }
            return Ok(false);
        }
        let (Some(kem), Some(sig_pk), Some(signed_bundle)) =
            (&doc.kem, &doc.signing_public_key, &doc.signed_kem_bundle)
        else {
            if existing_pin.is_some() {
                return Err(EnterpriseError::Server(
                    422,
                    "Studio PQC KEM document thiếu chữ ký hoặc khóa công khai trong khi server đã được ghim PQC.".to_string(),
                ));
            }
            return Ok(false);
        };
        if verify_pqc_hybrid_envelope(signed_bundle, &sig_pk.ed25519_pub, &sig_pk.mldsa65_pub, "artifact").is_err() {
            return Err(EnterpriseError::Server(
                422,
                "Studio PQC KEM bundle failed Ed25519 + ML-DSA-65 hybrid verification.".to_string(),
            ));
        }
        let signed_kid = signed_bundle.payload.get("key_id").and_then(|v| v.as_str()).unwrap_or("");
        let signed_mlkem = signed_bundle.payload.get("mlkem768_pub_b64").and_then(|v| v.as_str()).unwrap_or("");
        let signed_x25519 = signed_bundle.payload.get("x25519_pub_b64").and_then(|v| v.as_str()).unwrap_or("");
        if signed_kid != kem.key_id
            || signed_mlkem != kem.mlkem768_pub_b64
            || (!signed_x25519.is_empty() && signed_x25519 != kem.x25519_pub_b64)
            || signed_x25519.is_empty()
        {
            return Err(EnterpriseError::Server(
                422,
                "Studio PQC KEM bundle payload mismatch (key_id/mlkem768/x25519) against signed envelope.".to_string(),
            ));
        }

        // Recompute ML-DSA-65 SHA-256 fingerprint directly from decoded public key bytes (NEVER trust unverified JSON string!)
        let raw_ml_pk = B64_STD.decode(sig_pk.mldsa65_pub.trim()).map_err(|e| {
            EnterpriseError::Server(422, format!("Malformed ML-DSA-65 public key base64: {}", e))
        })?;
        let computed_fp = hex::encode(Sha256::digest(&raw_ml_pk))[..16].to_ascii_lowercase();
        let claimed_fp = sig_pk.mldsa65_fingerprint_sha256.trim().to_ascii_lowercase();
        if !claimed_fp.is_empty() && claimed_fp != computed_fp {
            return Err(EnterpriseError::Server(
                422,
                format!(
                    "Studio PQC mldsa65_fingerprint_sha256 mismatch (claimed {}, computed {}).",
                    claimed_fp, computed_fp
                ),
            ));
        }

        // Enforce TOFU / MDM Key Pinning: reject silent key substitution (MITM defense)
        let got_ed = sig_pk.ed25519_pub.trim().to_ascii_lowercase();
        if let Ok(mut pins) = self.pqc_pins.write() {
            if let Some((pin_ed, pin_fp)) = pins.get(&norm_srv) {
                if pin_ed != &got_ed || (!pin_fp.is_empty() && pin_fp != &computed_fp) {
                    return Err(EnterpriseError::Server(
                        422,
                        format!(
                            "CẢNH BÁO BẢO MẬT (PQC Key Pinning): Khóa hậu lượng tử của máy chủ '{}' đã thay đổi bất thường (kỳ vọng FP {}, nhận {}). Kiểm tra nguy cơ MITM hoặc xác nhận xoay khóa với IT Admin.",
                            norm_srv, pin_fp, computed_fp
                        ),
                    ));
                }
            } else if !got_ed.is_empty() {
                pins.insert(norm_srv, (got_ed, computed_fp));
            }
        }

        if let Ok(mut g) = self.pqc_kem_cache.write() {
            *g = Some(doc);
        }
        Ok(true)
    }

    /// Publicly fetch & verify Studio's Post-Quantum Hybrid KEM bundle (`GET /api/desktop/pqc-kem-key`).
    pub async fn fetch_pqc_kem_key(&self, server_url: &str) -> Result<ServerPqcKemDocument, EnterpriseError> {
        let norm = normalize_server_url(server_url)?;
        let url = format!("{}/api/desktop/pqc-kem-key", norm);
        let resp = self
            .http
            .get(&url)
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(EnterpriseError::Server(
                resp.status().as_u16(),
                resp.text().await.unwrap_or_default(),
            ));
        }
        let doc: ServerPqcKemDocument = resp
            .json()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        // P0-11: ALWAYS invoke verify_and_cache_pqc_doc unconditionally (even when enabled=false)
        // so PQC downgrade detection triggers on pinned servers!
        self.verify_and_cache_pqc_doc(&norm, doc.clone())?;
        Ok(doc)
    }

    pub fn device_identity(&self) -> &DeviceIdentity {
        &self.device
    }

    fn apply_auth_and_device_headers(
        &self,
        req: reqwest::RequestBuilder,
        tok: &str,
    ) -> reqwest::RequestBuilder {
        req.header(AUTHORIZATION, format!("Bearer {}", tok))
            .header("X-EvoNet-Device-Id", &self.device.device_id)
            .header("X-EvoNet-Device-Name", &self.device.hostname)
            .header("X-EvoNet-Device-OS", &self.device.os)
            .header("X-EvoNet-Device-Arch", &self.device.arch)
            .header("X-EvoNet-Desktop-Version", &self.device.desktop_version)
    }

    pub fn set_server_url(&self, raw: &str) -> Result<String, EnterpriseError> {
        let norm = normalize_server_url(raw)?;
        if let Ok(mut g) = self.server_url.write() {
            *g = Some(norm.clone());
        }
        Ok(norm)
    }

    pub fn server_url(&self) -> Option<String> {
        self.server_url.read().ok().and_then(|g| g.clone())
    }

    pub fn cached_bootstrap(&self) -> Option<BootstrapPayload> {
        self.bootstrap_cache.read().ok().and_then(|g| g.clone())
    }

    fn token_account_key(server_url: &str) -> String {
        format!("sso_token:{}", server_url.trim_end_matches('/'))
    }

    pub fn has_active_session(&self) -> bool {
        self.server_url()
            .and_then(|u| self.vault.get_token(&Self::token_account_key(&u)))
            .is_some()
    }

    fn require_connection(&self) -> Result<(String, String), EnterpriseError> {
        let srv = self.server_url().ok_or(EnterpriseError::NotConnected)?;
        let tok = self
            .vault
            .get_token(&Self::token_account_key(&srv))
            .ok_or(EnterpriseError::NotConnected)?;
        Ok((srv, tok))
    }

    fn check_remote_wipe(&self, resp: &reqwest::Response) -> Result<(), EnterpriseError> {
        if resp.status().as_u16() == 403 {
            let wipe = resp
                .headers()
                .get("X-EvoNet-Remote-Wipe")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            if wipe {
                if let Some(srv) = self.server_url() {
                    self.vault.delete_token(&Self::token_account_key(&srv));
                }
                if let Ok(mut b) = self.bootstrap_cache.write() {
                    *b = None;
                }
                return Err(EnterpriseError::RemoteWipeTriggered);
            }
        }
        Ok(())
    }

    /// Step 1 of 1-Click Connect: discover Enterprise edition, organization name, and OIDC provider.
    pub async fn fetch_connect_info(&self, raw_url: &str) -> Result<EnterpriseConnectInfo, EnterpriseError> {
        let srv = normalize_server_url(raw_url)?;
        let url = format!("{}/api/desktop/connect-info", srv);
        let resp = self
            .http
            .get(&url)
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Server(status, detail));
        }
        resp.json::<EnterpriseConnectInfo>()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))
    }

    /// Password + optional 2FA TOTP login against `POST /api/sso/login`.
    pub async fn login_password(
        &self,
        raw_url: &str,
        username: &str,
        password: &str,
        totp_code: Option<&str>,
    ) -> Result<LoginResponse, EnterpriseError> {
        let srv = self.set_server_url(raw_url)?;
        let url = format!("{}/api/sso/login", srv);
        let resp = self
            .http
            .post(&url)
            .timeout(Duration::from_secs(15))
            .json(&serde_json::json!({
                "username": username.trim(),
                "password": password,
                "totp_code": totp_code,
                "set_cookie": false
            }))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;

        self.check_remote_wipe(&resp)?;
        if resp.status().as_u16() == 401
            && resp
                .headers()
                .get("X-EvoNet-MFA-Required")
                .and_then(|v| v.to_str().ok())
                == Some("true")
        {
            return Err(EnterpriseError::MfaRequired);
        }
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let msg = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Auth(code, msg));
        }
        let body: LoginResponse = resp
            .json()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        self.vault
            .set_token(&Self::token_account_key(&srv), &body.access_token);
        Ok(body)
    }

    /// Start RFC 8252 Native OIDC PKCE flow on an ephemeral loopback port (`127.0.0.1:<port>/callback`).
    /// Returns `(authorize_url_to_open_in_system_browser, await_callback_future)`.
    pub async fn start_oidc_loopback_flow(
        &self,
        raw_url: &str,
    ) -> Result<(String, tokio::task::JoinHandle<Result<String, EnterpriseError>>, String), EnterpriseError> {
        let srv = self.set_server_url(raw_url)?;
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| EnterpriseError::Network(format!("Không mở được cổng loopback OIDC: {}", e)))?;
        let port = listener
            .local_addr()
            .map_err(|e| EnterpriseError::Network(e.to_string()))?
            .port();
        let redirect_uri = format!("http://127.0.0.1:{}/callback", port);
        let (verifier, challenge) = generate_pkce_pair();
        let mut state_bytes = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut state_bytes);
        let expected_state = URL_SAFE_NO_PAD.encode(state_bytes);

        let mut auth_url = Url::parse(&format!("{}/api/sso/oidc/login", srv))
            .map_err(|e| EnterpriseError::InvalidUrl(e.to_string()))?;
        auth_url
            .query_pairs_mut()
            .append_pair("client", "desktop")
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &expected_state);

        let handle = tokio::spawn(async move {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
            loop {
                let Some(rem) = deadline.checked_duration_since(tokio::time::Instant::now()) else {
                    return Err(EnterpriseError::Auth(
                        408,
                        "Hết thời gian chờ đăng nhập SSO (180s).".to_string(),
                    ));
                };
                let accept_res = tokio::time::timeout(rem, listener.accept()).await;
                let (mut socket, _) = accept_res
                    .map_err(|_| {
                        EnterpriseError::Auth(
                            408,
                            "Hết thời gian chờ đăng nhập SSO (180s).".to_string(),
                        )
                    })?
                    .map_err(|e| EnterpriseError::Network(e.to_string()))?;

                let mut buf = [0u8; 4096];
                let n = match tokio::time::timeout(Duration::from_secs(5), socket.read(&mut buf)).await {
                    Ok(Ok(n)) if n > 0 => n,
                    _ => continue,
                };
                let req_str = String::from_utf8_lossy(&buf[..n]);
                let req_path = req_str
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let Ok(dummy) = Url::parse(&format!("http://127.0.0.1{}", req_path)) else {
                    let _ = socket
                        .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    continue;
                };

                // Ignore stray browser requests (e.g. /favicon.ico) until /callback arrives
                if dummy.path() != "/callback" {
                    let _ = socket
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    continue;
                }

                let handoff = dummy
                    .query_pairs()
                    .find(|(k, _)| k == "ent_handoff")
                    .map(|(_, v)| v.into_owned())
                    .filter(|v| !v.trim().is_empty());
                let returned_state = dummy
                    .query_pairs()
                    .find(|(k, _)| k == "state")
                    .map(|(_, v)| v.into_owned())
                    .unwrap_or_default();

                let state_ok = ct_eq_str(&returned_state, &expected_state);
                let (status_line, html) = if !state_ok {
                    (
                        "400 Bad Request",
                        "<html><head><meta charset='utf-8'></head><body style='font-family:sans-serif;background:#090e1a;color:#ef4444;display:flex;align-items:center;justify-content:center;height:100vh'><div><h2>❌ Từ chối đăng nhập SSO (CSRF state không khớp)</h2><p>Vui lòng thử lại từ ứng dụng EvoNet Desktop.</p></div></body></html>",
                    )
                } else if handoff.is_some() {
                    (
                        "200 OK",
                        "<html><head><meta charset='utf-8'></head><body style='font-family:sans-serif;background:#090e1a;color:#f1f5f9;display:flex;align-items:center;justify-content:center;height:100vh'><div><h2>✅ Đăng nhập EvoNet Desktop thành công!</h2><p>Bạn có thể đóng tab này và quay lại ứng dụng EvoNet Desktop.</p></div></body></html>",
                    )
                } else {
                    (
                        "400 Bad Request",
                        "<html><head><meta charset='utf-8'></head><body style='font-family:sans-serif;background:#090e1a;color:#ef4444;display:flex;align-items:center;justify-content:center;height:100vh'><div><h2>❌ Đăng nhập SSO thất bại</h2><p>Không nhận được mã handoff hợp lệ.</p></div></body></html>",
                    )
                };
                let http_resp = format!(
                    "HTTP/1.1 {}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status_line,
                    html.len(),
                    html
                );
                let _ = socket.write_all(http_resp.as_bytes()).await;

                if !state_ok {
                    return Err(EnterpriseError::Auth(
                        401,
                        "OIDC CSRF state không khớp hoặc bị thiếu trong /callback.".to_string(),
                    ));
                }
                return handoff.ok_or_else(|| {
                    EnterpriseError::Auth(401, "Thiếu ent_handoff trong phản hồi OIDC.".to_string())
                });
            }
        });

        Ok((auth_url.to_string(), handle, verifier))
    }

    /// Exchange OIDC single-use handoff code + PKCE code_verifier for an RBAC Bearer session token.
    pub async fn exchange_oidc_handoff(
        &self,
        handoff_code: &str,
        code_verifier: Option<&str>,
    ) -> Result<LoginResponse, EnterpriseError> {
        let srv = self.server_url().ok_or(EnterpriseError::NotConnected)?;
        let url = format!("{}/api/sso/exchange-handoff", srv);
        let resp = self
            .http
            .post(&url)
            .timeout(Duration::from_secs(15))
            .json(&serde_json::json!({
                "code": handoff_code.trim(),
                "code_verifier": code_verifier
            }))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        self.check_remote_wipe(&resp)?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Auth(code, detail));
        }
        let body: LoginResponse = resp
            .json()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        self.vault
            .set_token(&Self::token_account_key(&srv), &body.access_token);
        Ok(body)
    }

    /// 1-Click Bootstrap: sync RBAC tenants, Decree 13 DLP policy, Prompts, MCP Tools, and Models in ONE call.
    pub async fn bootstrap(&self, dlp_engine: &EdgeDlpEngine) -> Result<BootstrapPayload, EnterpriseError> {
        let (srv, tok) = self.require_connection()?;
        let url = format!("{}/api/desktop/bootstrap", srv);
        let resp = self
            .apply_auth_and_device_headers(self.http.get(&url), &tok)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        self.check_remote_wipe(&resp)?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Server(code, detail));
        }
        let payload: BootstrapPayload = resp
            .json()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;

        // Immediately sync corporate Decree 13 DLP policy into local Rust Edge DLP Engine!
        dlp_engine.update_policy(payload.dlp_policy.clone());
        // P0-11: Unconditionally verify PQC metadata and fail closed if a pinned server omits or disables PQC!
        match payload.pqc {
            Some(ref pqc_doc) => {
                self.verify_and_cache_pqc_doc(&srv, pqc_doc.clone())?;
            }
            None => {
                if self.get_pinned_pqc_keys(&srv).is_some() {
                    return Err(EnterpriseError::Server(
                        422,
                        format!(
                            "PQC Downgrade Attack detected: pinned server '{}' omitted PQC metadata.",
                            srv
                        ),
                    ));
                }
            }
        }
        if let Ok(mut cache) = self.bootstrap_cache.write() {
            *cache = Some(payload.clone());
        }
        Ok(payload)
    }

    /// Sliding session renewal via `POST /api/sso/refresh` (enforces Remote Wipe if user/device was locked).
    pub async fn refresh_session(&self) -> Result<LoginResponse, EnterpriseError> {
        let (srv, tok) = self.require_connection()?;
        let url = format!("{}/api/sso/refresh", srv);
        let resp = self
            .apply_auth_and_device_headers(self.http.post(&url), &tok)
            .timeout(Duration::from_secs(12))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        self.check_remote_wipe(&resp)?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Auth(code, detail));
        }
        let body: LoginResponse = resp
            .json()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        self.vault
            .set_token(&Self::token_account_key(&srv), &body.access_token);
        Ok(body)
    }

    pub async fn logout(&self) -> Result<(), EnterpriseError> {
        if let Ok((srv, tok)) = self.require_connection() {
            let _ = self
                .apply_auth_and_device_headers(
                    self.http.post(format!("{}/api/sso/logout", srv)),
                    &tok,
                )
                .timeout(Duration::from_secs(5))
                .send()
                .await;
            self.vault.delete_token(&Self::token_account_key(&srv));
        }
        if let Ok(mut b) = self.bootstrap_cache.write() {
            *b = None;
        }
        if let Ok(mut p) = self.pqc_kem_cache.write() {
            *p = None;
        }
        Ok(())
    }

    /// Synchronous local session & credential wipe (used by Remote Wipe without relying on network roundtrip).
    pub fn clear_local_session(&self) {
        if let Some(srv) = self.server_url() {
            self.vault.delete_token(&Self::token_account_key(&srv));
            self.clear_pqc_pin(&srv);
        }
        if let Ok(mut s) = self.server_url.write() {
            *s = None;
        }
        if let Ok(mut b) = self.bootstrap_cache.write() {
            *b = None;
        }
        if let Ok(mut p) = self.pqc_kem_cache.write() {
            *p = None;
        }
    }

    /// P0: List corporate fine-tuned GGUF models & Air-Gapped ONNX embedding bundles hosted on Studio.
    pub async fn fetch_studio_artifacts(&self) -> Result<StudioArtifactsPayload, EnterpriseError> {
        let (srv, tok) = self.require_connection()?;
        let url = format!("{}/api/desktop/artifacts", srv);
        let resp = self
            .apply_auth_and_device_headers(self.http.get(&url), &tok)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        self.check_remote_wipe(&resp)?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Server(code, detail));
        }
        resp.json::<StudioArtifactsPayload>()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))
    }

    /// P0 + PQC: Stream-download a corporate GGUF model or Air-Gapped ONNX bundle file from Studio
    /// and verify BOTH SHA-256 digest AND `pqc-hybrid-v4` (`Ed25519 + ML-DSA-65`) supply-chain signature!
    pub async fn download_studio_artifact_verified(
        &self,
        kind: &str,
        artifact_id: &str,
        file: Option<&str>,
        dest_path: &Path,
        expected_sha256: Option<&str>,
    ) -> Result<(u64, bool, bool), EnterpriseError> {
        let (srv, tok) = self.require_connection()?;
        let mut url = Url::parse(&format!("{}/api/desktop/artifacts/download", srv))
            .map_err(|e| EnterpriseError::InvalidUrl(e.to_string()))?;
        {
            let mut qp = url.query_pairs_mut();
            qp.append_pair("kind", kind);
            qp.append_pair("artifact_id", artifact_id);
            if let Some(f) = file {
                qp.append_pair("file", f);
            }
        }

        let resp = self
            .apply_auth_and_device_headers(self.http.get(url), &tok)
            .timeout(Duration::from_secs(600))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        self.check_remote_wipe(&resp)?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Server(code, detail));
        }

        let require_sha = expected_sha256.is_some();
        let raw_expected = expected_sha256
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        if !raw_expected.is_empty()
            && (raw_expected.len() != 64 || !raw_expected.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(EnterpriseError::Server(
                422,
                format!("Mã SHA-256 dự kiến không hợp lệ cho artifact '{}'.", artifact_id),
            ));
        }
        let header_sha = resp
            .headers()
            .get("X-EvoNet-Sha256")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()));
        let header_pqc_sig_b64 = resp
            .headers()
            .get("X-EvoNet-Pqc-Signature")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_string());
        let check_sha = if !raw_expected.is_empty() {
            Some(raw_expected)
        } else {
            header_sha
        };
        if require_sha && check_sha.is_none() {
            return Err(EnterpriseError::Server(
                422,
                format!(
                    "Thiếu mã toàn vẹn SHA-256 cho artifact '{}' (cả catalog item.sha256 lẫn header X-EvoNet-Sha256 đều rỗng — fail-closed).",
                    artifact_id
                ),
            ));
        }

        if let Some(parent) = dest_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| EnterpriseError::Network(format!("Không tạo được thư mục lưu tệp: {}", e)))?;
        }
        let tmp_path = dest_path.with_extension("evonet.part");
        let mut out_file = std::fs::File::create(&tmp_path)
            .map_err(|e| EnterpriseError::Network(format!("Không tạo được tệp tạm: {}", e)))?;

        use std::io::Write as _;
        let mut hasher = Sha256::new();
        let mut total_bytes = 0u64;
        let mut stream = resp.bytes_stream();
        while let Some(chunk_res) = stream.next().await {
            let chunk = chunk_res.map_err(|e| EnterpriseError::Network(e.to_string()))?;
            hasher.update(&chunk);
            out_file
                .write_all(&chunk)
                .map_err(|e| EnterpriseError::Network(e.to_string()))?;
            total_bytes += chunk.len() as u64;
        }
        drop(out_file);

        let actual_sha = format!("{:x}", hasher.finalize());
        let verified = if let Some(ref exp) = check_sha {
            if &actual_sha != exp {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(EnterpriseError::Server(
                    422,
                    format!(
                        "SHA-256 không khớp cho artifact '{}' (kỳ vọng {}..., thực tế {}...). Đã hủy tệp để bảo mật.",
                        artifact_id,
                        &exp[..exp.len().min(12)],
                        &actual_sha[..12]
                    ),
                ));
            }
            true
        } else {
            false
        };

        // Post-Quantum Hybrid (`Ed25519 + ML-DSA-65`) artifact signature verification (fail-closed when Studio PQC is active/pinned!)
        let mut pqc_verified = false;
        let trusted_pk = self.cached_pqc_doc().and_then(|d| d.signing_public_key);
        if let Some(sig_b64) = header_pqc_sig_b64 {
            let raw_json = B64_STD.decode(&sig_b64).map_err(|e| {
                let _ = std::fs::remove_file(&tmp_path);
                EnterpriseError::Server(422, format!("Malformed X-EvoNet-Pqc-Signature base64: {}", e))
            })?;
            let pqc_env: PqcHybridEnvelope = serde_json::from_slice(&raw_json).map_err(|e| {
                let _ = std::fs::remove_file(&tmp_path);
                EnterpriseError::Server(422, format!("Malformed X-EvoNet-Pqc-Signature JSON: {}", e))
            })?;
            let Some(pk) = trusted_pk else {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(EnterpriseError::Server(
                    422,
                    "Nhận được chữ ký PQC cho artifact nhưng chưa có khóa công khai PQC đã ghim của Studio để xác thực.".to_string(),
                ));
            };
            if let Err(err) = verify_pqc_hybrid_envelope(&pqc_env, &pk.ed25519_pub, &pk.mldsa65_pub, "artifact") {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(EnterpriseError::Server(
                    422,
                    format!("Chữ ký hậu lượng tử PQC (Ed25519 + ML-DSA-65) không hợp lệ: {}", err),
                ));
            }
            let signed_sha = pqc_env
                .payload
                .get("sha256")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if signed_sha != actual_sha {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(EnterpriseError::Server(
                    422,
                    "SHA-256 đã ký trong chữ ký PQC không khớp tệp tải về. Đã hủy tệp.".to_string(),
                ));
            }
            pqc_verified = true;
        } else if trusted_pk.is_some() {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(EnterpriseError::Server(
                422,
                "Thiếu header chữ ký hậu lượng tử X-EvoNet-Pqc-Signature từ máy chủ Studio đã bật PQC (fail-closed).".to_string(),
            ));
        }

        std::fs::rename(&tmp_path, dest_path)
            .map_err(|e| EnterpriseError::Network(format!("Không hoàn tất ghi tệp: {}", e)))?;
        Ok((total_bytes, verified, pqc_verified))
    }

    /// Stream Enterprise Chat (with Tenant RAG + 2-layer Decree 13 DLP) via `POST /api/chat/stream`.
    #[allow(clippy::too_many_arguments)]
    pub async fn stream_enterprise_chat(
        &self,
        message: &str,
        history: &[serde_json::Value],
        tenant_id: Option<&str>,
        system_prompt: Option<&str>,
        enable_rag: bool,
        dlp_engine: &EdgeDlpEngine,
        tx: mpsc::Sender<ChatStreamEvent>,
    ) -> Result<String, EnterpriseError> {
        self.stream_enterprise_chat_with_options(
            message,
            history,
            EnterpriseChatOptions {
                tenant_id,
                system_prompt,
                model: None,
                enable_rag,
                cancel: None,
            },
            dlp_engine,
            tx,
        )
        .await
    }

    /// Stream Enterprise Chat with explicit model selection and cooperative cancellation support.
    pub async fn stream_enterprise_chat_with_options(
        &self,
        message: &str,
        history: &[serde_json::Value],
        opts: EnterpriseChatOptions<'_>,
        dlp_engine: &EdgeDlpEngine,
        tx: mpsc::Sender<ChatStreamEvent>,
    ) -> Result<String, EnterpriseError> {
        if opts
            .cancel
            .as_deref()
            .map(|f| f.load(Ordering::SeqCst))
            .unwrap_or(false)
        {
            let _ = tx
                .send(ChatStreamEvent::Done {
                    full_text: String::new(),
                    model: opts.model.unwrap_or("evonet-enterprise").to_string(),
                    trace_id: None,
                })
                .await;
            return Ok(String::new());
        }
        let (srv, tok) = self.require_connection()?;

        // Layer 1: Client-side Rust Edge DLP before anything leaves the laptop
        let dlp_res = dlp_engine.scan_and_mask(message, false);
        if dlp_res.has_violations {
            let cats: Vec<String> = dlp_res.matches.iter().map(|m| m.rule_name.clone()).collect();
            let _ = tx
                .send(ChatStreamEvent::DlpStatus {
                    action: dlp_res.action.clone(),
                    masked_count: dlp_res.total_matches,
                    categories: cats,
                })
                .await;
            if dlp_res.action == "block" {
                let err_msg = "🛡️ Bị chặn bởi chính sách DLP Doanh nghiệp (Nghị định 13/2023/NĐ-CP). Nội dung chứa thông tin mật không được phép gửi.".to_string();
                let _ = tx
                    .send(ChatStreamEvent::Error {
                        message: err_msg.clone(),
                        remote_wipe: false,
                    })
                    .await;
                return Err(EnterpriseError::Server(400, err_msg));
            }
        }

        let url = format!("{}/api/chat/stream", srv);
        let mut body = serde_json::json!({
            "message": dlp_res.sanitized_text,
            "history": history,
            "tenant_id": opts.tenant_id,
            "system_prompt": opts.system_prompt.unwrap_or(""),
            "enable_rag": opts.enable_rag,
            "temperature": 0.6,
            "max_tokens": 1024
        });
        if let Some(m) = opts.model.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(obj) = body.as_object_mut() {
                obj.insert("model".to_string(), serde_json::Value::String(m.to_string()));
            }
        }

        let resp = self
            .apply_auth_and_device_headers(self.http.post(&url), &tok)
            .header(CONTENT_TYPE, "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;

        self.check_remote_wipe(&resp)?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Server(code, detail));
        }

        parse_studio_sse_stream(resp, tx, opts.cancel).await
    }

    /// Stream Enterprise ReAct Agent + MCP Tools + HITL Approval frames via `POST /api/enterprise/agents/tool-chat/stream`.
    pub async fn stream_mcp_tool_chat(
        &self,
        message: &str,
        tenant_id: Option<&str>,
        dlp_engine: &EdgeDlpEngine,
        tx: mpsc::Sender<ChatStreamEvent>,
    ) -> Result<String, EnterpriseError> {
        self.stream_mcp_tool_chat_with_cancel(message, tenant_id, dlp_engine, tx, None)
            .await
    }

    /// Stream Enterprise MCP tool chat with cooperative cancellation support.
    pub async fn stream_mcp_tool_chat_with_cancel(
        &self,
        message: &str,
        tenant_id: Option<&str>,
        dlp_engine: &EdgeDlpEngine,
        tx: mpsc::Sender<ChatStreamEvent>,
        cancel: Option<Arc<AtomicBool>>,
    ) -> Result<String, EnterpriseError> {
        if cancel
            .as_deref()
            .map(|f| f.load(Ordering::SeqCst))
            .unwrap_or(false)
        {
            let _ = tx
                .send(ChatStreamEvent::Done {
                    full_text: String::new(),
                    model: "evonet-enterprise".to_string(),
                    trace_id: None,
                })
                .await;
            return Ok(String::new());
        }
        let (srv, tok) = self.require_connection()?;
        let dlp_res = dlp_engine.scan_and_mask(message, false);
        if dlp_res.has_violations {
            let _ = tx
                .send(ChatStreamEvent::DlpStatus {
                    action: dlp_res.action.clone(),
                    masked_count: dlp_res.total_matches,
                    categories: dlp_res.matches.iter().map(|m| m.rule_name.clone()).collect(),
                })
                .await;
            if dlp_res.action == "block" {
                return Err(EnterpriseError::Server(
                    400,
                    "Bị chặn bởi chính sách DLP Doanh nghiệp.".to_string(),
                ));
            }
        }

        let url = format!("{}/api/enterprise/agents/tool-chat/stream", srv);
        let resp = self
            .apply_auth_and_device_headers(self.http.post(&url), &tok)
            .json(&serde_json::json!({
                "message": dlp_res.sanitized_text,
                "tenant_id": tenant_id,
                "max_steps": 4
            }))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;

        self.check_remote_wipe(&resp)?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Server(code, detail));
        }

        parse_studio_sse_stream(resp, tx, cancel).await
    }

    /// Approve or reject an Enterprise MCP HITL tool action.
    pub async fn decide_mcp_approval(
        &self,
        approval_id: &str,
        approve: bool,
        reason: &str,
    ) -> Result<serde_json::Value, EnterpriseError> {
        let clean_id = approval_id.trim();
        if clean_id.is_empty()
            || clean_id.len() > 80
            || !clean_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(EnterpriseError::InvalidUrl(
                "Mã approval_id không hợp lệ (chỉ chấp nhận chữ cái, số, '_' và '-').".to_string(),
            ));
        }
        let (srv, tok) = self.require_connection()?;
        let action = if approve { "approve" } else { "reject" };
        let url = format!(
            "{}/api/enterprise/mcp/approvals/{}/{}",
            srv, clean_id, action
        );
        let resp = self
            .apply_auth_and_device_headers(self.http.post(&url), &tok)
            .timeout(Duration::from_secs(15))
            .json(&serde_json::json!({ "reason": reason }))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        self.check_remote_wipe(&resp)?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Server(code, detail));
        }
        resp.json()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))
    }

    /// Submit employee 👍/👎 + inline correction to `POST /api/enterprise/feedback`
    /// (DLP-masked on BOTH client & server, and automatically sealed with `X25519 + ML-KEM-768 + AES-256-GCM` E2EE when Studio supports PQC!).
    pub async fn submit_dpo_feedback(
        &self,
        payload: &DpoFeedbackPayload,
        dlp_engine: &EdgeDlpEngine,
    ) -> Result<DpoFeedbackResult, EnterpriseError> {
        let (srv, tok) = self.require_connection()?;

        // Mandatory Client-side Decree 13 masking before transmission!
        let safe_prompt = dlp_engine.scan_and_mask(&payload.prompt, false).sanitized_text;
        let safe_response = dlp_engine.scan_and_mask(&payload.response, false).sanitized_text;
        let safe_corrected = payload
            .corrected_answer
            .as_deref()
            .map(|c| dlp_engine.scan_and_mask(c, false).sanitized_text);

        let plain_body = serde_json::json!({
            "prompt": safe_prompt,
            "response": safe_response,
            "rating": payload.rating,
            "corrected_answer": safe_corrected,
            "model": payload.model,
            "tenant_id": payload.tenant_id,
            "source": payload.source
        });

        // P0-11: Fail closed when PQC is pinned or active on the server — NEVER silently downgrade DPO to plaintext!
        let pqc_pinned = self.get_pinned_pqc_keys(&srv).is_some();
        let cached_doc = self.cached_pqc_doc();
        let pqc_active = cached_doc.as_ref().map(|d| d.enabled).unwrap_or(false);
        let pqc_required = pqc_pinned || pqc_active;

        let request_body = if pqc_required {
            let kem = cached_doc.and_then(|d| d.kem).ok_or_else(|| {
                EnterpriseError::Server(
                    422,
                    "PQC Fail-Closed: không thể gửi DPO Feedback dạng plaintext vì máy chủ đã ghim/bật PQC nhưng thiếu khóa KEM trong cache.".to_string(),
                )
            })?;
            let sealed = pqc_seal_json(
                &plain_body,
                &kem.x25519_pub_b64,
                &kem.mlkem768_pub_b64,
                &kem.key_id,
                &format!("device:{}|/api/enterprise/feedback", self.device.device_id),
            )
            .map_err(|e| {
                EnterpriseError::Server(
                    422,
                    format!(
                        "PQC Fail-Closed: mã hóa hậu lượng tử DPO Feedback thất bại ({}) — từ chối hạ cấp về plaintext.",
                        e
                    ),
                )
            })?;
            serde_json::json!({ "pqc_envelope": sealed })
        } else {
            plain_body
        };

        let url = format!("{}/api/enterprise/feedback", srv);
        let resp = self
            .apply_auth_and_device_headers(self.http.post(&url), &tok)
            .json(&request_body)
            .timeout(Duration::from_secs(12))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;

        self.check_remote_wipe(&resp)?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Server(code, detail));
        }
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        let pqc_used = body
            .get("pqc_e2ee_decrypted")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        Ok(DpoFeedbackResult {
            delivered: true,
            queued_offline: false,
            dpo_recorded: body
                .get("dpo_recorded")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            dlp_sanitized: true,
            pqc_e2ee_decrypted: pqc_used,
            message: if pqc_used {
                "Đã đồng bộ DPO về EvoNet-Studio qua kênh mã hóa hậu lượng tử X25519 + ML-KEM-768 (đã che PII Nghị định 13).".to_string()
            } else {
                "Đã đồng bộ phản hồi & bản chỉnh sửa DPO về EvoNet-Studio (đã che PII Nghị định 13).".to_string()
            },
        })
    }

    /// Execute a bi-directional Post-Quantum E2EE RPC over `POST /api/desktop/pqc-tunnel` (`X25519 + ML-KEM-768 + AES-256-GCM`).
    pub async fn pqc_tunnel_call(
        &self,
        op: &str,
        payload: serde_json::Value,
    ) -> Result<serde_json::Value, EnterpriseError> {
        let (srv, tok) = self.require_connection()?;
        let server_kem = match self.cached_pqc_doc().and_then(|d| d.kem) {
            Some(k) => k,
            None => self
                .fetch_pqc_kem_key(&srv)
                .await?
                .kem
                .ok_or_else(|| EnterpriseError::Server(503, "Studio server does not expose a PQC KEM key.".to_string()))?,
        };
        let reply_kp = HybridKemKeypair::generate()
            .map_err(|e| EnterpriseError::Network(format!("Ephemeral KEM keygen failed: {}", e)))?;
        let reply_pub = reply_kp.public_bundle();

        let sealed_req = pqc_seal_json(
            &serde_json::json!({ "op": op, "payload": payload }),
            &server_kem.x25519_pub_b64,
            &server_kem.mlkem768_pub_b64,
            &server_kem.key_id,
            &format!("device:{}|/api/desktop/pqc-tunnel:{}", self.device.device_id, op),
        )
        .map_err(|e| EnterpriseError::Network(format!("PQC seal failed: {}", e)))?;

        let url = format!("{}/api/desktop/pqc-tunnel", srv);
        let resp = self
            .apply_auth_and_device_headers(self.http.post(&url), &tok)
            .json(&serde_json::json!({
                "pqc_envelope": sealed_req,
                "reply_x25519_pub_b64": reply_pub.x25519_pub_b64,
                "reply_mlkem768_pub_b64": reply_pub.mlkem768_pub_b64
            }))
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        self.check_remote_wipe(&resp)?;
        if !resp.status().is_success() {
            return Err(EnterpriseError::Server(
                resp.status().as_u16(),
                resp.text().await.unwrap_or_default(),
            ));
        }
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        if body.get("encrypted").and_then(|v| v.as_bool()).unwrap_or(false) {
            let env: PqcE2eeEnvelope = serde_json::from_value(
                body.get("pqc_envelope").cloned().unwrap_or(serde_json::Value::Null),
            )
            .map_err(|e| EnterpriseError::Network(format!("Malformed PQC reply envelope: {}", e)))?;
            reply_kp
                .open_json(&env, Some(&format!("pqc-tunnel-reply:{}", op)))
                .map_err(|e| EnterpriseError::Server(422, format!("PQC reply decrypt failed: {}", e)))
        } else {
            Err(EnterpriseError::Server(
                422,
                "Từ chối hạ cấp phản hồi PQC Tunnel về dạng plaintext (encrypted != true).".to_string(),
            ))
        }
    }

    /// P2: Run Vietnamese Legal Contract Review on EvoNet-Studio Enterprise (`POST /api/enterprise/solutions/legal/review`).
    pub async fn review_legal_via_studio(
        &self,
        partner_text: &str,
        standard_text: Option<&str>,
        contract_type: &str,
    ) -> Result<serde_json::Value, EnterpriseError> {
        let (srv, tok) = self.require_connection()?;
        let url = format!("{}/api/enterprise/solutions/legal/review", srv);
        let resp = self
            .apply_auth_and_device_headers(self.http.post(&url), &tok)
            .json(&serde_json::json!({
                "partner_text": partner_text,
                "standard_text": standard_text,
                "contract_type": contract_type,
                "export_track_changes": false
            }))
            .timeout(Duration::from_secs(45))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        self.check_remote_wipe(&resp)?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Server(code, detail));
        }
        resp.json()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))
    }

    /// P2: Run Vietnamese Structured VAT Invoice / Document Extractor on EvoNet-Studio Enterprise (`POST /api/enterprise/solutions/extract`).
    pub async fn extract_via_studio(
        &self,
        text: &str,
        preset: &str,
    ) -> Result<serde_json::Value, EnterpriseError> {
        let (srv, tok) = self.require_connection()?;
        let url = format!("{}/api/enterprise/solutions/extract", srv);
        let resp = self
            .apply_auth_and_device_headers(self.http.post(&url), &tok)
            .json(&serde_json::json!({
                "text": text,
                "preset": preset
            }))
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        self.check_remote_wipe(&resp)?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Server(code, detail));
        }
        resp.json()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))
    }

    /// Wave 2: Upload a scanned PDF or invoice/contract image to EvoNet-Studio Enterprise OCR (`POST /api/enterprise/solutions/ocr`).
    pub async fn ocr_file_via_studio(
        &self,
        file_path: &Path,
        mask_pii: bool,
    ) -> Result<crate::types::OcrResult, EnterpriseError> {
        let (srv, tok) = self.require_connection()?;
        let raw = read_bounded_upload_file(file_path, "tệp OCR")?;
        let fname = file_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "scan.png".to_string());
        let part = reqwest::multipart::Part::bytes(raw).file_name(fname.clone());
        let form = reqwest::multipart::Form::new()
            .part("file", part)
            .text("mask_pii", if mask_pii { "true" } else { "false" });
        let url = format!("{}/api/enterprise/solutions/ocr", srv);
        let resp = self
            .apply_auth_and_device_headers(self.http.post(&url), &tok)
            .multipart(form)
            .timeout(Duration::from_secs(90))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        self.check_remote_wipe(&resp)?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Server(code, detail));
        }
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        let text = body
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let char_count = text.chars().count();
        Ok(crate::types::OcrResult {
            source_name: body
                .get("filename")
                .and_then(|v| v.as_str())
                .unwrap_or(&fname)
                .to_string(),
            engine: format!(
                "enterprise_studio ({})",
                body.get("ocr_engine")
                    .and_then(|v| v.as_str())
                    .unwrap_or("vision_ocr")
            ),
            pages_processed: 1,
            text,
            char_count,
            dlp_masked: body
                .get("dlp_masked")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            dlp_matches: body
                .get("dlp_matches")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize,
        })
    }

    /// Stage 3 Edge Vision: Upload a scanned document image to EvoNet-Studio (`POST /api/vision/analyze`)
    /// for CDR sanitization, auto-deskew, BFS/ONNX document layout (red stamps, blue signatures, tables), and OCR.
    pub async fn analyze_document_vision_via_studio(
        &self,
        file_path: &Path,
        auto_deskew: bool,
        mask_visual_pii: bool,
    ) -> Result<serde_json::Value, EnterpriseError> {
        let (srv, tok) = self.require_connection()?;
        let raw = read_bounded_upload_file(file_path, "tệp ảnh Vision")?;
        let fname = file_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "document.png".to_string());
        let part = reqwest::multipart::Part::bytes(raw).file_name(fname);
        let form = reqwest::multipart::Form::new()
            .part("file", part)
            .text("auto_deskew", if auto_deskew { "true" } else { "false" })
            .text("mask_visual_pii", if mask_visual_pii { "true" } else { "false" });
        let url = format!("{}/api/vision/analyze", srv);
        let resp = self
            .apply_auth_and_device_headers(self.http.post(&url), &tok)
            .multipart(form)
            .timeout(Duration::from_secs(90))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        self.check_remote_wipe(&resp)?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Server(code, detail));
        }
        resp.json()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))
    }

    /// Stage 3 Edge Vision: Redact faces, official red stamps, blue signatures, and QR codes on an image
    /// under Decree 13/2023/ND-CP via EvoNet-Studio (`POST /api/vision/redact-pii`).
    pub async fn redact_image_pii_via_studio(
        &self,
        file_path: &Path,
        mask_faces: bool,
        mask_stamps: bool,
        mask_signatures: bool,
        mask_qr: bool,
        method: &str,
    ) -> Result<serde_json::Value, EnterpriseError> {
        let (srv, tok) = self.require_connection()?;
        let raw = read_bounded_upload_file(file_path, "tệp ảnh PII")?;
        let fname = file_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "card.png".to_string());
        let part = reqwest::multipart::Part::bytes(raw).file_name(fname);
        let form = reqwest::multipart::Form::new()
            .part("file", part)
            .text("mask_faces", if mask_faces { "true" } else { "false" })
            .text("mask_stamps", if mask_stamps { "true" } else { "false" })
            .text("mask_signatures", if mask_signatures { "true" } else { "false" })
            .text("mask_qr", if mask_qr { "true" } else { "false" })
            .text("method", method.to_string())
            .text("response_format", "json");
        let url = format!("{}/api/vision/redact-pii", srv);
        let resp = self
            .apply_auth_and_device_headers(self.http.post(&url), &tok)
            .multipart(form)
            .timeout(Duration::from_secs(90))
            .send()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))?;
        self.check_remote_wipe(&resp)?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            return Err(EnterpriseError::Server(code, detail));
        }
        resp.json()
            .await
            .map_err(|e| EnterpriseError::Network(e.to_string()))
    }

    /// Wave 2: Build authenticated download URL + headers for streaming Enterprise Studio artifacts via `DownloadManager`.
    pub fn artifact_download_request_spec(
        &self,
        kind: &str,
        artifact_id: &str,
        rel_path: Option<&str>,
    ) -> Result<(String, Vec<(String, String)>), EnterpriseError> {
        let (srv, tok) = self.require_connection()?;
        let mut url = Url::parse(&format!("{}/api/desktop/artifacts/download", srv))
            .map_err(|e| EnterpriseError::InvalidUrl(e.to_string()))?;
        {
            let mut qp = url.query_pairs_mut();
            qp.append_pair("kind", kind);
            qp.append_pair("artifact_id", artifact_id);
            if let Some(rp) = rel_path {
                if !rp.is_empty() {
                    qp.append_pair("file", rp);
                }
            }
        }
        let headers = vec![
            ("Authorization".to_string(), format!("Bearer {}", tok)),
            ("X-EvoNet-Device-Id".to_string(), self.device.device_id.clone()),
            ("X-EvoNet-Device-Name".to_string(), self.device.hostname.clone()),
            ("X-EvoNet-Device-OS".to_string(), self.device.os.clone()),
            ("X-EvoNet-Device-Arch".to_string(), self.device.arch.clone()),
            ("X-EvoNet-Desktop-Version".to_string(), self.device.desktop_version.clone()),
        ];
        Ok((url.to_string(), headers))
    }
}

pub struct EnterpriseChatOptions<'a> {
    pub tenant_id: Option<&'a str>,
    pub system_prompt: Option<&'a str>,
    pub model: Option<&'a str>,
    pub enable_rag: bool,
    pub cancel: Option<Arc<AtomicBool>>,
}

async fn next_sse_chunk_or_cancel<S, T>(
    stream: &mut S,
    cancel: Option<&AtomicBool>,
) -> Option<T>
where
    S: futures_util::Stream<Item = T> + Unpin,
{
    if cancel.map(|f| f.load(Ordering::SeqCst)).unwrap_or(false) {
        return None;
    }
    let Some(flag) = cancel else {
        return stream.next().await;
    };
    loop {
        if flag.load(Ordering::SeqCst) {
            return None;
        }
        tokio::select! {
            biased;
            item = stream.next() => return item,
            _ = tokio::time::sleep(Duration::from_millis(40)) => {
                if flag.load(Ordering::SeqCst) {
                    return None;
                }
            }
        }
    }
}

async fn parse_studio_sse_stream(
    resp: reqwest::Response,
    tx: mpsc::Sender<ChatStreamEvent>,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<String, EnterpriseError> {
    let mut stream = resp.bytes_stream();
    let mut buf = String::new();
    let mut current_event = String::from("message");
    let mut full_text = String::new();
    let mut last_model = String::from("evonet-enterprise");
    let mut last_trace: Option<String> = None;

    while let Some(chunk_res) = next_sse_chunk_or_cancel(&mut stream, cancel.as_deref()).await {
        let bytes = chunk_res.map_err(|e| EnterpriseError::Network(e.to_string()))?;
        buf.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(pos) = buf.find('\n') {
            if cancel
                .as_deref()
                .map(|f| f.load(Ordering::SeqCst))
                .unwrap_or(false)
            {
                break;
            }
            let line = buf[..pos].trim_end_matches('\r').to_string();
            buf.drain(..=pos);
            if line.is_empty() {
                current_event = "message".to_string();
                continue;
            }
            if let Some(ev) = line.strip_prefix("event:") {
                current_event = ev.trim().to_string();
                continue;
            }
            let Some(raw_data) = line.strip_prefix("data:") else {
                continue;
            };
            let data = raw_data.trim();
            if data.is_empty() || data == "[DONE]" {
                continue;
            }
            let Ok(val) = serde_json::from_str::<serde_json::Value>(data) else {
                continue;
            };

            match current_event.as_str() {
                "meta" | "citations" => {
                    if let Some(tid) = val.get("trace_id").and_then(|v| v.as_str()) {
                        last_trace = Some(tid.to_string());
                    }
                    if let Some(arr) = val.get("citations").and_then(|v| v.as_array()) {
                        let cits: Vec<Citation> = arr
                            .iter()
                            .enumerate()
                            .map(|(i, c)| Citation {
                                index: c.get("index").and_then(|v| v.as_u64()).unwrap_or((i + 1) as u64) as usize,
                                doc_id: c.get("doc_id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                doc_name: c.get("doc_id").and_then(|v| v.as_str()).unwrap_or("Tài liệu nội bộ").to_string(),
                                location: "RAG Phòng ban".to_string(),
                                score: c.get("score").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                                text: c.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                            })
                            .collect();
                        if !cits.is_empty() {
                            let _ = tx.send(ChatStreamEvent::Citations { citations: cits }).await;
                        }
                    }
                }
                "tool_call" => {
                    let _ = tx
                        .send(ChatStreamEvent::ToolCall {
                            tool_name: val.get("tool").or_else(|| val.get("name")).and_then(|v| v.as_str()).unwrap_or("mcp_tool").to_string(),
                            arguments: val.get("arguments").cloned().unwrap_or(serde_json::json!({})),
                        })
                        .await;
                }
                "tool_result" => {
                    let _ = tx
                        .send(ChatStreamEvent::ToolResult {
                            tool_name: val.get("tool").or_else(|| val.get("name")).and_then(|v| v.as_str()).unwrap_or("mcp_tool").to_string(),
                            status: val.get("status").and_then(|v| v.as_str()).unwrap_or("ok").to_string(),
                            output: val.get("result").cloned().unwrap_or(val.clone()),
                        })
                        .await;
                }
                "hitl_pending" => {
                    let _ = tx
                        .send(ChatStreamEvent::HitlPending {
                            approval_id: val.get("approval_id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                            tool_name: val.get("tool").and_then(|v| v.as_str()).unwrap_or("mcp_tool").to_string(),
                            arguments: val.get("arguments").cloned().unwrap_or(serde_json::json!({})),
                            reason: val.get("message").and_then(|v| v.as_str()).unwrap_or("Cần quản trị viên phê duyệt thao tác MCP.").to_string(),
                        })
                        .await;
                }
                "error" => {
                    let msg = val.get("error").or_else(|| val.get("detail")).and_then(|v| v.as_str()).unwrap_or("Stream error").to_string();
                    let _ = tx.send(ChatStreamEvent::Error { message: msg.clone(), remote_wipe: false }).await;
                    return Err(EnterpriseError::Server(500, msg));
                }
                "done" => {
                    if let Some(m) = val.get("model").and_then(|v| v.as_str()) {
                        last_model = m.to_string();
                    }
                    if let Some(reply) = val.get("reply").or_else(|| val.get("response")).and_then(|v| v.as_str()) {
                        if full_text.is_empty() && !reply.is_empty() {
                            full_text = reply.to_string();
                            let _ = tx.send(ChatStreamEvent::Token { delta: reply.to_string() }).await;
                        }
                    }
                }
                _ => {
                    // Handles Studio `/api/chat/stream` `token` / `delta` / `partial` frames
                    if let Some(delta) = val.get("delta").or_else(|| val.get("token")).and_then(|v| v.as_str()) {
                        if !delta.is_empty() {
                            full_text.push_str(delta);
                            let _ = tx.send(ChatStreamEvent::Token { delta: delta.to_string() }).await;
                        }
                    } else if let Some(partial) = val.get("partial").or_else(|| val.get("text")).and_then(|v| v.as_str()) {
                        if partial.len() > full_text.len() && partial.starts_with(&full_text) {
                            let diff = partial[full_text.len()..].to_string();
                            full_text = partial.to_string();
                            let _ = tx.send(ChatStreamEvent::Token { delta: diff }).await;
                        }
                    }
                }
            }
        }
        if cancel
            .as_deref()
            .map(|f| f.load(Ordering::SeqCst))
            .unwrap_or(false)
        {
            break;
        }
    }

    let _ = tx
        .send(ChatStreamEvent::Done {
            full_text: full_text.clone(),
            model: last_model,
            trace_id: last_trace,
        })
        .await;
    Ok(full_text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_deep_link_parser_strict_validation() {
        assert_eq!(
            parse_deep_link("evonet://connect?server=https://ai.congty.vn").unwrap(),
            DeepLinkAction::ConnectEnterprise {
                server_url: "https://ai.congty.vn".to_string()
            }
        );
        assert_eq!(
            parse_deep_link("evonet://auth/callback?ent_handoff=abc123xyz").unwrap(),
            DeepLinkAction::OidcCallback {
                handoff_code: "abc123xyz".to_string()
            }
        );
        assert!(parse_deep_link("evonet://connect?server=javascript:alert(1)").is_err());
        assert!(parse_deep_link("https://evil.com/connect").is_err());
    }

    #[test]
    fn test_pkce_s256_generation() {
        let (v, c) = generate_pkce_pair();
        assert!(v.len() >= 40);
        assert_eq!(
            URL_SAFE_NO_PAD.encode(Sha256::digest(v.as_bytes())),
            c
        );
    }

    #[test]
    fn test_pqc_key_pinning_blocks_mitm_substitution() {
        use crate::pqc::{derive_pqc_hybrid_public_keys, sign_pqc_hybrid_envelope};

        let make_doc = |seed: &str| {
            let kem = HybridKemKeypair::from_seed(seed).public_bundle();
            let sig_pk = derive_pqc_hybrid_public_keys(seed);
            let signed = sign_pqc_hybrid_envelope(seed, serde_json::to_value(&kem).unwrap(), "artifact").unwrap();
            ServerPqcKemDocument {
                enabled: true,
                fips_203_mlkem768: true,
                fips_204_mldsa65: true,
                scheme: "pqc-hybrid-v4".to_string(),
                e2ee_alg: "X25519-MLKEM768-HKDF-SHA256-AES256GCM".to_string(),
                kem: Some(kem),
                signing_public_key: Some(sig_pk),
                signed_kem_bundle: Some(signed),
            }
        };

        let client = EnterpriseClient::new(
            Arc::new(TokenVault::default()),
            DeviceIdentity {
                device_id: "dev-pin-test".to_string(),
                hostname: "test".to_string(),
                os: "linux".to_string(),
                arch: "x86_64".to_string(),
                desktop_version: "0.1.0".to_string(),
            },
        );
        let srv = "https://studio.corp.vn";
        let real_doc = make_doc("legitimate-studio-seed-2026");
        let mitm_doc = make_doc("attacker-rogue-studio-seed");

        // 1. First connection pins legitimate Studio PQC identity (TOFU)
        assert!(client.verify_and_cache_pqc_doc(srv, real_doc.clone()).unwrap());
        // 2. Repeat connection with same key succeeds
        assert!(client.verify_and_cache_pqc_doc(srv, real_doc).unwrap());
        // 3. MITM attacker substituting a self-signed rogue PQC keypair is BLOCKED!
        let mitm_err = client.verify_and_cache_pqc_doc(srv, mitm_doc).unwrap_err();
        assert!(mitm_err.to_string().contains("PQC Key Pinning"));
    }

    #[tokio::test]
    async fn test_p0_11_pqc_downgrade_dpo_fail_closed_and_oidc_csrf() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let feedback_hits = Arc::new(AtomicUsize::new(0));
        let fb_hits_srv = Arc::clone(&feedback_hits);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv_url = format!("http://127.0.0.1:{}", addr.port());

        let bootstrap_mode = Arc::new(std::sync::atomic::AtomicU8::new(0)); // 0=pqc None, 1=enabled false
        let bm_srv = Arc::clone(&bootstrap_mode);

        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let fb_c = Arc::clone(&fb_hits_srv);
                let bm_c = Arc::clone(&bm_srv);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    let path = first.split_whitespace().nth(1).unwrap_or("/");
                    let path_only = path.split('?').next().unwrap_or(path);
                    let body_json = if path_only == "/api/desktop/pqc-kem-key" {
                        serde_json::json!({ "enabled": false }).to_string()
                    } else if path_only == "/api/desktop/bootstrap" {
                        let mode = bm_c.load(Ordering::SeqCst);
                        let mut v = serde_json::json!({
                            "edition": "Enterprise",
                            "organization": "TestCorp",
                            "vietnamese_ai_version": "31.3.0",
                            "profile": { "username": "u", "role": "user", "mfa_enabled": false },
                            "tenants": [],
                            "dlp_policy": { "enabled": true, "default_action": "mask" },
                            "prompts": [],
                            "mcp_tools": [],
                            "models": []
                        });
                        if mode == 1 {
                            v["pqc"] = serde_json::json!({ "enabled": false });
                        }
                        v.to_string()
                    } else if path_only == "/api/desktop/artifacts/download" {
                        // Missing X-EvoNet-Sha256 header
                        "RAW_UNSIGNED_BYTES".to_string()
                    } else if path_only == "/api/enterprise/feedback" {
                        fb_c.fetch_add(1, Ordering::SeqCst);
                        serde_json::json!({"dpo_recorded": true}).to_string()
                    } else {
                        "{}".to_string()
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body_json.len(),
                        body_json
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let vault = Arc::new(TokenVault::default());
        let client = EnterpriseClient::new(
            Arc::clone(&vault),
            DeviceIdentity {
                device_id: "dev-p0-11".to_string(),
                hostname: "test".to_string(),
                os: "linux".to_string(),
                arch: "x86_64".to_string(),
                desktop_version: "0.1.0".to_string(),
            },
        );
        client.set_server_url(&srv_url).unwrap();
        vault.set_token(&EnterpriseClient::token_account_key(&srv_url), "tok-test");
        client.pin_server_pqc_keys(&srv_url, &"ab".repeat(32), &"cd".repeat(8));

        // 1. fetch_pqc_kem_key returning enabled=false on a pinned server MUST fail closed!
        let kem_err = client.fetch_pqc_kem_key(&srv_url).await.unwrap_err();
        assert!(kem_err.to_string().contains("Downgrade"));

        // 2. bootstrap returning pqc=None on a pinned server MUST fail closed!
        let dlp = EdgeDlpEngine::default();
        bootstrap_mode.store(0, Ordering::SeqCst);
        let boot_none_err = client.bootstrap(&dlp).await.unwrap_err();
        assert!(boot_none_err.to_string().contains("Downgrade"));

        // 3. bootstrap returning pqc.enabled=false on a pinned server MUST fail closed!
        bootstrap_mode.store(1, Ordering::SeqCst);
        let boot_false_err = client.bootstrap(&dlp).await.unwrap_err();
        assert!(boot_false_err.to_string().contains("Downgrade"));

        // 4. DPO feedback on pinned server without cached KEM MUST fail closed (0 HTTP hits, never plaintext)!
        let fb_payload = DpoFeedbackPayload {
            prompt: "p".to_string(),
            response: "r".to_string(),
            rating: "down".to_string(),
            corrected_answer: Some("c".to_string()),
            model: "m".to_string(),
            tenant_id: None,
            source: "desktop_chat".to_string(),
        };
        let dpo_err = client.submit_dpo_feedback(&fb_payload, &dlp).await.unwrap_err();
        assert!(dpo_err.to_string().contains("Fail-Closed") || dpo_err.to_string().contains("plaintext"));
        assert_eq!(feedback_hits.load(Ordering::SeqCst), 0, "DPO must NEVER downgrade to plaintext");

        // 5. download_studio_artifact_verified MUST fail closed when require_sha (Some("")) and header X-EvoNet-Sha256 missing
        let tmp = tempfile::TempDir::new().unwrap();
        let dl_err = client
            .download_studio_artifact_verified("gguf", "m1", None, &tmp.path().join("m1.gguf"), Some(""))
            .await
            .unwrap_err();
        assert!(dl_err.to_string().contains("SHA-256"));

        // 6. OIDC loopback skips /favicon.ico, rejects wrong state, and accepts valid state!
        let (auth_url_str, handle_bad, _v1) = client.start_oidc_loopback_flow(&srv_url).await.unwrap();
        let auth_url = Url::parse(&auth_url_str).unwrap();
        let redirect = auth_url
            .query_pairs()
            .find(|(k, _)| k == "redirect_uri")
            .unwrap()
            .1
            .into_owned();
        let redir_url = Url::parse(&redirect).unwrap();
        let base_cb = format!("http://127.0.0.1:{}", redir_url.port().unwrap());
        let http = reqwest::Client::new();
        // Stray /favicon.ico must be ignored (returns 404, keeps listening!)
        let fav = http.get(format!("{}/favicon.ico", base_cb)).send().await.unwrap();
        assert_eq!(fav.status().as_u16(), 404);
        // Wrong state on /callback must fail CSRF verification
        let bad_cb = http
            .get(format!("{}/callback?ent_handoff=abc&state=WRONG_STATE", base_cb))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_cb.status().as_u16(), 400);
        assert!(handle_bad.await.unwrap().is_err());

        // Valid state on /callback succeeds even after /favicon.ico!
        let (auth_url_str2, handle_ok, _v2) = client.start_oidc_loopback_flow(&srv_url).await.unwrap();
        let auth_url2 = Url::parse(&auth_url_str2).unwrap();
        let redirect2 = auth_url2.query_pairs().find(|(k, _)| k == "redirect_uri").unwrap().1.into_owned();
        let state2 = auth_url2.query_pairs().find(|(k, _)| k == "state").unwrap().1.into_owned();
        let port2 = Url::parse(&redirect2).unwrap().port().unwrap();
        let _ = http.get(format!("http://127.0.0.1:{}/favicon.ico", port2)).send().await.unwrap();
        let ok_cb = http
            .get(format!("http://127.0.0.1:{}/callback?ent_handoff=GOOD_CODE&state={}", port2, state2))
            .send()
            .await
            .unwrap();
        assert_eq!(ok_cb.status().as_u16(), 200);
        assert_eq!(handle_ok.await.unwrap().unwrap(), "GOOD_CODE");
    }
}
