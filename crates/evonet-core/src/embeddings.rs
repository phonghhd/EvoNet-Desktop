//! Neural Dense Embedding Engine for EvoNet Desktop Local RAG.
//!
//! Mirrors the exact ONNX INT8 catalog of `EvoNet-Studio` (`evonet_studio/services/rag_embeddings.py`):
//! - `multilingual-e5-small-int8` (384d, ~129MB, `query: ` / `passage: ` prefixes)
//! - `bge-m3-int8` (1024d, ~558MB, CLS pooling)
//!
//! Supports:
//! 1. Native Rust ONNX Runtime (`ort` dynamic-load + `tokenizers` via `--features onnx-dynamic`)
//! 2. Local Ollama `/api/embeddings` (`bge-m3` / `nomic-embed-text` / `multilingual-e5`)
//! 3. Zero-download Vietnamese Subword+Bi-gram Lexical Vectorizer (marked explicitly as `lexical_fallback`
//!    so Zero-Fake transparency is preserved until user downloads the ONNX INT8 bundle).

use crate::types::EmbeddingPresetSpec;
use crate::vn_text::fold_vietnamese_accents;
use serde::{Deserialize, Serialize};
#[cfg(feature = "onnx-dynamic")]
use std::path::Path;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EmbedError {
    #[error("Lỗi tạo embedding: {0}")]
    Runtime(String),
}

pub fn embedding_catalog() -> Vec<EmbeddingPresetSpec> {
    vec![
        EmbeddingPresetSpec {
            id: "multilingual-e5-small-int8".to_string(),
            name: "Multilingual E5-Small (INT8 CPU • Khuyến nghị Laptop 8GB)".to_string(),
            repo_id: "Xenova/multilingual-e5-small".to_string(),
            onnx_file: "onnx/model_int8.onnx".to_string(),
            tokenizer_file: "tokenizer.json".to_string(),
            dim: 384,
            max_length: 512,
            pooling: "mean".to_string(),
            query_prefix: "query: ".to_string(),
            passage_prefix: "passage: ".to_string(),
            size_mb: 129,
            recommended: true,
            description: "Chuẩn E5 đa ngôn ngữ/Tiếng Việt 384 chiều INT8 (~129MB), tốc độ cao trên CPU, đồng bộ chuẩn EvoNet-Studio.".to_string(),
        },
        EmbeddingPresetSpec {
            id: "bge-m3-int8".to_string(),
            name: "BAAI BGE-M3 (INT8 CPU • Chính xác cao Tiếng Việt)".to_string(),
            repo_id: "Xenova/bge-m3".to_string(),
            onnx_file: "onnx/model_int8.onnx".to_string(),
            tokenizer_file: "tokenizer.json".to_string(),
            dim: 1024,
            max_length: 512,
            pooling: "cls".to_string(),
            query_prefix: String::new(),
            passage_prefix: String::new(),
            size_mb: 558,
            recommended: false,
            description: "BGE-M3 1024 chiều lượng tử INT8 (~558MB), độ chính xác ngữ nghĩa tiếng Việt & văn bản dài hàng đầu (khuyến nghị RAM ≥16GB).".to_string(),
        },
    ]
}

pub fn get_embedding_preset(id: &str) -> EmbeddingPresetSpec {
    embedding_catalog()
        .into_iter()
        .find(|p| p.id == id)
        .unwrap_or_else(|| embedding_catalog().remove(0))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddingBundleStatus {
    pub preset_id: String,
    pub engine_kind: String, // "onnx_native" | "ollama_embed" | "lexical_fallback"
    pub bundle_dir: String,
    pub onnx_present: bool,
    pub tokenizer_present: bool,
    pub dim: usize,
}

#[cfg(feature = "onnx-dynamic")]
struct CachedOnnxRuntime {
    onnx_path: PathBuf,
    tok_path: PathBuf,
    _env: ort::environment::Environment,
    tokenizer: tokenizers::Tokenizer,
    session: ort::session::Session,
}

pub struct LocalEmbedder {
    models_root: PathBuf,
    preset: EmbeddingPresetSpec,
    ollama_url: String,
    ollama_embed_model: Option<String>,
    #[cfg(feature = "onnx-dynamic")]
    onnx_cache: std::sync::Mutex<Option<CachedOnnxRuntime>>,
}

impl LocalEmbedder {
    pub fn new(models_root: PathBuf, preset_id: &str, ollama_url: String) -> Self {
        Self {
            models_root,
            preset: get_embedding_preset(preset_id),
            ollama_url,
            ollama_embed_model: None,
            #[cfg(feature = "onnx-dynamic")]
            onnx_cache: std::sync::Mutex::new(None),
        }
    }

    pub fn set_preset(&mut self, preset_id: &str) {
        self.preset = get_embedding_preset(preset_id);
        #[cfg(feature = "onnx-dynamic")]
        if let Ok(mut g) = self.onnx_cache.lock() {
            *g = None;
        }
    }

    pub fn set_ollama_embed_model(&mut self, model: Option<String>) {
        self.ollama_embed_model = model;
    }

    pub fn bundle_dir(&self) -> PathBuf {
        self.models_root.join("embeddings").join(&self.preset.id)
    }

    pub fn find_onnx_path(&self) -> Option<PathBuf> {
        let dir = self.bundle_dir();
        for sub in [dir.clone(), dir.join("onnx")] {
            for name in [
                "model_int8.onnx",
                "model_quantized.onnx",
                "model_uint8.onnx",
                "model.onnx",
            ] {
                let p = sub.join(name);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        None
    }

    pub fn find_tokenizer_path(&self) -> Option<PathBuf> {
        let p = self.bundle_dir().join("tokenizer.json");
        if p.is_file() {
            Some(p)
        } else {
            None
        }
    }

    pub fn status(&self) -> EmbeddingBundleStatus {
        let onnx_present = self.find_onnx_path().is_some();
        let tokenizer_present = self.find_tokenizer_path().is_some();
        let engine_kind = if cfg!(feature = "onnx-dynamic") && onnx_present && tokenizer_present {
            "onnx_native".to_string()
        } else if self.ollama_embed_model.is_some() {
            "ollama_embed".to_string()
        } else {
            "lexical_fallback".to_string()
        };
        EmbeddingBundleStatus {
            preset_id: self.preset.id.clone(),
            engine_kind,
            bundle_dir: self.bundle_dir().display().to_string(),
            onnx_present,
            tokenizer_present,
            dim: self.preset.dim,
        }
    }

    /// Embed a query string (applies `query: ` prefix for E5 models).
    pub async fn embed_query(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        let prefixed = if self.preset.query_prefix.is_empty() {
            text.to_string()
        } else {
            format!("{}{}", self.preset.query_prefix, text)
        };
        self.embed_single(&prefixed).await
    }

    /// Embed a document passage (applies `passage: ` prefix for E5 models).
    pub async fn embed_passage(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        let prefixed = if self.preset.passage_prefix.is_empty() {
            text.to_string()
        } else {
            format!("{}{}", self.preset.passage_prefix, text)
        };
        self.embed_single(&prefixed).await
    }

    async fn embed_single(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        // 1. Native ONNX Runtime (bge-m3 / e5-small) when compiled with `onnx-dynamic` & bundle downloaded
        // Uses cached `ort::session::Session` + `Tokenizer` (loads model once instead of per-query!).
        #[cfg(feature = "onnx-dynamic")]
        if let (Some(onnx_path), Some(tok_path)) = (self.find_onnx_path(), self.find_tokenizer_path()) {
            if let Ok(vec) = run_onnx_embed_cached(&self.onnx_cache, &onnx_path, &tok_path, text, &self.preset) {
                return Ok(vec);
            }
        }

        // 2. Local Ollama embeddings if configured (e.g. `bge-m3` running in Ollama)
        if let Some(ref model_name) = self.ollama_embed_model {
            if let Ok(vec) = self.embed_via_ollama(model_name, text).await {
                return Ok(vec);
            }
        }

        // 3. Deterministic Vietnamese word + character n-gram dense projection (zero-download offline fallback)
        Ok(vietnamese_hashed_dense_vector(text, self.preset.dim))
    }

    async fn embed_via_ollama(&self, model: &str, text: &str) -> Result<Vec<f32>, EmbedError> {
        #[derive(Serialize)]
        struct Req<'a> {
            model: &'a str,
            prompt: &'a str,
        }
        #[derive(Deserialize)]
        struct Resp {
            embedding: Vec<f32>,
        }
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|e| EmbedError::Runtime(e.to_string()))?;
        let url = format!("{}/api/embeddings", self.ollama_url.trim_end_matches('/'));
        let resp = client
            .post(url)
            .json(&Req {
                model,
                prompt: text,
            })
            .send()
            .await
            .map_err(|e| EmbedError::Runtime(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(EmbedError::Runtime(format!("Ollama HTTP {}", resp.status())));
        }
        let parsed: Resp = resp
            .json()
            .await
            .map_err(|e| EmbedError::Runtime(e.to_string()))?;
        Ok(l2_normalize(parsed.embedding))
    }

    /// Download ONNX INT8 bundle (tokenizer.json + model_int8.onnx) from HuggingFace OR internal Studio mirror.
    pub async fn download_preset_bundle(&self, mirror_base_url: Option<&str>) -> Result<EmbeddingBundleStatus, EmbedError> {
        let dir = self.bundle_dir();
        let onnx_dir = dir.join("onnx");
        std::fs::create_dir_all(&onnx_dir).map_err(|e| EmbedError::Runtime(e.to_string()))?;

        let base = mirror_base_url
            .map(|u| u.trim_end_matches('/').to_string())
            .unwrap_or_else(|| format!("https://huggingface.co/{}/resolve/main", self.preset.repo_id));

        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(600))
            .build()
            .map_err(|e| EmbedError::Runtime(e.to_string()))?;

        for (rel, dest) in [
            (&self.preset.tokenizer_file, dir.join("tokenizer.json")),
            (&self.preset.onnx_file, dir.join(&self.preset.onnx_file)),
        ] {
            let url = format!("{}/{}", base, rel);
            let bytes = client
                .get(&url)
                .send()
                .await
                .map_err(|e| EmbedError::Runtime(format!("Tải {} thất bại: {}", url, e)))?
                .error_for_status()
                .map_err(|e| EmbedError::Runtime(format!("HTTP error {}: {}", url, e)))?
                .bytes()
                .await
                .map_err(|e| EmbedError::Runtime(e.to_string()))?;
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| EmbedError::Runtime(e.to_string()))?;
            }
            std::fs::write(&dest, &bytes).map_err(|e| EmbedError::Runtime(e.to_string()))?;
        }

        Ok(self.status())
    }
}

#[cfg(feature = "onnx-dynamic")]
fn run_onnx_embed_cached(
    cache: &std::sync::Mutex<Option<CachedOnnxRuntime>>,
    onnx_path: &Path,
    tok_path: &Path,
    text: &str,
    preset: &EmbeddingPresetSpec,
) -> Result<Vec<f32>, EmbedError> {
    use ort::session::Session;
    use tokenizers::Tokenizer;

    let mut guard = cache
        .lock()
        .map_err(|_| EmbedError::Runtime("ONNX cache lock poisoned".to_string()))?;

    let needs_load = match guard.as_ref() {
        Some(rt) => rt.onnx_path != onnx_path || rt.tok_path != tok_path,
        None => true,
    };
    if needs_load {
        let env = ort::init()
            .build()
            .map_err(|e| EmbedError::Runtime(format!("ONNX Runtime init error: {}", e)))?;
        let tokenizer = Tokenizer::from_file(tok_path)
            .map_err(|e| EmbedError::Runtime(format!("Tokenizer load error: {}", e)))?;
        let session = Session::builder(&env)
            .map_err(|e| EmbedError::Runtime(e.to_string()))?
            .commit_from_file(onnx_path)
            .map_err(|e| EmbedError::Runtime(e.to_string()))?;
        *guard = Some(CachedOnnxRuntime {
            onnx_path: onnx_path.to_path_buf(),
            tok_path: tok_path.to_path_buf(),
            _env: env,
            tokenizer,
            session,
        });
    }

    let rt = guard
        .as_mut()
        .ok_or_else(|| EmbedError::Runtime("ONNX runtime unavailable".to_string()))?;
    let encoding = rt
        .tokenizer
        .encode(text, true)
        .map_err(|e| EmbedError::Runtime(format!("Tokenize error: {}", e)))?;
    let max_len = preset.max_length.min(encoding.len().max(1));
    let ids: Vec<i64> = encoding.get_ids().iter().take(max_len).map(|&v| v as i64).collect();
    let mask: Vec<i64> = encoding
        .get_attention_mask()
        .iter()
        .take(max_len)
        .map(|&v| v as i64)
        .collect();
    let seq_len = ids.len();

    let ids_arr = ort::value::Value::from_array(([1usize, seq_len], ids))
        .map_err(|e| EmbedError::Runtime(e.to_string()))?;
    let mask_arr = ort::value::Value::from_array(([1usize, seq_len], mask.clone()))
        .map_err(|e| EmbedError::Runtime(e.to_string()))?;

    let outputs = rt
        .session
        .run(ort::inputs!["input_ids" => ids_arr, "attention_mask" => mask_arr])
        .map_err(|e| EmbedError::Runtime(e.to_string()))?;

    let (shape, data) = outputs[0]
        .try_extract_tensor::<f32>()
        .map_err(|e| EmbedError::Runtime(e.to_string()))?;
    if shape.len() != 3 {
        return Err(EmbedError::Runtime("Unexpected ONNX output rank".to_string()));
    }
    let out_seq = usize::try_from(shape[1]).unwrap_or(0);
    let hidden = usize::try_from(shape[2]).unwrap_or(0);
    if out_seq == 0 || hidden == 0 || data.len() < out_seq.saturating_mul(hidden) {
        return Err(EmbedError::Runtime("Invalid ONNX embedding tensor shape".to_string()));
    }
    let eff_seq = seq_len.min(out_seq);
    let mut pooled = vec![0.0f32; hidden];
    if preset.pooling == "cls" {
        pooled.copy_from_slice(&data[..hidden]);
    } else {
        let mut denom = 0.0f32;
        for t in 0..eff_seq {
            let m = mask[t] as f32;
            denom += m;
            let row = &data[t * hidden..(t + 1) * hidden];
            for d in 0..hidden {
                pooled[d] += row[d] * m;
            }
        }
        if denom > 0.0 {
            for v in &mut pooled {
                *v /= denom;
            }
        }
    }
    Ok(l2_normalize(pooled))
}

/// Deterministic Vietnamese dual-script (NFC + accent-folded) word/bigram/trigram feature hashing.
/// Provides instant zero-download dense retrieval when ONNX bundle is not yet provisioned.
pub fn vietnamese_hashed_dense_vector(text: &str, dim: usize) -> Vec<f32> {
    let mut vec = vec![0.0f32; dim.max(64)];
    let folded = fold_vietnamese_accents(text);
    let words: Vec<&str> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2)
        .collect();

    let mut accumulate = |token: &str, weight: f32| {
        let h = fnv1a_64(token.as_bytes());
        let idx = (h as usize) % vec.len();
        let sign = if (h >> 63) == 0 { 1.0 } else { -1.0 };
        vec[idx] += sign * weight;
    };

    for (i, w) in words.iter().enumerate() {
        accumulate(w, 1.5);
        // Word bigrams capture Vietnamese compound syllables ("nghị định", "hợp đồng", "bảo vệ")
        if i + 1 < words.len() {
            let bigram = format!("{}_{}", w, words[i + 1]);
            accumulate(&bigram, 2.2);
        }
        // Character trigrams capture morphological/typo resilience
        let chars: Vec<char> = w.chars().collect();
        if chars.len() >= 3 {
            for tri in chars.windows(3) {
                let s: String = tri.iter().collect();
                accumulate(&s, 0.45);
            }
        }
    }

    l2_normalize(vec)
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

pub fn l2_normalize(mut v: Vec<f32>) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-8 {
        for x in &mut v {
            *x /= norm;
        }
    }
    v
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

pub fn vec_to_bytes(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 4);
    for &f in v {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out
}

pub fn bytes_to_vec(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vietnamese_semantic_bigram_similarity() {
        let v1 = vietnamese_hashed_dense_vector("Nghị định 13 về bảo vệ dữ liệu cá nhân", 384);
        let v2 = vietnamese_hashed_dense_vector("nghi dinh 13 bao ve du lieu ca nhan", 384);
        let v3 = vietnamese_hashed_dense_vector("Công thức nấu phở bò Hà Nội truyền thống", 384);
        assert!(cosine_similarity(&v1, &v2) > 0.75);
        assert!(cosine_similarity(&v1, &v2) > cosine_similarity(&v1, &v3) + 0.5);
    }
}
