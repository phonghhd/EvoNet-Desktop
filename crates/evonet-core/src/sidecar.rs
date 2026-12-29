//! Managed Local Sidecar Lifecycle Manager (`llama-server` for `llama.cpp` GGUF models).
//!
//! Keeps the EvoNet Desktop installer < 15 MB while delivering zero-config offline inference:
//! - Discovers local `.gguf` models (Personal + Enterprise `@production` downloads)
//! - Spawns/monitors/stops `llama-server` cleanly on `127.0.0.1:<port>`
//! - Automatically reaps idle `llama-server` processes after inactivity to free laptop RAM/VRAM
//! - Guarantees no orphan child process survives app exit via `Drop`

use crate::types::{LocalGgufFile, SidecarStatus};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

struct RunningSidecar {
    child: Child,
    pid: u32,
    model_path: PathBuf,
    model_name: String,
    port: u16,
    api_key: String,
    started_at: Instant,
    last_activity: Instant,
}

pub struct ManagedSidecarManager {
    data_root: PathBuf,
    running: Mutex<Option<RunningSidecar>>,
}

impl ManagedSidecarManager {
    pub fn new(data_root: PathBuf) -> Self {
        Self {
            data_root,
            running: Mutex::new(None),
        }
    }

    pub fn sidecar_bin_dir(&self) -> PathBuf {
        self.data_root.join("sidecars").join("bin")
    }

    /// Locate `llama-server` (or `llama-server.exe`) inside `<data_root>/sidecars/bin` or OS `PATH`.
    pub fn find_llama_server_binary(&self) -> Option<PathBuf> {
        let bin_name = if cfg!(windows) {
            "llama-server.exe"
        } else {
            "llama-server"
        };
        let local = self.sidecar_bin_dir().join(bin_name);
        if local.is_file() {
            return Some(local);
        }
        // Check PATH
        if let Ok(path_var) = std::env::var("PATH") {
            for dir in std::env::split_paths(&path_var) {
                let cand = dir.join(bin_name);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
        None
    }

    /// List all local `.gguf` models across personal (`models/gguf/`) and corporate (`models/enterprise_gguf/`).
    pub fn list_local_gguf_files(&self) -> Vec<LocalGgufFile> {
        let mut out = Vec::new();
        let dirs = [
            ("enterprise", self.data_root.join("models").join("enterprise_gguf")),
            ("personal", self.data_root.join("models").join("gguf")),
        ];
        for (source, dir) in dirs {
            if !dir.is_dir() {
                continue;
            }
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_file()
                        && p.extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.eq_ignore_ascii_case("gguf"))
                            .unwrap_or(false)
                    {
                        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                        let name = p
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_default();
                        out.push(LocalGgufFile {
                            name,
                            path: p.display().to_string(),
                            source: source.to_string(),
                            size_bytes,
                        });
                    }
                }
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    pub fn touch_activity(&self) {
        if let Ok(mut g) = self.running.lock() {
            if let Some(ref mut proc) = *g {
                proc.last_activity = Instant::now();
            }
        }
    }

    /// Return the ephemeral per-launch API key for the managed `llama-server` instance (if running).
    pub fn current_api_key(&self) -> Option<String> {
        if let Ok(g) = self.running.lock() {
            return g.as_ref().map(|p| p.api_key.clone());
        }
        None
    }

    /// Reap idle `llama-server` if inactive for more than `max_idle_secs` (saves laptop RAM & battery).
    pub fn reap_if_idle(&self, max_idle_secs: u64) -> bool {
        if let Ok(mut g) = self.running.lock() {
            if let Some(ref mut proc) = *g {
                if proc.last_activity.elapsed() >= Duration::from_secs(max_idle_secs) {
                    let _ = proc.child.kill();
                    let _ = proc.child.wait();
                    *g = None;
                    return true;
                }
            }
        }
        false
    }

    pub fn status(&self) -> SidecarStatus {
        let bin = self.find_llama_server_binary();
        let gguf_files = self.list_local_gguf_files();
        if let Ok(mut g) = self.running.lock() {
            // Check if process exited unexpectedly
            if let Some(ref mut proc) = *g {
                if let Ok(Some(_)) = proc.child.try_wait() {
                    *g = None;
                }
            }
            if let Some(ref proc) = *g {
                return SidecarStatus {
                    binary_installed: bin.is_some(),
                    binary_path: bin.map(|p| p.display().to_string()),
                    running: true,
                    pid: Some(proc.pid),
                    port: proc.port,
                    active_model_name: Some(proc.model_name.clone()),
                    active_model_path: Some(proc.model_path.display().to_string()),
                    uptime_secs: proc.started_at.elapsed().as_secs(),
                    idle_secs: proc.last_activity.elapsed().as_secs(),
                    local_gguf_files: gguf_files,
                };
            }
        }
        SidecarStatus {
            binary_installed: bin.is_some(),
            binary_path: bin.map(|p| p.display().to_string()),
            running: false,
            pid: None,
            port: 18081,
            active_model_name: None,
            active_model_path: None,
            uptime_secs: 0,
            idle_secs: 0,
            local_gguf_files: gguf_files,
        }
    }

    /// Spawn `llama-server` on `127.0.0.1:<port>` for the given `.gguf` file.
    pub fn start_llama_server(
        &self,
        model_path: &Path,
        port: u16,
        ctx_size: u32,
        gpu_layers: i32,
    ) -> Result<SidecarStatus, String> {
        let bin = self.find_llama_server_binary().ok_or_else(|| {
            format!(
                "Chưa tìm thấy tệp thực thi 'llama-server'. Hãy đặt llama-server vào {} hoặc cài đặt llama.cpp vào PATH (hoặc dùng Ollama có sẵn).",
                self.sidecar_bin_dir().display()
            )
        })?;
        if !model_path.is_file() {
            return Err(format!("Không tìm thấy file model GGUF: {}", model_path.display()));
        }
        if !model_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("gguf"))
            .unwrap_or(false)
        {
            return Err("Tệp mô hình cho llama-server bắt buộc có phần mở rộng .gguf.".to_string());
        }

        self.stop_llama_server();

        // P1: Protect local llama-server (127.0.0.1:<port>) with a per-launch CSPRNG API key
        // passed via LLAMA_API_KEY env var (NEVER CLI argv, preventing /proc/<pid>/cmdline leak!).
        let mut raw_key = [0u8; 24];
        rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut raw_key);
        let api_key = format!("evn_llama_{}", hex::encode(raw_key));

        let child = Command::new(&bin)
            .args([
                "--model",
                &model_path.display().to_string(),
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--ctx-size",
                &ctx_size.max(2048).to_string(),
                "-ngl",
                &gpu_layers.to_string(),
            ])
            .env("LLAMA_API_KEY", &api_key)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Không thể khởi chạy llama-server: {}", e))?;

        let pid = child.id();
        let model_name = model_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "model.gguf".to_string());
        let now = Instant::now();

        if let Ok(mut g) = self.running.lock() {
            *g = Some(RunningSidecar {
                child,
                pid,
                model_path: model_path.to_path_buf(),
                model_name,
                port,
                api_key,
                started_at: now,
                last_activity: now,
            });
        }
        Ok(self.status())
    }

    pub fn stop_llama_server(&self) -> SidecarStatus {
        if let Ok(mut g) = self.running.lock() {
            if let Some(mut proc) = g.take() {
                let _ = proc.child.kill();
                let _ = proc.child.wait();
            }
        }
        self.status()
    }
}

impl Drop for ManagedSidecarManager {
    fn drop(&mut self) {
        let _ = self.stop_llama_server();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_sidecar_gguf_discovery_and_status() {
        let tmp = TempDir::new().unwrap();
        let ent_dir = tmp.path().join("models").join("enterprise_gguf");
        std::fs::create_dir_all(&ent_dir).unwrap();
        std::fs::write(ent_dir.join("evonet-vn-prod.gguf"), b"GGUF_TEST").unwrap();

        let mgr = ManagedSidecarManager::new(tmp.path().to_path_buf());
        let st = mgr.status();
        assert!(!st.running);
        assert_eq!(st.local_gguf_files.len(), 1);
        assert_eq!(st.local_gguf_files[0].source, "enterprise");
        assert_eq!(st.local_gguf_files[0].name, "evonet-vn-prod.gguf");
    }
}
