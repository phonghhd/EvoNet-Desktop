//! 1-Click Model & Runtime Hub (`llama-server` Sidecar + Curated Vietnamese GGUF Models).
//!
//! Keeps the EvoNet Desktop installer < 15 MB while enabling 1-click offline setup:
//! - Curated Vietnamese GGUF catalog (Qwen 2.5 1.5B/3B/7B, Gemma 3 4B Vision OCR)
//! - OS/Arch/Accelerator-aware `llama-server` binary installer (`.zip` pure-Rust & `.tar.gz` safe extraction)
//! - Streaming downloads with real-time `DownloadProgressEvent` (MB/s, %, cancel token, HTTP Range resume)
//! - Fail-closed cryptographic verification: streaming `SHA-256` + optional `pqc-hybrid-v4` (`Ed25519 + ML-DSA-65`)

use crate::pqc::{verify_pqc_hybrid_envelope, PqcHybridEnvelope};
pub use crate::types::OnnxRuntimeBinarySpec;
use crate::types::{CuratedGgufSpec, DownloadProgressEvent, HardwareProfile, LlamaServerBinarySpec};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use uuid::Uuid;
use zip::ZipArchive;

/// Default pinned `llama.cpp` prebuilt release tag (can be overridden by `EVONET_LLAMA_CPP_TAG` or Enterprise mirror).
pub const DEFAULT_LLAMA_CPP_RELEASE_TAG: &str = "b5145";

/// Default pinned ONNX Runtime prebuilt release version (can be overridden by `EVONET_ONNXRUNTIME_VERSION`).
pub const DEFAULT_ONNXRUNTIME_VERSION: &str = "1.20.1";

/// Curated Vietnamese-ready direct GGUF catalog (runs 100% offline via Managed `llama-server`).
pub fn curated_gguf_catalog() -> Vec<CuratedGgufSpec> {
    vec![
        CuratedGgufSpec {
            id: "qwen2.5-3b-q4_k_m".to_string(),
            name: "Qwen 2.5 3B Instruct (Tiếng Việt Siêu nhẹ — Laptop 8GB)".to_string(),
            filename: "qwen2.5-3b-instruct-q4_k_m.gguf".to_string(),
            quantization: "Q4_K_M".to_string(),
            size_gb: 1.93,
            min_ram_gb: 6,
            vietnamese_score: "Tốt (8.4/10)".to_string(),
            supports_vision: false,
            recommended: true,
            download_url: "https://huggingface.co/Qwen/Qwen2.5-3B-Instruct-GGUF/resolve/main/qwen2.5-3b-instruct-q4_k_m.gguf".to_string(),
            expected_sha256: None,
            description: "Khởi chạy cực nhanh trên CPU/Laptop 8GB RAM; lý tưởng cho Quick Bar (Ctrl+Space), tóm tắt tài liệu và soạn email/công văn.".to_string(),
        },
        CuratedGgufSpec {
            id: "qwen2.5-7b-q4_k_m".to_string(),
            name: "Qwen 2.5 7B Instruct (Khuyến nghị Tiếng Việt — Văn phòng/Pháp lý)".to_string(),
            filename: "qwen2.5-7b-instruct-q4_k_m.gguf".to_string(),
            quantization: "Q4_K_M".to_string(),
            size_gb: 4.68,
            min_ram_gb: 8,
            vietnamese_score: "Xuất sắc (9.2/10)".to_string(),
            supports_vision: false,
            recommended: true,
            download_url: "https://huggingface.co/Qwen/Qwen2.5-7B-Instruct-GGUF/resolve/main/qwen2.5-7b-instruct-q4_k_m.gguf".to_string(),
            expected_sha256: None,
            description: "Đọc hiểu hợp đồng, luật doanh nghiệp, văn phong hành chính và suy luận tiếng Việt xuất sắc 100% offline.".to_string(),
        },
        CuratedGgufSpec {
            id: "qwen2.5-1.5b-q4_k_m".to_string(),
            name: "Qwen 2.5 1.5B Instruct (Siêu gọn 1GB — Máy cấu hình thấp)".to_string(),
            filename: "qwen2.5-1.5b-instruct-q4_k_m.gguf".to_string(),
            quantization: "Q4_K_M".to_string(),
            size_gb: 1.00,
            min_ram_gb: 4,
            vietnamese_score: "Khá (7.7/10)".to_string(),
            supports_vision: false,
            recommended: false,
            download_url: "https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/resolve/main/qwen2.5-1.5b-instruct-q4_k_m.gguf".to_string(),
            expected_sha256: None,
            description: "Dung lượng chỉ ~1 GB, chạy mượt trên máy văn phòng RAM 4–8GB hoặc mini PC không có GPU rời.".to_string(),
        },
        CuratedGgufSpec {
            id: "gemma-3-4b-it-q4_k_m".to_string(),
            name: "Gemma 3 4B IT (Đa năng Tiếng Việt & Hỗ trợ OCR/Ảnh)".to_string(),
            filename: "gemma-3-4b-it-Q4_K_M.gguf".to_string(),
            quantization: "Q4_K_M".to_string(),
            size_gb: 2.49,
            min_ram_gb: 8,
            vietnamese_score: "Tốt (8.6/10)".to_string(),
            supports_vision: true,
            recommended: false,
            download_url: "https://huggingface.co/bartowski/google_gemma-3-4b-it-GGUF/resolve/main/google_gemma-3-4b-it-Q4_K_M.gguf".to_string(),
            expected_sha256: None,
            description: "Mô hình nhẹ thế hệ mới hỗ trợ tốt tiếng Việt, phân tích hóa đơn và tài liệu văn phòng trên laptop 8–16GB.".to_string(),
        },
    ]
}

/// Resolve the recommended official prebuilt `llama-server` release archive for the detected host OS/Arch/GPU.
pub fn llama_server_binary_spec_for_host(hw: &HardwareProfile) -> LlamaServerBinarySpec {
    let tag = std::env::var("EVONET_LLAMA_CPP_TAG")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_LLAMA_CPP_RELEASE_TAG.to_string());
    let base = format!(
        "https://github.com/ggml-org/llama.cpp/releases/download/{}",
        tag
    );

    match (hw.os.as_str(), hw.arch.as_str()) {
        ("macos", "aarch64") => LlamaServerBinarySpec {
            id: format!("llama-server-{}-macos-arm64", tag),
            platform_label: "macOS Apple Silicon (Metal GPU)".to_string(),
            os: hw.os.clone(),
            arch: hw.arch.clone(),
            accelerator: "apple_silicon".to_string(),
            version_tag: tag.clone(),
            archive_format: "zip".to_string(),
            download_url: format!("{}/llama-{}-bin-macos-arm64.zip", base, tag),
            expected_sha256: None,
            binary_name: "llama-server".to_string(),
            size_mb_approx: 24,
        },
        ("macos", _) => LlamaServerBinarySpec {
            id: format!("llama-server-{}-macos-x64", tag),
            platform_label: "macOS Intel x64".to_string(),
            os: hw.os.clone(),
            arch: hw.arch.clone(),
            accelerator: "cpu_edge".to_string(),
            version_tag: tag.clone(),
            archive_format: "zip".to_string(),
            download_url: format!("{}/llama-{}-bin-macos-x64.zip", base, tag),
            expected_sha256: None,
            binary_name: "llama-server".to_string(),
            size_mb_approx: 22,
        },
        ("windows", _) => LlamaServerBinarySpec {
            id: format!("llama-server-{}-win-x64", tag),
            platform_label: if hw.accelerator == "nvidia_cuda" {
                "Windows x64 (Vulkan/CPU Universal)".to_string()
            } else {
                "Windows x64 (CPU AVX2)".to_string()
            },
            os: hw.os.clone(),
            arch: hw.arch.clone(),
            accelerator: hw.accelerator.clone(),
            version_tag: tag.clone(),
            archive_format: "zip".to_string(),
            download_url: format!("{}/llama-{}-bin-win-avx2-x64.zip", base, tag),
            expected_sha256: None,
            binary_name: "llama-server.exe".to_string(),
            size_mb_approx: 28,
        },
        _ => LlamaServerBinarySpec {
            id: format!("llama-server-{}-ubuntu-x64", tag),
            platform_label: "Linux x86_64 (CPU AVX2/OpenMP)".to_string(),
            os: hw.os.clone(),
            arch: hw.arch.clone(),
            accelerator: hw.accelerator.clone(),
            version_tag: tag.clone(),
            archive_format: "zip".to_string(),
            download_url: format!("{}/llama-{}-bin-ubuntu-x64.zip", base, tag),
            expected_sha256: None,
            binary_name: "llama-server".to_string(),
            size_mb_approx: 26,
        },
    }
}

/// Resolve the recommended official prebuilt `onnxruntime` runtime archive for the detected host OS/Arch.
pub fn onnxruntime_binary_spec_for_host(hw: &HardwareProfile) -> OnnxRuntimeBinarySpec {
    let ver = std::env::var("EVONET_ONNXRUNTIME_VERSION")
        .ok()
        .map(|s| s.trim().trim_start_matches('v').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_ONNXRUNTIME_VERSION.to_string());
    let base = format!(
        "https://github.com/microsoft/onnxruntime/releases/download/v{}",
        ver
    );

    match (hw.os.as_str(), hw.arch.as_str()) {
        ("macos", "aarch64") => OnnxRuntimeBinarySpec {
            id: format!("onnxruntime-osx-arm64-{}", ver),
            platform_label: "macOS Apple Silicon (arm64)".to_string(),
            os: hw.os.clone(),
            arch: hw.arch.clone(),
            version: ver.clone(),
            archive_format: "tgz".to_string(),
            download_url: format!("{}/onnxruntime-osx-arm64-{}.tgz", base, ver),
            expected_sha256: None,
            dylib_name: "libonnxruntime.dylib".to_string(),
            size_mb_approx: 14,
        },
        ("macos", _) => OnnxRuntimeBinarySpec {
            id: format!("onnxruntime-osx-x86_64-{}", ver),
            platform_label: "macOS Intel (x86_64)".to_string(),
            os: hw.os.clone(),
            arch: hw.arch.clone(),
            version: ver.clone(),
            archive_format: "tgz".to_string(),
            download_url: format!("{}/onnxruntime-osx-x86_64-{}.tgz", base, ver),
            expected_sha256: None,
            dylib_name: "libonnxruntime.dylib".to_string(),
            size_mb_approx: 14,
        },
        ("windows", "aarch64") => OnnxRuntimeBinarySpec {
            id: format!("onnxruntime-win-arm64-{}", ver),
            platform_label: "Windows ARM64".to_string(),
            os: hw.os.clone(),
            arch: hw.arch.clone(),
            version: ver.clone(),
            archive_format: "zip".to_string(),
            download_url: format!("{}/onnxruntime-win-arm64-{}.zip", base, ver),
            expected_sha256: None,
            dylib_name: "onnxruntime.dll".to_string(),
            size_mb_approx: 16,
        },
        ("windows", _) => OnnxRuntimeBinarySpec {
            id: format!("onnxruntime-win-x64-{}", ver),
            platform_label: "Windows x64".to_string(),
            os: hw.os.clone(),
            arch: hw.arch.clone(),
            version: ver.clone(),
            archive_format: "zip".to_string(),
            download_url: format!("{}/onnxruntime-win-x64-{}.zip", base, ver),
            expected_sha256: None,
            dylib_name: "onnxruntime.dll".to_string(),
            size_mb_approx: 16,
        },
        (_, "aarch64") => OnnxRuntimeBinarySpec {
            id: format!("onnxruntime-linux-aarch64-{}", ver),
            platform_label: "Linux ARM64".to_string(),
            os: hw.os.clone(),
            arch: hw.arch.clone(),
            version: ver.clone(),
            archive_format: "tgz".to_string(),
            download_url: format!("{}/onnxruntime-linux-aarch64-{}.tgz", base, ver),
            expected_sha256: None,
            dylib_name: "libonnxruntime.so".to_string(),
            size_mb_approx: 15,
        },
        _ => OnnxRuntimeBinarySpec {
            id: format!("onnxruntime-linux-x64-{}", ver),
            platform_label: "Linux x86_64".to_string(),
            os: hw.os.clone(),
            arch: hw.arch.clone(),
            version: ver.clone(),
            archive_format: "tgz".to_string(),
            download_url: format!("{}/onnxruntime-linux-x64-{}.tgz", base, ver),
            expected_sha256: None,
            dylib_name: "libonnxruntime.so".to_string(),
            size_mb_approx: 15,
        },
    }
}

/// Fail-closed streaming SHA-256 verification for a local file (e.g. downloaded ONNX Runtime archive or dylib).
pub fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<String, String> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Mã SHA-256 dự kiến không hợp lệ (bắt buộc đúng 64 ký tự hex).".to_string());
    }
    let mut file = File::open(path).map_err(|e| {
        format!(
            "Không mở được tệp '{}' để kiểm tra SHA-256: {}",
            path.display(),
            e
        )
    })?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| {
            format!(
                "Lỗi đọc tệp '{}' khi tính SHA-256: {}",
                path.display(),
                e
            )
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = hex::encode(hasher.finalize());
    let mut diff = 0u8;
    for (a, b) in actual.bytes().zip(expected.bytes()) {
        diff |= a ^ b;
    }
    if diff != 0 {
        return Err(format!(
            "SHA-256 không khớp cho '{}': dự kiến {}..., thực tế {}...",
            path.display(),
            &expected[..12],
            &actual[..12]
        ));
    }
    Ok(actual)
}

/// Optional cryptographic verification policy for a downloaded file.
#[derive(Debug, Clone, Default)]
pub struct DownloadVerifyPolicy {
    pub expected_sha256: Option<String>,
    pub require_sha256: bool,
    pub pqc_signature: Option<PqcHybridEnvelope>,
    pub expected_ed25519_pub_hex: Option<String>,
    pub expected_mldsa65_pub_b64: Option<String>,
    pub require_pqc_signature: bool,
}

/// Manages active & recent streaming downloads with cancellation tokens and throttled progress snapshots.
pub struct DownloadManager {
    tasks: RwLock<HashMap<String, DownloadProgressEvent>>,
    cancel_flags: Mutex<HashMap<String, Arc<AtomicBool>>>,
    http: reqwest::Client,
}

impl Default for DownloadManager {
    fn default() -> Self {
        Self::new()
    }
}

impl DownloadManager {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .user_agent("EvoNet-Desktop/0.1.0 (ModelHub)")
            .build()
            .unwrap_or_default();
        Self {
            tasks: RwLock::new(HashMap::new()),
            cancel_flags: Mutex::new(HashMap::new()),
            http,
        }
    }

    pub fn list_tasks(&self) -> Vec<DownloadProgressEvent> {
        let mut items: Vec<DownloadProgressEvent> = self
            .tasks
            .read()
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default();
        items.sort_by(|a, b| b.download_id.cmp(&a.download_id));
        items
    }

    pub fn get_task(&self, download_id: &str) -> Option<DownloadProgressEvent> {
        self.tasks
            .read()
            .ok()
            .and_then(|m| m.get(download_id).cloned())
    }

    pub fn cancel_download(&self, download_id: &str) -> bool {
        if let Ok(flags) = self.cancel_flags.lock() {
            if let Some(flag) = flags.get(download_id) {
                flag.store(true, Ordering::SeqCst);
                return true;
            }
        }
        false
    }

    fn record_and_emit(
        &self,
        ev: DownloadProgressEvent,
        tx: Option<&mpsc::Sender<DownloadProgressEvent>>,
    ) {
        if let Ok(mut m) = self.tasks.write() {
            m.insert(ev.download_id.clone(), ev.clone());
            // Keep history bounded to latest 32 tasks
            if m.len() > 32 {
                let oldest_finished = m
                    .values()
                    .find(|t| {
                        matches!(
                            t.status.as_str(),
                            "completed" | "cancelled" | "failed"
                        )
                    })
                    .map(|t| t.download_id.clone());
                if let Some(k) = oldest_finished {
                    m.remove(&k);
                }
            }
        }
        if let Some(sender) = tx {
            let _ = sender.try_send(ev);
        }
    }

    /// Stream a file from `url` to `dest_path` (via `.part` atomic staging with Range resume,
    /// cancel support, live `DownloadProgressEvent`, and fail-closed `SHA-256` + `ML-DSA-65` verification).
    #[allow(clippy::too_many_arguments)]
    pub async fn download_file_verified(
        &self,
        download_id: Option<String>,
        item_id: &str,
        kind: &str,
        label: &str,
        url: &str,
        extra_headers: &[(String, String)],
        dest_path: &Path,
        policy: &DownloadVerifyPolicy,
        progress_tx: Option<mpsc::Sender<DownloadProgressEvent>>,
    ) -> Result<DownloadProgressEvent, String> {
        let dl_id = download_id.unwrap_or_else(|| format!("dl-{}", Uuid::new_v4().simple()));
        let cancel_flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut flags) = self.cancel_flags.lock() {
            flags.insert(dl_id.clone(), Arc::clone(&cancel_flag));
        }

        let res = self
            .run_download_inner(
                &dl_id,
                item_id,
                kind,
                label,
                url,
                extra_headers,
                dest_path,
                policy,
                &cancel_flag,
                progress_tx.as_ref(),
            )
            .await;

        if let Ok(mut flags) = self.cancel_flags.lock() {
            flags.remove(&dl_id);
        }
        res
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_download_inner(
        &self,
        dl_id: &str,
        item_id: &str,
        kind: &str,
        label: &str,
        url: &str,
        extra_headers: &[(String, String)],
        dest_path: &Path,
        policy: &DownloadVerifyPolicy,
        cancel_flag: &AtomicBool,
        progress_tx: Option<&mpsc::Sender<DownloadProgressEvent>>,
    ) -> Result<DownloadProgressEvent, String> {
        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Không tạo được thư mục đích: {}", e))?;
        }

        let part_path = PathBuf::from(format!("{}.part", dest_path.display()));
        let existing_part_len = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);

        self.record_and_emit(
            DownloadProgressEvent {
                download_id: dl_id.to_string(),
                item_id: item_id.to_string(),
                kind: kind.to_string(),
                label: label.to_string(),
                downloaded_bytes: existing_part_len,
                total_bytes: None,
                percent: 0.0,
                speed_mbps: 0.0,
                status: "starting".to_string(),
                local_path: None,
                sha256_hex: None,
                sha256_verified: false,
                pqc_verified: false,
                error: None,
            },
            progress_tx,
        );

        let mut req = self.http.get(url);
        for (k, v) in extra_headers {
            req = req.header(k.as_str(), v.as_str());
        }
        if existing_part_len > 0 {
            req = req.header("Range", format!("bytes={}-", existing_part_len));
        }

        let resp = req.send().await.map_err(|e| {
            let msg = format!("Lỗi kết nối khi tải '{}': {}", label, e);
            self.emit_failure(dl_id, item_id, kind, label, existing_part_len, None, &msg, progress_tx);
            msg
        })?;

        let status_code = resp.status();
        // Handle 416 Range Not Satisfiable by retrying cleanly from byte 0
        let (resp, resumed_offset) = if status_code.as_u16() == 416 && existing_part_len > 0 {
            let _ = fs::remove_file(&part_path);
            let mut retry = self.http.get(url);
            for (k, v) in extra_headers {
                retry = retry.header(k.as_str(), v.as_str());
            }
            let r2 = retry.send().await.map_err(|e| {
                let msg = format!("Lỗi tải lại '{}': {}", label, e);
                self.emit_failure(dl_id, item_id, kind, label, 0, None, &msg, progress_tx);
                msg
            })?;
            (r2, 0u64)
        } else if status_code.as_u16() == 206 && existing_part_len > 0 {
            (resp, existing_part_len)
        } else {
            (resp, 0u64)
        };

        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let detail = resp.text().await.unwrap_or_default();
            let msg = format!("Máy chủ trả về HTTP {} khi tải '{}': {}", code, label, detail.chars().take(160).collect::<String>());
            self.emit_failure(dl_id, item_id, kind, label, resumed_offset, None, &msg, progress_tx);
            return Err(msg);
        }

        // Capture server-supplied SHA-256 or PQC signature headers if present (e.g. EvoNet-Studio Enterprise)
        let header_sha256 = resp
            .headers()
            .get("X-EvoNet-Sha256")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| s.len() == 64);

        let total_bytes = resp
            .content_length()
            .map(|cl| cl + resumed_offset);

        let mut file = if resumed_offset > 0 {
            let mut f = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&part_path)
                .map_err(|e| format!("Không mở được tệp tạm để tải tiếp: {}", e))?;
            f.seek(SeekFrom::End(0))
                .map_err(|e| format!("Lỗi seek tệp tạm: {}", e))?;
            f
        } else {
            File::create(&part_path)
                .map_err(|e| format!("Không tạo được tệp tạm: {}", e))?
        };

        let mut hasher = Sha256::new();
        if resumed_offset > 0 {
            // Hash already-downloaded prefix so streaming SHA-256 covers the entire file accurately
            let mut reader = File::open(&part_path)
                .map_err(|e| format!("Không đọc lại được phần đã tải để tính SHA-256: {}", e))?;
            let mut buf = vec![0u8; 64 * 1024];
            let mut left = resumed_offset as usize;
            while left > 0 {
                let to_read = left.min(buf.len());
                let n = reader
                    .read(&mut buf[..to_read])
                    .map_err(|e| format!("Lỗi đọc phần đệm SHA-256: {}", e))?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                left -= n;
            }
        }

        let start = Instant::now();
        let mut last_emit = Instant::now() - Duration::from_secs(1);
        let mut downloaded = resumed_offset;
        let mut session_bytes = 0u64;
        let mut stream = resp.bytes_stream();

        while let Some(chunk_res) = stream.next().await {
            if cancel_flag.load(Ordering::SeqCst) {
                drop(file);
                let ev = DownloadProgressEvent {
                    download_id: dl_id.to_string(),
                    item_id: item_id.to_string(),
                    kind: kind.to_string(),
                    label: label.to_string(),
                    downloaded_bytes: downloaded,
                    total_bytes,
                    percent: calc_percent(downloaded, total_bytes),
                    speed_mbps: 0.0,
                    status: "cancelled".to_string(),
                    local_path: None,
                    sha256_hex: None,
                    sha256_verified: false,
                    pqc_verified: false,
                    error: Some("Người dùng đã hủy tải xuống.".to_string()),
                };
                self.record_and_emit(ev, progress_tx);
                return Err("Đã hủy tải xuống theo yêu cầu người dùng.".to_string());
            }

            let chunk = chunk_res.map_err(|e| {
                let msg = format!("Lỗi luồng mạng khi tải '{}': {}", label, e);
                self.emit_failure(dl_id, item_id, kind, label, downloaded, total_bytes, &msg, progress_tx);
                msg
            })?;
            file.write_all(&chunk).map_err(|e| {
                let msg = format!("Lỗi ghi ổ đĩa '{}': {}", label, e);
                self.emit_failure(dl_id, item_id, kind, label, downloaded, total_bytes, &msg, progress_tx);
                msg
            })?;
            hasher.update(&chunk);
            let n = chunk.len() as u64;
            downloaded += n;
            session_bytes += n;

            if last_emit.elapsed() >= Duration::from_millis(120) {
                let elapsed = start.elapsed().as_secs_f64().max(0.001);
                let speed_mbps = ((session_bytes as f64) / (1024.0 * 1024.0) / elapsed) as f32;
                self.record_and_emit(
                    DownloadProgressEvent {
                        download_id: dl_id.to_string(),
                        item_id: item_id.to_string(),
                        kind: kind.to_string(),
                        label: label.to_string(),
                        downloaded_bytes: downloaded,
                        total_bytes,
                        percent: calc_percent(downloaded, total_bytes),
                        speed_mbps: (speed_mbps * 100.0).round() / 100.0,
                        status: "downloading".to_string(),
                        local_path: None,
                        sha256_hex: None,
                        sha256_verified: false,
                        pqc_verified: false,
                        error: None,
                    },
                    progress_tx,
                );
                last_emit = Instant::now();
            }
        }
        file.flush().map_err(|e| format!("Lỗi flush ổ đĩa: {}", e))?;
        drop(file);

        // Phase 2: Fail-closed SHA-256 + PQC ML-DSA-65 cryptographic verification
        let actual_sha256 = hex::encode(hasher.finalize());
        self.record_and_emit(
            DownloadProgressEvent {
                download_id: dl_id.to_string(),
                item_id: item_id.to_string(),
                kind: kind.to_string(),
                label: label.to_string(),
                downloaded_bytes: downloaded,
                total_bytes: total_bytes.or(Some(downloaded)),
                percent: 99.0,
                speed_mbps: 0.0,
                status: "verifying".to_string(),
                local_path: None,
                sha256_hex: Some(actual_sha256.clone()),
                sha256_verified: false,
                pqc_verified: false,
                error: None,
            },
            progress_tx,
        );

        let policy_sha = policy
            .expected_sha256
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());

        if policy.require_sha256 && policy_sha.is_none() {
            let _ = fs::remove_file(&part_path);
            let msg = format!(
                "Chính sách bảo mật yêu cầu mã SHA-256 tin cậy (không chấp nhận tải không kiểm toàn vẹn) cho '{}'.",
                label
            );
            self.emit_failure(dl_id, item_id, kind, label, downloaded, total_bytes, &msg, progress_tx);
            return Err(msg);
        }

        // If both policy expected_sha256 and HTTP X-EvoNet-Sha256 are present, verify they agree
        if let (Some(ref exp), Some(ref hdr)) = (&policy_sha, &header_sha256) {
            if !exp.eq_ignore_ascii_case(hdr) {
                let _ = fs::remove_file(&part_path);
                let msg = format!(
                    "Header X-EvoNet-Sha256 không khớp SHA-256 tin cậy cho '{}' (đã xóa tệp).",
                    label
                );
                self.emit_failure(dl_id, item_id, kind, label, downloaded, total_bytes, &msg, progress_tx);
                return Err(msg);
            }
        }

        // Only trust header_sha256 when caller did NOT require an out-of-band SHA-256
        let expected_sha = if policy.require_sha256 {
            policy_sha
        } else {
            policy_sha.or(header_sha256)
        };

        let sha256_verified = if let Some(ref exp) = expected_sha {
            if !exp.eq_ignore_ascii_case(&actual_sha256) {
                let _ = fs::remove_file(&part_path);
                let msg = format!(
                    "CẢNH BÁO TOÀN VẸN SHA-256 không khớp cho '{}'! Dự kiến {}..., thực tế {}... (Đã xóa tệp lỗi).",
                    label,
                    &exp[..exp.len().min(12)],
                    &actual_sha256[..12]
                );
                self.emit_failure(dl_id, item_id, kind, label, downloaded, total_bytes, &msg, progress_tx);
                return Err(msg);
            }
            true
        } else {
            false
        };

        let mut pqc_verified = false;
        if let Some(ref pqc_env) = policy.pqc_signature {
            let (ed_pub, ml_pub) = match (
                policy.expected_ed25519_pub_hex.as_deref(),
                policy.expected_mldsa65_pub_b64.as_deref(),
            ) {
                (Some(e), Some(m)) if !e.is_empty() && !m.is_empty() => (e, m),
                _ => {
                    let _ = fs::remove_file(&part_path);
                    let msg = "Thiếu khóa công khai PQC (Ed25519 + ML-DSA-65) để xác thực chữ ký artifact.".to_string();
                    self.emit_failure(dl_id, item_id, kind, label, downloaded, total_bytes, &msg, progress_tx);
                    return Err(msg);
                }
            };
            verify_pqc_hybrid_envelope(pqc_env, ed_pub, ml_pub, "artifact")
                .map_err(|e| {
                    let _ = fs::remove_file(&part_path);
                    let msg = format!("Chữ ký hậu lượng tử PQC ML-DSA-65 không hợp lệ cho '{}': {}", label, e);
                    self.emit_failure(dl_id, item_id, kind, label, downloaded, total_bytes, &msg, progress_tx);
                    msg
                })?;
            let signed_sha = pqc_env
                .payload
                .get("sha256")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !signed_sha.eq_ignore_ascii_case(&actual_sha256) {
                let _ = fs::remove_file(&part_path);
                let msg = format!(
                    "SHA-256 trong chữ ký PQC ML-DSA-65 không khớp tệp tải về '{}' (đã chặn và xóa tệp).",
                    label
                );
                self.emit_failure(dl_id, item_id, kind, label, downloaded, total_bytes, &msg, progress_tx);
                return Err(msg);
            }
            pqc_verified = true;
        } else if policy.require_pqc_signature {
            let _ = fs::remove_file(&part_path);
            let msg = format!("Chính sách bảo mật yêu cầu chữ ký hậu lượng tử PQC ML-DSA-65 cho '{}'.", label);
            self.emit_failure(dl_id, item_id, kind, label, downloaded, total_bytes, &msg, progress_tx);
            return Err(msg);
        }

        fs::rename(&part_path, dest_path)
            .map_err(|e| format!("Không thể hoàn tất lưu tệp đích: {}", e))?;

        let done_ev = DownloadProgressEvent {
            download_id: dl_id.to_string(),
            item_id: item_id.to_string(),
            kind: kind.to_string(),
            label: label.to_string(),
            downloaded_bytes: downloaded,
            total_bytes: total_bytes.or(Some(downloaded)),
            percent: 100.0,
            speed_mbps: 0.0,
            status: "completed".to_string(),
            local_path: Some(dest_path.display().to_string()),
            sha256_hex: Some(actual_sha256),
            sha256_verified: sha256_verified || pqc_verified,
            pqc_verified,
            error: None,
        };
        self.record_and_emit(done_ev.clone(), progress_tx);
        Ok(done_ev)
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_failure(
        &self,
        dl_id: &str,
        item_id: &str,
        kind: &str,
        label: &str,
        downloaded: u64,
        total: Option<u64>,
        err: &str,
        progress_tx: Option<&mpsc::Sender<DownloadProgressEvent>>,
    ) {
        self.record_and_emit(
            DownloadProgressEvent {
                download_id: dl_id.to_string(),
                item_id: item_id.to_string(),
                kind: kind.to_string(),
                label: label.to_string(),
                downloaded_bytes: downloaded,
                total_bytes: total,
                percent: calc_percent(downloaded, total),
                speed_mbps: 0.0,
                status: "failed".to_string(),
                local_path: None,
                sha256_hex: None,
                sha256_verified: false,
                pqc_verified: false,
                error: Some(err.to_string()),
            },
            progress_tx,
        );
    }

    /// Download, verify (`SHA-256` / `ML-DSA-65`), and safely extract `llama-server` (+ companion `.so`/`.dylib`/`.dll`)
    /// into `<sidecar_bin_dir>` with full zip-slip protection.
    #[allow(clippy::too_many_arguments)]
    pub async fn install_llama_server_from_archive(
        &self,
        download_id: Option<String>,
        spec: &LlamaServerBinarySpec,
        sidecar_bin_dir: &Path,
        policy: &DownloadVerifyPolicy,
        progress_tx: Option<mpsc::Sender<DownloadProgressEvent>>,
    ) -> Result<DownloadProgressEvent, String> {
        fs::create_dir_all(sidecar_bin_dir)
            .map_err(|e| format!("Không tạo được thư mục sidecar bin: {}", e))?;
        let archive_ext = if spec.archive_format == "tar.gz" {
            "tar.gz"
        } else {
            "zip"
        };
        let staging_archive = sidecar_bin_dir.join(format!("{}.{}", spec.id, archive_ext));

        let dl_ev = self
            .download_file_verified(
                download_id,
                &spec.id,
                "llama_server",
                &format!("llama-server ({})", spec.platform_label),
                &spec.download_url,
                &[],
                &staging_archive,
                policy,
                progress_tx.clone(),
            )
            .await?;

        self.record_and_emit(
            DownloadProgressEvent {
                status: "extracting".to_string(),
                percent: 99.5,
                ..dl_ev.clone()
            },
            progress_tx.as_ref(),
        );

        let installed_bin = if archive_ext == "zip" {
            extract_llama_server_from_zip(&staging_archive, sidecar_bin_dir, &spec.binary_name)?
        } else {
            extract_llama_server_from_targz(&staging_archive, sidecar_bin_dir, &spec.binary_name)?
        };
        let _ = fs::remove_file(&staging_archive);

        let done_ev = DownloadProgressEvent {
            status: "completed".to_string(),
            percent: 100.0,
            local_path: Some(installed_bin.display().to_string()),
            ..dl_ev
        };
        self.record_and_emit(done_ev.clone(), progress_tx.as_ref());
        Ok(done_ev)
    }
}

fn calc_percent(downloaded: u64, total: Option<u64>) -> f32 {
    match total {
        Some(t) if t > 0 => (((downloaded as f64 / t as f64) * 100.0).min(100.0) * 10.0).round() as f32 / 10.0,
        _ => 0.0,
    }
}

fn is_safe_archive_member(name: &str) -> Option<String> {
    let p = Path::new(name);
    for comp in p.components() {
        match comp {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
            _ => {}
        }
    }
    let fname = p.file_name()?.to_str()?.trim();
    if fname.is_empty() || fname.starts_with('.') {
        return None;
    }
    Some(fname.to_string())
}

fn is_llama_runtime_asset(fname: &str, binary_name: &str) -> bool {
    if fname.eq_ignore_ascii_case(binary_name) {
        return true;
    }
    let low = fname.to_ascii_lowercase();
    low.ends_with(".dll")
        || low.ends_with(".dylib")
        || low.ends_with(".so")
        || low.contains(".so.")
        || low.ends_with(".metal")
}

const MAX_SIDECAR_EXTRACT_BYTES: u64 = 256 * 1024 * 1024;

/// Pure-Rust ZIP extractor for `llama-server` + companion runtime shared libraries (blocks Zip-Slip & zip bombs).
pub fn extract_llama_server_from_zip(
    zip_path: &Path,
    dest_bin_dir: &Path,
    binary_name: &str,
) -> Result<PathBuf, String> {
    let f = File::open(zip_path).map_err(|e| format!("Không mở được gói ZIP llama-server: {}", e))?;
    let mut archive = ZipArchive::new(f)
        .map_err(|e| format!("Gói ZIP llama-server bị hỏng hoặc không hợp lệ: {}", e))?;

    let mut found_bin: Option<PathBuf> = None;
    let mut total_extracted: u64 = 0;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("Lỗi đọc mục ZIP #{}: {}", i, e))?;
        if entry.is_dir() {
            continue;
        }
        let raw_name = entry.name().to_string();
        let Some(safe_fname) = is_safe_archive_member(&raw_name) else {
            return Err(format!("Từ chối đường dẫn nguy hiểm (Zip-Slip) trong gói tải về: {}", raw_name));
        };
        if !is_llama_runtime_asset(&safe_fname, binary_name) {
            continue;
        }

        let target = dest_bin_dir.join(&safe_fname);
        let mut out = File::create(&target)
            .map_err(|e| format!("Không ghi được tệp '{}': {}", safe_fname, e))?;
        let remaining = MAX_SIDECAR_EXTRACT_BYTES.saturating_sub(total_extracted);
        let mut limited = entry.take(remaining.saturating_add(1));
        let copied = std::io::copy(&mut limited, &mut out)
            .map_err(|e| format!("Lỗi giải nén '{}': {}", safe_fname, e))?;
        total_extracted = total_extracted.saturating_add(copied);
        if total_extracted > MAX_SIDECAR_EXTRACT_BYTES {
            drop(out);
            let _ = fs::remove_file(&target);
            return Err(format!(
                "Gói ZIP llama-server vượt quá giới hạn giải nén an toàn ({} MB).",
                MAX_SIDECAR_EXTRACT_BYTES / (1024 * 1024)
            ));
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if safe_fname.eq_ignore_ascii_case(binary_name) {
                0o755
            } else {
                0o644
            };
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(mode));
        }

        if safe_fname.eq_ignore_ascii_case(binary_name) {
            found_bin = Some(target);
        }
    }

    found_bin.ok_or_else(|| {
        format!(
            "Không tìm thấy tệp thực thi '{}' bên trong gói cài đặt llama.cpp.",
            binary_name
        )
    })
}

pub fn extract_llama_server_from_targz(
    targz_path: &Path,
    dest_bin_dir: &Path,
    binary_name: &str,
) -> Result<PathBuf, String> {
    extract_llama_server_from_targz_with_limit(
        targz_path,
        dest_bin_dir,
        binary_name,
        MAX_SIDECAR_EXTRACT_BYTES,
    )
}

fn extract_llama_server_from_targz_with_limit(
    targz_path: &Path,
    dest_bin_dir: &Path,
    binary_name: &str,
    max_extract_bytes: u64,
) -> Result<PathBuf, String> {
    let f = File::open(targz_path)
        .map_err(|e| format!("Không mở được gói .tar.gz llama-server: {}", e))?;
    let gz = flate2::read::GzDecoder::new(f);
    let mut archive = tar::Archive::new(gz);
    archive.set_preserve_permissions(false);
    archive.set_preserve_mtime(false);
    archive.set_unpack_xattrs(false);

    let entries = archive
        .entries()
        .map_err(|e| format!("Gói .tar.gz llama-server bị hỏng hoặc không hợp lệ: {}", e))?;

    let mut found_bin: Option<PathBuf> = None;
    let mut total_extracted: u64 = 0;

    for entry_res in entries {
        let entry = entry_res
            .map_err(|e| format!("Lỗi đọc mục trong gói .tar.gz: {}", e))?;
        let entry_type = entry.header().entry_type();

        // Block symlinks, hardlinks, device nodes, FIFOs portably across Linux/macOS/Windows!
        if entry_type.is_symlink()
            || entry_type.is_hard_link()
            || entry_type.is_character_special()
            || entry_type.is_block_special()
            || entry_type.is_fifo()
        {
            return Err(format!(
                "Từ chối tệp đặc biệt/symlink nguy hiểm trong .tar.gz ({:?}).",
                entry_type
            ));
        }

        // Inspect raw entry path bytes BEFORE normalization to catch `..`, `/...`, `\`
        let raw_bytes = entry.path_bytes();
        let raw_name = String::from_utf8_lossy(&raw_bytes).into_owned();
        if raw_name.contains('\0')
            || raw_name.starts_with('/')
            || raw_name.starts_with('\\')
            || raw_name.contains('\\')
            || raw_name.split('/').any(|seg| seg == "..")
        {
            return Err(format!(
                "Từ chối đường dẫn nguy hiểm (Tar-Slip) trong .tar.gz: {}",
                raw_name
            ));
        }

        if entry_type.is_dir() {
            continue;
        }
        if !entry_type.is_file() {
            continue;
        }

        let Some(safe_fname) = is_safe_archive_member(&raw_name) else {
            return Err(format!(
                "Từ chối đường dẫn nguy hiểm (Tar-Slip) trong .tar.gz: {}",
                raw_name
            ));
        };

        // Check declared header size as early bomb guard
        if let Ok(header_sz) = entry.header().size() {
            if total_extracted.saturating_add(header_sz) > max_extract_bytes {
                return Err(format!(
                    "Gói .tar.gz vượt quá giới hạn dung lượng giải nén an toàn ({} MB).",
                    max_extract_bytes / (1024 * 1024)
                ));
            }
        }

        if !is_llama_runtime_asset(&safe_fname, binary_name) {
            // Still bound-check uncompressed stream bytes to defeat tar bombs hidden in non-runtime files
            let remaining = max_extract_bytes.saturating_sub(total_extracted);
            let mut limited = entry.take(remaining.saturating_add(1));
            let skipped = std::io::copy(&mut limited, &mut std::io::sink())
                .map_err(|e| format!("Lỗi đọc mục '{}' trong .tar.gz: {}", safe_fname, e))?;
            total_extracted = total_extracted.saturating_add(skipped);
            if total_extracted > max_extract_bytes {
                return Err(format!(
                    "Gói .tar.gz vượt quá giới hạn dung lượng giải nén an toàn ({} MB).",
                    max_extract_bytes / (1024 * 1024)
                ));
            }
            continue;
        }

        let target = dest_bin_dir.join(&safe_fname);
        let mut out = File::create(&target)
            .map_err(|e| format!("Không ghi được tệp '{}': {}", safe_fname, e))?;
        let remaining = max_extract_bytes.saturating_sub(total_extracted);
        let mut limited = entry.take(remaining.saturating_add(1));
        let copied = std::io::copy(&mut limited, &mut out)
            .map_err(|e| format!("Lỗi giải nén '{}': {}", safe_fname, e))?;
        total_extracted = total_extracted.saturating_add(copied);
        if total_extracted > max_extract_bytes {
            drop(out);
            let _ = fs::remove_file(&target);
            return Err(format!(
                "Gói .tar.gz vượt quá giới hạn dung lượng giải nén an toàn ({} MB).",
                max_extract_bytes / (1024 * 1024)
            ));
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if safe_fname.eq_ignore_ascii_case(binary_name) {
                0o755
            } else {
                0o644
            };
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(mode));
        }

        if safe_fname.eq_ignore_ascii_case(binary_name) {
            found_bin = Some(target);
        }
    }

    found_bin.ok_or_else(|| format!("Không tìm thấy '{}' trong gói .tar.gz.", binary_name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pqc::{derive_pqc_hybrid_public_keys, sign_pqc_hybrid_envelope};
    use tempfile::TempDir;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock_file_server(payload: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..3 {
                if let Ok((mut sock, _)) = listener.accept().await {
                    let mut req_buf = [0u8; 2048];
                    let _ = sock.read(&mut req_buf).await;
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n",
                        payload.len()
                    );
                    let _ = sock.write_all(header.as_bytes()).await;
                    let _ = sock.write_all(&payload).await;
                    let _ = sock.shutdown().await;
                }
            }
        });
        format!("http://{}/model.gguf", addr)
    }

    #[tokio::test]
    async fn test_streaming_download_sha256_and_pqc_mldsa65_verification() {
        let tmp = TempDir::new().unwrap();
        let payload = b"GGUF\x03\x00\x00\x00EVONET_VIETNAMESE_MODEL_DATA_TEST_PAYLOAD".to_vec();
        let actual_sha = hex::encode(Sha256::digest(&payload));
        let url = spawn_mock_file_server(payload.clone()).await;

        // 1. Valid SHA-256 + valid PQC ML-DSA-65 + Ed25519 signature MUST succeed
        let secret = "EVONET_MODEL_HUB_TEST_SECRET";
        let pubs = derive_pqc_hybrid_public_keys(secret);
        let env = sign_pqc_hybrid_envelope(
            secret,
            serde_json::json!({ "artifact_id": "test-gguf", "sha256": actual_sha }),
            "artifact",
        )
        .unwrap();
        let ed_pub = pubs.ed25519_pub;
        let ml_pub = pubs.mldsa65_pub;
        let mgr = DownloadManager::new();
        let dest_ok = tmp.path().join("qwen-ok.gguf");
        let (tx, mut rx) = mpsc::channel(32);
        let ev = mgr
            .download_file_verified(
                None,
                "qwen-ok",
                "gguf",
                "Qwen Test",
                &url,
                &[],
                &dest_ok,
                &DownloadVerifyPolicy {
                    expected_sha256: Some(actual_sha.clone()),
                    require_sha256: true,
                    pqc_signature: Some(env.clone()),
                    expected_ed25519_pub_hex: Some(ed_pub.clone()),
                    expected_mldsa65_pub_b64: Some(ml_pub.clone()),
                    require_pqc_signature: true,
                },
                Some(tx),
            )
            .await
            .expect("valid signed download must pass");
        assert_eq!(ev.status, "completed");
        assert!(ev.sha256_verified);
        assert!(ev.pqc_verified);
        assert_eq!(fs::read(&dest_ok).unwrap(), payload);
        assert!(rx.try_recv().is_ok());

        // 2. Wrong SHA-256 MUST fail closed & delete staging `.part`
        let dest_bad = tmp.path().join("qwen-bad.gguf");
        let err = mgr
            .download_file_verified(
                None,
                "qwen-bad",
                "gguf",
                "Qwen Bad",
                &url,
                &[],
                &dest_bad,
                &DownloadVerifyPolicy {
                    expected_sha256: Some("0".repeat(64)),
                    ..Default::default()
                },
                None,
            )
            .await
            .unwrap_err();
        assert!(err.contains("SHA-256"));
        assert!(!dest_bad.exists());
        assert!(!PathBuf::from(format!("{}.part", dest_bad.display())).exists());
    }

    #[test]
    fn test_llama_server_zip_extraction_and_zip_slip_guard() {
        let tmp = TempDir::new().unwrap();
        let good_zip = tmp.path().join("llama-good.zip");
        {
            let f = File::create(&good_zip).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("build/bin/llama-server", opts).unwrap();
            z.write_all(b"#!/bin/sh\necho ok\n").unwrap();
            z.start_file("build/bin/libllama.so.0", opts).unwrap();
            z.write_all(b"ELF_FAKE_LIB").unwrap();
            z.finish().unwrap();
        }
        let bin_dir = tmp.path().join("bin");
        fs::create_dir_all(&bin_dir).unwrap();
        let extracted = extract_llama_server_from_zip(&good_zip, &bin_dir, "llama-server").unwrap();
        assert!(extracted.is_file());
        assert!(bin_dir.join("libllama.so.0").is_file());

        // Malicious Zip-Slip entry MUST be rejected
        let evil_zip = tmp.path().join("evil.zip");
        {
            let f = File::create(&evil_zip).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("../../etc/evil", opts).unwrap();
            z.write_all(b"pwned").unwrap();
            z.finish().unwrap();
        }
        let err = extract_llama_server_from_zip(&evil_zip, &bin_dir, "llama-server").unwrap_err();
        assert!(err.contains("Zip-Slip"));
    }

    #[test]
    fn test_pure_rust_targz_extraction_and_traversal_symlink_bomb_guards() {
        use flate2::{write::GzEncoder, Compression};

        let tmp = TempDir::new().unwrap();
        let bin_dir = tmp.path().join("bin");
        fs::create_dir_all(&bin_dir).unwrap();

        // 1. Valid .tar.gz extracts llama-server + shared lib portably
        let good_tgz = tmp.path().join("llama-good.tar.gz");
        {
            let f = File::create(&good_tgz).unwrap();
            let enc = GzEncoder::new(f, Compression::default());
            let mut tar = tar::Builder::new(enc);
            let bin_bytes = b"#!/bin/sh\necho ok\n";
            let mut hdr = tar::Header::new_gnu();
            hdr.set_size(bin_bytes.len() as u64);
            hdr.set_mode(0o755);
            hdr.set_cksum();
            tar.append_data(&mut hdr, "build/bin/llama-server", &bin_bytes[..]).unwrap();

            let lib_bytes = b"ELF_LIB_BYTES";
            let mut lhdr = tar::Header::new_gnu();
            lhdr.set_size(lib_bytes.len() as u64);
            lhdr.set_mode(0o644);
            lhdr.set_cksum();
            tar.append_data(&mut lhdr, "build/bin/libggml.so.0", &lib_bytes[..]).unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        let extracted = extract_llama_server_from_targz(&good_tgz, &bin_dir, "llama-server").unwrap();
        assert!(extracted.is_file());
        assert!(bin_dir.join("libggml.so.0").is_file());

        // 2. Traversal (`../evil`) in raw tar header MUST be rejected!
        let trav_tgz = tmp.path().join("traversal.tar.gz");
        {
            let f = File::create(&trav_tgz).unwrap();
            let enc = GzEncoder::new(f, Compression::default());
            let mut tar = tar::Builder::new(enc);
            let data = b"pwned";
            let mut hdr = tar::Header::new_gnu();
            hdr.as_gnu_mut().unwrap().name[..14].copy_from_slice(b"../../etc/evil");
            hdr.set_size(data.len() as u64);
            hdr.set_mode(0o644);
            hdr.set_cksum();
            tar.append(&hdr, &data[..]).unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        let trav_err = extract_llama_server_from_targz(&trav_tgz, &bin_dir, "llama-server").unwrap_err();
        assert!(trav_err.contains("Tar-Slip"));

        // 3. Symlink entry inside .tar.gz MUST be rejected!
        let sym_tgz = tmp.path().join("symlink.tar.gz");
        {
            let f = File::create(&sym_tgz).unwrap();
            let enc = GzEncoder::new(f, Compression::default());
            let mut tar = tar::Builder::new(enc);
            let mut hdr = tar::Header::new_gnu();
            hdr.set_entry_type(tar::EntryType::Symlink);
            hdr.set_size(0);
            hdr.set_mode(0o777);
            tar.append_link(&mut hdr, "llama-server", "/etc/passwd").unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        let sym_err = extract_llama_server_from_targz(&sym_tgz, &bin_dir, "llama-server").unwrap_err();
        assert!(sym_err.contains("symlink"));

        // 4. Uncompressed tar bomb exceeding cap MUST be rejected!
        let bomb_tgz = tmp.path().join("bomb.tar.gz");
        {
            let f = File::create(&bomb_tgz).unwrap();
            let enc = GzEncoder::new(f, Compression::fast());
            let mut tar = tar::Builder::new(enc);
            let big_zeros = vec![0u8; 2 * 1024 * 1024];
            let mut hdr = tar::Header::new_gnu();
            hdr.set_size(big_zeros.len() as u64);
            hdr.set_mode(0o755);
            hdr.set_cksum();
            tar.append_data(&mut hdr, "llama-server", &big_zeros[..]).unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        let bomb_err = extract_llama_server_from_targz_with_limit(
            &bomb_tgz,
            &bin_dir,
            "llama-server",
            1024 * 1024, // 1 MB cap vs 2 MB payload
        )
        .unwrap_err();
        assert!(bomb_err.contains("giới hạn"));
    }

    #[test]
    fn test_onnxruntime_binary_spec_and_verify_file_sha256() {
        let hw = crate::engines::detect_hardware_profile();
        let spec = onnxruntime_binary_spec_for_host(&hw);
        assert!(spec.download_url.starts_with("https://github.com/microsoft/onnxruntime/releases/"));
        assert!(!spec.dylib_name.is_empty());

        let tmp = TempDir::new().unwrap();
        let sample = tmp.path().join("libonnxruntime.so");
        let payload = b"ONNXRUNTIME_ARCHIVE_SAMPLE_BYTES_V1";
        fs::write(&sample, payload).unwrap();
        let expected = hex::encode(Sha256::digest(payload));

        // 1. Valid SHA-256 succeeds (case-insensitive)
        let verified = verify_file_sha256(&sample, &expected.to_ascii_uppercase()).unwrap();
        assert_eq!(verified, expected);

        // 2. Wrong SHA-256 fails closed
        let mismatch = verify_file_sha256(&sample, &"f".repeat(64)).unwrap_err();
        assert!(mismatch.contains("SHA-256"));

        // 3. Malformed hex fails closed
        assert!(verify_file_sha256(&sample, "not-a-sha256").is_err());

        // 4. Missing file fails closed
        assert!(verify_file_sha256(&tmp.path().join("missing.so"), &expected).is_err());
    }
}
