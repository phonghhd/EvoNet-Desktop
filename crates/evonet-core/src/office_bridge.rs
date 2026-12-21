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
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Semaphore};

pub const DEFAULT_OFFICE_BRIDGE_PORT: u16 = 17425;

const ADDIN_MANIFEST_XML: &str = include_str!("../../../integrations/office-addin/manifest.xml");
const ADDIN_TASKPANE_HTML: &str = include_str!("../../../integrations/office-addin/taskpane.html");
const ADDIN_TASKPANE_JS: &str = include_str!("../../../integrations/office-addin/taskpane.js");

const ALLOWED_OFFICE_ORIGINS: &[&str] = &[
    "http://127.0.0.1:17425",
    "http://localhost:17425",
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

pub fn is_allowed_office_origin(origin: &str) -> bool {
    let norm = origin.trim().to_ascii_lowercase();
    if norm.is_empty() {
        // Native non-browser HTTP clients (Rust/Word Desktop/curl) omit Origin; Host + constant-time Token still enforced.
        return true;
    }
    // Reject opaque sandboxed iframe "null" origins and untrusted wildcard browser extensions!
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
    ALLOWED_OFFICE_ORIGINS
        .iter()
        .any(|o| o.eq_ignore_ascii_case(&norm))
}

fn is_allowed_loopback_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    if h.is_empty() {
        return true;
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

    // 1. Decree 13 Edge DLP scan & mask (mandatory in Enterprise mode or when `mask_pii` is true)
    let is_ent = core.current_mode() == AppMode::Enterprise;
    let should_mask = req.mask_pii || is_ent || req.action == "kiem_tra_nd13";
    let dlp_res = core.dlp.scan_and_mask(&clean_input, false);
    if is_ent && dlp_res.action == "block" {
        return Err(
            "🛡️ Bị chặn bởi chính sách DLP Doanh nghiệp (Nghị định 13/2023/NĐ-CP). Văn bản Office chứa dữ liệu cấm gửi."
                .to_string(),
        );
    }
    let (working_text, dlp_masked, dlp_matches) = if should_mask && dlp_res.total_matches > 0 {
        (dlp_res.sanitized_text.clone(), true, dlp_res.total_matches)
    } else {
        (clean_input.clone(), false, dlp_res.total_matches)
    };

    let working_paras: Vec<String> = if should_mask && dlp_res.total_matches > 0 {
        input_paras
            .iter()
            .map(|p| {
                let r = core.dlp.scan_and_mask(p, false);
                if r.total_matches > 0 {
                    r.sanitized_text
                } else {
                    p.clone()
                }
            })
            .collect()
    } else {
        input_paras.clone()
    };

    // 2. Instant Legal Risk Audit when working on Word contracts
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
            pqc_e2ee: is_ent && core.state_summary().pqc.enterprise_pqc_e2ee_active,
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
                core.state_summary().pqc.enterprise_pqc_e2ee_active,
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

/// Spawn the secure loopback-only HTTP/1.1 Office Bridge (`127.0.0.1:<port>`) in the background.
/// Returns the bound local `SocketAddr` on success (fails gracefully if port is already bound).
pub async fn spawn_office_bridge_server(
    core: Arc<EvoNetCore>,
    port: u16,
) -> Result<std::net::SocketAddr, String> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|e| format!("Không mở được cổng Office Bridge 127.0.0.1:{}: {}", port, e))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    core.set_office_bridge_running(true, addr.port());

    let core_bg = Arc::clone(&core);
    let sem = Arc::new(Semaphore::new(32));
    tokio::spawn(async move {
        while let Ok((stream, _peer)) = listener.accept().await {
            let Ok(permit) = sem.clone().try_acquire_owned() else {
                drop(stream);
                continue;
            };
            let c = Arc::clone(&core_bg);
            tokio::spawn(async move {
                let _permit = permit;
                let _ = tokio::time::timeout(Duration::from_secs(60), handle_office_http_conn(stream, c)).await;
            });
        }
    });
    Ok(addr)
}

async fn handle_office_http_conn(mut stream: TcpStream, core: Arc<EvoNetCore>) -> Result<(), String> {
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
            "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: {}\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, X-EvoNet-Office-Token\r\nAccess-Control-Max-Age: 600\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            cors_origin
        );
        stream.write_all(resp.as_bytes()).await.map_err(|e| e.to_string())?;
        return Ok(());
    }

    // Read remaining request body up to 2 MB
    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
        .min(2 * 1024 * 1024);
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_len {
        let n = stream.read(&mut tmp).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_len);

    // Public static Office Add-in assets + health check
    if method == "GET" && path == "/v1/office/health" {
        let st = core.state_summary();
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

async fn write_http_json(
    stream: &mut TcpStream,
    status: u16,
    cors_origin: &str,
    val: &serde_json::Value,
) -> Result<(), String> {
    let payload = serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec());
    write_http_raw(stream, status, "application/json; charset=utf-8", cors_origin, &payload).await
}

async fn write_http_raw(
    stream: &mut TcpStream,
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
    }
}
