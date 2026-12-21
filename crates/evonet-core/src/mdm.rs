//! OS-Level Enterprise MDM Policy Loader (`policy.json`).
//!
//! Enables IT administrators (Intune, Jamf, Ansible, GPO) to deploy an immutable workstation policy
//! BEFORE the user first launches EvoNet Desktop, eliminating the TOFU MITM window by pre-pinning
//! the corporate EvoNet-Studio PQC identity (`Ed25519` + `ML-DSA-65` fingerprint), locking
//! `allow_personal_mode`, and enforcing a maximum offline Enterprise TTL (`max_offline_hours`).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MdmPolicy {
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

/// Candidate OS-managed policy file paths checked in priority order.
pub fn candidate_mdm_policy_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(explicit) = std::env::var("EVONET_MDM_POLICY_PATH") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            paths.push(PathBuf::from(trimmed));
        }
    }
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
    for path in candidate_mdm_policy_paths() {
        if let Some(pol) = load_mdm_policy_from_path(&path) {
            return Some(pol);
        }
    }
    None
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
}
