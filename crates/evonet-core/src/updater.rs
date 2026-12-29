//! Signed Auto-Updater & Post-Quantum Release Verifier (`evonet-studio-portal` & Enterprise Air-Gapped Mirror).
//!
//! Connects EvoNet Desktop directly to:
//! - Public Portal: `https://evonet-studio-portal.founder-27e.workers.dev/api/desktop/update/{target}/{current_version}`
//! - Public PQC Release Catalog: `https://evonet-studio-portal.founder-27e.workers.dev/api/desktop/releases`
//!   (verified strictly with `pqc-hybrid-v4` = `Ed25519 + NIST FIPS 204 ML-DSA-65` pinned to the official Portal keys!)
//! - Enterprise Air-Gapped Mirror: `{enterprise_server_url}/api/desktop/updates/latest.json`

use crate::pqc::{canonical_json_string, verify_pqc_hybrid_envelope, PqcHybridEnvelope};
use crate::types::UpdateCheckResult;
use base64::engine::general_purpose::STANDARD as B64_STD;
use base64::Engine;
use sha2::{Digest, Sha256};
use std::time::Duration;

fn normalize_ver_str(v: &str) -> &str {
    v.trim().trim_start_matches(['v', 'V'])
}

fn is_hex_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Expected release metadata bound into a PQC-signed desktop update envelope.
pub struct UpdateBindingExpectation<'a> {
    pub version: &'a str,
    pub target: &'a str,
    pub url: Option<&'a str>,
    pub sha256: Option<&'a str>,
    pub mirror_platforms: Option<&'a serde_json::Value>,
}

/// Strictly verify a `pqc-hybrid-v4` (`Ed25519 + ML-DSA-65`) `"artifact"` update envelope AND bind
/// its signed payload explicitly to `expected.version`, `expected.target`, `expected.url`, and `expected.sha256`.
///
/// Supports both:
/// 1. Direct release manifests (EvoNet Portal `/api/desktop/releases` or direct artifact payload)
/// 2. Studio Enterprise Air-Gapped Mirror digest envelopes (`kind == "desktop_update_manifest"`),
///    recomputing SHA-256 of canonical `{"platforms": ..., "version": ...}`.
pub fn verify_update_pqc_envelope_binding(
    env: &PqcHybridEnvelope,
    ed_pub: &str,
    ml_pub: &str,
    expected: &UpdateBindingExpectation<'_>,
) -> Result<Option<String>, String> {
    let expected_version = expected.version;
    let expected_target = expected.target;
    let expected_url = expected.url;
    let expected_sha256 = expected.sha256;
    let mirror_platforms = expected.mirror_platforms;

    verify_pqc_hybrid_envelope(env, ed_pub, ml_pub, "artifact")
        .map_err(|e| format!("PQC signature verification failed: {}", e))?;

    let exp_ver = normalize_ver_str(expected_version);
    if exp_ver.is_empty() {
        return Err("Empty expected version".to_string());
    }
    let exp_url = expected_url.map(|s| s.trim()).filter(|s| !s.is_empty());
    let exp_sha = expected_sha256
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    // Format 1: Studio Enterprise Mirror canonical digest envelope (`kind == "desktop_update_manifest"`)
    if env.payload.get("kind").and_then(|v| v.as_str()) == Some("desktop_update_manifest") {
        let Some(plats_val) = mirror_platforms else {
            return Err("Missing mirror platforms table for desktop_update_manifest verification".to_string());
        };
        let expected_aid = format!("desktop-update-mirror:v{}", expected_version.trim());
        let expected_aid_norm = format!("desktop-update-mirror:v{}", exp_ver);
        let got_aid = env
            .payload
            .get("artifact_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if got_aid != expected_aid && got_aid != expected_aid_norm {
            return Err(format!(
                "PQC mirror artifact_id version mismatch: got '{}', expected '{}'",
                got_aid, expected_aid
            ));
        }
        let canon = canonical_json_string(&serde_json::json!({
            "version": expected_version.trim(),
            "platforms": plats_val,
        }));
        let computed_digest = hex::encode(Sha256::digest(canon.as_bytes()));
        let signed_digest = env
            .payload
            .get("sha256")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if signed_digest != computed_digest {
            return Err("PQC mirror manifest canonical digest mismatch".to_string());
        }
        let target_entry = plats_val
            .get(expected_target)
            .ok_or_else(|| format!("Target '{}' missing in signed mirror manifest", expected_target))?;
        let entry_url = target_entry
            .get("url")
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty());
        if let Some(u) = exp_url {
            if entry_url != Some(u) {
                return Err("Mirror target URL mismatch against signed manifest".to_string());
            }
        }
        let entry_sha = target_entry
            .get("sha256")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| is_hex_sha256(s));
        if let Some(ref s) = exp_sha {
            if entry_sha.as_deref() != Some(s.as_str()) {
                return Err("Mirror target SHA-256 mismatch against signed manifest".to_string());
            }
        }
        return Ok(entry_sha);
    }

    // Format 2: Direct manifest payload (Portal `/api/desktop/releases` or explicit target artifact payload)
    let signed_ver = env
        .payload
        .get("version")
        .and_then(|v| v.as_str())
        .map(normalize_ver_str)
        .unwrap_or("");
    if signed_ver.is_empty() || signed_ver != exp_ver {
        return Err(format!(
            "PQC payload version mismatch: signed '{}', expected '{}'",
            signed_ver, exp_ver
        ));
    }

    let check_entry = |entry: &serde_json::Value| -> Option<Option<String>> {
        let entry_url = entry
            .get("url")
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty());
        if let Some(u) = exp_url {
            if entry_url != Some(u) {
                return None;
            }
        }
        let entry_sha = entry
            .get("sha256")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| is_hex_sha256(s));
        if let Some(ref s) = exp_sha {
            if entry_sha.as_deref() != Some(s.as_str()) {
                return None;
            }
        }
        Some(entry_sha)
    };

    // 2a. Check `updater_platforms[target]` (Portal's Tauri updater entries)
    if let Some(entry) = env
        .payload
        .get("updater_platforms")
        .and_then(|v| v.get(expected_target))
    {
        if let Some(sha) = check_entry(entry) {
            return Ok(sha);
        }
    }

    // 2b. Check `platforms` as object map `{ "<target>": { url, sha256, ... } }`
    if let Some(entry) = env
        .payload
        .get("platforms")
        .and_then(|v| v.as_object())
        .and_then(|m| m.get(expected_target))
    {
        if let Some(sha) = check_entry(entry) {
            return Ok(sha);
        }
    }

    // 2c. Check `platforms` as array `[{ target, url, sha256, ... }]`
    if let Some(arr) = env.payload.get("platforms").and_then(|v| v.as_array()) {
        for item in arr {
            if item.get("target").and_then(|v| v.as_str()) == Some(expected_target) {
                if let Some(sha) = check_entry(item) {
                    return Ok(sha);
                }
            }
        }
    }

    // 2d. Single-target artifact payload directly on `env.payload` (`{ version, target, url, sha256 }`)
    if env.payload.get("target").and_then(|v| v.as_str()) == Some(expected_target) {
        if let Some(sha) = check_entry(&env.payload) {
            return Ok(sha);
        }
    }

    Err(format!(
        "PQC signed envelope payload does not bind target='{}', version='{}', url={:?}, sha256={:?}",
        expected_target, expected_version, exp_url, exp_sha
    ))
}

fn compute_mldsa65_fp_hex(ml_pub_b64: &str) -> Option<String> {
    let raw = B64_STD.decode(ml_pub_b64.trim()).ok()?;
    if raw.len() != 1952 {
        return None;
    }
    Some(hex::encode(Sha256::digest(&raw))[..16].to_ascii_lowercase())
}

pub const DEFAULT_PORTAL_BASE_URL: &str = "https://evonet-studio-portal.founder-27e.workers.dev";
pub const CANONICAL_PORTAL_BASE_URL: &str = "https://portal.evonetai.cloud";
pub const OFFICIAL_PORTAL_HOSTS: &[&str] = &[
    "portal.evonetai.cloud",
    "evonet-studio-portal.founder-27e.workers.dev",
];
pub const CURRENT_DESKTOP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Return `true` iff `raw_url` uses HTTPS on standard port 443 without embedded credentials and
/// targets an official EvoNet Portal host (`portal.evonetai.cloud` or legacy `founder-27e.workers.dev`).
pub fn is_official_portal_origin(raw_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw_url.trim()) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    if parsed.port().is_some_and(|p| p != 443) {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    OFFICIAL_PORTAL_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
}

/// Resolve the active EvoNet Portal base URL (`explicit` -> `EVONET_PORTAL_URL` -> `DEFAULT_PORTAL_BASE_URL`).
pub fn resolve_portal_base_url(explicit: Option<&str>) -> String {
    if let Some(u) = explicit
        .map(|s| s.trim().trim_end_matches('/'))
        .filter(|s| !s.is_empty())
    {
        return u.to_string();
    }
    if let Ok(env_url) = std::env::var("EVONET_PORTAL_URL") {
        let cleaned = env_url.trim().trim_end_matches('/');
        if !cleaned.is_empty() {
            return cleaned.to_string();
        }
    }
    DEFAULT_PORTAL_BASE_URL.to_string()
}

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
    let arch = std::env::consts::ARCH;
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
                        let plat_url = plat
                            .and_then(|p| p.get("url"))
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        let plat_sha = plat
                            .and_then(|p| p.get("sha256"))
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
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
                                    if verify_update_pqc_envelope_binding(
                                        &env,
                                        ed_pub,
                                        ml_pub,
                                        &UpdateBindingExpectation {
                                            version: latest_ver,
                                            target: &target,
                                            url: plat_url.as_deref(),
                                            sha256: plat_sha.as_deref(),
                                            mirror_platforms: body.get("platforms"),
                                        },
                                    )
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
                                download_url: plat_url,
                                signature: plat
                                    .and_then(|p| p.get("signature"))
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string()),
                                sha256: plat_sha,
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
    let base = resolve_portal_base_url(portal_base_url);

    let mut portal_pqc_bundle: Option<(PqcHybridEnvelope, String, String)> = None;

    // Fetch & pre-verify Portal's PQC-signed release catalog (`/api/desktop/releases`),
    // then bind strictly to exact version/target/url/sha256 returned by `/api/desktop/update`!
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
                    // Enforce pinned Portal public keys when talking to any official Portal host
                    // (`portal.evonetai.cloud` or legacy `evonet-studio-portal.founder-27e.workers.dev`)
                    let pin_ok = if is_official_portal_origin(&base) {
                        fp_consistent
                            && ed_pub.eq_ignore_ascii_case(PINNED_PORTAL_ED25519_PUB_HEX)
                            && computed_ml_fp.eq_ignore_ascii_case(PINNED_PORTAL_MLDSA65_FP_SHA256)
                    } else {
                        fp_consistent && !ed_pub.is_empty() && !ml_pub.is_empty()
                    };
                    if pin_ok {
                        if let Ok(env) = serde_json::from_value::<PqcHybridEnvelope>(sig_val.clone()) {
                            if verify_pqc_hybrid_envelope(&env, ed_pub, ml_pub, "artifact").is_ok() {
                                portal_pqc_bundle = Some((env, ed_pub.to_string(), ml_pub.to_string()));
                            }
                        }
                    }
                }
            }
        }
    }

    let upd_url = format!("{}/api/desktop/update/{}/{}", base, target, current);
    match client.get(&upd_url).send().await {
        Ok(resp) if resp.status().as_u16() == 204 => {
            let (pqc_verified, sha256_found) = match portal_pqc_bundle.as_ref() {
                Some((env, ed_pub, ml_pub)) => {
                    match verify_update_pqc_envelope_binding(
                        env,
                        ed_pub,
                        ml_pub,
                        &UpdateBindingExpectation {
                            version: &current,
                            target: &target,
                            url: None,
                            sha256: None,
                            mirror_platforms: None,
                        },
                    ) {
                        Ok(sha) => (true, sha),
                        Err(_) => (false, None),
                    }
                }
                None => (false, None),
            };
            UpdateCheckResult {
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
            }
        }
        Ok(resp) if resp.status().is_success() => {
            if let Ok(body) = resp.json::<serde_json::Value>().await {
                let latest = body
                    .get("version")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&current)
                    .to_string();
                let dl_url = body
                    .get("url")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let body_sha = body
                    .get("sha256")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| is_hex_sha256(s));
                let avail = compare_semver(&latest, &current) > 0;

                // P0-11: Mark pqc_verified=true ONLY when the signed PQC envelope binds exact version, target, url, and sha256!
                let (pqc_verified, verified_sha) = match portal_pqc_bundle.as_ref() {
                    Some((env, ed_pub, ml_pub)) => {
                        match verify_update_pqc_envelope_binding(
                            env,
                            ed_pub,
                            ml_pub,
                            &UpdateBindingExpectation {
                                version: &latest,
                                target: &target,
                                url: dl_url.as_deref(),
                                sha256: body_sha.as_deref(),
                                mirror_platforms: None,
                            },
                        ) {
                            Ok(signed_sha) => (true, signed_sha.or(body_sha)),
                            Err(_) => (false, None),
                        }
                    }
                    None => (false, body_sha),
                };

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
                    download_url: dl_url,
                    signature: body
                        .get("signature")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    sha256: verified_sha,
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
                pqc_verified: false,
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

    #[test]
    fn test_p0_11_updater_pqc_payload_binding_rejects_mismatches() {
        use crate::pqc::{derive_pqc_hybrid_public_keys, sign_pqc_hybrid_envelope};

        let secret = "EVONET_UPDATER_TEST_SECRET_2026";
        let pubs = derive_pqc_hybrid_public_keys(secret);
        let good_sha = "a".repeat(64);
        let bad_sha = "b".repeat(64);
        let good_url = "https://portal.evonet.vn/api/desktop/download/evonet_0.2.0_amd64.AppImage.tar.gz";

        // 1. Portal-style release manifest envelope
        let portal_payload = serde_json::json!({
            "version": "0.2.0",
            "updater_platforms": {
                "linux-x86_64": {
                    "url": good_url,
                    "sha256": good_sha,
                    "signature": "minisign-sig"
                }
            },
            "platforms": [
                {
                    "target": "linux-x86_64",
                    "url": good_url,
                    "sha256": good_sha
                }
            ]
        });
        let env = sign_pqc_hybrid_envelope(secret, portal_payload, "artifact").unwrap();

        // Exact match succeeds and extracts signed sha256
        let bound_sha = verify_update_pqc_envelope_binding(
            &env,
            &pubs.ed25519_pub,
            &pubs.mldsa65_pub,
            &UpdateBindingExpectation {
                version: "0.2.0",
                target: "linux-x86_64",
                url: Some(good_url),
                sha256: Some(&good_sha),
                mirror_platforms: None,
            },
        )
        .unwrap();
        assert_eq!(bound_sha.as_deref(), Some(good_sha.as_str()));

        // Version mismatch MUST fail
        assert!(verify_update_pqc_envelope_binding(
            &env,
            &pubs.ed25519_pub,
            &pubs.mldsa65_pub,
            &UpdateBindingExpectation {
                version: "0.9.9",
                target: "linux-x86_64",
                url: Some(good_url),
                sha256: Some(&good_sha),
                mirror_platforms: None,
            },
        )
        .is_err());

        // Target mismatch MUST fail
        assert!(verify_update_pqc_envelope_binding(
            &env,
            &pubs.ed25519_pub,
            &pubs.mldsa65_pub,
            &UpdateBindingExpectation {
                version: "0.2.0",
                target: "windows-x86_64",
                url: Some(good_url),
                sha256: Some(&good_sha),
                mirror_platforms: None,
            },
        )
        .is_err());

        // URL substitution MUST fail
        assert!(verify_update_pqc_envelope_binding(
            &env,
            &pubs.ed25519_pub,
            &pubs.mldsa65_pub,
            &UpdateBindingExpectation {
                version: "0.2.0",
                target: "linux-x86_64",
                url: Some("https://evil.attacker.example/trojan.tar.gz"),
                sha256: Some(&good_sha),
                mirror_platforms: None,
            },
        )
        .is_err());

        // SHA-256 mismatch MUST fail
        assert!(verify_update_pqc_envelope_binding(
            &env,
            &pubs.ed25519_pub,
            &pubs.mldsa65_pub,
            &UpdateBindingExpectation {
                version: "0.2.0",
                target: "linux-x86_64",
                url: Some(good_url),
                sha256: Some(&bad_sha),
                mirror_platforms: None,
            },
        )
        .is_err());

        // Replayed unrelated artifact envelope (e.g. KEM bundle) MUST fail
        let kem_env = sign_pqc_hybrid_envelope(
            secret,
            serde_json::json!({ "key_id": "pqc-kem-1234", "x25519_pub_b64": "abc" }),
            "artifact",
        )
        .unwrap();
        assert!(verify_update_pqc_envelope_binding(
            &kem_env,
            &pubs.ed25519_pub,
            &pubs.mldsa65_pub,
            &UpdateBindingExpectation {
                version: "0.2.0",
                target: "linux-x86_64",
                url: Some(good_url),
                sha256: Some(&good_sha),
                mirror_platforms: None,
            },
        )
        .is_err());

        // 2. Studio Enterprise Mirror canonical digest envelope
        let mirror_plats = serde_json::json!({
            "linux-x86_64": {
                "url": "https://ai.corp.vn/api/desktop/updates/files/evonet.tar.gz",
                "sha256": good_sha,
                "size_bytes": 123456
            }
        });
        let canon = canonical_json_string(&serde_json::json!({
            "version": "0.2.0",
            "platforms": mirror_plats
        }));
        let digest = hex::encode(Sha256::digest(canon.as_bytes()));
        let mirror_env = sign_pqc_hybrid_envelope(
            secret,
            serde_json::json!({
                "artifact_id": "desktop-update-mirror:v0.2.0",
                "kind": "desktop_update_manifest",
                "sha256": digest,
                "size_bytes": 123456
            }),
            "artifact",
        )
        .unwrap();

        assert!(verify_update_pqc_envelope_binding(
            &mirror_env,
            &pubs.ed25519_pub,
            &pubs.mldsa65_pub,
            &UpdateBindingExpectation {
                version: "0.2.0",
                target: "linux-x86_64",
                url: Some("https://ai.corp.vn/api/desktop/updates/files/evonet.tar.gz"),
                sha256: Some(&good_sha),
                mirror_platforms: Some(&mirror_plats),
            },
        )
        .is_ok());

        // Tampered mirror URL invalidates canonical digest and MUST fail!
        let tampered_plats = serde_json::json!({
            "linux-x86_64": {
                "url": "https://evil.corp.vn/trojan.tar.gz",
                "sha256": good_sha,
                "size_bytes": 123456
            }
        });
        assert!(verify_update_pqc_envelope_binding(
            &mirror_env,
            &pubs.ed25519_pub,
            &pubs.mldsa65_pub,
            &UpdateBindingExpectation {
                version: "0.2.0",
                target: "linux-x86_64",
                url: Some("https://evil.corp.vn/trojan.tar.gz"),
                sha256: Some(&good_sha),
                mirror_platforms: Some(&tampered_plats),
            },
        )
        .is_err());
    }

    #[test]
    fn test_p3_official_portal_origin_allowlist() {
        // Both custom domain and legacy Cloudflare Workers URL are trusted official Portal origins
        assert!(is_official_portal_origin(CANONICAL_PORTAL_BASE_URL));
        assert!(is_official_portal_origin("https://portal.evonetai.cloud/api/desktop/releases"));
        assert!(is_official_portal_origin("https://PORTAL.EVONETAI.CLOUD:443/api/health"));
        assert!(is_official_portal_origin(DEFAULT_PORTAL_BASE_URL));
        assert!(is_official_portal_origin(
            "https://evonet-studio-portal.founder-27e.workers.dev/api/desktop/update/linux-x86_64/0.1.0"
        ));

        // Untrusted, plaintext, lookalike, credentialed, or non-443 origins MUST be rejected
        assert!(!is_official_portal_origin("http://portal.evonetai.cloud"));
        assert!(!is_official_portal_origin("http://evonet-studio-portal.founder-27e.workers.dev"));
        assert!(!is_official_portal_origin("https://portal.evonetai.cloud.evil.example"));
        assert!(!is_official_portal_origin("https://evil-portal.evonetai.cloud"));
        assert!(!is_official_portal_origin("https://attacker.workers.dev"));
        assert!(!is_official_portal_origin("https://user:pass@portal.evonetai.cloud"));
        assert!(!is_official_portal_origin("https://portal.evonetai.cloud:8443"));
        assert!(!is_official_portal_origin("not-a-url"));
        assert!(!is_official_portal_origin(""));

        assert_eq!(
            resolve_portal_base_url(Some("https://portal.evonetai.cloud/")),
            CANONICAL_PORTAL_BASE_URL
        );
    }
}
