//! Direct MS Word / Outlook / Zalo Work Secure Local Office Bridge (`127.0.0.1:17425`).
//!
//! Zero external HTTP server crates required — built directly on `tokio::net::TcpListener`:
//! - Strict loopback binding (`127.0.0.1:17425`)
//! - Strict `Origin` allowlist (MS Word/Outlook Add-in WebView, `https://chat.zalo.me`, `chrome-extension://`, localhost)
//! - Per-installation random Bearer token (`X-EvoNet-Office-Token`) verified in constant time
//! - Format-preserving Vietnamese administrative document engine (Decree 30/2020/NĐ-CP & Decree 13/2023/NĐ-CP)
//! - Serves the ready-to-sideload Word/Outlook Office.js Taskpane Add-in directly from localhost

use crate::engines::LocalChatMessage;
use crate::types::{
    AppMode, ChatStreamEvent, LegalRiskAlert, OfficePreset, OfficeTransformRequest,
    OfficeTransformResponse,
};
use crate::vn_text::clean_vietnamese_document_text;
use crate::EvoNetCore;
use rustls_pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, Semaphore};

pub const DEFAULT_OFFICE_BRIDGE_PORT: u16 = 17425;
const MAX_OFFICE_BODY_BYTES: usize = 2 * 1024 * 1024;

const ADDIN_MANIFEST_XML: &str = include_str!("../../../integrations/office-addin/manifest.xml");
const ADDIN_TASKPANE_HTML: &str = include_str!("../../../integrations/office-addin/taskpane.html");
const ADDIN_TASKPANE_JS: &str = include_str!("../../../integrations/office-addin/taskpane.js");
const ADDIN_ICON_32_PNG: &[u8] = include_bytes!("../../../src-tauri/icons/32x32.png");
const ADDIN_ICON_64_PNG: &[u8] = include_bytes!("../../../src-tauri/icons/64x64.png");

const ALLOWED_OFFICE_ORIGINS: &[&str] = &[
    "http://127.0.0.1:17425",
    "http://localhost:17425",
    "https://127.0.0.1:17425",
    "https://localhost:17425",
    "http://127.0.0.1:1420",
    "http://localhost:1420",
    "https://chat.zalo.me",
    "https://zalo.me",
    "https://outlook.office.com",
    "https://outlook.office365.com",
    "https://outlook.live.com",
    "https://word-edit.officeapps.live.com",
    "https://excel.officeapps.live.com",
];

fn is_valid_chromium_extension_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

pub fn is_allowed_office_origin(origin: &str) -> bool {
    let norm = origin.trim().to_ascii_lowercase();
    if norm.is_empty() {
        // Native non-browser HTTP clients (Rust/Word Desktop/curl) omit Origin; Host + constant-time Token still enforced.
        return true;
    }
    // Reject opaque sandboxed iframe "null" origins!
    if norm == "null" {
        return false;
    }
    if let Ok(extra) = std::env::var("EVONET_OFFICE_ALLOWED_ORIGINS") {
        if extra
            .split(',')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .any(|o| o.eq_ignore_ascii_case(&norm))
        {
            return true;
        }
    }
    // Allow configured or structurally valid Chromium extension IDs (`chrome-extension://<32 chars a..p>`)
    // used by the EvoNet Zalo Work MV3 background service worker; reject arbitrary/wildcard strings!
    if let Some(ext_id) = norm.strip_prefix("chrome-extension://") {
        if !is_valid_chromium_extension_id(ext_id) {
            return false;
        }
        if let Ok(allowed_exts) = std::env::var("EVONET_OFFICE_ALLOWED_EXTENSIONS") {
            let list: Vec<&str> = allowed_exts
                .split(',')
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            if !list.is_empty() {
                return list.iter().any(|id| id.eq_ignore_ascii_case(ext_id));
            }
        }
        return true;
    }
    ALLOWED_OFFICE_ORIGINS
        .iter()
        .any(|o| o.eq_ignore_ascii_case(&norm))
}

fn is_allowed_loopback_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    if h.is_empty() {
        // Reject missing/empty Host header (RFC 9110 + DNS rebinding protection)
        return false;
    }
    let host_only = h
        .strip_prefix('[')
        .and_then(|s| s.split(']').next())
        .unwrap_or_else(|| h.split(':').next().unwrap_or(""));
    matches!(host_only, "127.0.0.1" | "localhost" | "::1")
}

fn ct_eq(a: &str, b: &str) -> bool {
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

/// Curated Vietnamese Office / Administrative / Legal / Zalo Work presets.
pub fn office_presets() -> Vec<OfficePreset> {
    vec![
        OfficePreset {
            id: "hanh_chinh_nd30".to_string(),
            label: "Chuẩn hóa Công văn / Tờ trình (Nghị định 30/2020/NĐ-CP)".to_string(),
            apps: vec!["word".to_string(), "outlook".to_string()],
            description: "Biên tập văn phong hành chính chuẩn mực, giữ nguyên cấu trúc Quốc hiệu, Tiêu ngữ, Điều/Khoản và đánh số đoạn.".to_string(),
            system_instruction: "Bạn là chuyên viên soạn thảo văn bản hành chính Việt Nam chuẩn Nghị định 30/2020/NĐ-CP. Hãy hiệu đính chính tả, ngữ pháp, văn phong hành chính trang trọng và GIỮ NGUYÊN số lượng cũng như thứ tự từng đoạn văn bản.".to_string(),
        },
        OfficePreset {
            id: "hop_dong_sua_dieu_khoan".to_string(),
            label: "Chỉnh sửa Điều khoản Hợp đồng (BLDS 2015 / Luật TM 2005 / NĐ13)".to_string(),
            apps: vec!["word".to_string()],
            description: "Đề xuất chỉnh sửa điều khoản bất lợi (phạt >8%, đơn phương chấm dứt, thiếu điều khoản NĐ13) nhưng giữ nguyên bố cục Điều/Khoản.".to_string(),
            system_instruction: "Bạn là luật sư doanh nghiệp Việt Nam. Hãy đề xuất câu chữ chỉnh sửa điều khoản hợp đồng chặt chẽ theo BLDS 2015, Luật Thương mại 2005 và Nghị định 13/2023/NĐ-CP, GIỮ NGUYÊN cấu trúc Điều/Khoản gốc.".to_string(),
        },
        OfficePreset {
            id: "email_chuyen_nghiep".to_string(),
            label: "Trau chuốt Email Outlook chuyên nghiệp".to_string(),
            apps: vec!["outlook".to_string(), "word".to_string()],
            description: "Viết lại email lịch sự, rõ ràng, đúng ngữ cảnh đối tác/lãnh đạo Việt Nam.".to_string(),
            system_instruction: "Hãy trau chuốt email tiếng Việt dưới đây sao cho trang trọng, rõ ý, ngắn gọn và chuyên nghiệp trong môi trường doanh nghiệp Việt Nam.".to_string(),
        },
        OfficePreset {
            id: "zalo_work_tra_loi".to_string(),
            label: "Trả lời nhanh Zalo Work chuyên nghiệp".to_string(),
            apps: vec!["zalo_work".to_string()],
            description: "Biên tập tin nhắn Zalo Work súc tích, lịch sự, rõ đầu việc và thời hạn.".to_string(),
            system_instruction: "Hãy viết lại tin nhắn Zalo Work bằng tiếng Việt tự nhiên, lịch sự, ngắn gọn, rõ việc cần làm và tránh lan man.".to_string(),
        },
        OfficePreset {
            id: "tom_tat_bien_ban".to_string(),
            label: "Tóm tắt Biên bản họp → Action Items".to_string(),
            apps: vec!["word".to_string(), "outlook".to_string(), "zalo_work".to_string()],
            description: "Trích xuất quyết định chính, người phụ trách và thời hạn thực hiện.".to_string(),
            system_instruction: "Hãy tóm tắt văn bản thành 3 mục: (1) Kết luận chính, (2) Đầu việc cần làm (Người phụ trách + Hạn), (3) Rủi ro/Cần phê duyệt.".to_string(),
        },
        OfficePreset {
            id: "dich_chuyen_nganh".to_string(),
            label: "Dịch Anh ↔ Việt chuyên ngành Pháp lý / Tài chính / CNTT".to_string(),
            apps: vec!["word".to_string(), "outlook".to_string(), "zalo_work".to_string()],
            description: "Dịch thuật chuẩn xác thuật ngữ Việt Nam và giữ nguyên cấu trúc đoạn.".to_string(),
            system_instruction: "Hãy dịch chuẩn xác giữa tiếng Anh và tiếng Việt theo thuật ngữ Pháp lý/Tài chính/CNTT, GIỮ NGUYÊN số lượng đoạn văn bản.".to_string(),
        },
        OfficePreset {
            id: "kiem_tra_nd13".to_string(),
            label: "Quét & Che Dữ liệu Cá nhân (Nghị định 13/2023/NĐ-CP)".to_string(),
            apps: vec!["word".to_string(), "outlook".to_string(), "zalo_work".to_string()],
            description: "Che tức thì CCCD, SĐT, Email, STK, địa chỉ nhạy cảm trong < 2ms trước khi gửi ra ngoài.".to_string(),
            system_instruction: "Che dữ liệu cá nhân theo Nghị định 13/2023/NĐ-CP.".to_string(),
        },
    ]
}

/// Process a Word / Outlook / Zalo Work document transformation with Decree 13 DLP protection
/// and paragraph-structure preservation.
pub async fn process_office_transform(
    core: &EvoNetCore,
    req: &OfficeTransformRequest,
) -> Result<OfficeTransformResponse, String> {
    let raw_text = req.text.trim();
    if raw_text.is_empty() {
        return Err("Nội dung văn bản đầu vào đang trống.".to_string());
    }

    let (clean_input, _) = clean_vietnamese_document_text(raw_text);
    let input_paras: Vec<String> = if !req.paragraphs.is_empty() {
        req.paragraphs
            .iter()
            .map(|p| clean_vietnamese_document_text(p).0)
            .collect()
    } else {
        clean_input
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    };

    // 1. Enforce Enterprise Offline TTL before processing any corporate document!
    let is_ent = core.current_mode() == AppMode::Enterprise;
    if is_ent {
        core.enforce_enterprise_offline_ttl()
            .map_err(|e| e.to_string())?;
    }

    // 2. Decree 13 Edge DLP scan & mask (mandatory in Enterprise mode or when `mask_pii` is true)
    let should_mask = req.mask_pii || is_ent || req.action == "kiem_tra_nd13";
    let dlp_res = core.dlp.scan_and_mask(&clean_input, false);
    if is_ent && dlp_res.action == "block" {
        return Err(
            "🛡️ Bị chặn bởi chính sách DLP Doanh nghiệp (Nghị định 13/2023/NĐ-CP). Văn bản Office chứa dữ liệu cấm gửi."
                .to_string(),
        );
    }
    // Honestly report `dlp_masked = true` ONLY when text was actually masked (NOT when action is "warn"!)
    let actually_masked = should_mask
        && dlp_res.total_matches > 0
        && dlp_res.action != "warn"
        && dlp_res.sanitized_text != clean_input;
    let (working_text, dlp_masked, dlp_matches) = if actually_masked {
        (dlp_res.sanitized_text.clone(), true, dlp_res.total_matches)
    } else {
        (clean_input.clone(), false, dlp_res.total_matches)
    };

    let working_paras: Vec<String> = if actually_masked {
        input_paras
            .iter()
            .map(|p| {
                let r = core.dlp.scan_and_mask(p, false);
                if r.total_matches > 0 && r.action != "warn" {
                    r.sanitized_text
                } else {
                    p.clone()
                }
            })
            .collect()
    } else {
        input_paras.clone()
    };

    // 3. Instant Legal Risk Audit when working on Word contracts
    let legal_alerts: Vec<LegalRiskAlert> =
        if req.app == "word" || req.action == "hop_dong_sua_dieu_khoan" {
            crate::solutions::review_contract_offline(&clean_input, "tu_dong").alerts
        } else {
            Vec::new()
        };

    // Fast pure-Rust path for Decree 13 PII Masking (0 ms LLM latency, 100% deterministic & format-preserving)
    if req.action == "kiem_tra_nd13" {
        let mode_str = if is_ent { "enterprise" } else { "personal" }.to_string();
        return Ok(OfficeTransformResponse {
            app: req.app.clone(),
            action: req.action.clone(),
            mode: mode_str,
            model: "evonet-edge-dlp-nd13".to_string(),
            result_text: working_text,
            result_paragraphs: working_paras,
            preserved_paragraph_count: true,
            dlp_masked,
            dlp_matches,
            // Pure-local DLP runs on-device without PQC KEM tunnel
            pqc_e2ee: false,
            legal_alerts,
        });
    }

    // 3. Build format-preserving prompt (tagged `[[P0]]`, `[[P1]]` when multiple paragraphs exist)
    let preset_inst = req
        .custom_instruction
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            office_presets()
                .into_iter()
                .find(|p| p.id == req.action)
                .map(|p| p.system_instruction)
                .unwrap_or_else(|| "Hãy biên tập văn bản tiếng Việt rõ ràng, chuyên nghiệp và giữ nguyên cấu trúc đoạn.".to_string())
        });

    let use_para_tags = req.preserve_formatting && working_paras.len() > 1 && working_paras.len() <= 40;
    let prompt_body = if use_para_tags {
        let tagged = working_paras
            .iter()
            .enumerate()
            .map(|(i, p)| format!("[[P{}]] {}", i, p))
            .collect::<Vec<_>>()
            .join("\n");
        format!(
            "{}\n\nQUY TẮC GIỮ ĐỊNH DẠNG BẮT BUỘC: Văn bản gồm {} đoạn được đánh dấu [[P0]]..[[P{}]]. Hãy trả về ĐÚNG các thẻ [[P0]]..[[P{}]] tương ứng cho từng đoạn đã biên tập, không giải thích thừa.\n\n{}",
            preset_inst,
            working_paras.len(),
            working_paras.len() - 1,
            working_paras.len() - 1,
            tagged
        )
    } else {
        format!(
            "{}\n\nChỉ trả về văn bản tiếng Việt đã xử lý (không thêm lời bình luận):\n\n{}",
            preset_inst, working_text
        )
    };

    // 4. Route to Enterprise Studio (PQC E2EE) or Local Offline LLM (Ollama / llama-server / Apple MLX)
    let (raw_output, model_used, mode_str, pqc_e2ee) = if is_ent {
        let (tx, _rx) = mpsc::channel::<ChatStreamEvent>(32);
        let tid = core.state_summary().active_tenant_id;
        match core
            .enterprise
            .stream_enterprise_chat(
                &prompt_body,
                &[],
                tid.as_deref(),
                None,
                false,
                &core.dlp,
                tx,
            )
            .await
        {
            Ok(reply) if !reply.trim().is_empty() => (
                reply,
                "evonet-studio-enterprise".to_string(),
                "enterprise".to_string(),
                // `/api/chat/stream` runs over TLS, not ML-KEM-768 E2EE tunnel — report honestly!
                false,
            ),
            Err(crate::enterprise::EnterpriseError::RemoteWipeTriggered) => {
                let _ = core.perform_remote_wipe();
                return Err("Thiết bị đã bị Quản trị viên thu hồi (Remote Wipe).".to_string());
            }
            _ => (
                working_text.clone(),
                "offline-nd30-normalizer".to_string(),
                "enterprise".to_string(),
                false,
            ),
        }
    } else {
        let engines = core.engine_status().await;
        let (rt, mdl) = if engines.llama_server_running {
            ("llama_cpp", "local-gguf".to_string())
        } else if engines.ollama_running && !engines.ollama_models.is_empty() {
            ("ollama", engines.ollama_models[0].clone())
        } else if engines.mlx_server_running {
            ("apple_mlx", "mlx-local".to_string())
        } else {
            ("", String::new())
        };

        if !rt.is_empty() {
            let (tx, _rx) = mpsc::channel::<ChatStreamEvent>(32);
            let msgs = vec![
                LocalChatMessage {
                    role: "system".to_string(),
                    content: "Bạn là EvoNet Desktop Office Copilot chạy 100% offline, tối ưu văn bản hành chính & pháp lý tiếng Việt.".to_string(),
                },
                LocalChatMessage {
                    role: "user".to_string(),
                    content: prompt_body,
                },
            ];
            let cfg = core.runtime_config_snapshot();
            match crate::engines::stream_local_chat(&cfg, rt, &mdl, &msgs, 0.35, tx).await {
                Ok(reply) if !reply.trim().is_empty() => (reply, mdl, "personal".to_string(), false),
                _ => (
                    working_text.clone(),
                    "offline-nd30-normalizer".to_string(),
                    "personal".to_string(),
                    false,
                ),
            }
        } else {
            // Clean offline fallback: Unicode NFC + Decree 30 whitespace/punctuation normalization
            (
                working_text.clone(),
                "offline-nd30-normalizer".to_string(),
                "personal".to_string(),
                false,
            )
        }
    };

    // 5. Reconstruct format-preserving paragraphs if `[[Pi]]` tags were returned
    let (final_text, final_paras, preserved_count) = if use_para_tags {
        if let Some(parsed) = parse_tagged_paragraphs(&raw_output, working_paras.len()) {
            let joined = parsed.join("\n");
            (joined, parsed, true)
        } else {
            let fallback: Vec<String> = raw_output
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            let same = fallback.len() == working_paras.len();
            (raw_output.trim().to_string(), fallback, same)
        }
    } else {
        let lines: Vec<String> = raw_output
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();
        let same = lines.len() == working_paras.len();
        (raw_output.trim().to_string(), lines, same)
    };

    Ok(OfficeTransformResponse {
        app: req.app.clone(),
        action: req.action.clone(),
        mode: mode_str,
        model: model_used,
        result_text: final_text,
        result_paragraphs: final_paras,
        preserved_paragraph_count: preserved_count,
        dlp_masked,
        dlp_matches,
        pqc_e2ee,
        legal_alerts,
    })
}

fn parse_tagged_paragraphs(output: &str, expected: usize) -> Option<Vec<String>> {
    let mut map: HashMap<usize, String> = HashMap::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("[[P") {
            if let Some((idx_str, content)) = rest.split_once("]]") {
                if let Ok(idx) = idx_str.trim().parse::<usize>() {
                    if idx < expected {
                        map.insert(idx, content.trim().to_string());
                    }
                }
            }
        }
    }
    if map.len() != expected {
        return None;
    }
    let mut out = Vec::with_capacity(expected);
    for i in 0..expected {
        out.push(map.remove(&i)?);
    }
    Some(out)
}

/// Resolve local HTTPS certificate & private key paths for the Office Bridge.
///
/// Search order:
/// 1. `EVONET_OFFICE_TLS_CERT` + `EVONET_OFFICE_TLS_KEY` (when both point to existing files)
/// 2. `<data_root>/certs/office-bridge.crt` + `<data_root>/certs/office-bridge.key`
/// 3. `None` (plaintext HTTP loopback fallback)
pub fn resolve_office_tls_paths(data_root: &Path) -> Option<(PathBuf, PathBuf)> {
    if let (Ok(cert_env), Ok(key_env)) = (
        std::env::var("EVONET_OFFICE_TLS_CERT"),
        std::env::var("EVONET_OFFICE_TLS_KEY"),
    ) {
        let cert_p = PathBuf::from(cert_env.trim());
        let key_p = PathBuf::from(key_env.trim());
        if cert_p.is_file() && key_p.is_file() {
            return Some((cert_p, key_p));
        }
    }
    let cert_default = data_root.join("certs").join("office-bridge.crt");
    let key_default = data_root.join("certs").join("office-bridge.key");
    if cert_default.is_file() && key_default.is_file() {
        return Some((cert_default, key_default));
    }
    None
}

#[derive(Debug)]
struct OfficeTlsCryptoBackend;

impl rustls::crypto::SecureRandom for OfficeTlsCryptoBackend {
    fn fill(&self, buf: &mut [u8]) -> Result<(), rustls::crypto::GetRandomFailed> {
        rand::RngCore::try_fill_bytes(&mut rand::rngs::OsRng, buf)
            .map_err(|_| rustls::crypto::GetRandomFailed)
    }
}

impl rustls::crypto::KeyProvider for OfficeTlsCryptoBackend {
    fn load_private_key(
        &self,
        key_der: PrivateKeyDer<'static>,
    ) -> Result<Arc<dyn rustls::sign::SigningKey>, rustls::Error> {
        rustls::crypto::ring::sign::any_supported_type(&key_der)
    }
}

fn office_tls_crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::CryptoProvider {
        cipher_suites: rustls::crypto::ring::DEFAULT_CIPHER_SUITES.to_vec(),
        kx_groups: rustls::crypto::ring::DEFAULT_KX_GROUPS.to_vec(),
        signature_verification_algorithms: rustls::crypto::WebPkiSupportedAlgorithms {
            all: &[],
            mapping: &[],
        },
        secure_random: &OfficeTlsCryptoBackend,
        key_provider: &OfficeTlsCryptoBackend,
    })
}

/// Build a fail-closed `tokio_rustls::TlsAcceptor` from PEM certificate chain and private key files.
pub fn load_office_tls_acceptor(
    cert_path: &Path,
    key_path: &Path,
) -> Result<tokio_rustls::TlsAcceptor, String> {
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(cert_path)
        .map_err(|e| format!("Không mở được chứng chỉ TLS '{}': {}", cert_path.display(), e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Chứng chỉ TLS '{}' không hợp lệ: {}", cert_path.display(), e))?;
    if certs.is_empty() {
        return Err(format!(
            "Không tìm thấy chứng chỉ X.509 hợp lệ trong '{}'.",
            cert_path.display()
        ));
    }
    let key = PrivateKeyDer::from_pem_file(key_path).map_err(|e| {
        format!(
            "Không đọc được khóa riêng TLS '{}': {}",
            key_path.display(),
            e
        )
    })?;
    let mut server_cfg = rustls::ServerConfig::builder_with_provider(office_tls_crypto_provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("Lỗi cấu hình phiên bản TLS: {}", e))?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| format!("Cặp chứng chỉ/khóa TLS không khớp hoặc không hợp lệ: {}", e))?;
    server_cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(tokio_rustls::TlsAcceptor::from(Arc::new(server_cfg)))
}

/// Spawn the secure loopback-only HTTP/1.1 or HTTPS (TLS) Office Bridge (`127.0.0.1:<port>`) in the background.
///
/// Fail-closed TLS behavior: when `tls_paths` is `Some(...)`, invalid/unreadable certificates fail
/// immediately and NEVER silently downgrade to plaintext HTTP.
pub async fn spawn_office_bridge_server_with_tls(
    core: Arc<EvoNetCore>,
    port: u16,
    tls_paths: Option<(PathBuf, PathBuf)>,
) -> Result<std::net::SocketAddr, String> {
    let tls_setup = match tls_paths {
        Some((cert_path, key_path)) => {
            let acceptor = load_office_tls_acceptor(&cert_path, &key_path)?;
            Some((acceptor, cert_path))
        }
        None => None,
    };

    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|e| format!("Không mở được cổng Office Bridge 127.0.0.1:{}: {}", port, e))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    if let Some((_, ref cert_path)) = tls_setup {
        core.set_office_bridge_runtime(
            true,
            addr.port(),
            true,
            Some(cert_path.display().to_string()),
        );
    } else {
        core.set_office_bridge_runtime(true, addr.port(), false, None);
    }

    let core_bg = Arc::clone(&core);
    let sem = Arc::new(Semaphore::new(32));
    let tls_acceptor = tls_setup.map(|(acc, _)| acc);
    tokio::spawn(async move {
        while let Ok((stream, _peer)) = listener.accept().await {
            let Ok(permit) = sem.clone().try_acquire_owned() else {
                drop(stream);
                continue;
            };
            let c = Arc::clone(&core_bg);
            let acc = tls_acceptor.clone();
            tokio::spawn(async move {
                let _permit = permit;
                if let Some(acceptor) = acc {
                    if let Ok(Ok(tls_stream)) =
                        tokio::time::timeout(Duration::from_secs(10), acceptor.accept(stream)).await
                    {
                        let _ = tokio::time::timeout(
                            Duration::from_secs(60),
                            handle_office_http_conn(tls_stream, c),
                        )
                        .await;
                    }
                } else {
                    let _ = tokio::time::timeout(
                        Duration::from_secs(60),
                        handle_office_http_conn(stream, c),
                    )
                    .await;
                }
            });
        }
    });
    Ok(addr)
}

/// Spawn the secure loopback-only Office Bridge (`127.0.0.1:<port>`), auto-enabling HTTPS TLS
/// when certificates are provisioned in `<data_root>/certs/office-bridge.{crt,key}` or env vars.
pub async fn spawn_office_bridge_server(
    core: Arc<EvoNetCore>,
    port: u16,
) -> Result<std::net::SocketAddr, String> {
    let tls_paths = resolve_office_tls_paths(core.data_root());
    spawn_office_bridge_server_with_tls(core, port, tls_paths).await
}

async fn handle_office_http_conn<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    core: Arc<EvoNetCore>,
) -> Result<(), String> {
    let mut buf = Vec::with_capacity(8192);
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        let n = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut tmp))
            .await
            .map_err(|_| "Timeout reading HTTP header".to_string())?
            .map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 64 * 1024 {
            write_http_json(&mut stream, 431, "", &serde_json::json!({"error": "Header too large"})).await?;
            return Ok(());
        }
    }

    let header_str = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = header_str.lines();
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_ascii_uppercase();
    let raw_path = parts.next().unwrap_or("/");
    let path = raw_path.split('?').next().unwrap_or("/");

    let mut headers: HashMap<String, String> = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    // DNS rebinding defense: Host header MUST be localhost / 127.0.0.1 / [::1]
    let host_hdr = headers.get("host").map(|s| s.as_str()).unwrap_or("");
    if !is_allowed_loopback_host(host_hdr) {
        write_http_json(
            &mut stream,
            403,
            "",
            &serde_json::json!({ "error": "Host header không hợp lệ (chặn DNS rebinding)." }),
        )
        .await?;
        return Ok(());
    }

    let origin = headers.get("origin").cloned().unwrap_or_default();
    if !is_allowed_office_origin(&origin) {
        write_http_json(
            &mut stream,
            403,
            "",
            &serde_json::json!({ "error": "Origin không nằm trong danh sách cho phép của EvoNet Office Bridge." }),
        )
        .await?;
        return Ok(());
    }
    let cors_origin = if origin.is_empty() { "" } else { origin.as_str() };

    if method == "OPTIONS" {
        let resp = format!(
            "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: {}\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, X-EvoNet-Office-Token\r\nAccess-Control-Allow-Private-Network: true\r\nVary: Origin\r\nAccess-Control-Max-Age: 600\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            cors_origin
        );
        stream.write_all(resp.as_bytes()).await.map_err(|e| e.to_string())?;
        return Ok(());
    }

    // Read remaining request body strictly bounded to 2 MB (return 413 Payload Too Large if exceeded!)
    let content_len: usize = match headers.get("content-length") {
        Some(v) => match v.trim().parse::<usize>() {
            Ok(n) => n,
            Err(_) => {
                return write_http_json(
                    &mut stream,
                    400,
                    cors_origin,
                    &serde_json::json!({ "error": "Invalid Content-Length header" }),
                )
                .await;
            }
        },
        None => 0,
    };
    if content_len > MAX_OFFICE_BODY_BYTES || buf.len().saturating_sub(header_end) > MAX_OFFICE_BODY_BYTES {
        return write_http_json(
            &mut stream,
            413,
            cors_origin,
            &serde_json::json!({ "error": "Payload Too Large: nội dung vượt quá giới hạn tối đa 2 MB." }),
        )
        .await;
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_len {
        let n = tokio::time::timeout(Duration::from_secs(15), stream.read(&mut tmp))
            .await
            .map_err(|_| "Timeout reading HTTP body".to_string())?
            .map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
        if body.len() > MAX_OFFICE_BODY_BYTES {
            return write_http_json(
                &mut stream,
                413,
                cors_origin,
                &serde_json::json!({ "error": "Payload Too Large: nội dung vượt quá giới hạn tối đa 2 MB." }),
            )
            .await;
        }
    }
    body.truncate(content_len);

    // Public static Office Add-in assets + health check
    if method == "GET" && path == "/v1/office/health" {
        let st = core.state_summary();
        let bridge_st = core.office_bridge_status();
        return write_http_json(
            &mut stream,
            200,
            cors_origin,
            &serde_json::json!({
                "service": "evonet-desktop-office-bridge",
                "version": env!("CARGO_PKG_VERSION"),
                "mode": st.mode,
                "dlp_enabled": st.dlp_enabled,
                "pqc_active": st.pqc.enterprise_pqc_e2ee_active,
                "tls_enabled": bridge_st.tls_enabled,
                "requires_token": true,
            }),
        )
        .await;
    }
    if method == "GET" && path == "/addin/taskpane.html" {
        return write_http_raw(&mut stream, 200, "text/html; charset=utf-8", cors_origin, ADDIN_TASKPANE_HTML.as_bytes()).await;
    }
    if method == "GET" && path == "/addin/taskpane.js" {
        return write_http_raw(&mut stream, 200, "application/javascript; charset=utf-8", cors_origin, ADDIN_TASKPANE_JS.as_bytes()).await;
    }
    if method == "GET" && path == "/addin/manifest.xml" {
        return write_http_raw(&mut stream, 200, "application/xml; charset=utf-8", cors_origin, ADDIN_MANIFEST_XML.as_bytes()).await;
    }
    if method == "GET" && path == "/addin/icon-32.png" {
        return write_http_raw(&mut stream, 200, "image/png", cors_origin, ADDIN_ICON_32_PNG).await;
    }
    if method == "GET" && path == "/addin/icon-64.png" {
        return write_http_raw(&mut stream, 200, "image/png", cors_origin, ADDIN_ICON_64_PNG).await;
    }

    // All /v1/office/* routes require strict constant-time X-EvoNet-Office-Token
    let supplied_tok = headers
        .get("x-evonet-office-token")
        .map(|s| s.trim())
        .unwrap_or("");
    let expected_tok = core.office_bridge_token();
    if !ct_eq(supplied_tok, &expected_tok) {
        return write_http_json(
            &mut stream,
            401,
            cors_origin,
            &serde_json::json!({ "error": "Thiếu hoặc sai X-EvoNet-Office-Token. Hãy sao chép mã từ EvoNet Desktop → Cài đặt." }),
        )
        .await;
    }

    // Enforce Enterprise offline TTL across authenticated Office Bridge endpoints
    if core.current_mode() == AppMode::Enterprise {
        if let Err(e) = core.enforce_enterprise_offline_ttl() {
            return write_http_json(
                &mut stream,
                403,
                cors_origin,
                &serde_json::json!({ "error": e.to_string(), "remote_wipe": true }),
            )
            .await;
        }
    }

    match (method.as_str(), path) {
        ("GET", "/v1/office/presets") => {
            write_http_json(&mut stream, 200, cors_origin, &serde_json::json!({ "presets": office_presets() })).await
        }
        ("POST", "/v1/office/dlp-check") => {
            let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            let text = parsed.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let res = core.dlp.scan_and_mask(text, false);
            write_http_json(&mut stream, 200, cors_origin, &serde_json::to_value(res).unwrap()).await
        }
        ("POST", "/v1/office/legal-check") => {
            let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            let text = parsed.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let ctype = parsed
                .get("contract_type")
                .and_then(|v| v.as_str())
                .unwrap_or("tu_dong");
            match core.review_vn_contract(Some(text), None, ctype).await {
                Ok(res) => write_http_json(&mut stream, 200, cors_origin, &serde_json::to_value(res).unwrap()).await,
                Err(e) => write_http_json(&mut stream, 400, cors_origin, &serde_json::json!({ "error": e.to_string() })).await,
            }
        }
        ("POST", "/v1/office/transform") => {
            let req: OfficeTransformRequest = match serde_json::from_slice(&body) {
                Ok(r) => r,
                Err(e) => {
                    return write_http_json(
                        &mut stream,
                        400,
                        cors_origin,
                        &serde_json::json!({ "error": format!("JSON không hợp lệ: {}", e) }),
                    )
                    .await;
                }
            };
            match process_office_transform(&core, &req).await {
                Ok(res) => write_http_json(&mut stream, 200, cors_origin, &serde_json::to_value(res).unwrap()).await,
                Err(e) => write_http_json(&mut stream, 400, cors_origin, &serde_json::json!({ "error": e })).await,
            }
        }
        _ => write_http_json(&mut stream, 404, cors_origin, &serde_json::json!({ "error": "Not found" })).await,
    }
}

async fn write_http_json<S: AsyncWrite + Unpin>(
    stream: &mut S,
    status: u16,
    cors_origin: &str,
    val: &serde_json::Value,
) -> Result<(), String> {
    let payload = serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec());
    write_http_raw(stream, status, "application/json; charset=utf-8", cors_origin, &payload).await
}

async fn write_http_raw<S: AsyncWrite + Unpin>(
    stream: &mut S,
    status: u16,
    content_type: &str,
    cors_origin: &str,
    payload: &[u8],
) -> Result<(), String> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    };
    let cors_hdr = if cors_origin.is_empty() {
        String::new()
    } else {
        format!(
            "Access-Control-Allow-Origin: {}\r\nAccess-Control-Allow-Headers: Content-Type, X-EvoNet-Office-Token\r\n",
            cors_origin
        )
    };
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\n{}Connection: close\r\n\r\n",
        status,
        reason,
        content_type,
        payload.len(),
        cors_hdr
    );
    stream.write_all(head.as_bytes()).await.map_err(|e| e.to_string())?;
    stream.write_all(payload).await.map_err(|e| e.to_string())?;
    let _ = stream.shutdown().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;
    use tokio::net::TcpStream;

    #[tokio::test]
    async fn test_office_bridge_security_dlp_legal_and_format_preservation() {
        let tmp = TempDir::new().unwrap();
        let core = Arc::new(EvoNetCore::new(Some(tmp.path().to_path_buf())).unwrap());
        let addr = spawn_office_bridge_server(Arc::clone(&core), 0).await.unwrap();
        let base = format!("http://{}", addr);
        let client = reqwest::Client::new();
        let tok = core.office_bridge_token();

        // 1. Public health works
        let h: serde_json::Value = client
            .get(format!("{}/v1/office/health", base))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(h["service"], "evonet-desktop-office-bridge");
        assert_eq!(h["requires_token"], true);

        // 2. Evil external website Origin MUST be blocked with 403
        let evil = client
            .get(format!("{}/v1/office/presets", base))
            .header("Origin", "https://evil-phishing.example")
            .header("X-EvoNet-Office-Token", &tok)
            .send()
            .await
            .unwrap();
        assert_eq!(evil.status().as_u16(), 403);

        // 3. Missing/wrong token MUST be blocked with 401
        let unauth = client
            .post(format!("{}/v1/office/dlp-check", base))
            .header("Origin", "https://chat.zalo.me")
            .json(&serde_json::json!({ "text": "test" }))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status().as_u16(), 401);

        // 4. Zalo Work Origin + valid token -> Decree 13 DLP check & format-preserving transform succeed
        let dlp_res: serde_json::Value = client
            .post(format!("{}/v1/office/transform", base))
            .header("Origin", "https://chat.zalo.me")
            .header("X-EvoNet-Office-Token", &tok)
            .json(&serde_json::json!({
                "app": "zalo_work",
                "action": "kiem_tra_nd13",
                "text": "Gửi anh Hùng\nCCCD: 001092012345, SĐT: 0912345678",
                "paragraphs": ["Gửi anh Hùng", "CCCD: 001092012345, SĐT: 0912345678"],
                "preserve_formatting": true,
                "mask_pii": true
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(dlp_res["dlp_masked"], true);
        assert_eq!(dlp_res["preserved_paragraph_count"], true);
        assert!(!dlp_res["result_text"].as_str().unwrap().contains("001092012345"));
        assert!(!dlp_res["result_text"].as_str().unwrap().contains("0912345678"));
        assert_eq!(dlp_res["result_paragraphs"].as_array().unwrap().len(), 2);

        // 5. Word Legal Check catches 15% penalty violation (>8% Luật Thương mại 2005)
        let legal_res: serde_json::Value = client
            .post(format!("{}/v1/office/legal-check", base))
            .header("X-EvoNet-Office-Token", &tok)
            .json(&serde_json::json!({
                "text": "Điều 5: Bên vi phạm chịu mức phạt vi phạm 15% tổng giá trị hợp đồng."
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(legal_res["alerts_count"].as_u64().unwrap() >= 1);

        // 6. Add-in HTML & Manifest served directly from localhost
        let html = client
            .get(format!("{}/addin/taskpane.html", base))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(html.contains("EvoNet Copilot"));

        // 7. OPTIONS preflight returns Access-Control-Allow-Private-Network: true & allows valid 32-char [a-p] chrome-extension ID
        let valid_ext_origin = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";
        assert!(is_allowed_office_origin(valid_ext_origin));
        assert!(!is_allowed_office_origin("chrome-extension://malicious-ext-id"));
        let pna_resp = client
            .request(reqwest::Method::OPTIONS, format!("{}/v1/office/transform", base))
            .header("Origin", valid_ext_origin)
            .send()
            .await
            .unwrap();
        assert_eq!(pna_resp.status().as_u16(), 204);
        assert_eq!(
            pna_resp
                .headers()
                .get("access-control-allow-private-network")
                .and_then(|v| v.to_str().ok()),
            Some("true")
        );

        // 8. Body > 2 MB MUST return 413 Payload Too Large (never silent truncation!)
        let mut raw_sock = TcpStream::connect(addr).await.unwrap();
        let oversized_hdr = format!(
            "POST /v1/office/dlp-check HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-EvoNet-Office-Token: {}\r\nContent-Length: {}\r\n\r\n",
            addr.port(),
            tok,
            3 * 1024 * 1024
        );
        raw_sock.write_all(oversized_hdr.as_bytes()).await.unwrap();
        let mut resp_buf = [0u8; 512];
        let n = raw_sock.read(&mut resp_buf).await.unwrap();
        let resp_str = String::from_utf8_lossy(&resp_buf[..n]);
        assert!(resp_str.contains("413 Payload Too Large"), "Expected 413, got: {}", resp_str);

        // 9. Missing Host header MUST be rejected with 403 Forbidden
        let mut raw_no_host = TcpStream::connect(addr).await.unwrap();
        raw_no_host
            .write_all(b"GET /v1/office/health HTTP/1.1\r\n\r\n")
            .await
            .unwrap();
        let mut nh_buf = [0u8; 512];
        let nn = raw_no_host.read(&mut nh_buf).await.unwrap();
        let nh_str = String::from_utf8_lossy(&nh_buf[..nn]);
        assert!(nh_str.contains("403 Forbidden"), "Missing Host must return 403, got: {}", nh_str);

        // 10. DLP `warn` policy MUST honestly report `dlp_masked == false` (never claim masked when unmasked!)
        let warn_pol = crate::types::DlpPolicy {
            default_action: "warn".to_string(),
            ..Default::default()
        };
        core.dlp.update_policy(warn_pol);
        let warn_res: serde_json::Value = client
            .post(format!("{}/v1/office/transform", base))
            .header("X-EvoNet-Office-Token", &tok)
            .json(&serde_json::json!({
                "app": "zalo_work",
                "action": "kiem_tra_nd13",
                "text": "CCCD 001092012345",
                "mask_pii": true
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(warn_res["dlp_masked"], false, "warn policy must NOT falsely report dlp_masked=true");
        assert_eq!(warn_res["pqc_e2ee"], false, "must honestly report pqc_e2ee=false");
        assert!(warn_res["dlp_matches"].as_u64().unwrap() >= 1);
    }

    #[tokio::test]
    async fn test_office_bridge_real_https_tls_health_and_dlp_transform() {
        let tmp = TempDir::new().unwrap();
        let certs_dir = tmp.path().join("certs");
        std::fs::create_dir_all(&certs_dir).unwrap();
        let cert_path = certs_dir.join("office-bridge.crt");
        let key_path = certs_dir.join("office-bridge.key");
        let ca_cert_path = certs_dir.join("office-bridge-ca.crt");
        let ca_key_path = certs_dir.join("office-bridge-ca.key");
        let csr_path = certs_dir.join("office-bridge.csr");
        let ext_path = certs_dir.join("office-bridge.ext");

        // Generate an ephemeral local Root CA (CA:TRUE) + leaf server cert (CA:FALSE, SAN IP:127.0.0.1,DNS:localhost)
        // per RFC 5280 / rustls-webpki requirements.
        let ca_status = std::process::Command::new("openssl")
            .args([
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-days",
                "2",
                "-subj",
                "/CN=EvoNet Desktop Test Root CA/O=EvoNet AI",
                "-addext",
                "basicConstraints=critical,CA:TRUE,pathlen:0",
                "-addext",
                "keyUsage=critical,keyCertSign,cRLSign",
                "-keyout",
            ])
            .arg(&ca_key_path)
            .arg("-out")
            .arg(&ca_cert_path)
            .status()
            .expect("openssl CLI must be installed to run TLS test");
        assert!(ca_status.success(), "openssl test Root CA generation failed");

        let csr_status = std::process::Command::new("openssl")
            .args([
                "req",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-subj",
                "/CN=127.0.0.1/O=EvoNet Desktop Local Office Bridge",
                "-keyout",
            ])
            .arg(&key_path)
            .arg("-out")
            .arg(&csr_path)
            .status()
            .expect("openssl CSR generation must execute");
        assert!(csr_status.success(), "openssl leaf CSR generation failed");

        std::fs::write(
            &ext_path,
            "basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1,DNS:localhost\n",
        )
        .unwrap();

        let sign_status = std::process::Command::new("openssl")
            .args(["x509", "-req", "-days", "2", "-CAcreateserial", "-in"])
            .arg(&csr_path)
            .arg("-CA")
            .arg(&ca_cert_path)
            .arg("-CAkey")
            .arg(&ca_key_path)
            .arg("-extfile")
            .arg(&ext_path)
            .arg("-out")
            .arg(&cert_path)
            .status()
            .expect("openssl leaf cert signing must execute");
        assert!(sign_status.success(), "openssl leaf cert signing failed");

        // 1. Auto-discovery finds <data_root>/certs/office-bridge.{crt,key}
        let resolved = resolve_office_tls_paths(tmp.path());
        assert_eq!(resolved, Some((cert_path.clone(), key_path.clone())));

        let core = Arc::new(EvoNetCore::new(Some(tmp.path().to_path_buf())).unwrap());
        let addr = spawn_office_bridge_server_with_tls(
            Arc::clone(&core),
            0,
            Some((cert_path.clone(), key_path.clone())),
        )
        .await
        .expect("HTTPS TLS Office Bridge must bind cleanly");

        // 2. OfficeBridgeStatus reports https:// URLs and tls_enabled=true
        let st = core.office_bridge_status();
        assert!(st.running);
        assert!(st.tls_enabled);
        assert_eq!(st.bind_url, format!("https://127.0.0.1:{}", addr.port()));
        assert!(st.taskpane_url.starts_with("https://127.0.0.1:"));
        assert!(st.manifest_url.starts_with("https://127.0.0.1:"));
        assert_eq!(st.tls_cert_path.as_deref(), Some(cert_path.to_string_lossy().as_ref()));

        // 3. Real TLS client trusting the generated local Root CA cert
        let ca_pem = std::fs::read(&ca_cert_path).unwrap();
        let root_cert = reqwest::Certificate::from_pem(&ca_pem).unwrap();
        let tls_client = reqwest::Client::builder()
            .add_root_certificate(root_cert)
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap();
        let https_base = format!("https://127.0.0.1:{}", addr.port());

        // 4. GET /v1/office/health over real TLS -> 200 OK + tls_enabled=true
        let health_resp = tls_client
            .get(format!("{}/v1/office/health", https_base))
            .send()
            .await
            .expect("HTTPS GET /v1/office/health must succeed");
        assert_eq!(health_resp.status().as_u16(), 200);
        let health_json: serde_json::Value = health_resp.json().await.unwrap();
        assert_eq!(health_json["service"], "evonet-desktop-office-bridge");
        assert_eq!(health_json["tls_enabled"], true);

        // 5. POST /v1/office/transform (kiem_tra_nd13 + PII + X-EvoNet-Office-Token) over real TLS
        let tok = core.office_bridge_token();
        let tr_resp = tls_client
            .post(format!("{}/v1/office/transform", https_base))
            .header("Origin", "https://word-edit.officeapps.live.com")
            .header("X-EvoNet-Office-Token", &tok)
            .json(&serde_json::json!({
                "app": "word",
                "action": "kiem_tra_nd13",
                "text": "Hợp đồng khách hàng Nguyễn Văn An\nCCCD: 001092012345, SĐT: 0912345678",
                "paragraphs": [
                    "Hợp đồng khách hàng Nguyễn Văn An",
                    "CCCD: 001092012345, SĐT: 0912345678"
                ],
                "preserve_formatting": true,
                "mask_pii": true
            }))
            .send()
            .await
            .expect("HTTPS POST /v1/office/transform must succeed");
        assert_eq!(tr_resp.status().as_u16(), 200);
        let tr_json: serde_json::Value = tr_resp.json().await.unwrap();
        assert_eq!(tr_json["dlp_masked"], true);
        assert!(tr_json["dlp_matches"].as_u64().unwrap() >= 2);
        let out_text = tr_json["result_text"].as_str().unwrap();
        assert!(!out_text.contains("001092012345"));
        assert!(!out_text.contains("0912345678"));

        // 6. Fail-closed TLS: plaintext HTTP request to the TLS port MUST fail (never downgrade!)
        let plain_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        let plain_attempt = plain_client
            .get(format!("http://127.0.0.1:{}/v1/office/health", addr.port()))
            .send()
            .await;
        assert!(
            plain_attempt.is_err(),
            "TLS Office Bridge must reject plaintext HTTP (fail-closed)"
        );

        // 7. Fail-closed TLS config: corrupt cert/key MUST fail immediately instead of downgrading to HTTP
        let bad_cert = certs_dir.join("bad.crt");
        let bad_key = certs_dir.join("bad.key");
        std::fs::write(&bad_cert, b"not-a-pem-cert").unwrap();
        std::fs::write(&bad_key, b"not-a-pem-key").unwrap();
        let bad_spawn = spawn_office_bridge_server_with_tls(
            Arc::clone(&core),
            0,
            Some((bad_cert, bad_key)),
        )
        .await;
        assert!(
            bad_spawn.is_err(),
            "Invalid TLS cert/key must fail closed and never silently downgrade to HTTP"
        );
    }
}
