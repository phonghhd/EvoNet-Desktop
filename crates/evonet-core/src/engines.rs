//! Multi-Accelerator Hardware HAL Detector & Local Inference Runtime Manager
//! (Ollama Auto-Discovery, Managed `llama-server` Sidecar, and Apple MLX Server).

use crate::types::{ChatStreamEvent, EngineStatus, HardwareProfile, LocalModelSpec};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;
use sysinfo::System;
use thiserror::Error;
use tokio::sync::mpsc;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("Lỗi kết nối Local LLM Engine: {0}")]
    Connection(String),
    #[error("Không tìm thấy mô hình hoặc runtime: {0}")]
    NotReady(String),
    #[error("Lỗi runtime: {0}")]
    Runtime(String),
}

/// Detect local OS, CPU, RAM, Apple Silicon / NVIDIA CUDA / AMD ROCm, and recommend optimal runtime.
pub fn detect_hardware_profile() -> HardwareProfile {
    let mut sys = System::new_all();
    sys.refresh_memory();
    sys.refresh_cpu_all();

    let os = std::env::consts::OS.to_string();
    let arch = std::env::consts::ARCH.to_string();
    let cpu_cores = sys.cpus().len().max(1);
    let cpu_brand = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{}-{}", os, arch));
    let total_ram_gb = (sys.total_memory() as f64) / (1024.0 * 1024.0 * 1024.0);
    let available_ram_gb = (sys.available_memory() as f64) / (1024.0 * 1024.0 * 1024.0);

    let (accelerator, gpu_name, recommended_runtime) = if os == "macos" && arch == "aarch64" {
        (
            "apple_silicon".to_string(),
            Some(format!("Apple Silicon Unified Memory ({:.0} GB)", total_ram_gb)),
            "apple_mlx".to_string(),
        )
    } else if let Some(nv) = probe_nvidia_gpu() {
        ("nvidia_cuda".to_string(), Some(nv), "ollama".to_string())
    } else if probe_amd_rocm() {
        (
            "amd_rocm".to_string(),
            Some("AMD ROCm GPU".to_string()),
            "llama_cpp".to_string(),
        )
    } else {
        ("cpu_edge".to_string(), None, "ollama".to_string())
    };

    let recommended_llm_tier = if total_ram_gb >= 24.0 {
        "14B–32B (Q4_K_M / MLX-4bit)".to_string()
    } else if total_ram_gb >= 14.0 {
        "7B–9B Tiếng Việt (Q4_K_M / MLX-4bit)".to_string()
    } else {
        "3B–4B Siêu nhẹ Laptop 8GB (Q4_K_M)".to_string()
    };

    let recommended_embedding_preset = if total_ram_gb >= 15.0 {
        "bge-m3-int8".to_string()
    } else {
        "multilingual-e5-small-int8".to_string()
    };

    HardwareProfile {
        os,
        arch,
        cpu_brand,
        cpu_cores,
        total_ram_gb: (total_ram_gb * 10.0).round() / 10.0,
        available_ram_gb: (available_ram_gb * 10.0).round() / 10.0,
        accelerator,
        gpu_name,
        recommended_runtime,
        recommended_llm_tier,
        recommended_embedding_preset,
    }
}

fn probe_nvidia_gpu() -> Option<String> {
    let out = Command::new("nvidia-smi")
        .args(["--query-gpu=name,memory.total", "--format=csv,noheader"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s.lines().next().unwrap_or(&s).to_string())
    }
}

fn probe_amd_rocm() -> bool {
    Path::new("/dev/kfd").exists()
}

/// Curated Vietnamese-first Local Model Catalog (compatible with Ollama, llama.cpp GGUF, Apple MLX, and vietnamese-ai exports).
pub fn curated_local_models() -> Vec<LocalModelSpec> {
    vec![
        LocalModelSpec {
            id: "qwen2.5:7b".to_string(),
            name: "Qwen 2.5 7B Instruct (Khuyến nghị Tiếng Việt)".to_string(),
            runtime: "ollama".to_string(),
            quantization: "Q4_K_M".to_string(),
            size_gb: 4.7,
            min_ram_gb: 8,
            vietnamese_score: "Xuất sắc (9.2/10)".to_string(),
            supports_vision: false,
            recommended: true,
            description: "Hiểu văn bản hành chính, hợp đồng, email và code tiếng Việt vượt trội; chạy mượt trên laptop 8–16GB RAM.".to_string(),
        },
        LocalModelSpec {
            id: "qwen2.5:3b".to_string(),
            name: "Qwen 2.5 3B Instruct (Siêu nhẹ Laptop 8GB / CPU)".to_string(),
            runtime: "ollama".to_string(),
            quantization: "Q4_K_M".to_string(),
            size_gb: 1.9,
            min_ram_gb: 6,
            vietnamese_score: "Tốt (8.3/10)".to_string(),
            supports_vision: false,
            recommended: true,
            description: "Tốc độ phản hồi cực nhanh cho Quick Bar (Ctrl+Space) tóm tắt, dịch thuật và sửa chính tả.".to_string(),
        },
        LocalModelSpec {
            id: "gemma3:4b".to_string(),
            name: "Gemma 3 4B Multimodal (Đọc ảnh & PDF Scan)".to_string(),
            runtime: "ollama".to_string(),
            quantization: "Q4_K_M".to_string(),
            size_gb: 3.3,
            min_ram_gb: 8,
            vietnamese_score: "Tốt (8.6/10)".to_string(),
            supports_vision: true,
            recommended: false,
            description: "Hỗ trợ đa phương thức (Vision) để đọc hóa đơn, ảnh chụp màn hình và PDF scan 100% offline.".to_string(),
        },
        LocalModelSpec {
            id: "mlx-community/Qwen2.5-7B-Instruct-4bit".to_string(),
            name: "Qwen 2.5 7B MLX 4-bit (Tối ưu Apple M1–M4)".to_string(),
            runtime: "apple_mlx".to_string(),
            quantization: "MLX-4bit".to_string(),
            size_gb: 4.2,
            min_ram_gb: 8,
            vietnamese_score: "Xuất sắc (9.2/10)".to_string(),
            supports_vision: false,
            recommended: true,
            description: "Chạy gốc trên Apple Silicon Unified Memory qua mlx_lm.server, nhanh hơn 15–25% so với CPU/GGUF.".to_string(),
        },
        LocalModelSpec {
            id: "evonet-vietnamese-ai-custom.gguf".to_string(),
            name: "Mô hình Fine-Tune từ EvoNet-Studio (vietnamese-ai GGUF)".to_string(),
            runtime: "llama_cpp".to_string(),
            quantization: "Q4_K_M / BitLoRA".to_string(),
            size_gb: 4.5,
            min_ram_gb: 8,
            vietnamese_score: "Tùy biến nội bộ".to_string(),
            supports_vision: false,
            recommended: false,
            description: "Nạp trực tiếp file .gguf xuất từ EvoNet-Studio (export/gguf) chạy qua managed llama-server 100% Air-Gapped.".to_string(),
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct LocalRuntimeConfig {
    pub ollama_url: String,
    pub llama_server_url: String,
    pub llama_server_api_key: Option<String>,
    pub mlx_server_url: String,
    pub sidecar_dir: PathBuf,
}

impl LocalRuntimeConfig {
    pub fn new(data_root: &Path) -> Self {
        Self {
            ollama_url: "http://127.0.0.1:11434".to_string(),
            llama_server_url: "http://127.0.0.1:18081".to_string(),
            llama_server_api_key: None,
            mlx_server_url: "http://127.0.0.1:8080".to_string(),
            sidecar_dir: data_root.join("sidecars"),
        }
    }
}

/// Probe Ollama, llama-server, and Apple MLX server availability in parallel.
pub async fn probe_local_engines(
    cfg: &LocalRuntimeConfig,
    active_embed_engine: &str,
    active_embed_preset: &str,
) -> EngineStatus {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(1200))
        .build()
        .unwrap_or_default();

    let llama_health = format!("{}/health", cfg.llama_server_url.trim_end_matches('/'));
    let mlx_models = format!("{}/v1/models", cfg.mlx_server_url.trim_end_matches('/'));
    let (ollama_res, llama_ok, mlx_ok) = tokio::join!(
        probe_ollama(&client, &cfg.ollama_url),
        probe_health(&client, &llama_health, cfg.llama_server_api_key.as_deref()),
        probe_health(&client, &mlx_models, None),
    );

    let (ollama_running, ollama_models) = match ollama_res {
        Some(models) => (true, models),
        None => (false, Vec::new()),
    };

    EngineStatus {
        ollama_running,
        ollama_url: cfg.ollama_url.clone(),
        ollama_models,
        llama_server_running: llama_ok,
        llama_server_url: cfg.llama_server_url.clone(),
        mlx_server_running: mlx_ok,
        mlx_server_url: cfg.mlx_server_url.clone(),
        active_embedding_engine: active_embed_engine.to_string(),
        active_embedding_preset: active_embed_preset.to_string(),
    }
}

async fn probe_ollama(client: &reqwest::Client, base_url: &str) -> Option<Vec<String>> {
    #[derive(Deserialize)]
    struct TagEntry {
        name: String,
    }
    #[derive(Deserialize)]
    struct TagsResp {
        models: Vec<TagEntry>,
    }
    let url = format!("{}/api/tags", base_url.trim_end_matches('/'));
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body: TagsResp = resp.json().await.ok()?;
    Some(body.models.into_iter().map(|m| m.name).collect())
}

async fn probe_health(client: &reqwest::Client, url: &str, bearer: Option<&str>) -> bool {
    let mut req = client.get(url);
    if let Some(tok) = bearer {
        if !tok.is_empty() {
            req = req.bearer_auth(tok);
        }
    }
    match req.send().await {
        Ok(r) => r.status().is_success(),
        Err(_) => false,
    }
}

fn is_cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.map(|f| f.load(Ordering::SeqCst)).unwrap_or(false)
}

async fn next_stream_chunk_or_cancel<S, T>(
    stream: &mut S,
    cancel: Option<&AtomicBool>,
) -> Option<T>
where
    S: futures_util::Stream<Item = T> + Unpin,
{
    if is_cancelled(cancel) {
        return None;
    }
    let Some(flag) = cancel else {
        return stream.next().await;
    };
    loop {
        if flag.load(Ordering::SeqCst) {
            return None;
        }
        tokio::select! {
            biased;
            item = stream.next() => return item,
            _ = tokio::time::sleep(Duration::from_millis(40)) => {
                if flag.load(Ordering::SeqCst) {
                    return None;
                }
            }
        }
    }
}

/// Stream a chat completion from Ollama (`/api/chat` NDJSON) OR OpenAI-compatible `llama-server`/`mlx_lm.server` (`/v1/chat/completions` SSE).
pub async fn stream_local_chat(
    cfg: &LocalRuntimeConfig,
    runtime: &str, // "ollama" | "llama_cpp" | "apple_mlx"
    model: &str,
    messages: &[LocalChatMessage],
    temperature: f32,
    tx: mpsc::Sender<ChatStreamEvent>,
) -> Result<String, EngineError> {
    stream_local_chat_with_cancel(cfg, runtime, model, messages, temperature, tx, None).await
}

/// Stream a local chat completion with cooperative cancellation support.
pub async fn stream_local_chat_with_cancel(
    cfg: &LocalRuntimeConfig,
    runtime: &str, // "ollama" | "llama_cpp" | "apple_mlx"
    model: &str,
    messages: &[LocalChatMessage],
    temperature: f32,
    tx: mpsc::Sender<ChatStreamEvent>,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<String, EngineError> {
    if is_cancelled(cancel.as_deref()) {
        let _ = tx
            .send(ChatStreamEvent::Done {
                full_text: String::new(),
                model: model.to_string(),
                trace_id: None,
            })
            .await;
        return Ok(String::new());
    }
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| EngineError::Connection(e.to_string()))?;

    if runtime == "ollama" {
        stream_ollama_chat(&client, &cfg.ollama_url, model, messages, temperature, tx, cancel).await
    } else {
        let endpoint = if runtime == "apple_mlx" {
            (cfg.mlx_server_url.as_str(), None)
        } else {
            (cfg.llama_server_url.as_str(), cfg.llama_server_api_key.as_deref())
        };
        stream_openai_compat_chat(&client, endpoint, model, messages, temperature, tx, cancel).await
    }
}

async fn stream_ollama_chat(
    client: &reqwest::Client,
    ollama_url: &str,
    model: &str,
    messages: &[LocalChatMessage],
    temperature: f32,
    tx: mpsc::Sender<ChatStreamEvent>,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<String, EngineError> {
    let url = format!("{}/api/chat", ollama_url.trim_end_matches('/'));
    let payload = serde_json::json!({
        "model": model,
        "messages": messages,
        "stream": true,
        "options": { "temperature": temperature }
    });

    let resp = client
        .post(&url)
        .json(&payload)
        .send()
        .await
        .map_err(|e| {
            EngineError::Connection(format!(
                "Không thể kết nối Ollama tại {} ({}). Hãy đảm bảo Ollama đang chạy hoặc chuyển sang llama.cpp / EvoNet-Studio Enterprise.",
                ollama_url, e
            ))
        })?;

    if !resp.status().is_success() {
        let code = resp.status();
        let err_body = resp.text().await.unwrap_or_default();
        return Err(EngineError::Runtime(format!(
            "Ollama trả về HTTP {}: {}",
            code, err_body
        )));
    }

    let mut stream = resp.bytes_stream();
    let mut buf = String::new();
    let mut full_text = String::new();

    while let Some(chunk_res) = next_stream_chunk_or_cancel(&mut stream, cancel.as_deref()).await {
        let bytes = chunk_res.map_err(|e| EngineError::Runtime(e.to_string()))?;
        buf.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(pos) = buf.find('\n') {
            if is_cancelled(cancel.as_deref()) {
                break;
            }
            let line = buf[..pos].trim().to_string();
            buf.drain(..=pos);
            if line.is_empty() {
                continue;
            }
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&line) {
                if let Some(delta) = val
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(|c| c.as_str())
                {
                    if !delta.is_empty() {
                        full_text.push_str(delta);
                        let _ = tx
                            .send(ChatStreamEvent::Token {
                                delta: delta.to_string(),
                            })
                            .await;
                    }
                }
            }
        }
        if is_cancelled(cancel.as_deref()) {
            break;
        }
    }

    let _ = tx
        .send(ChatStreamEvent::Done {
            full_text: full_text.clone(),
            model: model.to_string(),
            trace_id: None,
        })
        .await;
    Ok(full_text)
}

async fn stream_openai_compat_chat(
    client: &reqwest::Client,
    endpoint: (&str, Option<&str>),
    model: &str,
    messages: &[LocalChatMessage],
    temperature: f32,
    tx: mpsc::Sender<ChatStreamEvent>,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<String, EngineError> {
    let (base_url, bearer_api_key) = endpoint;
    let url = format!("{}/v1/chat/completions", base_url.trim_end_matches('/'));
    let payload = serde_json::json!({
        "model": model,
        "messages": messages,
        "temperature": temperature,
        "stream": true
    });

    let mut req = client.post(&url).json(&payload);
    if let Some(tok) = bearer_api_key {
        if !tok.is_empty() {
            req = req.bearer_auth(tok);
        }
    }
    let resp = req
        .send()
        .await
        .map_err(|e| EngineError::Connection(format!("Không kết nối được {}: {}", base_url, e)))?;

    if !resp.status().is_success() {
        let code = resp.status();
        let err_body = resp.text().await.unwrap_or_default();
        return Err(EngineError::Runtime(format!(
            "Local OpenAI-compat server HTTP {}: {}",
            code, err_body
        )));
    }

    let mut stream = resp.bytes_stream();
    let mut buf = String::new();
    let mut full_text = String::new();

    while let Some(chunk_res) = next_stream_chunk_or_cancel(&mut stream, cancel.as_deref()).await {
        let bytes = chunk_res.map_err(|e| EngineError::Runtime(e.to_string()))?;
        buf.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(pos) = buf.find('\n') {
            if is_cancelled(cancel.as_deref()) {
                break;
            }
            let line = buf[..pos].trim().to_string();
            buf.drain(..=pos);
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data.is_empty() || data == "[DONE]" {
                continue;
            }
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(data) {
                if let Some(delta) = val
                    .get("choices")
                    .and_then(|c| c.get(0))
                    .and_then(|c| c.get("delta"))
                    .and_then(|d| d.get("content"))
                    .and_then(|t| t.as_str())
                {
                    if !delta.is_empty() {
                        full_text.push_str(delta);
                        let _ = tx
                            .send(ChatStreamEvent::Token {
                                delta: delta.to_string(),
                            })
                            .await;
                    }
                }
            }
        }
        if is_cancelled(cancel.as_deref()) {
            break;
        }
    }

    let _ = tx
        .send(ChatStreamEvent::Done {
            full_text: full_text.clone(),
            model: model.to_string(),
            trace_id: None,
        })
        .await;
    Ok(full_text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hardware_detection_and_catalog() {
        let hw = detect_hardware_profile();
        assert!(hw.cpu_cores >= 1);
        assert!(hw.total_ram_gb > 0.0);
        assert!(!hw.recommended_embedding_preset.is_empty());
        assert!(curated_local_models().len() >= 4);
    }
}
