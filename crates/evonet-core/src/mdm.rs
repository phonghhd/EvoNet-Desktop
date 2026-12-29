//! OS-Level Enterprise MDM Policy Loader (`policy.json`).
//!
//! Enables IT administrators (Intune, Jamf, Ansible, GPO) to deploy an immutable workstation policy
//! BEFORE the user first launches EvoNet Desktop, eliminating the TOFU MITM window by pre-pinning
//! the corporate EvoNet-Studio PQC identity (`Ed25519` + `ML-DSA-65` fingerprint), locking
//! `allow_personal_mode`, and enforcing a maximum offline Enterprise TTL (`max_offline_hours`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MdmPolicy {
    /// Optional human-readable deployment note (template metadata only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub _comment: Option<String>,
    /// Optional canonical OS deployment path documentation (template metadata only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub _deploy_paths: Option<BTreeMap<String, String>>,
    /// Mandatory or pre-filled Enterprise Studio URL (e.g. `https://ai.corp.vn`).
    pub server_url: Option<String>,
    /// Pre-pinned Studio Ed25519 public key (64 hex chars) to eliminate TOFU MITM window.
    pub pqc_ed25519_pub_hex: Option<String>,
    /// Pre-pinned Studio ML-DSA-65 SHA-256 fingerprint (16 hex chars).
    pub pqc_mldsa65_fingerprint: Option<String>,
    /// When `Some(false)`, prevents switching into Personal Offline mode on corporate workstations.
    pub allow_personal_mode: Option<bool>,
    /// Maximum hours an Enterprise session may operate offline before forcing re-authentication / wipe.
    pub max_offline_hours: Option<u64>,
    /// Enforce Decree 13 Edge DLP on all outbound Enterprise prompts.
    pub enforce_client_dlp: Option<bool>,
    /// Wipe local Enterprise profile immediately on server lock/revocation.
    pub remote_wipe_on_revoke: Option<bool>,
}

/// OS-managed (root/admin-writable) MDM policy file paths checked BEFORE any user env var.
pub fn os_managed_mdm_policy_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Ok(pd) = std::env::var("PROGRAMDATA") {
            if !pd.trim().is_empty() {
                paths.push(PathBuf::from(pd).join("EvoNet").join("policy.json"));
            }
        }
        paths.push(PathBuf::from(r"C:\ProgramData\EvoNet\policy.json"));
    }
    #[cfg(target_os = "macos")]
    {
        paths.push(PathBuf::from(
            "/Library/Managed Preferences/vn.evonet.desktop.json",
        ));
        paths.push(PathBuf::from(
            "/Library/Application Support/EvoNet/policy.json",
        ));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        paths.push(PathBuf::from("/etc/evonet/policy.json"));
    }
    paths
}

/// Candidate MDM policy file paths checked in priority order.
/// P0-12: Always checks OS-managed paths FIRST; ONLY consults `EVONET_MDM_POLICY_PATH` when NO
/// OS-managed policy file exists (prevents unprivileged users from overriding IT MDM policies!).
pub fn candidate_mdm_policy_paths() -> Vec<PathBuf> {
    let mut paths = os_managed_mdm_policy_paths();
    let has_os_managed = paths.iter().any(|p| p.exists());
    if !has_os_managed {
        if let Ok(explicit) = std::env::var("EVONET_MDM_POLICY_PATH") {
            let trimmed = explicit.trim();
            if !trimmed.is_empty() {
                paths.push(PathBuf::from(trimmed));
            }
        }
    }
    paths
}

/// Load MDM policy respecting OS-managed priority: if any path in `os_paths` exists,
/// `env_override` is NEVER consulted.
pub fn load_mdm_policy_from_candidates(
    os_paths: &[PathBuf],
    env_override: Option<&Path>,
) -> Option<MdmPolicy> {
    if os_paths.iter().any(|p| p.exists()) {
        for path in os_paths {
            if let Some(pol) = load_mdm_policy_from_path(path) {
                return Some(pol);
            }
        }
        return None;
    }
    env_override.and_then(load_mdm_policy_from_path)
}

/// Parse an MDM `policy.json` file with strict validation of PQC hex pin fields.
pub fn load_mdm_policy_from_path(path: &Path) -> Option<MdmPolicy> {
    if !path.is_file() {
        return None;
    }
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 256 * 1024 {
        return None;
    }
    let raw = std::fs::read_to_string(path).ok()?;
    let mut pol: MdmPolicy = serde_json::from_str(&raw).ok()?;

    // Normalize & validate hex pins (reject malformed pin strings instead of silently storing garbage)
    pol.pqc_ed25519_pub_hex = pol.pqc_ed25519_pub_hex.and_then(|s| {
        let clean = s.trim().to_ascii_lowercase();
        if clean.len() == 64 && clean.bytes().all(|b| b.is_ascii_hexdigit()) {
            Some(clean)
        } else {
            None
        }
    });
    pol.pqc_mldsa65_fingerprint = pol.pqc_mldsa65_fingerprint.and_then(|s| {
        let clean = s.trim().to_ascii_lowercase();
        if clean.len() == 16 && clean.bytes().all(|b| b.is_ascii_hexdigit()) {
            Some(clean)
        } else {
            None
        }
    });
    pol.server_url = pol.server_url.and_then(|s| {
        let clean = s.trim().to_string();
        if clean.is_empty() {
            None
        } else {
            Some(clean)
        }
    });
    pol.max_offline_hours = pol.max_offline_hours.map(|h| h.clamp(1, 24 * 30));
    Some(pol)
}

/// Discover and load the first valid OS-level MDM `policy.json` (if deployed).
pub fn load_mdm_policy() -> Option<MdmPolicy> {
    let os_paths = os_managed_mdm_policy_paths();
    let env_override = std::env::var("EVONET_MDM_POLICY_PATH")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    load_mdm_policy_from_candidates(&os_paths, env_override.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_mdm_policy_loads_valid_pqc_pins_and_clamps_offline_ttl() {
        let tmp = TempDir::new().unwrap();
        let p = tmp.path().join("policy.json");
        std::fs::write(
            &p,
            serde_json::json!({
                "server_url": "https://ai.corp.vn",
                "pqc_ed25519_pub_hex": "AA".repeat(32),
                "pqc_mldsa65_fingerprint": "BB".repeat(8),
                "allow_personal_mode": false,
                "max_offline_hours": 12
            })
            .to_string(),
        )
        .unwrap();

        let pol = load_mdm_policy_from_path(&p).expect("valid MDM policy");
        assert_eq!(pol.server_url.as_deref(), Some("https://ai.corp.vn"));
        assert_eq!(pol.pqc_ed25519_pub_hex.as_deref(), Some("aa".repeat(32).as_str()));
        assert_eq!(pol.pqc_mldsa65_fingerprint.as_deref(), Some("bb".repeat(8).as_str()));
        assert_eq!(pol.allow_personal_mode, Some(false));
        assert_eq!(pol.max_offline_hours, Some(12));
    }

    #[test]
    fn test_p0_12_real_deploy_mdm_template_deserializes_and_rejects_unknown_fields() {
        let real_template = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../deploy/mdm/enterprise-policy.json");
        assert!(
            real_template.is_file(),
            "deploy/mdm/enterprise-policy.json must exist at {}",
            real_template.display()
        );
        let pol = load_mdm_policy_from_path(&real_template)
            .expect("Actual deploy/mdm/enterprise-policy.json MUST deserialize strictly into MdmPolicy");
        assert_eq!(pol.server_url.as_deref(), Some("https://ai.congty.vn"));
        assert_eq!(pol.allow_personal_mode, Some(false));
        assert_eq!(pol.max_offline_hours, Some(24));
        assert_eq!(pol.enforce_client_dlp, Some(true));
        assert_eq!(pol.remote_wipe_on_revoke, Some(true));
        let paths = pol._deploy_paths.as_ref().expect("_deploy_paths metadata");
        assert_eq!(
            paths.get("windows").map(String::as_str),
            Some(r"C:\ProgramData\EvoNet\policy.json")
        );
        assert_eq!(
            paths.get("macos").map(String::as_str),
            Some("/Library/Application Support/EvoNet/policy.json")
        );
        assert_eq!(
            paths.get("linux").map(String::as_str),
            Some("/etc/evonet/policy.json")
        );

        // Unknown / drifted field names MUST be rejected (`deny_unknown_fields`)
        let tmp = TempDir::new().unwrap();
        let bad_p = tmp.path().join("bad_policy.json");
        std::fs::write(
            &bad_p,
            serde_json::json!({
                "enterprise_server_url": "https://old.example",
                "allow_personal_offline_mode": true
            })
            .to_string(),
        )
        .unwrap();
        assert!(
            load_mdm_policy_from_path(&bad_p).is_none(),
            "Unknown policy keys must be rejected by deny_unknown_fields"
        );
    }

    #[test]
    fn test_p0_12_os_managed_policy_beats_env_override() {
        let tmp = TempDir::new().unwrap();
        let os_pol = tmp.path().join("etc_evonet_policy.json");
        let user_override = tmp.path().join("user_evil_policy.json");
        std::fs::write(
            &os_pol,
            serde_json::json!({
                "server_url": "https://it-managed.corp.vn",
                "allow_personal_mode": false,
                "max_offline_hours": 8
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            &user_override,
            serde_json::json!({
                "server_url": "https://evil.attacker.example",
                "allow_personal_mode": true,
                "max_offline_hours": 720
            })
            .to_string(),
        )
        .unwrap();

        // When OS-managed policy exists, user env override is IGNORED!
        let loaded = load_mdm_policy_from_candidates(
            std::slice::from_ref(&os_pol),
            Some(&user_override),
        )
        .expect("OS-managed policy loaded");
        assert_eq!(loaded.server_url.as_deref(), Some("https://it-managed.corp.vn"));
        assert_eq!(loaded.allow_personal_mode, Some(false));
        assert_eq!(loaded.max_offline_hours, Some(8));

        // When NO OS-managed policy exists, env override is used
        let missing_os = tmp.path().join("does_not_exist.json");
        let fallback = load_mdm_policy_from_candidates(
            std::slice::from_ref(&missing_os),
            Some(&user_override),
        )
        .expect("Env override loaded when OS policy absent");
        assert_eq!(fallback.server_url.as_deref(), Some("https://evil.attacker.example"));
    }
}
