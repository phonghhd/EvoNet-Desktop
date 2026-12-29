//! Client-Side Rust Edge DLP Engine (Decree 13/2023/NĐ-CP Compliant).
//!
//! Mirrors EvoNet-Studio Enterprise's server-side Decree 13 DLP policy using
//! Rust linear-time `regex` (immune to ReDoS), executing in < 2ms before any prompt or DPO
//! correction leaves the employee's laptop.

use crate::types::{DlpCustomRule, DlpMatchItem, DlpPolicy, DlpScanResult};
use regex::Regex;
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};
use unicode_normalization::UnicodeNormalization;

fn normalize_for_dlp(raw: &str) -> String {
    // NFKC collapses fullwidth/homoglyph digits & letters;
    // strip zero-width/invisible AND Unicode bidi control evasion chars!
    raw.nfkc()
        .filter(|c| {
            !matches!(
                c,
                '\u{00AD}'
                    | '\u{061C}'
                    | '\u{180E}'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{202A}'..='\u{202E}'
                    | '\u{2060}'
                    | '\u{2066}'..='\u{2069}'
                    | '\u{FEFF}'
            )
        })
        .collect()
}

fn action_rank(act: &str) -> u8 {
    match act.to_ascii_lowercase().as_str() {
        "block" => 3,
        "mask" => 2,
        "warn" => 1,
        _ => 0,
    }
}

struct BuiltinPatterns {
    email: Regex,
    ip_address: Regex,
    phone_vn: Regex,
    phone_intl: Regex,
    cccd_12: Regex,
    mst_vn: Regex,
    pem_private_key: Regex,
    jwt_token: Regex,
    api_secret: Regex,
    bank_card_or_acct: Regex,
    person_name_vn: Regex,
}

fn builtin_patterns() -> &'static BuiltinPatterns {
    static PATS: OnceLock<BuiltinPatterns> = OnceLock::new();
    PATS.get_or_init(|| {
        let vn_upper = "A-ZÀÁÂÃÈÉÊÌÍÒÓÔÕÙÚÝĂĐĨŨƠƯẠẢẤẦẨẪẬẮẰẲẴẶẸẺẼẾỀỂỄỆỈỊỌỎỐỒỔỖỘỚỜỞỠỢỤỦỨỪỬỮỰỲỴỶỸ";
        let vn_lower = "a-zàáâãèéêìíòóôõùúýăđĩũơưạảấầẩẫậắằẳẵặẹẻẽếềểễệỉịọỏốồổỗộớờởỡợụủứừửữựỳỵỷỹ";
        let person_re = format!(
            r"((?i:\b(?:my name is|name is|tôi tên là|tên là|họ và tên:?|ông|bà|anh|chị|mr\.?|mrs\.?|ms\.?|dr\.?)\s+))([{vn_upper}][{vn_lower}]+(?:\s+[{vn_upper}][{vn_lower}]+){{1,3}})"
        );

        BuiltinPatterns {
            email: Regex::new(r"\b[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}\b").unwrap(),
            ip_address: Regex::new(
                r"\b(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)\b",
            )
            .unwrap(),
            phone_vn: Regex::new(
                r"\b(?:\+?84[\s.-]?|0)(?:3|5|7|8|9)\d[\s.-]?\d{3}[\s.-]?\d{4}\b",
            )
            .unwrap(),
            phone_intl: Regex::new(
                r"\b(?:\+?\d{1,3}[\s.-])?(?:\(\d{3}\)|\d{3})[\s.-]\d{3}[\s.-]\d{4}\b",
            )
            .unwrap(),
            // Vietnamese 12-digit CCCD (plain or spaced/dashed/dotted, e.g. `079 203 001 234` or `079-203-001-234`)
            cccd_12: Regex::new(r"\b0(?:[\s.-]?[0-9]){2}[\s.-]?[0-3](?:[\s.-]?[0-9]){8}\b").unwrap(),
            // Vietnamese Tax ID (MST: 10 digits or 10-3 digits preceded by MST/Mã số thuế)
            mst_vn: Regex::new(r"(?i)(?:mst|mã số thuế|ma so thue)[:\s#-]*(\d{10}(?:-\d{3})?)\b")
                .unwrap(),
            // PEM Private Keys (RSA, EC, Ed25519, PKCS#8, OpenSSH)
            pem_private_key: Regex::new(
                r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]{16,8192}?-----END [A-Z0-9 ]*PRIVATE KEY-----",
            )
            .unwrap(),
            // JSON Web Tokens (JWT: eyJ<header>.eyJ<payload>.<sig>)
            jwt_token: Regex::new(
                r"\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{16,}\b",
            )
            .unwrap(),
            // Cloud/API secrets
            api_secret: Regex::new(
                r"\b(?:sk-[a-zA-Z0-9_-]{20,}|ghp_[a-zA-Z0-9]{30,}|evonet_[a-zA-Z0-9_-]{16,}|AKIA[0-9A-Z]{16})\b",
            )
            .unwrap(),
            // Context-bound Vietnamese Bank Account (STK / số tài khoản / tài khoản ngân hàng)
            bank_card_or_acct: Regex::new(
                r"(?i)(?:stk|số tài khoản|so tai khoan|tài khoản ngân hàng|tk ngân hàng)[:\s#-]*(\d{8,19})\b",
            )
            .unwrap(),
            person_name_vn: Regex::new(&person_re).unwrap(),
        }
    })
}

struct CompiledCustomRule {
    meta: DlpCustomRule,
    regex: Regex,
}

/// Thread-safe Rust Edge DLP Engine synced with EvoNet-Studio policy.
pub struct EdgeDlpEngine {
    policy: RwLock<DlpPolicy>,
    compiled_custom: RwLock<Vec<CompiledCustomRule>>,
}

impl Default for EdgeDlpEngine {
    fn default() -> Self {
        Self::new(DlpPolicy::default())
    }
}

impl EdgeDlpEngine {
    pub fn new(policy: DlpPolicy) -> Self {
        let engine = Self {
            policy: RwLock::new(DlpPolicy::default()),
            compiled_custom: RwLock::new(Vec::new()),
        };
        engine.update_policy(policy);
        engine
    }

    pub fn get_policy(&self) -> DlpPolicy {
        self.policy.read().map(|p| p.clone()).unwrap_or_default()
    }

    pub fn update_policy(&self, policy: DlpPolicy) {
        let mut compiled = Vec::new();
        for rule in &policy.custom_rules {
            if !rule.enabled || rule.pattern.trim().is_empty() || rule.pattern.len() > 300 {
                continue;
            }
            let pat = if rule.is_regex {
                format!("(?i){}", rule.pattern.trim())
            } else {
                format!("(?i){}", regex::escape(rule.pattern.trim()))
            };
            if let Ok(re) = Regex::new(&pat) {
                compiled.push(CompiledCustomRule {
                    meta: rule.clone(),
                    regex: re,
                });
            }
        }
        if let Ok(mut guard) = self.policy.write() {
            *guard = policy;
        }
        if let Ok(mut guard) = self.compiled_custom.write() {
            *guard = compiled;
        }
    }

    /// Evaluate and optionally mask text according to Decree 13 & Enterprise Custom DLP rules.
    /// When `reversible` is true, masked values receive indexed placeholders and a local restore map.
    pub fn scan_and_mask(&self, raw_input: &str, reversible: bool) -> DlpScanResult {
        let policy = self.get_policy();
        let text = normalize_for_dlp(raw_input);
        if !policy.enabled || text.is_empty() {
            return DlpScanResult {
                has_violations: false,
                action: "allow".to_string(),
                total_matches: 0,
                sanitized_text: text,
                matches: Vec::new(),
                restore_vault: HashMap::new(),
            };
        }

        struct ScanState {
            overall_action: String,
            working: String,
            matches: Vec<DlpMatchItem>,
            restore_vault: HashMap<String, String>,
            token_seq: usize,
            reversible: bool,
        }

        impl ScanState {
            fn bump_action(&mut self, act: &str) {
                if action_rank(act) > action_rank(&self.overall_action) {
                    self.overall_action = act.to_string();
                }
            }

            fn apply_simple(
                &mut self,
                category: &str,
                rule_name: &str,
                re: &Regex,
                placeholder: &str,
                rule_action: &str,
            ) {
                let count = re.find_iter(&self.working).count();
                if count == 0 {
                    return;
                }
                self.bump_action(rule_action);
                self.matches.push(DlpMatchItem {
                    category: category.to_string(),
                    rule_name: rule_name.to_string(),
                    action: rule_action.to_string(),
                    count,
                    placeholder: placeholder.to_string(),
                });
                if rule_action == "mask" || rule_action == "block" {
                    let reversible = self.reversible;
                    let mut seq = self.token_seq;
                    let mut vault = std::mem::take(&mut self.restore_vault);
                    let replaced = re.replace_all(&self.working, |caps: &regex::Captures| {
                        let orig = caps.get(0).map(|m| m.as_str()).unwrap_or("");
                        if reversible {
                            seq += 1;
                            let tag = placeholder.trim_matches(|c| c == '<' || c == '>');
                            let tok = format!("<{}_{}>", tag, seq);
                            vault.insert(tok.clone(), orig.to_string());
                            tok
                        } else {
                            placeholder.to_string()
                        }
                    });
                    self.working = replaced.into_owned();
                    self.token_seq = seq;
                    self.restore_vault = vault;
                }
            }
        }

        let pats = builtin_patterns();
        let default_act = policy.default_action.to_ascii_lowercase();
        let mut st = ScanState {
            overall_action: "allow".to_string(),
            working: text,
            matches: Vec::new(),
            restore_vault: HashMap::new(),
            token_seq: 0,
            reversible,
        };

        // 1. Custom Enterprise Rules first (highest priority, may be "block")
        if let Ok(customs) = self.compiled_custom.read() {
            for cr in customs.iter() {
                st.apply_simple(
                    "custom_rule",
                    &cr.meta.name,
                    &cr.regex,
                    &cr.meta.replacement,
                    &cr.meta.action,
                );
            }
        }

        // 2. Built-in Decree 13 Vietnamese & International Categories
        let cats = &policy.builtin_categories;
        if cats.cccd_bank_secrets {
            st.apply_simple(
                "cccd_bank_secrets",
                "PEM Private Key",
                &pats.pem_private_key,
                "<PRIVATE_KEY>",
                &default_act,
            );
            st.apply_simple(
                "cccd_bank_secrets",
                "JWT Access Token",
                &pats.jwt_token,
                "<JWT_TOKEN>",
                &default_act,
            );
            st.apply_simple(
                "cccd_bank_secrets",
                "API Key / Secret Token",
                &pats.api_secret,
                "<SECRET_KEY>",
                &default_act,
            );
            st.apply_simple(
                "cccd_bank_secrets",
                "Số CCCD (12 chữ số - Nghị định 13)",
                &pats.cccd_12,
                "<CCCD_VN>",
                &default_act,
            );

            // Context-preserving replacement for MST & STK (keep label, mask number)
            for (rule_name, re, placeholder) in [
                ("Mã số thuế (MST)", &pats.mst_vn, "<MST_VN>"),
                ("Số tài khoản ngân hàng (STK)", &pats.bank_card_or_acct, "<BANK_ACCOUNT>"),
            ] {
                let count = re.find_iter(&st.working).count();
                if count > 0 {
                    st.bump_action(&default_act);
                    st.matches.push(DlpMatchItem {
                        category: "cccd_bank_secrets".to_string(),
                        rule_name: rule_name.to_string(),
                        action: default_act.clone(),
                        count,
                        placeholder: placeholder.to_string(),
                    });
                    if default_act == "mask" || default_act == "block" {
                        let mut seq = st.token_seq;
                        let mut vault = std::mem::take(&mut st.restore_vault);
                        let replaced = re.replace_all(&st.working, |caps: &regex::Captures| {
                            let full = caps.get(0).map(|m| m.as_str()).unwrap_or("");
                            let val = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                            let rep = if reversible {
                                seq += 1;
                                let tag = placeholder.trim_matches(|c| c == '<' || c == '>');
                                let tok = format!("<{}_{}>", tag, seq);
                                vault.insert(tok.clone(), val.to_string());
                                tok
                            } else {
                                placeholder.to_string()
                            };
                            full.replacen(val, &rep, 1)
                        });
                        st.working = replaced.into_owned();
                        st.token_seq = seq;
                        st.restore_vault = vault;
                    }
                }
            }
        }

        if cats.email {
            st.apply_simple(
                "email",
                "Địa chỉ Email",
                &pats.email,
                "<EMAIL_ADDRESS>",
                &default_act,
            );
        }
        if cats.ip_address {
            st.apply_simple(
                "ip_address",
                "Địa chỉ IP",
                &pats.ip_address,
                "<IP_ADDRESS>",
                &default_act,
            );
        }
        if cats.phone {
            st.apply_simple(
                "phone",
                "Số điện thoại Việt Nam",
                &pats.phone_vn,
                "<PHONE_NUMBER>",
                &default_act,
            );
            st.apply_simple(
                "phone",
                "Số điện thoại quốc tế",
                &pats.phone_intl,
                "<PHONE_NUMBER>",
                &default_act,
            );
        }
        if cats.person_name {
            let count = pats.person_name_vn.find_iter(&st.working).count();
            if count > 0 {
                st.bump_action(&default_act);
                st.matches.push(DlpMatchItem {
                    category: "person_name".to_string(),
                    rule_name: "Họ và tên cá nhân".to_string(),
                    action: default_act.clone(),
                    count,
                    placeholder: "<PERSON>".to_string(),
                });
                if default_act == "mask" || default_act == "block" {
                    let mut seq = st.token_seq;
                    let mut vault = std::mem::take(&mut st.restore_vault);
                    let replaced = pats
                        .person_name_vn
                        .replace_all(&st.working, |caps: &regex::Captures| {
                            let prefix = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                            let name = caps.get(2).map(|m| m.as_str()).unwrap_or("");
                            let rep = if reversible {
                                seq += 1;
                                let tok = format!("<PERSON_{}>", seq);
                                vault.insert(tok.clone(), name.to_string());
                                tok
                            } else {
                                "<PERSON>".to_string()
                            };
                            format!("{}{}", prefix, rep)
                        });
                    st.working = replaced.into_owned();
                    st.token_seq = seq;
                    st.restore_vault = vault;
                }
            }
        }

        let total_matches: usize = st.matches.iter().map(|m| m.count).sum();
        DlpScanResult {
            has_violations: total_matches > 0,
            action: st.overall_action,
            total_matches,
            sanitized_text: st.working,
            matches: st.matches,
            restore_vault: st.restore_vault,
        }
    }

    /// Restore locally-masked reversible placeholders in an assistant reply.
    pub fn restore_text(masked_reply: &str, vault: &HashMap<String, String>) -> String {
        let mut out = masked_reply.to_string();
        for (tok, orig) in vault {
            out = out.replace(tok, orig);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decree_13_vn_pii_masking_and_reversible_restore() {
        let dlp = EdgeDlpEngine::default();
        let raw = "Gửi anh Nguyễn Văn An, CCCD 001092012345, SĐT 0912345678, STK: 1903456789012, email an.nguyen@congty.vn";
        let res = dlp.scan_and_mask(raw, false);
        assert!(res.has_violations);
        assert_eq!(res.action, "mask");
        assert!(!res.sanitized_text.contains("001092012345"));
        assert!(!res.sanitized_text.contains("0912345678"));
        assert!(!res.sanitized_text.contains("1903456789012"));
        assert!(!res.sanitized_text.contains("an.nguyen@congty.vn"));
        assert!(res.sanitized_text.contains("<CCCD_VN>"));
        assert!(res.sanitized_text.contains("<PHONE_NUMBER>"));

        // Reversible mode
        let rev = dlp.scan_and_mask(raw, true);
        assert!(!rev.restore_vault.is_empty());
        let restored = EdgeDlpEngine::restore_text(&rev.sanitized_text, &rev.restore_vault);
        assert!(restored.contains("001092012345"));
        assert!(restored.contains("an.nguyen@congty.vn"));
    }

    #[test]
    fn test_custom_enterprise_block_rule() {
        let mut pol = DlpPolicy::default();
        pol.custom_rules.push(DlpCustomRule {
            id: "r1".to_string(),
            name: "Dự án Mật".to_string(),
            pattern: "PROJECT-APOLLO-VN".to_string(),
            is_regex: false,
            replacement: "<TOP_SECRET>".to_string(),
            action: "block".to_string(),
            enabled: true,
        });
        let dlp = EdgeDlpEngine::new(pol);
        let res = dlp.scan_and_mask("Tài liệu mật PROJECT-APOLLO-VN cần kiểm tra", false);
        assert_eq!(res.action, "block");
        assert!(!res.sanitized_text.contains("PROJECT-APOLLO-VN"));
    }

    #[test]
    fn test_p1_dlp_spaced_cccd_jwt_pem_and_bidi_evasion() {
        let dlp = EdgeDlpEngine::default();
        let jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkV2b05ldCJ9.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";
        let pem = concat!(
            "-----BEGIN ",
            "PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQCtestkeydata123456\n-----END ",
            "PRIVATE KEY-----"
        );
        let raw = format!(
            "CCCD có khoảng trắng: 079 203 001 234 và gạch nối 079-203-001-235 và bidi 001\u{202E}092\u{2066}012345\nToken: {}\nKey:\n{}",
            jwt, pem
        );
        let res = dlp.scan_and_mask(&raw, false);
        assert!(res.has_violations);
        assert!(!res.sanitized_text.contains("079 203 001 234"));
        assert!(!res.sanitized_text.contains("079-203-001-235"));
        assert!(!res.sanitized_text.contains("001092012345"));
        assert!(!res.sanitized_text.contains("eyJhbGci"));
        assert!(!res.sanitized_text.contains("BEGIN PRIVATE KEY"));
        assert!(res.sanitized_text.contains("<CCCD_VN>"));
        assert!(res.sanitized_text.contains("<JWT_TOKEN>"));
        assert!(res.sanitized_text.contains("<PRIVATE_KEY>"));
    }
}
