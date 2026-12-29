//! Post-Quantum Hybrid Cryptography & Encrypted Local Vault Layer for EvoNet Desktop.
//!
//! Bit-for-bit interoperable with:
//! - Python `vietnamese_ai.crypto.pqc` & `evonet_studio/core/pqc_hybrid.py` (OpenSSL 3.5+/4.1)
//! - Cloudflare Workers `src/crypto/pqc.ts` (`@noble/post-quantum` + WebCrypto)
//!
//! Implements 3 quantum-resistant security pillars:
//! 1. **Local SQLite Vault Encryption at Rest (`AES-256-GCM`)**:
//!    Per-profile 256-bit DEK stored in OS Keychain (with `0600` keyfile fallback) + zeroized in RAM;
//!    supports cryptographic erasure on Enterprise Remote Wipe.
//! 2. **Hybrid Post-Quantum E2EE Transport (`X25519 + ML-KEM-768 + HKDF-SHA256 + AES-256-GCM`, NIST FIPS 203)**:
//!    Protects Desktop <-> EvoNet-Studio Enterprise traffic against Harvest Now, Decrypt Later (HNDL).
//! 3. **Hybrid Post-Quantum Digital Signatures (`pqc-hybrid-v4`: `Ed25519 + ML-DSA-65`, NIST FIPS 204)**:
//!    Verifies Studio KEM bundles, GGUF/ONNX artifacts, Portal release manifests, and v4 Licenses/CRLs.

use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use ed25519_dalek::{Signature as EdSignature, Signer as _, SigningKey as EdSigningKey, Verifier as _, VerifyingKey as EdVerifyingKey};
use fips203::{
    ml_kem_768,
    traits::{Decaps, Encaps, KeyGen as KemKeyGen, SerDes as KemSerDes},
};
use fips204::{
    ml_dsa_65,
    traits::{KeyGen as DsaKeyGen, SerDes as DsaSerDes, Signer as DsaSigner, Verifier as DsaVerifier},
};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256, Sha512};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;
use x25519_dalek::{PublicKey as X25519PublicKey, StaticSecret as X25519StaticSecret};
use zeroize::Zeroizing;

pub const PQC_HYBRID_SCHEME: &str = "pqc-hybrid-v4";
pub const PQC_E2EE_ALG: &str = "X25519-MLKEM768-HKDF-SHA256-AES256GCM";

const ED25519_KEY_DOMAIN: &[u8] = b"evonet-ed25519-key-v3:";
const MLDSA65_KEY_DOMAIN: &[u8] = b"evonet-mldsa65-key-v4:";
const X25519_KEM_KEY_DOMAIN: &[u8] = b"evonet-x25519-kem-v1:";
const MLKEM768_KEM_KEY_DOMAIN: &[u8] = b"evonet-mlkem768-kem-v1:";

const HYBRID_KEM_SALT_DOMAIN: &[u8] = b"evonet-hybrid-kem-v1:";
const HYBRID_KEM_HKDF_INFO: &[u8] = b"evonet-pqc-e2ee-aes256gcm-v1";

const ENC_PREFIX: &str = "enc:v1:";

#[derive(Debug, Error)]
pub enum PqcError {
    #[error("PQC cryptographic error: {0}")]
    Crypto(String),
    #[error("PQC verification failed: {0}")]
    Verification(String),
    #[error("PQC IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("PQC JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Canonical JSON serialization with recursively sorted object keys and no extra whitespace,
/// bit-for-bit identical to Python `json.dumps(..., sort_keys=True, separators=(",", ":"), ensure_ascii=False)`
/// and TypeScript `canonicalJson(...)`.
pub fn canonical_json_string(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null
        | serde_json::Value::Bool(_)
        | serde_json::Value::Number(_)
        | serde_json::Value::String(_) => serde_json::to_string(value).unwrap_or_else(|_| "null".to_string()),
        serde_json::Value::Array(arr) => {
            let parts: Vec<String> = arr.iter().map(canonical_json_string).collect();
            format!("[{}]", parts.join(","))
        }
        serde_json::Value::Object(map) => {
            let sorted: BTreeMap<&String, &serde_json::Value> = map.iter().collect();
            let parts: Vec<String> = sorted
                .into_iter()
                .map(|(k, v)| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(k).unwrap_or_else(|_| "\"\"".to_string()),
                        canonical_json_string(v)
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}

fn domain_prefix(envelope_type: &str) -> Result<&'static [u8], PqcError> {
    match envelope_type {
        "license" => Ok(b"evonet-license-pqc-hybrid-v4:"),
        "crl" => Ok(b"evonet-crl-pqc-hybrid-v4:"),
        "artifact" => Ok(b"evonet-artifact-pqc-hybrid-v4:"),
        "poi" => Ok(b"evonet-poi-pqc-hybrid-v4:"),
        other => Err(PqcError::Verification(format!(
            "Unsupported PQC envelope_type '{}'",
            other
        ))),
    }
}

fn signing_message(payload: &serde_json::Value, envelope_type: &str) -> Result<Vec<u8>, PqcError> {
    let prefix = domain_prefix(envelope_type)?;
    let canon = canonical_json_string(payload);
    let mut msg = Vec::with_capacity(prefix.len() + canon.len());
    msg.extend_from_slice(prefix);
    msg.extend_from_slice(canon.as_bytes());
    Ok(msg)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PqcHybridSignatureBlock {
    pub ed25519_sig: String,
    pub ed25519_pub: String,
    pub mldsa65_sig: String,
    pub mldsa65_pub: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PqcHybridEnvelope {
    pub version: u32,
    pub scheme: String,
    #[serde(default)]
    pub algorithms: Vec<String>,
    pub envelope_type: String,
    pub payload: serde_json::Value,
    pub signature: PqcHybridSignatureBlock,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PqcHybridPublicKeyBundle {
    #[serde(default = "default_pqc_scheme")]
    pub scheme: String,
    pub ed25519_pub: String,
    pub mldsa65_pub: String,
    #[serde(default)]
    pub mldsa65_fingerprint_sha256: String,
}

fn default_pqc_scheme() -> String {
    PQC_HYBRID_SCHEME.to_string()
}

/// Derive deterministic `Ed25519 + ML-DSA-65` signing keys from a master secret (matches Python & JS Portal).
pub fn derive_pqc_hybrid_public_keys(secret: &str) -> PqcHybridPublicKeyBundle {
    let mut ed_hasher = Sha256::new();
    ed_hasher.update(ED25519_KEY_DOMAIN);
    ed_hasher.update(secret.as_bytes());
    let ed_seed = Zeroizing::new(<[u8; 32]>::from(ed_hasher.finalize()));
    let ed_sk = EdSigningKey::from_bytes(&ed_seed);
    let ed_pub_hex = hex::encode(ed_sk.verifying_key().to_bytes());

    let mut ml_hasher = Sha256::new();
    ml_hasher.update(MLDSA65_KEY_DOMAIN);
    ml_hasher.update(secret.as_bytes());
    let ml_seed = Zeroizing::new(<[u8; 32]>::from(ml_hasher.finalize()));
    let (ml_pk, _ml_sk) = ml_dsa_65::KG::keygen_from_seed(&ml_seed);
    let ml_pk_bytes = ml_pk.into_bytes();
    let fp = hex::encode(Sha256::digest(ml_pk_bytes))[..16].to_string();

    PqcHybridPublicKeyBundle {
        scheme: PQC_HYBRID_SCHEME.to_string(),
        ed25519_pub: ed_pub_hex,
        mldsa65_pub: B64.encode(ml_pk_bytes),
        mldsa65_fingerprint_sha256: fp,
    }
}

/// Sign a JSON payload with Hybrid `Ed25519 + ML-DSA-65` (`pqc-hybrid-v4`).
pub fn sign_pqc_hybrid_envelope(
    secret: &str,
    payload: serde_json::Value,
    envelope_type: &str,
) -> Result<PqcHybridEnvelope, PqcError> {
    let msg = signing_message(&payload, envelope_type)?;

    let mut ed_hasher = Sha256::new();
    ed_hasher.update(ED25519_KEY_DOMAIN);
    ed_hasher.update(secret.as_bytes());
    let ed_seed = Zeroizing::new(<[u8; 32]>::from(ed_hasher.finalize()));
    let ed_sk = EdSigningKey::from_bytes(&ed_seed);
    let ed_pub_hex = hex::encode(ed_sk.verifying_key().to_bytes());
    let ed_sig_hex = hex::encode(ed_sk.sign(&msg).to_bytes());

    let mut ml_hasher = Sha256::new();
    ml_hasher.update(MLDSA65_KEY_DOMAIN);
    ml_hasher.update(secret.as_bytes());
    let ml_seed = Zeroizing::new(<[u8; 32]>::from(ml_hasher.finalize()));
    let (ml_pk, ml_sk) = ml_dsa_65::KG::keygen_from_seed(&ml_seed);
    let ml_sig = ml_sk
        .try_sign(&msg, &[])
        .map_err(|e| PqcError::Crypto(format!("ML-DSA-65 sign failed: {}", e)))?;

    Ok(PqcHybridEnvelope {
        version: 4,
        scheme: PQC_HYBRID_SCHEME.to_string(),
        algorithms: vec!["Ed25519".to_string(), "ML-DSA-65".to_string()],
        envelope_type: envelope_type.to_string(),
        payload,
        signature: PqcHybridSignatureBlock {
            ed25519_sig: ed_sig_hex,
            ed25519_pub: ed_pub_hex,
            mldsa65_sig: B64.encode(ml_sig),
            mldsa65_pub: B64.encode(ml_pk.into_bytes()),
        },
    })
}

/// Verify a `pqc-hybrid-v4` envelope strictly: BOTH `Ed25519` AND `ML-DSA-65` signatures MUST verify!
pub fn verify_pqc_hybrid_envelope(
    envelope: &PqcHybridEnvelope,
    expected_ed25519_pub_hex: &str,
    expected_mldsa65_pub_b64: &str,
    expected_envelope_type: &str,
) -> Result<(), PqcError> {
    if envelope.scheme != PQC_HYBRID_SCHEME {
        return Err(PqcError::Verification(format!(
            "Unexpected PQC scheme '{}'",
            envelope.scheme
        )));
    }
    if envelope.envelope_type != expected_envelope_type {
        return Err(PqcError::Verification(format!(
            "PQC domain separation violation: expected '{}', got '{}'",
            expected_envelope_type, envelope.envelope_type
        )));
    }

    let got_ed_pub = envelope.signature.ed25519_pub.trim().to_ascii_lowercase();
    let exp_ed_pub = expected_ed25519_pub_hex.trim().to_ascii_lowercase();
    if exp_ed_pub.len() != 64 || got_ed_pub != exp_ed_pub {
        return Err(PqcError::Verification(
            "Ed25519 public key mismatch in pqc-hybrid-v4 envelope".to_string(),
        ));
    }

    let got_ml_pub = B64
        .decode(envelope.signature.mldsa65_pub.trim())
        .map_err(|e| PqcError::Verification(format!("Invalid ML-DSA-65 pub base64: {}", e)))?;
    let exp_ml_pub = B64
        .decode(expected_mldsa65_pub_b64.trim())
        .map_err(|e| PqcError::Verification(format!("Invalid expected ML-DSA-65 pub base64: {}", e)))?;
    if got_ml_pub.len() != 1952 || got_ml_pub != exp_ml_pub {
        return Err(PqcError::Verification(
            "ML-DSA-65 public key mismatch in pqc-hybrid-v4 envelope".to_string(),
        ));
    }

    let ed_pub_bytes: [u8; 32] = hex::decode(&got_ed_pub)
        .map_err(|e| PqcError::Verification(format!("Invalid Ed25519 pub hex: {}", e)))?
        .try_into()
        .map_err(|_| PqcError::Verification("Invalid Ed25519 pub length".to_string()))?;
    let ed_sig_bytes: [u8; 64] = hex::decode(envelope.signature.ed25519_sig.trim())
        .map_err(|e| PqcError::Verification(format!("Invalid Ed25519 sig hex: {}", e)))?
        .try_into()
        .map_err(|_| PqcError::Verification("Invalid Ed25519 sig length".to_string()))?;

    let ml_pub_arr: [u8; 1952] = got_ml_pub
        .try_into()
        .map_err(|_| PqcError::Verification("Invalid ML-DSA-65 pub length".to_string()))?;
    let ml_sig_arr: [u8; 3309] = B64
        .decode(envelope.signature.mldsa65_sig.trim())
        .map_err(|e| PqcError::Verification(format!("Invalid ML-DSA-65 sig base64: {}", e)))?
        .try_into()
        .map_err(|_| PqcError::Verification("Invalid ML-DSA-65 sig length".to_string()))?;

    let msg = signing_message(&envelope.payload, expected_envelope_type)?;

    let ed_vk = EdVerifyingKey::from_bytes(&ed_pub_bytes)
        .map_err(|e| PqcError::Verification(format!("Malformed Ed25519 pubkey: {}", e)))?;
    let ed_sig = EdSignature::from_bytes(&ed_sig_bytes);
    ed_vk
        .verify(&msg, &ed_sig)
        .map_err(|e| PqcError::Verification(format!("Ed25519 signature invalid: {}", e)))?;

    let ml_pk = ml_dsa_65::PublicKey::try_from_bytes(ml_pub_arr)
        .map_err(|e| PqcError::Verification(format!("Malformed ML-DSA-65 pubkey: {}", e)))?;
    if !ml_pk.verify(&msg, &ml_sig_arr, &[]) {
        return Err(PqcError::Verification(
            "ML-DSA-65 post-quantum signature invalid".to_string(),
        ));
    }

    Ok(())
}

// =============================================================================
// Hybrid KEM + AES-256-GCM E2EE (`X25519 + ML-KEM-768 + HKDF-SHA256 + AES-256-GCM`)
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PqcKemPublicBundle {
    pub key_id: String,
    pub alg: String,
    pub x25519_pub_b64: String,
    pub mlkem768_pub_b64: String,
    #[serde(default)]
    pub fingerprint_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerPqcKemDocument {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub fips_203_mlkem768: bool,
    #[serde(default)]
    pub fips_204_mldsa65: bool,
    #[serde(default)]
    pub scheme: String,
    #[serde(default)]
    pub e2ee_alg: String,
    #[serde(default)]
    pub kem: Option<PqcKemPublicBundle>,
    #[serde(default)]
    pub signing_public_key: Option<PqcHybridPublicKeyBundle>,
    #[serde(default)]
    pub signed_kem_bundle: Option<PqcHybridEnvelope>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PqcE2eeEnvelope {
    pub version: u32,
    pub alg: String,
    pub key_id: String,
    pub ephemeral_x25519_pk: String,
    pub mlkem768_ct: String,
    pub nonce: String,
    pub aad: String,
    pub ciphertext: String,
}

pub struct HybridKemKeypair {
    pub key_id: String,
    x25519_sk: X25519StaticSecret,
    x25519_pk_raw: [u8; 32],
    mlkem_dk: ml_kem_768::DecapsKey,
    mlkem_ek_raw: [u8; 1184],
}

impl HybridKemKeypair {
    pub fn generate() -> Result<Self, PqcError> {
        let mut x_seed = Zeroizing::new([0u8; 32]);
        rand::rngs::OsRng.fill_bytes(x_seed.as_mut());
        let x25519_sk = X25519StaticSecret::from(*x_seed);
        let x25519_pk_raw = X25519PublicKey::from(&x25519_sk).to_bytes();

        let (ek, dk) = ml_kem_768::KG::try_keygen()
            .map_err(|e| PqcError::Crypto(format!("ML-KEM-768 keygen failed: {}", e)))?;
        let mlkem_ek_raw = ek.into_bytes();

        let mut h = Sha256::new();
        h.update(x25519_pk_raw);
        h.update(mlkem_ek_raw);
        let kid = format!("pqc-kem-{}", &hex::encode(h.finalize())[..12]);

        Ok(Self {
            key_id: kid,
            x25519_sk,
            x25519_pk_raw,
            mlkem_dk: dk,
            mlkem_ek_raw,
        })
    }

    pub fn from_seed(seed_secret: &str) -> Self {
        let mut x_h = Sha256::new();
        x_h.update(X25519_KEM_KEY_DOMAIN);
        x_h.update(seed_secret.as_bytes());
        let x_seed = Zeroizing::new(<[u8; 32]>::from(x_h.finalize()));
        let x25519_sk = X25519StaticSecret::from(*x_seed);
        let x25519_pk_raw = X25519PublicKey::from(&x25519_sk).to_bytes();

        let mut m_h = Sha512::new();
        m_h.update(MLKEM768_KEM_KEY_DOMAIN);
        m_h.update(seed_secret.as_bytes());
        let m_seed = Zeroizing::new(<[u8; 64]>::from(m_h.finalize()));
        let mut d = Zeroizing::new([0u8; 32]);
        let mut z = Zeroizing::new([0u8; 32]);
        d.copy_from_slice(&m_seed[..32]);
        z.copy_from_slice(&m_seed[32..]);
        let (ek, dk) = ml_kem_768::KG::keygen_from_seed(*d, *z);
        let mlkem_ek_raw = ek.into_bytes();

        let mut h = Sha256::new();
        h.update(x25519_pk_raw);
        h.update(mlkem_ek_raw);
        let kid = format!("pqc-kem-{}", &hex::encode(h.finalize())[..12]);

        Self {
            key_id: kid,
            x25519_sk,
            x25519_pk_raw,
            mlkem_dk: dk,
            mlkem_ek_raw,
        }
    }

    pub fn public_bundle(&self) -> PqcKemPublicBundle {
        let mut h = Sha256::new();
        h.update(self.x25519_pk_raw);
        h.update(self.mlkem_ek_raw);
        PqcKemPublicBundle {
            key_id: self.key_id.clone(),
            alg: PQC_E2EE_ALG.to_string(),
            x25519_pub_b64: B64.encode(self.x25519_pk_raw),
            mlkem768_pub_b64: B64.encode(self.mlkem_ek_raw),
            fingerprint_sha256: hex::encode(h.finalize())[..16].to_string(),
        }
    }

    pub fn open_bytes(
        &self,
        envelope: &PqcE2eeEnvelope,
        expected_aad: Option<&str>,
    ) -> Result<Vec<u8>, PqcError> {
        if envelope.alg != PQC_E2EE_ALG {
            return Err(PqcError::Crypto(format!(
                "Unsupported PQC E2EE alg '{}'",
                envelope.alg
            )));
        }
        if let Some(exp) = expected_aad {
            if envelope.aad != exp {
                return Err(PqcError::Verification("PQC envelope AAD mismatch".to_string()));
            }
        }
        let eph_x_raw: [u8; 32] = B64
            .decode(envelope.ephemeral_x25519_pk.trim())
            .map_err(|e| PqcError::Crypto(e.to_string()))?
            .try_into()
            .map_err(|_| PqcError::Crypto("Invalid ephemeral X25519 pubkey length".to_string()))?;
        let kem_ct_raw: [u8; 1088] = B64
            .decode(envelope.mlkem768_ct.trim())
            .map_err(|e| PqcError::Crypto(e.to_string()))?
            .try_into()
            .map_err(|_| PqcError::Crypto("Invalid ML-KEM-768 ciphertext length".to_string()))?;
        let nonce_raw: [u8; 12] = B64
            .decode(envelope.nonce.trim())
            .map_err(|e| PqcError::Crypto(e.to_string()))?
            .try_into()
            .map_err(|_| PqcError::Crypto("Invalid AES-GCM nonce length".to_string()))?;
        let ct_and_tag = B64
            .decode(envelope.ciphertext.trim())
            .map_err(|e| PqcError::Crypto(e.to_string()))?;

        let ss_x25519 = self.x25519_sk.diffie_hellman(&X25519PublicKey::from(eph_x_raw));
        if !ss_x25519.was_contributory() {
            return Err(PqcError::Verification(
                "Rejected non-contributory low-order X25519 ephemeral public key".to_string(),
            ));
        }
        let ct = ml_kem_768::CipherText::try_from_bytes(kem_ct_raw)
            .map_err(|e| PqcError::Crypto(format!("Malformed ML-KEM-768 ct: {}", e)))?;
        let ss_mlkem = self
            .mlkem_dk
            .try_decaps(&ct)
            .map_err(|e| PqcError::Crypto(format!("ML-KEM-768 decaps failed: {}", e)))?;

        let aead_key = derive_hybrid_aead_key(
            &ss_mlkem.into_bytes(),
            ss_x25519.as_bytes(),
            &kem_ct_raw,
            &eph_x_raw,
            &self.x25519_pk_raw,
        )?;
        let cipher = Aes256Gcm::new_from_slice(aead_key.as_ref())
            .map_err(|e| PqcError::Crypto(e.to_string()))?;
        cipher
            .decrypt(
                Nonce::from_slice(&nonce_raw),
                Payload {
                    msg: &ct_and_tag,
                    aad: envelope.aad.as_bytes(),
                },
            )
            .map_err(|_| PqcError::Verification("PQC AES-256-GCM authentication failed".to_string()))
    }

    pub fn open_json(
        &self,
        envelope: &PqcE2eeEnvelope,
        expected_aad: Option<&str>,
    ) -> Result<serde_json::Value, PqcError> {
        let pt = self.open_bytes(envelope, expected_aad)?;
        Ok(serde_json::from_slice(&pt)?)
    }
}

fn derive_hybrid_aead_key(
    ss_mlkem: &[u8; 32],
    ss_x25519: &[u8; 32],
    kem_ct: &[u8; 1088],
    eph_x25519_pk: &[u8; 32],
    recipient_x25519_pk: &[u8; 32],
) -> Result<Zeroizing<[u8; 32]>, PqcError> {
    let mut ikm = Zeroizing::new([0u8; 64]);
    ikm[..32].copy_from_slice(ss_mlkem);
    ikm[32..].copy_from_slice(ss_x25519);

    let mut salt_hasher = Sha256::new();
    salt_hasher.update(HYBRID_KEM_SALT_DOMAIN);
    salt_hasher.update(kem_ct);
    salt_hasher.update(eph_x25519_pk);
    salt_hasher.update(recipient_x25519_pk);
    let salt: [u8; 32] = salt_hasher.finalize().into();

    let hk = Hkdf::<Sha256>::new(Some(&salt), ikm.as_ref());
    let mut out = Zeroizing::new([0u8; 32]);
    hk.expand(HYBRID_KEM_HKDF_INFO, out.as_mut())
        .map_err(|e| PqcError::Crypto(format!("HKDF-SHA256 expand failed: {}", e)))?;
    Ok(out)
}

pub fn pqc_seal_bytes(
    plaintext: &[u8],
    recipient_x25519_pub_b64: &str,
    recipient_mlkem768_pub_b64: &str,
    key_id: &str,
    aad: &str,
) -> Result<PqcE2eeEnvelope, PqcError> {
    let rec_x_raw: [u8; 32] = B64
        .decode(recipient_x25519_pub_b64.trim())
        .map_err(|e| PqcError::Crypto(e.to_string()))?
        .try_into()
        .map_err(|_| PqcError::Crypto("Invalid recipient X25519 pubkey length".to_string()))?;
    let rec_ml_raw: [u8; 1184] = B64
        .decode(recipient_mlkem768_pub_b64.trim())
        .map_err(|e| PqcError::Crypto(e.to_string()))?
        .try_into()
        .map_err(|_| PqcError::Crypto("Invalid recipient ML-KEM-768 pubkey length".to_string()))?;

    let mut eph_seed = Zeroizing::new([0u8; 32]);
    rand::rngs::OsRng.fill_bytes(eph_seed.as_mut());
    let eph_sk = X25519StaticSecret::from(*eph_seed);
    let eph_pk_raw = X25519PublicKey::from(&eph_sk).to_bytes();
    let ss_x25519 = eph_sk.diffie_hellman(&X25519PublicKey::from(rec_x_raw));
    if !ss_x25519.was_contributory() {
        return Err(PqcError::Crypto(
            "Rejected non-contributory low-order recipient X25519 public key".to_string(),
        ));
    }

    let ek = ml_kem_768::EncapsKey::try_from_bytes(rec_ml_raw)
        .map_err(|e| PqcError::Crypto(format!("Malformed ML-KEM-768 pubkey: {}", e)))?;
    let (ss_mlkem, ct) = ek
        .try_encaps()
        .map_err(|e| PqcError::Crypto(format!("ML-KEM-768 encaps failed: {}", e)))?;
    let kem_ct_raw = ct.into_bytes();

    let aead_key = derive_hybrid_aead_key(
        &ss_mlkem.into_bytes(),
        ss_x25519.as_bytes(),
        &kem_ct_raw,
        &eph_pk_raw,
        &rec_x_raw,
    )?;

    let mut nonce_raw = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce_raw);
    let cipher = Aes256Gcm::new_from_slice(aead_key.as_ref())
        .map_err(|e| PqcError::Crypto(e.to_string()))?;
    let ct_and_tag = cipher
        .encrypt(
            Nonce::from_slice(&nonce_raw),
            Payload {
                msg: plaintext,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|e| PqcError::Crypto(format!("AES-256-GCM encrypt failed: {}", e)))?;

    Ok(PqcE2eeEnvelope {
        version: 1,
        alg: PQC_E2EE_ALG.to_string(),
        key_id: key_id.to_string(),
        ephemeral_x25519_pk: B64.encode(eph_pk_raw),
        mlkem768_ct: B64.encode(kem_ct_raw),
        nonce: B64.encode(nonce_raw),
        aad: aad.to_string(),
        ciphertext: B64.encode(ct_and_tag),
    })
}

pub fn pqc_seal_json<T: Serialize>(
    data: &T,
    recipient_x25519_pub_b64: &str,
    recipient_mlkem768_pub_b64: &str,
    key_id: &str,
    aad: &str,
) -> Result<PqcE2eeEnvelope, PqcError> {
    let raw = serde_json::to_vec(data)?;
    pqc_seal_bytes(&raw, recipient_x25519_pub_b64, recipient_mlkem768_pub_b64, key_id, aad)
}

// =============================================================================
// Local Profile AES-256-GCM Data-at-Rest Vault Cipher (Quantum-Resistant 128-bit)
// =============================================================================

/// Per-profile AES-256-GCM cipher protecting SQLite messages, DPO corrections, and document chunks at rest.
/// Destroying the DEK on Enterprise Remote Wipe performs instant cryptographic erasure.
pub struct LocalVaultCipher {
    profile_id: String,
    key_file: PathBuf,
    key: Zeroizing<[u8; 32]>,
}

impl LocalVaultCipher {
    fn write_keyfile_atomic_0600(profile_dir: &Path, key_file: &Path, encoded: &str) -> Result<(), PqcError> {
        use std::io::Write as _;
        let tmp_name = format!(".vault.dek.tmp.{}", uuid::Uuid::new_v4().simple());
        let tmp_path = profile_dir.join(tmp_name);
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp_path)?;
        if let Err(e) = f.write_all(encoded.as_bytes()).and_then(|_| f.sync_all()) {
            drop(f);
            let _ = fs::remove_file(&tmp_path);
            return Err(PqcError::Io(e));
        }
        drop(f);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600));
        }
        if let Err(e) = fs::rename(&tmp_path, key_file) {
            let _ = fs::remove_file(&tmp_path);
            return Err(PqcError::Io(e));
        }
        Ok(())
    }

    pub fn open_or_create(profile_dir: &Path, profile_id: &str) -> Result<Self, PqcError> {
        fs::create_dir_all(profile_dir)?;
        let key_file = profile_dir.join(".vault.dek");

        #[cfg(feature = "os-keychain")]
        if let Ok(entry) = keyring::Entry::new("vn.evonet.desktop.vault", profile_id) {
            if let Ok(b64) = entry.get_password() {
                let b64 = Zeroizing::new(b64);
                if let Ok(raw) = B64.decode(b64.trim()) {
                    let raw = Zeroizing::new(raw);
                    if raw.len() == 32 {
                        let mut k = Zeroizing::new([0u8; 32]);
                        k.copy_from_slice(&raw);
                        return Ok(Self {
                            profile_id: profile_id.to_string(),
                            key_file,
                            key: k,
                        });
                    }
                }
            }
        }

        if key_file.is_file() {
            let txt = Zeroizing::new(fs::read_to_string(&key_file)?);
            let raw = Zeroizing::new(
                B64.decode(txt.trim())
                    .map_err(|e| PqcError::Crypto(format!("Corrupted local vault keyfile: {}", e)))?,
            );
            if raw.len() == 32 {
                let mut k = Zeroizing::new([0u8; 32]);
                k.copy_from_slice(&raw);
                return Ok(Self {
                    profile_id: profile_id.to_string(),
                    key_file,
                    key: k,
                });
            }
        }

        // Fail-closed: if evonet.db ALREADY exists on disk, NEVER silently generate a brand-new DEK
        // (doing so when OS Keychain is temporarily locked would permanently destroy access to encrypted user data!).
        if profile_dir.join("evonet.db").is_file() {
            return Err(PqcError::Crypto(format!(
                "Existing encrypted vault database detected for '{}' but vault DEK could not be loaded from OS Keychain or keyfile. Unlock Keychain instead of overwriting the vault key.",
                profile_id
            )));
        }

        let mut fresh = Zeroizing::new([0u8; 32]);
        rand::rngs::OsRng.fill_bytes(fresh.as_mut());
        let encoded = Zeroizing::new(B64.encode(fresh.as_ref()));

        // P0-1: Always round-trip verify OS Keychain persistence before trusting it;
        // if keychain fails or doesn't persist (e.g. headless Linux without D-Bus Secret Service),
        // atomically fall back to a 0o600 `.vault.dek` file so launch #2 never crash-loops!
        #[cfg(feature = "os-keychain")]
        let stored_in_keychain = keyring::Entry::new("vn.evonet.desktop.vault", profile_id)
            .ok()
            .map(|e| {
                if e.set_password(encoded.as_str()).is_err() {
                    return false;
                }
                e.get_password()
                    .map(|v| {
                        let v = Zeroizing::new(v);
                        v.as_str() == encoded.as_str()
                    })
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        #[cfg(not(feature = "os-keychain"))]
        let stored_in_keychain = false;

        if !stored_in_keychain {
            Self::write_keyfile_atomic_0600(profile_dir, &key_file, encoded.as_str())?;
        }

        Ok(Self {
            profile_id: profile_id.to_string(),
            key_file,
            key: fresh,
        })
    }

    /// Cryptographic erasure: destroy the profile's 256-bit DEK from OS Keychain & overwrite keyfile.
    #[allow(unused_variables)]
    pub fn destroy_key(profile_dir: &Path, profile_id: &str) {
        #[cfg(feature = "os-keychain")]
        if let Ok(entry) = keyring::Entry::new("vn.evonet.desktop.vault", profile_id) {
            let _ = entry.delete_credential();
        }
        let key_file = profile_dir.join(".vault.dek");
        if key_file.is_file() {
            let _ = fs::write(&key_file, vec![0u8; 64]);
            let _ = fs::remove_file(&key_file);
        }
    }

    pub fn profile_id(&self) -> &str {
        &self.profile_id
    }

    pub fn key_file(&self) -> &Path {
        &self.key_file
    }

    pub fn encrypt_text(&self, plaintext: &str, aad: &str) -> Result<String, PqcError> {
        let mut nonce_raw = [0u8; 12];
        rand::rngs::OsRng.fill_bytes(&mut nonce_raw);
        let cipher = Aes256Gcm::new_from_slice(self.key.as_ref())
            .map_err(|e| PqcError::Crypto(e.to_string()))?;
        let ct = cipher
            .encrypt(
                Nonce::from_slice(&nonce_raw),
                Payload {
                    msg: plaintext.as_bytes(),
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|e| PqcError::Crypto(format!("Vault encrypt failed: {}", e)))?;
        Ok(format!("{}{}:{}", ENC_PREFIX, B64.encode(nonce_raw), B64.encode(ct)))
    }

    /// Transparently decrypts `enc:v1:...` rows, while remaining backward-compatible with pre-PQC plaintext rows.
    pub fn decrypt_text(&self, stored: &str, aad: &str) -> String {
        let Some(rest) = stored.strip_prefix(ENC_PREFIX) else {
            return stored.to_string();
        };
        let Some((nonce_b64, ct_b64)) = rest.split_once(':') else {
            return stored.to_string();
        };
        let (Ok(nonce_bytes), Ok(ct_bytes)) = (B64.decode(nonce_b64), B64.decode(ct_b64)) else {
            return stored.to_string();
        };
        if nonce_bytes.len() != 12 {
            return stored.to_string();
        }
        let Ok(cipher) = Aes256Gcm::new_from_slice(self.key.as_ref()) else {
            return stored.to_string();
        };
        match cipher.decrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &ct_bytes,
                aad: aad.as_bytes(),
            },
        ) {
            Ok(pt) => String::from_utf8(pt).unwrap_or_else(|_| stored.to_string()),
            Err(_) => "[🔒 Dữ liệu mã hóa không thể giải mã — sai khóa Vault]".to_string(),
        }
    }

    /// Strict fail-closed decryption for security-critical vault entries (PQC pins, tokens, offline TTL).
    /// Rejects missing `enc:v1:` prefix, malformed encodings, wrong AAD, or authentication tag failures.
    pub fn decrypt_text_strict(&self, stored: &str, aad: &str) -> Result<String, PqcError> {
        let rest = stored.strip_prefix(ENC_PREFIX).ok_or_else(|| {
            PqcError::Verification("Missing required 'enc:v1:' vault ciphertext prefix (fail-closed)".to_string())
        })?;
        let (nonce_b64, ct_b64) = rest
            .split_once(':')
            .ok_or_else(|| PqcError::Verification("Malformed vault ciphertext framing".to_string()))?;
        let nonce_bytes = B64
            .decode(nonce_b64)
            .map_err(|e| PqcError::Verification(format!("Invalid vault nonce base64: {}", e)))?;
        let ct_bytes = B64
            .decode(ct_b64)
            .map_err(|e| PqcError::Verification(format!("Invalid vault ciphertext base64: {}", e)))?;
        if nonce_bytes.len() != 12 {
            return Err(PqcError::Verification("Invalid vault AES-GCM nonce length".to_string()));
        }
        let cipher = Aes256Gcm::new_from_slice(self.key.as_ref())
            .map_err(|e| PqcError::Crypto(e.to_string()))?;
        let pt = cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &ct_bytes,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| PqcError::Verification("Vault AES-256-GCM authentication failed".to_string()))?;
        String::from_utf8(pt)
            .map_err(|e| PqcError::Verification(format!("Vault decrypted bytes are not valid UTF-8: {}", e)))
    }

    pub fn is_encrypted(stored: &str) -> bool {
        stored.starts_with(ENC_PREFIX)
    }

    /// Keyed HMAC-SHA256 Blind-Index Tokenization for SQLite FTS5 Searchable Encryption.
    /// Converts folded Vietnamese words into irreversible per-vault keyed tokens (`t<16hex>`)
    /// so SQLite FTS5 BM25 works with ZERO plaintext words ever written to `evonet.db`!
    pub fn blind_index_tokens(&self, folded_text: &str) -> Vec<String> {
        let hk = Hkdf::<Sha256>::new(Some(b"evonet-fts5-salt-v1"), self.key.as_ref());
        let mut fts_key = Zeroizing::new([0u8; 32]);
        let _ = hk.expand(b"evonet-local-fts5-blind-index-v1", fts_key.as_mut());

        folded_text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() >= 2)
            .map(|w| {
                let lower = w.to_ascii_lowercase();
                let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(fts_key.as_ref())
                    .expect("HMAC-SHA256 accepts 32-byte key");
                mac.update(lower.as_bytes());
                let digest = mac.finalize().into_bytes();
                format!("t{}", &hex::encode(digest)[..16])
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_fips203_and_fips204_cross_language_kat_vectors() {
        // Exact match against Python `cryptography 51.0` (OpenSSL 4.1.1) and JS `@noble/post-quantum`:
        let seed32: [u8; 32] = std::array::from_fn(|i| i as u8);
        let (ml_pk, _) = ml_dsa_65::KG::keygen_from_seed(&seed32);
        let ml_pk_bytes = ml_pk.into_bytes();
        assert_eq!(ml_pk_bytes.len(), 1952);
        assert_eq!(hex::encode(&ml_pk_bytes[..8]), "48683d91978e31eb");

        let d: [u8; 32] = std::array::from_fn(|i| i as u8);
        let z: [u8; 32] = std::array::from_fn(|i| (i + 32) as u8);
        let (kem_ek, _kem_dk) = ml_kem_768::KG::keygen_from_seed(d, z);
        let kem_ek_bytes = kem_ek.into_bytes();
        assert_eq!(kem_ek_bytes.len(), 1184);
        assert_eq!(hex::encode(&kem_ek_bytes[..8]), "298aa10d423c8dda");
    }

    #[test]
    fn test_pqc_hybrid_v4_sign_verify_and_tamper_rejection() {
        let secret = "EVONET_PQC_RUST_TEST_2026";
        let pubs = derive_pqc_hybrid_public_keys(secret);
        let payload = serde_json::json!({
            "artifact_id": "qwen2.5-7b-vi-q4.gguf",
            "kind": "gguf",
            "sha256": "a".repeat(64),
            "size_bytes": 123456
        });
        let env = sign_pqc_hybrid_envelope(secret, payload, "artifact").unwrap();
        assert!(verify_pqc_hybrid_envelope(&env, &pubs.ed25519_pub, &pubs.mldsa65_pub, "artifact").is_ok());

        // Cross-domain must fail
        assert!(verify_pqc_hybrid_envelope(&env, &pubs.ed25519_pub, &pubs.mldsa65_pub, "license").is_err());

        // Tampering ML-DSA-65 alone must fail
        let mut bad_ml = env.clone();
        let mut ml_raw = B64.decode(&bad_ml.signature.mldsa65_sig).unwrap();
        ml_raw[0] ^= 0xFF;
        bad_ml.signature.mldsa65_sig = B64.encode(ml_raw);
        assert!(verify_pqc_hybrid_envelope(&bad_ml, &pubs.ed25519_pub, &pubs.mldsa65_pub, "artifact").is_err());
    }

    #[test]
    fn test_hybrid_kem_e2ee_and_aes256_local_vault() {
        let server = HybridKemKeypair::from_seed("evonet-kem-seed");
        let pub_b = server.public_bundle();
        let sealed = pqc_seal_json(
            &serde_json::json!({"msg": "Hợp đồng mật Nghị định 13"}),
            &pub_b.x25519_pub_b64,
            &pub_b.mlkem768_pub_b64,
            &pub_b.key_id,
            "dev-01|/api/enterprise/feedback",
        )
        .unwrap();
        let opened = server
            .open_json(&sealed, Some("dev-01|/api/enterprise/feedback"))
            .unwrap();
        assert_eq!(opened["msg"], "Hợp đồng mật Nghị định 13");
        assert!(server.open_json(&sealed, Some("wrong-aad")).is_err());

        // Local AES-256-GCM vault
        let tmp = TempDir::new().unwrap();
        let vault = LocalVaultCipher::open_or_create(tmp.path(), "personal").unwrap();
        let enc = vault.encrypt_text("Bí mật tài chính Q4", "messages:m1").unwrap();
        assert!(LocalVaultCipher::is_encrypted(&enc));
        assert!(!enc.contains("Bí mật"));
        assert_eq!(vault.decrypt_text(&enc, "messages:m1"), "Bí mật tài chính Q4");
        // Legacy plaintext passes through transparently in non-strict decrypt_text
        assert_eq!(vault.decrypt_text("legacy text", "messages:m2"), "legacy text");

        // Strict fail-closed decryption MUST reject stripped enc:v1:, tampered ciphertext, and wrong AAD
        assert_eq!(
            vault.decrypt_text_strict(&enc, "messages:m1").unwrap(),
            "Bí mật tài chính Q4"
        );
        assert!(vault.decrypt_text_strict("stripped_plaintext_pin", "kv_settings:pqc_pin:1").is_err());
        assert!(vault.decrypt_text_strict(&enc, "messages:wrong_aad").is_err());
        let mut tampered = enc.clone();
        tampered.push('A');
        assert!(vault.decrypt_text_strict(&tampered, "messages:m1").is_err());

        // Launch #2 reopens the same vault cleanly and decrypts existing ciphertext
        let vault2 = LocalVaultCipher::open_or_create(tmp.path(), "personal").unwrap();
        assert_eq!(
            vault2.decrypt_text_strict(&enc, "messages:m1").unwrap(),
            "Bí mật tài chính Q4"
        );
        #[cfg(unix)]
        if vault.key_file().is_file() {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(vault.key_file()).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, ".vault.dek must be strictly 0600");
        }
    }
}
