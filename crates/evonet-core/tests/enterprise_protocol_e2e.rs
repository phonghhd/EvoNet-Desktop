//! End-to-End Integration Test for `evonet-core` <-> EvoNet-Studio Enterprise protocol:
//! 1. `GET /api/desktop/connect-info` handshake
//! 2. `POST /api/sso/login` -> `GET /api/desktop/bootstrap` (syncs tenants, custom Decree 13 DLP rules, prompts, MCP tools)
//! 3. `POST /api/chat/stream` SSE streaming + client-side Rust Edge DLP masking
//! 4. `POST /api/enterprise/feedback` DPO correction with mandatory Decree 13 PII redaction
//! 5. Offline DPO outbox queueing & automatic flush
//! 6. Remote Wipe (`403` + `X-EvoNet-Remote-Wipe: true`) wiping Enterprise SQLite while keeping Personal profile intact!

use evonet_core::{
    types::{AppMode, ChatStreamEvent, DpoFeedbackPayload},
    EvoNetCore,
};
use sha2::{Digest, Sha256};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

const MOCK_GGUF_BYTES: &[u8] = b"GGUF_MOCK_EVONET_VN_PRODUCTION_MODEL_WEIGHTS";
const MOCK_ONNX_TOK: &[u8] = br#"{"version":"1.0","model":"bge-m3"}"#;
const MOCK_ONNX_BIN: &[u8] = b"ONNX_INT8_BGE_M3_WEIGHTS_BYTES";

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

async fn spawn_mock_studio_server() -> (
    String,
    Arc<AtomicBool>,
    Arc<Mutex<Vec<String>>>,
    Arc<Mutex<Vec<String>>>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://127.0.0.1:{}", addr.port());
    let locked_flag = Arc::new(AtomicBool::new(false));
    let recorded_feedback = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_device_ids = Arc::new(Mutex::new(Vec::<String>::new()));

    let lf = Arc::clone(&locked_flag);
    let rf = Arc::clone(&recorded_feedback);
    let sd = Arc::clone(&seen_device_ids);

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let lf_c = Arc::clone(&lf);
            let rf_c = Arc::clone(&rf);
            let sd_c = Arc::clone(&sd);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16384];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("GET");
                let full_path = parts.next().unwrap_or("/");
                let path = full_path.split('?').next().unwrap_or(full_path);
                let body = req.split("\r\n\r\n").nth(1).unwrap_or("");

                for hdr_line in req.lines().skip(1) {
                    if hdr_line.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = hdr_line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("x-evonet-device-id") {
                            sd_c.lock().unwrap().push(v.trim().to_string());
                        }
                    }
                }

                let (status, extra_hdrs, content_type, resp_bytes): (&str, String, &str, Vec<u8>) =
                    if method == "GET" && path == "/api/desktop/connect-info" {
                        (
                            "200 OK",
                            String::new(),
                            "application/json",
                            serde_json::json!({
                                "studio": "EvoNet-Studio Enterprise v2",
                                "edition": "Enterprise",
                                "license_valid": true,
                                "organization": "Cong Ty Co Phan EvoNet VN",
                                "vietnamese_ai_version": "31.3.0",
                                "oidc_enabled": true,
                                "oidc_provider_preset": "google",
                                "oidc_provider_label": "Google Workspace",
                                "mfa_supported": true,
                                "deep_link_scheme": "evonet",
                                "min_desktop_version": "0.1.0"
                            })
                            .to_string()
                            .into_bytes(),
                        )
                    } else if method == "POST" && path == "/api/sso/login" {
                        (
                            "200 OK",
                            String::new(),
                            "application/json",
                            serde_json::json!({
                                "access_token": "ent-jwt-token-001",
                                "token_type": "bearer",
                                "username": "nhanvien01@evonet.vn",
                                "role": "developer",
                                "mfa_enabled": false
                            })
                            .to_string()
                            .into_bytes(),
                        )
                    } else if lf_c.load(Ordering::SeqCst) && path != "/api/sso/logout" {
                        (
                            "403 Forbidden",
                            "X-EvoNet-Remote-Wipe: true\r\n".to_string(),
                            "application/json",
                            serde_json::json!({"detail": "Desktop device revoked by Administrator."})
                                .to_string()
                                .into_bytes(),
                        )
                    } else if method == "GET" && path == "/api/desktop/bootstrap" {
                        (
                            "200 OK",
                            String::new(),
                            "application/json",
                            serde_json::json!({
                                "edition": "Enterprise",
                                "organization": "Cong Ty Co Phan EvoNet VN",
                                "vietnamese_ai_version": "31.3.0",
                                "profile": { "username": "nhanvien01@evonet.vn", "role": "developer", "mfa_enabled": false },
                                "tenants": [{ "tenant_id": "phap_che", "name": "Phòng Pháp chế", "tier": "enterprise" }],
                                "dlp_policy": {
                                    "enabled": true,
                                    "default_action": "mask",
                                    "builtin_categories": {
                                        "email": true, "ip_address": true, "phone": true, "person_name": true, "cccd_bank_secrets": true
                                    },
                                    "custom_rules": [{
                                        "id": "r-secret",
                                        "name": "Mã dự án nội bộ",
                                        "pattern": "DU-AN-MAT-99",
                                        "is_regex": false,
                                        "replacement": "<SECRET_PROJECT>",
                                        "action": "mask",
                                        "enabled": true
                                    }]
                                },
                                "prompts": [{ "id": "p1", "title": "Rà soát hợp đồng", "department": "Pháp chế", "content": "Hãy rà soát rủi ro pháp lý của hợp đồng sau." }],
                                "mcp_tools": [],
                                "models": [{ "id": "evonet-vn-7b-prod", "provider": "studio_local", "default": true }],
                                "desktop_policy": {
                                    "enforce_client_dlp": true,
                                    "allow_local_fallback": true,
                                    "allow_personal_mode": true,
                                    "remote_wipe_on_revoke": true,
                                    "min_desktop_version": "0.1.0",
                                    "allowed_models": [],
                                    "session_ttl_sec": 86400
                                }
                            })
                            .to_string()
                            .into_bytes(),
                        )
                    } else if method == "GET" && path == "/api/desktop/artifacts" {
                        (
                            "200 OK",
                            String::new(),
                            "application/json",
                            serde_json::json!({
                                "allow_local_fallback": true,
                                "gguf_models": [{
                                    "id": "evonet-vn-7b-prod.gguf",
                                    "name": "evonet-vn-7b-prod.gguf",
                                    "rel_path": "evonet-vn-7b-prod.gguf",
                                    "size_bytes": MOCK_GGUF_BYTES.len(),
                                    "sha256": sha256_hex(MOCK_GGUF_BYTES),
                                    "is_production": true,
                                    "updated_at": "2026-12-15T00:00:00Z"
                                }],
                                "onnx_bundles": [{
                                    "id": "bge-m3-int8",
                                    "name": "bge-m3-int8",
                                    "total_bytes": MOCK_ONNX_TOK.len() + MOCK_ONNX_BIN.len(),
                                    "files": [
                                        { "rel_path": "tokenizer.json", "size_bytes": MOCK_ONNX_TOK.len(), "sha256": sha256_hex(MOCK_ONNX_TOK) },
                                        { "rel_path": "onnx/model_int8.onnx", "size_bytes": MOCK_ONNX_BIN.len(), "sha256": sha256_hex(MOCK_ONNX_BIN) }
                                    ]
                                }]
                            })
                            .to_string()
                            .into_bytes(),
                        )
                    } else if method == "GET" && path == "/api/desktop/artifacts/download" {
                        if full_path.contains("kind=gguf") {
                            (
                                "200 OK",
                                format!("X-EvoNet-Sha256: {}\r\n", sha256_hex(MOCK_GGUF_BYTES)),
                                "application/octet-stream",
                                MOCK_GGUF_BYTES.to_vec(),
                            )
                        } else if full_path.contains("tokenizer.json") {
                            (
                                "200 OK",
                                format!("X-EvoNet-Sha256: {}\r\n", sha256_hex(MOCK_ONNX_TOK)),
                                "application/octet-stream",
                                MOCK_ONNX_TOK.to_vec(),
                            )
                        } else {
                            (
                                "200 OK",
                                format!("X-EvoNet-Sha256: {}\r\n", sha256_hex(MOCK_ONNX_BIN)),
                                "application/octet-stream",
                                MOCK_ONNX_BIN.to_vec(),
                            )
                        }
                    } else if method == "POST" && path == "/api/chat/stream" {
                        let masked_ok = !body.contains("001092012345") && !body.contains("DU-AN-MAT-99");
                        let reply = if masked_ok {
                            "Đã nhận yêu cầu sạch PII (Nghị định 13). Dưới đây là kết quả từ RAG Phòng Pháp chế."
                        } else {
                            "LEAK_DETECTED"
                        };
                        let sse = format!(
                            "event: meta\ndata: {{\"trace_id\":\"tr-01\",\"citations\":[{{\"index\":1,\"doc_id\":\"QuyTrinhPhapChe.pdf\",\"score\":0.92,\"text\":\"Điều 5: Ký duyệt hợp đồng\"}}]}}\n\nevent: token\ndata: {{\"delta\":\"{}\"}}\n\nevent: done\ndata: {{\"model\":\"evonet-vn-7b-prod\"}}\n\n",
                            reply
                        );
                        ("200 OK", String::new(), "text/event-stream", sse.into_bytes())
                    } else if method == "POST" && path == "/api/enterprise/feedback" {
                        rf_c.lock().unwrap().push(body.to_string());
                        (
                            "200 OK",
                            String::new(),
                            "application/json",
                            serde_json::json!({
                                "status": "recorded",
                                "rating": "down",
                                "dpo_recorded": true,
                                "dlp_sanitized": true
                            })
                            .to_string()
                            .into_bytes(),
                        )
                    } else {
                        ("200 OK", String::new(), "application/json", b"{}".to_vec())
                    };

                let head = format!(
                    "HTTP/1.1 {}\r\nContent-Type: {}\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n",
                    status,
                    content_type,
                    extra_hdrs,
                    resp_bytes.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&resp_bytes).await;
            });
        }
    });

    (base_url, locked_flag, recorded_feedback, seen_device_ids)
}

#[tokio::test]
async fn test_enterprise_1click_connect_dlp_dpo_and_remote_wipe() {
    let tmp = TempDir::new().unwrap();
    let core = EvoNetCore::new(Some(tmp.path().to_path_buf())).unwrap();

    // Seed a Personal chat so we verify Remote Wipe NEVER touches Personal data!
    let personal_sess = core.create_session("Ghi chú cá nhân riêng tư", "qwen2.5:7b").unwrap();

    let (srv_url, locked_flag, recorded_fb, seen_device_ids) = spawn_mock_studio_server().await;

    // 1. Handshake discovery
    let info = core.enterprise.fetch_connect_info(&srv_url).await.unwrap();
    assert_eq!(info.organization, "Cong Ty Co Phan EvoNet VN");
    assert!(info.oidc_enabled);

    // 2. 1-Click Password Connect -> Bootstrap syncs Tenants, Custom DLP rule, Prompts + registers Device ID!
    let boot = core
        .connect_enterprise_password(&srv_url, "nhanvien01@evonet.vn", "Secret123!", None)
        .await
        .unwrap();
    assert_eq!(boot.tenants[0].tenant_id, "phap_che");
    assert_eq!(core.current_mode(), AppMode::Enterprise);
    assert!(core.list_prompts().unwrap().iter().any(|p| p.title == "Rà soát hợp đồng"));
    let expected_dev_id = core.state_summary().device_id;
    assert!(expected_dev_id.starts_with("evonet-"));
    assert!(seen_device_ids.lock().unwrap().contains(&expected_dev_id));

    // 3. P0 Air-Gapped Artifact Sync: download corporate @production GGUF & ONNX bge-m3-int8 directly from Studio with SHA-256 verification!
    let artifacts = core.list_studio_artifacts().await.unwrap();
    assert_eq!(artifacts.gguf_models.len(), 1);
    assert!(artifacts.gguf_models[0].is_production);
    assert_eq!(artifacts.onnx_bundles.len(), 1);

    let gguf_dl = core
        .download_gguf_from_studio("evonet-vn-7b-prod.gguf")
        .await
        .unwrap();
    assert!(gguf_dl.sha256_verified);
    assert_eq!(gguf_dl.bytes_written as usize, MOCK_GGUF_BYTES.len());
    assert!(std::path::Path::new(&gguf_dl.local_path).is_file());

    let onnx_dl = core.sync_onnx_from_studio("bge-m3-int8").await.unwrap();
    assert!(onnx_dl.sha256_verified);
    let emb_st = core.embedding_status();
    assert_eq!(emb_st.preset_id, "bge-m3-int8");
    assert!(emb_st.onnx_present);
    assert!(emb_st.tokenizer_present);

    // 4. Enterprise Chat Stream with CCCD + Custom Rule -> Rust Edge DLP masks BEFORE transmission
    let ent_sess = core.create_session("Hỏi đáp Pháp chế", "evonet-vn-7b-prod").unwrap();
    let (tx, mut rx) = mpsc::channel(32);
    let reply_msg = core
        .send_chat_stream(
            &ent_sess.id,
            "Kiểm tra hồ sơ DU-AN-MAT-99 của CCCD 001092012345",
            "studio",
            "evonet-vn-7b-prod",
            true,
            false,
            tx,
        )
        .await
        .unwrap();
    assert!(reply_msg.content.contains("sạch PII"));
    assert!(!reply_msg.content.contains("LEAK_DETECTED"));

    let mut saw_dlp_event = false;
    let mut saw_citation = false;
    while let Ok(ev) = rx.try_recv() {
        match ev {
            ChatStreamEvent::DlpStatus { masked_count, .. } if masked_count >= 2 => {
                saw_dlp_event = true;
            }
            ChatStreamEvent::Citations { citations } if !citations.is_empty() => {
                saw_citation = true;
            }
            _ => {}
        }
    }
    assert!(saw_dlp_event);
    assert!(saw_citation);
    // Verify Enterprise RAG citations are persisted on the assistant message in SQLite!
    assert_eq!(reply_msg.citations.len(), 1);
    assert_eq!(reply_msg.citations[0].doc_id, "QuyTrinhPhapChe.pdf");
    let persisted = core.get_messages(&ent_sess.id).unwrap();
    let persisted_assistant = persisted.iter().find(|m| m.role == "assistant").unwrap();
    assert_eq!(persisted_assistant.citations.len(), 1);
    assert_eq!(persisted_assistant.citations[0].doc_id, "QuyTrinhPhapChe.pdf");

    // 4B. Dual-Profile RAG Isolation: ingesting a corporate file in Enterprise mode goes to Enterprise DB, NOT Personal DB!
    let corp_doc_path = tmp.path().join("HopDongNoiBo.txt");
    std::fs::write(&corp_doc_path, "Điều 1. Nội quy mật nội bộ phòng Pháp chế EvoNet.").unwrap();
    let corp_doc = core.ingest_local_file(&corp_doc_path).await.unwrap();
    assert_eq!(corp_doc.name, "HopDongNoiBo.txt");
    assert_eq!(core.list_local_documents().unwrap().len(), 1);

    // 5. Submit Employee DPO Correction containing Phone + Email -> masked before hitting Studio!
    let fb_res = core
        .submit_dpo_feedback(
            Some(&reply_msg.id),
            DpoFeedbackPayload {
                prompt: "Gửi anh Bình SĐT 0987654321".to_string(),
                response: reply_msg.content.clone(),
                rating: "down".to_string(),
                corrected_answer: Some("Kính gửi anh Bình (0987654321, binh@evonet.vn), điều khoản đã được phê duyệt.".to_string()),
                model: "evonet-vn-7b-prod".to_string(),
                tenant_id: Some("phap_che".to_string()),
                source: "desktop_chat".to_string(),
            },
        )
        .await
        .unwrap();
    assert!(fb_res.delivered);
    assert!(fb_res.dpo_recorded);
    let sent_fb = recorded_fb.lock().unwrap().join("\n");
    assert!(!sent_fb.contains("0987654321"));
    assert!(!sent_fb.contains("binh@evonet.vn"));

    // 6. Admin revokes this device -> Server responds 403 + X-EvoNet-Remote-Wipe: true
    locked_flag.store(true, Ordering::SeqCst);
    let (tx2, _rx2) = mpsc::channel(16);
    let wipe_err = core
        .send_chat_stream(&ent_sess.id, "Xin chào", "studio", "evonet-vn-7b-prod", true, false, tx2)
        .await;
    assert!(wipe_err.is_err());

    // Verify Enterprise profile was wiped and app reverted cleanly to Personal mode with Personal session intact
    // and ZERO corporate RAG documents leaked into Personal storage!
    assert_eq!(core.current_mode(), AppMode::Personal);
    assert!(!core.enterprise.has_active_session());
    assert!(core.list_local_documents().unwrap().is_empty());
    let personal_sessions = core.list_sessions().unwrap();
    assert_eq!(personal_sessions.len(), 1);
    assert_eq!(personal_sessions[0].id, personal_sess.id);
}
