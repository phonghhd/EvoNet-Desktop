//! Signed Auto-Updater & Post-Quantum Release Verifier (`evonet-studio-portal` & Enterprise Air-Gapped Mirror).
//!
//! Connects EvoNet Desktop directly to:
//! - Public Portal: `https://evonet-studio-portal.founder-27e.workers.dev/api/desktop/update/{target}/{current_version}`
//! - Public PQC Release Catalog: `https://evonet-studio-portal.founder-27e.workers.dev/api/desktop/releases`
//!   (verified strictly with `pqc-hybrid-v4` = `Ed25519 + NIST FIPS 204 ML-DSA-65` pinned to the official Portal keys!)
//! - Enterprise Air-Gapped Mirror: `{enterprise_server_url}/api/desktop/updates/latest.json`

use crate::pqc::{verify_pqc_hybrid_envelope, PqcHybridEnvelope};
use crate::types::UpdateCheckResult;
use base64::engine::general_purpose::STANDARD as B64_STD;
use base64::Engine;
use sha2::{Digest, Sha256};
use std::time::Duration;

fn compute_mldsa65_fp_hex(ml_pub_b64: &str) -> Option<String> {
    let raw = B64_STD.decode(ml_pub_b64.trim()).ok()?;
    if raw.len() != 1952 {
        return None;
    }
    Some(hex::encode(Sha256::digest(&raw))[..16].to_ascii_lowercase())
}

pub const DEFAULT_PORTAL_BASE_URL: &str = "https://evonet-studio-portal.founder-27e.workers.dev";
pub const CURRENT_DESKTOP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Pinned official EvoNet Portal verify-only keys (`pqc-hybrid-v4` = `Ed25519 + ML-DSA-65`).
/// Verifies Portal `/api/desktop/releases` manifests against MITM / DNS spoofing even without Enterprise mode.
pub const PINNED_PORTAL_ED25519_PUB_HEX: &str =
    "58df9a0444d5e696bbfa21c404af2907ca29245ba4d05c2fe3eae613f21e8fe0";
pub const PINNED_PORTAL_MLDSA65_FP_SHA256: &str = "954325725e568718";

/// Return the canonical Tauri v2 updater target triple for the running host.
pub fn current_updater_target() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "windows",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        other => other,
    };
    format!("{}-{}", os, arch)
}

/// Compare two semantic version strings (e.g. `"0.2.0"` vs `"0.1.0"`). Returns `> 0` if `a > b`.
pub fn compare_semver(a: &str, b: &str) -> i32 {
    let parse = |s: &str| -> (u64, u64, u64) {
        let clean = s.trim().trim_start_matches(['v', 'V']);
        let core = clean.split('-').next().unwrap_or(clean);
        let mut parts = core.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
        (
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
        )
    };
    let va = parse(a);
    let vb = parse(b);
    if va > vb {
        1
    } else if va < vb {
        -1
    } else {
        0
    }
}

/// Check for signed Desktop updates against Enterprise Air-Gapped Mirror (if connected) or EvoNet Portal,
/// cross-checking the Portal's `pqc-hybrid-v4` (`Ed25519 + ML-DSA-65`) manifest signature when available.
pub async fn check_desktop_update(
    portal_base_url: Option<&str>,
    enterprise_server_url: Option<&str>,
    signing_ready: bool,
) -> UpdateCheckResult {
    check_desktop_update_with_pins(portal_base_url, enterprise_server_url, None, signing_ready).await
}

pub async fn check_desktop_update_with_pins(
    portal_base_url: Option<&str>,
    enterprise_server_url: Option<&str>,
    pinned_enterprise_pqc: Option<(&str, &str)>,
    signing_ready: bool,
) -> UpdateCheckResult {
    let target = current_updater_target();
    let current = CURRENT_DESKTOP_VERSION.to_string();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent(format!("EvoNet-Desktop/{}", current))
        .build()
        .unwrap_or_default();

    // 1. Enterprise Air-Gapped Mirror takes precedence when connected to corporate Studio
    if let Some(ent_url) = enterprise_server_url.filter(|s| !s.trim().is_empty()) {
        let mirror_url = format!("{}/api/desktop/updates/latest.json", ent_url.trim_end_matches('/'));
        if let Ok(resp) = client.get(&mirror_url).send().await {
            if resp.status().as_u16() == 200 {
                if let Ok(body) = resp.json::<serde_json::Value>().await {
                    if let Some(latest_ver) = body.get("version").and_then(|v| v.as_str()) {
                        let plat = body.get("platforms").and_then(|p| p.get(&target));
                        let update_available =
                            plat.is_some() && compare_semver(latest_ver, &current) > 0;
                        let mut mirror_pqc_ok = false;
                        if let (Some(sig_val), Some(pub_val)) = (
                            body.get("pqc_manifest_signature"),
                            body.get("pqc_signing_public_key"),
                        ) {
                            let ed_pub = pub_val
                                .get("ed25519_pub")
                                .or_else(|| pub_val.get("ed25519_public_key_hex"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let ml_pub = pub_val
                                .get("mldsa65_pub")
                                .or_else(|| pub_val.get("mldsa65_public_key_b64"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            // Enterprise Mirror MUST match pinned Studio PQC keys (never accept self-signed untrusted key!)
                            let mirror_pin_ok = if let Some((pin_ed, pin_fp)) = pinned_enterprise_pqc {
                                let computed_fp = compute_mldsa65_fp_hex(ml_pub).unwrap_or_default();
                                !ed_pub.is_empty()
                                    && ed_pub.eq_ignore_ascii_case(pin_ed)
                                    && !computed_fp.is_empty()
                                    && (pin_fp.is_empty() || computed_fp.eq_ignore_ascii_case(pin_fp))
                            } else {
                                false
                            };
                            if mirror_pin_ok {
                                if let Ok(env) =
                                    serde_json::from_value::<PqcHybridEnvelope>(sig_val.clone())
                                {
                                    if verify_pqc_hybrid_envelope(&env, ed_pub, ml_pub, "artifact")
                                        .is_ok()
                                    {
                                        mirror_pqc_ok = true;
                                    }
                                }
                            }
                        }
                        if plat.is_some() {
                            return UpdateCheckResult {
                                current_version: current,
                                latest_version: latest_ver.to_string(),
                                update_available,
                                source: if update_available {
                                    "enterprise_mirror".to_string()
                                } else {
                                    "up_to_date".to_string()
                                },
                                target,
                                notes: body
                                    .get("notes")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("Bản cập nhật nội bộ từ EvoNet-Studio Enterprise.")
                                    .to_string(),
                                pub_date: body
                                    .get("pub_date")
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string()),
                                download_url: plat
                                    .and_then(|p| p.get("url"))
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string()),
                                signature: plat
                                    .and_then(|p| p.get("signature"))
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string()),
                                sha256: plat
                                    .and_then(|p| p.get("sha256"))
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string()),
                                pqc_verified: mirror_pqc_ok,
                                signing_ready,
                            };
                        }
                    }
                }
            }
        }
    }

    // 2. Official EvoNet Portal (Tauri v2 target-aware endpoint + PQC v4 Release Catalog verification)
    let base = portal_base_url
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_PORTAL_BASE_URL);

    let mut pqc_verified = false;
    let mut sha256_found: Option<String> = None;

    // Cross-verify Portal's PQC-signed release catalog (`/api/desktop/releases`)
    let rel_url = format!("{}/api/desktop/releases", base);
    if let Ok(rel_resp) = client.get(&rel_url).send().await {
        if rel_resp.status().is_success() {
            if let Ok(rel_json) = rel_resp.json::<serde_json::Value>().await {
                if let (Some(sig_val), Some(pub_val)) = (
                    rel_json.get("pqc_manifest_signature"),
                    rel_json.get("pqc_signing_public_key"),
                ) {
                    let ed_pub = pub_val
                        .get("ed25519_pub")
                        .or_else(|| pub_val.get("ed25519_public_key_hex"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let ml_pub = pub_val
                        .get("mldsa65_pub")
                        .or_else(|| pub_val.get("mldsa65_public_key_b64"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    // Recompute ML-DSA-65 SHA-256 fingerprint directly from decoded public key bytes (NEVER trust unverified JSON string!)
                    let computed_ml_fp = compute_mldsa65_fp_hex(ml_pub).unwrap_or_default();
                    let claimed_ml_fp = pub_val
                        .get("mldsa65_fingerprint_sha256")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    let fp_consistent = !computed_ml_fp.is_empty()
                        && (claimed_ml_fp.is_empty() || claimed_ml_fp.eq_ignore_ascii_case(&computed_ml_fp));
                    // Enforce pinned Portal public keys when talking to the official Portal host
                    let pin_ok = if base == DEFAULT_PORTAL_BASE_URL {
                        fp_consistent
                            && ed_pub.eq_ignore_ascii_case(PINNED_PORTAL_ED25519_PUB_HEX)
                            && computed_ml_fp.eq_ignore_ascii_case(PINNED_PORTAL_MLDSA65_FP_SHA256)
                    } else {
                        fp_consistent && !ed_pub.is_empty() && !ml_pub.is_empty()
                    };
                    if pin_ok {
                        if let Ok(env) = serde_json::from_value::<PqcHybridEnvelope>(sig_val.clone()) {
                            if verify_pqc_hybrid_envelope(&env, ed_pub, ml_pub, "artifact").is_ok() {
                                pqc_verified = true;
                                if let Some(plats) =
                                    env.payload.get("platforms").and_then(|v| v.as_array())
                                {
                                    for p in plats {
                                        if p.get("target").and_then(|v| v.as_str())
                                            == Some(target.as_str())
                                        {
                                            let s = p
                                                .get("sha256")
                                                .and_then(|v| v.as_str())
                                                .unwrap_or("")
                                                .trim();
                                            if s.len() == 64 {
                                                sha256_found = Some(s.to_ascii_lowercase());
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let upd_url = format!("{}/api/desktop/update/{}/{}", base, target, current);
    match client.get(&upd_url).send().await {
        Ok(resp) if resp.status().as_u16() == 204 => UpdateCheckResult {
            current_version: current.clone(),
            latest_version: current,
            update_available: false,
            source: "up_to_date".to_string(),
            target,
            notes: "Bạn đang sử dụng phiên bản EvoNet Desktop mới nhất.".to_string(),
            pub_date: None,
            download_url: None,
            signature: None,
            sha256: sha256_found,
            pqc_verified,
            signing_ready,
        },
        Ok(resp) if resp.status().is_success() => {
            if let Ok(body) = resp.json::<serde_json::Value>().await {
                let latest = body
                    .get("version")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&current)
                    .to_string();
                let avail = compare_semver(&latest, &current) > 0;
                return UpdateCheckResult {
                    current_version: current,
                    latest_version: latest,
                    update_available: avail,
                    source: if avail {
                        "portal".to_string()
                    } else {
                        "up_to_date".to_string()
                    },
                    target,
                    notes: body
                        .get("notes")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Bản cập nhật mới từ EvoNet Portal.")
                        .to_string(),
                    pub_date: body
                        .get("pub_date")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    download_url: body
                        .get("url")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    signature: body
                        .get("signature")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    sha256: sha256_found,
                    pqc_verified,
                    signing_ready,
                };
            }
            UpdateCheckResult {
                current_version: current.clone(),
                latest_version: current,
                update_available: false,
                source: "unreachable".to_string(),
                target,
                notes: "Phản hồi cập nhật từ Portal không đúng định dạng.".to_string(),
                pub_date: None,
                download_url: None,
                signature: None,
                sha256: None,
                pqc_verified,
                signing_ready,
            }
        }
        _ => UpdateCheckResult {
            current_version: current.clone(),
            latest_version: current,
            update_available: false,
            source: "unreachable".to_string(),
            target,
            notes: "Không thể kết nối EvoNet Portal để kiểm tra bản cập nhật (đang ở chế độ offline).".to_string(),
            pub_date: None,
            download_url: None,
            signature: None,
            sha256: None,
            pqc_verified: false,
            signing_ready,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_semver_comparison_and_target_triple() {
        assert_eq!(compare_semver("0.2.0", "0.1.0"), 1);
        assert_eq!(compare_semver("v1.0.0", "0.9.9"), 1);
        assert_eq!(compare_semver("0.1.0", "0.1.0"), 0);
        assert_eq!(compare_semver("0.1.0", "0.1.1"), -1);
        let t = current_updater_target();
        assert!(t.contains('-'));
    }
}
