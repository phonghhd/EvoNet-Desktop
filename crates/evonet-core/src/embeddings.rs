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
use std::path::{Path, PathBuf};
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
    pub engine_kind: String, // "onnx_native" | "ollama_embed" | "lexical_hash_fallback"
    pub bundle_dir: String,
    pub onnx_present: bool,
    pub tokenizer_present: bool,
    pub onnx_dylib_found: bool,
    pub onnx_dylib_path: Option<String>,
    pub dim: usize,
}

fn is_onnxruntime_dylib_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    // Exclude provider helper libraries such as `libonnxruntime_providers_shared.so`
    if low.contains("providers") {
        return false;
    }
    if low == "libonnxruntime.so" || low.starts_with("libonnxruntime.so.") {
        return true;
    }
    if low == "libonnxruntime.dylib"
        || (low.starts_with("libonnxruntime.") && low.ends_with(".dylib"))
    {
        return true;
    }
    low == "onnxruntime.dll"
}

fn find_onnxruntime_in_dir(dir: &Path) -> Option<PathBuf> {
    if !dir.is_dir() {
        return None;
    }
    for exact in ["libonnxruntime.so", "libonnxruntime.dylib", "onnxruntime.dll"] {
        let p = dir.join(exact);
        if p.is_file() {
            return Some(p);
        }
    }
    let mut matches: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|s| s.to_str())
                    .map(is_onnxruntime_dylib_name)
                    .unwrap_or(false)
        })
        .collect();
    // Prefer higher versioned sonames deterministically (e.g. .so.1.32.0 over .so.1.19.0)
    matches.sort();
    matches.pop()
}

fn discover_onnxruntime_dylib_with_env(
    data_root: &Path,
    ort_dylib_env: Option<&str>,
    extra_search_dirs_env: Option<&str>,
) -> Option<PathBuf> {
    // 1. Explicit ORT_DYLIB_PATH override
    if let Some(raw) = ort_dylib_env.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        if p.is_file() {
            return Some(p);
        }
    }

    // 2. Managed sidecar runtime directory (`<data_root>/sidecars/onnxruntime`)
    let sidecar_ort_dir = data_root.join("sidecars").join("onnxruntime");
    if let Some(found) = find_onnxruntime_in_dir(&sidecar_ort_dir) {
        return Some(found);
    }

    // 3. EVONET_ORT_SEARCH_DIRS (`:` on Unix, `;` on Windows)
    if let Some(raw_dirs) = extra_search_dirs_env {
        let sep = if cfg!(windows) { ';' } else { ':' };
        for dir in raw_dirs.split(sep).map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(found) = find_onnxruntime_in_dir(Path::new(dir)) {
                return Some(found);
            }
        }
    }

    // 4. Standard OS library search directories
    for std_dir in [
        "/usr/lib",
        "/usr/local/lib",
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib/aarch64-linux-gnu",
    ] {
        if let Some(found) = find_onnxruntime_in_dir(Path::new(std_dir)) {
            return Some(found);
        }
    }

    None
}

/// Auto-locate the native ONNX Runtime shared library (`libonnxruntime.so` / `.dylib` / `.dll`).
///
/// Search order:
/// 1. `ORT_DYLIB_PATH` environment variable (when pointing to an existing file)
/// 2. `<data_root>/sidecars/onnxruntime/`
/// 3. `EVONET_ORT_SEARCH_DIRS` (`:` on Unix, `;` on Windows)
/// 4. Standard OS library directories (`/usr/lib`, `/usr/local/lib`, `/usr/lib/x86_64-linux-gnu`, `/usr/lib/aarch64-linux-gnu`)
pub fn discover_onnxruntime_dylib(data_root: &Path) -> Option<PathBuf> {
    let env_dylib = std::env::var("ORT_DYLIB_PATH").ok();
    let extra_dirs = std::env::var("EVONET_ORT_SEARCH_DIRS").ok();
    discover_onnxruntime_dylib_with_env(data_root, env_dylib.as_deref(), extra_dirs.as_deref())
}

#[cfg(feature = "onnx-dynamic")]
static GLOBAL_ORT_ENV: std::sync::OnceLock<(PathBuf, ort::environment::Environment)> =
    std::sync::OnceLock::new();

#[cfg(feature = "onnx-dynamic")]
static ORT_INIT_GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(feature = "onnx-dynamic")]
fn init_global_ort_env(data_root: &Path) -> Result<(PathBuf, ort::environment::Environment), EmbedError> {
    if let Some((path, env)) = GLOBAL_ORT_ENV.get() {
        return Ok((path.clone(), env.clone()));
    }
    let _guard = ORT_INIT_GUARD
        .lock()
        .map_err(|_| EmbedError::Runtime("ONNX Runtime init lock poisoned".to_string()))?;
    if let Some((path, env)) = GLOBAL_ORT_ENV.get() {
        return Ok((path.clone(), env.clone()));
    }
    let dylib_path = discover_onnxruntime_dylib(data_root).ok_or_else(|| {
        EmbedError::Runtime(
            "Không tìm thấy thư viện động libonnxruntime (đặt ORT_DYLIB_PATH hoặc cài vào <data_root>/sidecars/onnxruntime)."
                .to_string(),
        )
    })?;
    let builder = ort::init_from(&dylib_path).map_err(|e| {
        EmbedError::Runtime(format!(
            "Không nạp được thư viện ONNX Runtime từ '{}': {}",
            dylib_path.display(),
            e
        ))
    })?;
    let env = builder.with_name("evonet-desktop").build().map_err(|e| {
        EmbedError::Runtime(format!("Lỗi khởi tạo ONNX Runtime Environment: {}", e))
    })?;
    let _ = GLOBAL_ORT_ENV.set((dylib_path.clone(), env.clone()));
    Ok((dylib_path, env))
}

/// Locate the native `libonnxruntime` shared library and verify real ONNX Runtime dynamic initialization.
#[cfg(feature = "onnx-dynamic")]
pub fn probe_onnx_dylib_init(data_root: &Path) -> Result<PathBuf, EmbedError> {
    let (path, _env) = init_global_ort_env(data_root)?;
    Ok(path)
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
    data_root: PathBuf,
    models_root: PathBuf,
    preset: EmbeddingPresetSpec,
    ollama_url: String,
    ollama_embed_model: Option<String>,
    #[cfg(feature = "onnx-dynamic")]
    onnx_cache: std::sync::Mutex<Option<CachedOnnxRuntime>>,
}

impl LocalEmbedder {
    pub fn new(models_root: PathBuf, preset_id: &str, ollama_url: String) -> Self {
        let data_root = if models_root.file_name().and_then(|s| s.to_str()) == Some("models") {
            models_root
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| models_root.clone())
        } else {
            models_root.clone()
        };
        Self::with_data_root(data_root, models_root, preset_id, ollama_url)
    }

    pub fn with_data_root(
        data_root: PathBuf,
        models_root: PathBuf,
        preset_id: &str,
        ollama_url: String,
    ) -> Self {
        Self {
            data_root,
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
        let onnx_path = self.find_onnx_path();
        let tok_path = self.find_tokenizer_path();
        let onnx_present = onnx_path.is_some();
        let tokenizer_present = tok_path.is_some();
        let dylib = discover_onnxruntime_dylib(&self.data_root);
        let onnx_dylib_found = dylib.is_some();
        let onnx_dylib_path = dylib.as_ref().map(|p| p.display().to_string());

        // Honestly report `"onnx_native"` ONLY when ONNX Runtime actually loads & initializes!
        #[cfg(feature = "onnx-dynamic")]
        let onnx_runtime_ready = match (onnx_path.as_deref(), tok_path.as_deref()) {
            (Some(op), Some(tp)) => {
                ensure_onnx_runtime_loaded(&self.onnx_cache, &self.data_root, op, tp).is_ok()
            }
            _ => false,
        };
        #[cfg(not(feature = "onnx-dynamic"))]
        let onnx_runtime_ready = false;

        let engine_kind = if onnx_runtime_ready {
            "onnx_native".to_string()
        } else if self.ollama_embed_model.is_some() {
            "ollama_embed".to_string()
        } else {
            "lexical_hash_fallback".to_string()
        };
        EmbeddingBundleStatus {
            preset_id: self.preset.id.clone(),
            engine_kind,
            bundle_dir: self.bundle_dir().display().to_string(),
            onnx_present,
            tokenizer_present,
            onnx_dylib_found,
            onnx_dylib_path,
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
            if let Ok(vec) = run_onnx_embed_cached(
                &self.onnx_cache,
                &self.data_root,
                &onnx_path,
                &tok_path,
                text,
                &self.preset,
            ) {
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
fn ensure_onnx_runtime_loaded(
    cache: &std::sync::Mutex<Option<CachedOnnxRuntime>>,
    data_root: &Path,
    onnx_path: &Path,
    tok_path: &Path,
) -> Result<(), EmbedError> {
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
        let (_dylib_path, env) = init_global_ort_env(data_root)?;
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
    Ok(())
}

#[cfg(feature = "onnx-dynamic")]
fn run_onnx_embed_cached(
    cache: &std::sync::Mutex<Option<CachedOnnxRuntime>>,
    data_root: &Path,
    onnx_path: &Path,
    tok_path: &Path,
    text: &str,
    preset: &EmbeddingPresetSpec,
) -> Result<Vec<f32>, EmbedError> {
    ensure_onnx_runtime_loaded(cache, data_root, onnx_path, tok_path)?;
    let mut guard = cache
        .lock()
        .map_err(|_| EmbedError::Runtime("ONNX cache lock poisoned".to_string()))?;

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
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&c| f32::from_le_bytes(c))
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

    #[test]
    fn test_embedding_status_reports_lexical_hash_fallback_honestly() {
        let tmp = tempfile::TempDir::new().unwrap();
        let emb_dir = tmp.path().join("embeddings").join("bge-m3-int8");
        std::fs::create_dir_all(emb_dir.join("onnx")).unwrap();
        // Even if dummy/corrupt files exist on disk, status MUST NOT falsely claim "onnx_native"!
        std::fs::write(emb_dir.join("tokenizer.json"), b"not-a-valid-tokenizer").unwrap();
        std::fs::write(emb_dir.join("onnx").join("model_int8.onnx"), b"not-a-valid-onnx").unwrap();

        let emb = LocalEmbedder::new(
            tmp.path().to_path_buf(),
            "bge-m3-int8",
            "http://127.0.0.1:11434".to_string(),
        );
        let st = emb.status();
        assert!(st.onnx_present);
        assert!(st.tokenizer_present);
        assert_eq!(st.engine_kind, "lexical_hash_fallback");
    }

    #[test]
    fn test_discover_onnxruntime_dylib_sidecars_and_search_dirs() {
        let tmp = tempfile::TempDir::new().unwrap();
        let ort_dir = tmp.path().join("sidecars").join("onnxruntime");
        std::fs::create_dir_all(&ort_dir).unwrap();
        // Provider helper library MUST be ignored in favor of real libonnxruntime
        std::fs::write(ort_dir.join("libonnxruntime_providers_shared.so"), b"helper").unwrap();
        let fake_so = ort_dir.join("libonnxruntime.so.1.20.1");
        std::fs::write(&fake_so, b"ELF_FAKE_ORT").unwrap();

        let found = discover_onnxruntime_dylib_with_env(tmp.path(), None, None);
        assert_eq!(found.as_deref(), Some(fake_so.as_path()));

        // Explicit ORT_DYLIB_PATH takes priority over sidecars dir
        let override_so = tmp.path().join("custom_libonnxruntime.so");
        std::fs::write(&override_so, b"ELF_OVERRIDE").unwrap();
        let found_override = discover_onnxruntime_dylib_with_env(
            tmp.path(),
            Some(&override_so.display().to_string()),
            None,
        );
        assert_eq!(found_override.as_deref(), Some(override_so.as_path()));

        // EVONET_ORT_SEARCH_DIRS fallback when sidecars dir has no dylib
        let empty_root = tempfile::TempDir::new().unwrap();
        let extra_dir = tempfile::TempDir::new().unwrap();
        let extra_dylib = extra_dir.path().join("libonnxruntime.1.20.1.dylib");
        std::fs::write(&extra_dylib, b"MACHO_FAKE").unwrap();
        let found_extra = discover_onnxruntime_dylib_with_env(
            empty_root.path(),
            None,
            Some(&extra_dir.path().display().to_string()),
        );
        assert_eq!(found_extra.as_deref(), Some(extra_dylib.as_path()));

        // LocalEmbedder reports onnx_dylib_found=true when sidecars/onnxruntime has a dylib
        let emb = LocalEmbedder::with_data_root(
            tmp.path().to_path_buf(),
            tmp.path().join("models"),
            "multilingual-e5-small-int8",
            "http://127.0.0.1:11434".to_string(),
        );
        let st = emb.status();
        assert!(st.onnx_dylib_found);
        assert!(st.onnx_dylib_path.is_some());
    }

    #[cfg(feature = "onnx-dynamic")]
    #[test]
    fn test_real_onnxruntime_dylib_init() {
        let tmp = tempfile::TempDir::new().unwrap();
        let env_set = std::env::var("ORT_DYLIB_PATH")
            .ok()
            .filter(|s| !s.trim().is_empty());
        if let Some(expected_path) = env_set {
            let loaded = probe_onnx_dylib_init(tmp.path())
                .expect("ORT_DYLIB_PATH must initialize real ONNX Runtime via ort::init_from");
            assert_eq!(loaded, PathBuf::from(&expected_path));
            let build_info = ort::info();
            assert!(
                !build_info.trim().is_empty(),
                "ort::info() must return real ONNX Runtime build metadata"
            );
            println!(
                "[ONNX-DYNAMIC VERIFIED] dylib={} | {}",
                loaded.display(),
                build_info
            );
        } else {
            // Without ORT_DYLIB_PATH or installed system dylib, probe must NEVER panic
            let res = probe_onnx_dylib_init(tmp.path());
            if let Ok(p) = res {
                assert!(p.is_file());
                assert!(!ort::info().trim().is_empty());
            }
        }
    }
}
