//! Live Cross-Repo Contract Integration Test: `evonet-core` (Rust) <-> Real `EvoNet-Studio Enterprise` (Python FastAPI).
//!
//! Verifies end-to-end across BOTH languages (Rust `fips203`/`fips204`/`aes-gcm` <-> Python `cryptography 51` OpenSSL 4.1):
//! 1. Public Handshake (`GET /api/desktop/connect-info`) & PQC KEM Self-Signed Bundle (`GET /api/desktop/pqc-kem-key`)
//! 2. 1-Click Connect (`POST /api/sso/login` -> `GET /api/desktop/bootstrap` + Device Registry + PQC key verification)
//! 3. Bi-Directional Post-Quantum Hybrid E2EE Tunnel (`POST /api/desktop/pqc-tunnel` using `X25519 + ML-KEM-768 + AES-256-GCM`)
//! 4. Air-Gapped Artifacts Catalog & Download verified with BOTH SHA-256 AND `pqc-hybrid-v4` (`Ed25519 + ML-DSA-65`)!
//! 5. Vietnamese Specialized Solutions (`legal/review` & `extract`)
//! 6. Decree 13 DLP + PQC E2EE Sealed DPO Feedback (`POST /api/enterprise/feedback` -> `pqc_e2ee_decrypted == true`)
//! 7. Live Edge Vision & Decree 13 Visual PII Shield (`POST /api/vision/analyze` & `POST /api/vision/redact-pii`)
//! 8. Sliding Session Refresh (`POST /api/sso/refresh`) & Clean Disconnect + Cryptographic Wipe
//!
//! Runs automatically when `EVONET_LIVE_STUDIO_URL` is provided in the environment; otherwise skips cleanly.

use evonet_core::{
    types::{AppMode, DpoFeedbackPayload},
    EvoNetCore,
};
use tempfile::TempDir;

/// Build a valid 24-bit uncompressed RGB BMP (160x120) on a clean white page containing
/// a vivid red corporate seal and a blue ink signature stroke (zero extra crate dependencies).
fn build_contract_sample_bmp() -> Vec<u8> {
    let w: u32 = 160;
    let h: u32 = 120;
    let row_bytes = (w * 3) as usize; // 480, already 4-byte aligned
    let pixel_bytes = row_bytes * (h as usize);
    let file_size = 54 + pixel_bytes as u32;
    let mut out = Vec::with_capacity(file_size as usize);

    // BITMAPFILEHEADER (14 bytes)
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());

    // BITMAPINFOHEADER (40 bytes)
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes()); // bottom-up
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    for row in 0..h {
        let y = h - 1 - row;
        for x in 0..w {
            let (r, g, b): (u8, u8, u8) =
                if (18..=68).contains(&x) && (45..=95).contains(&y) {
                    // Vivid crimson red stamp block
                    (220, 24, 32)
                } else if (92..=144).contains(&x) && (55..=90).contains(&y) {
                    // Vivid blue ink signature block
                    (16, 62, 224)
                } else {
                    // Clean white paper
                    (252, 252, 252)
                };
            // BMP pixel order is BGR
            out.push(b);
            out.push(g);
            out.push(r);
        }
    }
    out
}

#[tokio::test]
#[ignore = "Requires live EvoNet-Studio Enterprise server via EVONET_LIVE_STUDIO_URL"]
async fn test_live_evonet_studio_enterprise_contract() {
    let studio_url = std::env::var("EVONET_LIVE_STUDIO_URL")
        .expect("EVONET_LIVE_STUDIO_URL must be set to run live contract test");
    let username = std::env::var("EVONET_LIVE_STUDIO_USER").unwrap_or_else(|_| "admin@evonet.vn".to_string());
    let password = std::env::var("EVONET_LIVE_STUDIO_PASS").unwrap_or_else(|_| "AdminPassword123!".to_string());

    let tmp = TempDir::new().unwrap();
    let core = EvoNetCore::new(Some(tmp.path().to_path_buf())).unwrap();

    // 1. Public Handshake (`GET /api/desktop/connect-info`) & Verified PQC KEM Bundle (`GET /api/desktop/pqc-kem-key`)
    let info = core.enterprise.fetch_connect_info(&studio_url).await.unwrap();
    assert_eq!(info.edition, "Enterprise");
    assert_eq!(info.deep_link_scheme, "evonet");
    assert!(info.mfa_supported);

    let pqc_doc = core.enterprise.fetch_pqc_kem_key(&studio_url).await.unwrap();
    assert!(pqc_doc.enabled, "Live EvoNet-Studio Enterprise should advertise PQC Hybrid FIPS 203/204");
    assert!(pqc_doc.fips_203_mlkem768);
    assert!(pqc_doc.fips_204_mldsa65);

    // 2. 1-Click Connect (`POST /api/sso/login` -> `GET /api/desktop/bootstrap` + Device Registry)
    let boot = core
        .connect_enterprise_password(&studio_url, &username, &password, None)
        .await
        .unwrap();
    assert_eq!(boot.edition, "Enterprise");
    assert_eq!(core.current_mode(), AppMode::Enterprise);
    assert!(boot.desktop_policy.enforce_client_dlp);
    let st_connected = core.state_summary();
    assert!(st_connected.pqc.local_vault_aes256_gcm);
    assert!(st_connected.pqc.enterprise_pqc_e2ee_active);

    // 3. Bi-Directional Post-Quantum Hybrid E2EE Tunnel (Rust X25519+ML-KEM-768 <-> Python OpenSSL 4.1 X25519+ML-KEM-768)
    let tunnel_res = core.pqc_tunnel_ping("rust-python-fips203-ok").await.unwrap();
    assert_eq!(tunnel_res["ok"], serde_json::json!(true));
    assert_eq!(tunnel_res["echo"], serde_json::json!("rust-python-fips203-ok"));

    // 4. Air-Gapped Artifacts Catalog & Wave 2 Streaming Download verified with SHA-256 + Ed25519 + ML-DSA-65
    let artifacts = core.list_studio_artifacts().await.unwrap();
    assert!(artifacts.pqc_signing_public_key.is_some());
    if let Some(first_gguf) = artifacts.gguf_models.first() {
        let dl = core.download_gguf_from_studio(&first_gguf.id).await.unwrap();
        assert!(dl.sha256_verified, "Downloaded GGUF must pass SHA-256 verification");
        assert!(
            dl.pqc_signature_verified,
            "Downloaded GGUF must pass live Python->Rust Ed25519 + ML-DSA-65 PQC signature verification"
        );
        // Also verify Wave 2 DownloadManager streaming progress + PQC verification
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        let prog = core
            .download_gguf_from_studio_with_progress(None, &first_gguf.id, Some(tx))
            .await
            .unwrap();
        assert_eq!(prog.status, "completed");
        assert!(prog.sha256_verified);
        assert!(prog.pqc_verified);
        assert!(rx.try_recv().is_ok());
    }

    // 5. Vietnamese Specialized Solutions via Live Studio (`legal/review` & `extract`)
    let legal = core
        .review_vn_contract(
            Some("HỢP ĐỒNG DỊCH VỤ PHẦN MỀM\nĐiều 5: Phạt vi phạm 15% giá trị hợp đồng.\nĐiều 6: Đơn phương chấm dứt không cần báo trước."),
            None,
            "tu_dong",
        )
        .await
        .unwrap();
    assert!(!legal.contract_type.is_empty());

    let ext = core
        .extract_vn_structured(
            Some("HÓA ĐƠN GIÁ TRỊ GIA TĂNG\nSố hóa đơn: 00008888\nMST: 0109876543\nTổng cộng tiền thanh toán: 5.500.000 VNĐ"),
            None,
            "hoa_don",
        )
        .await
        .unwrap();
    assert!(!ext.fields.is_empty());

    // 6. Decree 13 DLP-Sanitized + PQC E2EE Sealed DPO Feedback (`POST /api/enterprise/feedback`)
    let fb = core
        .submit_dpo_feedback(
            None,
            DpoFeedbackPayload {
                prompt: "Hỏi quy trình duyệt chi cho anh Nam SĐT 0912345678".to_string(),
                response: "Hỏi kế toán.".to_string(),
                rating: "down".to_string(),
                corrected_answer: Some("Gửi phiếu đề nghị duyệt chi trên ERP trước 3 ngày làm việc.".to_string()),
                model: "micro-core-edge".to_string(),
                tenant_id: boot.tenants.first().map(|t| t.tenant_id.clone()),
                source: "desktop_chat".to_string(),
            },
        )
        .await
        .unwrap();
    assert!(fb.delivered);
    assert!(fb.dlp_sanitized);
    assert!(fb.dpo_recorded);
    assert!(
        fb.pqc_e2ee_decrypted,
        "DPO feedback MUST be end-to-end encrypted via X25519 + ML-KEM-768 and decrypted by Python Studio"
    );

    // 7. Live Edge Vision & Decree 13 Visual PII Shield (`POST /api/vision/analyze` & `/api/vision/redact-pii`)
    let sample_bmp_path = tmp.path().join("hop_dong_mau.bmp");
    std::fs::write(&sample_bmp_path, build_contract_sample_bmp()).unwrap();

    let vis_ana = core
        .vision_analyze_document(&sample_bmp_path, false, true)
        .await
        .unwrap();
    assert_eq!(vis_ana["co_dau_do"], serde_json::json!(true), "Live Vision must detect red stamp: {}", vis_ana);
    assert_eq!(vis_ana["co_chu_ky_xanh"], serde_json::json!(true), "Live Vision must detect blue signature: {}", vis_ana);

    let vis_red = core
        .vision_redact_image_pii(&sample_bmp_path, true, true, true, false, "pixelate")
        .await
        .unwrap();
    assert!(
        vis_red["bao_cao"]["tong_so_vung_da_che"].as_u64().unwrap_or(0) >= 2,
        "Live Decree 13 Visual PII Shield must redact red stamp & blue signature: {}",
        vis_red
    );
    assert!(
        !vis_red["image_png_b64"].as_str().unwrap_or("").is_empty(),
        "Redacted PNG base64 must be returned"
    );

    // 8. Sliding Session Refresh (`POST /api/sso/refresh`)
    let refreshed = core.enterprise.refresh_session().await.unwrap();
    assert!(!refreshed.access_token.is_empty());

    // 9. Clean Disconnect & Cryptographic Cache Wipe
    let st = core.disconnect_enterprise(true).await.unwrap();
    assert_eq!(st.mode, AppMode::Personal);
    assert!(!st.enterprise_connected);
}
