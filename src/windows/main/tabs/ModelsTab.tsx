import { useState } from "preact/hooks";
import { bridge } from "../../../lib/bridge";
import type {
  AppStateSummary,
  DownloadProgressEvent,
  HardwareBundleResponse,
  StudioArtifactsPayload,
} from "../../../lib/types";
import type { LocalRuntime } from "./tabTypes";

export interface ModelsTabProps {
  state: AppStateSummary | null;
  hwBundle: HardwareBundleResponse;
  studioArtifacts: StudioArtifactsPayload | null;
  activeDownloads: Record<string, DownloadProgressEvent>;
  onHwBundleChange: (hw: HardwareBundleResponse) => void;
  onStudioArtifactsChange: (artifacts: StudioArtifactsPayload | null) => void;
  onTrackDownload: (ev: DownloadProgressEvent) => void;
  onSelectModel: (runtime: LocalRuntime, model: string, goChat: boolean) => void;
  notify: (msg: string) => void;
}

export function ModelsTab({
  state,
  hwBundle,
  studioArtifacts,
  activeDownloads,
  onHwBundleChange,
  onStudioArtifactsChange,
  onTrackDownload,
  onSelectModel,
  notify,
}: ModelsTabProps) {
  const [artifactBusyId, setArtifactBusyId] = useState<string | null>(null);
  const downloads = Object.values(activeDownloads);

  async function refreshHw() {
    onHwBundleChange(await bridge.getHardwareAndEngines());
  }

  async function runBusy(id: string, fn: () => Promise<void>, errPrefix: string) {
    setArtifactBusyId(id);
    try {
      await fn();
    } catch (e) {
      notify(`${errPrefix}: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setArtifactBusyId(null);
    }
  }

  async function startLlamaWith(path: string, name: string, goChat: boolean) {
    try {
      await bridge.sidecarStartLlama(path);
      onSelectModel("llama_cpp", name, goChat);
      await refreshHw();
      notify(`✓ Đã khởi chạy llama-server với ${name}!`);
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e));
    }
  }

  return (
    <div class="panel-scroll">
      <div class="panel-inner">
        <div class="card">
          <h3>⚡ Multi-Accelerator HAL (Tự động nhận diện phần cứng)</h3>
          <div class="grid-3" style="margin-top:10px;">
            <div class="card" style="padding:10px;">
              <div style="font-size:11.5px;color:var(--text-muted);">Hệ thống &amp; CPU</div>
              <strong>{hwBundle.hardware.os.toUpperCase()} • {hwBundle.hardware.arch}</strong>
              <div style="font-size:12px;color:var(--text-muted);">
                {hwBundle.hardware.cpu_cores} nhân • {hwBundle.hardware.total_ram_gb} GB RAM
              </div>
            </div>
            <div class="card" style="padding:10px;">
              <div style="font-size:11.5px;color:var(--text-muted);">Bộ tăng tốc AI</div>
              <strong>{hwBundle.hardware.accelerator}</strong>
              <div style="font-size:12px;color:var(--text-muted);">
                {hwBundle.hardware.gpu_name || "CPU AVX2 / NEON"}
              </div>
            </div>
            <div class="card" style="padding:10px;">
              <div style="font-size:11.5px;color:var(--text-muted);">Khuyến nghị tối ưu</div>
              <strong>{hwBundle.hardware.recommended_llm_tier}</strong>
              <div style="font-size:12px;color:var(--text-muted);">
                Embedding: {hwBundle.hardware.recommended_embedding_preset}
              </div>
            </div>
          </div>
          <div style="display:flex;gap:8px;margin-top:12px;flex-wrap:wrap;">
            <span class={`chip ${hwBundle.engines.ollama_running ? "chip-ok" : "chip-warn"}`}>
              Ollama ({hwBundle.engines.ollama_models.length} models)
            </span>
            <span class={`chip ${hwBundle.engines.llama_server_running ? "chip-ok" : ""}`}>
              llama.cpp Sidecar
            </span>
            <span class={`chip ${hwBundle.engines.mlx_server_running ? "chip-ok" : ""}`}>
              Apple MLX Server
            </span>
            <span class="chip chip-violet">
              ONNX Embedding: {hwBundle.embedding_status.preset_id} ({hwBundle.embedding_status.engine_kind})
            </span>
          </div>
        </div>

        {state?.enterprise_connected && (
          <div class="card">
            <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">
              <h3>🏢 Kho Model Nội Bộ &amp; ONNX Air-Gapped (Từ EvoNet-Studio)</h3>
              <button
                class="btn btn-sm"
                onClick={() =>
                  bridge
                    .enterpriseListArtifacts()
                    .then((a) => {
                      onStudioArtifactsChange(a);
                      notify("✓ Đã đồng bộ danh sách Model & ONNX từ EvoNet-Studio.");
                    })
                    .catch((e) => notify(e instanceof Error ? e.message : String(e)))
                }
              >
                🔄 Làm mới từ Studio
              </button>
            </div>
            <p style="font-size:12.5px;color:var(--text-muted);margin:4px 0 10px;">
              Tải trực tiếp mô hình GGUF <code>@production</code> công ty đã fine-tune bằng <code>vietnamese-ai</code> (chạy Hybrid Offline Failover) và gói ONNX <code>bge-m3</code> / <code>e5-small</code> có kiểm tra <strong>SHA-256</strong> mà không cần truy cập HuggingFace.
            </p>
            {!studioArtifacts ? (
              <p style="font-size:12.5px;color:var(--text-muted);">Đang kiểm tra kho artifact của EvoNet-Studio...</p>
            ) : (
              <div class="grid-2">
                <div class="card" style="padding:11px;">
                  <strong style="font-size:13px;">🧠 Model GGUF Nội Bộ ({studioArtifacts.gguf_models.length})</strong>
                  {!studioArtifacts.allow_local_fallback ? (
                    <div class="chip chip-warn" style="margin-top:8px;border-radius:8px;">
                      🔒 Admin đã tắt quyền tải GGUF chạy offline (allow_local_fallback = false).
                    </div>
                  ) : studioArtifacts.gguf_models.length === 0 ? (
                    <p style="font-size:12px;color:var(--text-muted);margin-top:6px;">
                      Chưa có tệp .gguf nào trong thư mục outputs của Studio.
                    </p>
                  ) : (
                    <div style="display:flex;flex-direction:column;gap:7px;margin-top:8px;">
                      {studioArtifacts.gguf_models.map((g) => (
                        <div key={g.id} style="display:flex;align-items:center;gap:8px;padding:7px 9px;border-radius:8px;background:var(--surface);border:1px solid var(--border);">
                          <div style="flex:1;min-width:0;">
                            <div style="font-weight:600;font-size:12.5px;overflow:hidden;text-overflow:ellipsis;">
                              {g.name} {g.is_production && <span class="chip chip-ok" style="font-size:10px;padding:1px 6px;">@production</span>}
                            </div>
                            <div style="font-size:11px;color:var(--text-muted);">
                              {(g.size_bytes / (1024 * 1024)).toFixed(1)} MB • SHA256: {g.sha256.slice(0, 10)}…
                            </div>
                          </div>
                          <button
                            class="btn btn-sm btn-primary"
                            disabled={artifactBusyId === g.id}
                            onClick={() =>
                              void runBusy(
                                g.id,
                                async () => {
                                  const res = await bridge.enterpriseDownloadGgufModel(g.id, onTrackDownload);
                                  onTrackDownload(res);
                                  await refreshHw();
                                  notify(`✓ Đã tải ${g.name} (${res.sha256_verified ? "SHA-256 ✓" : "ok"}${res.pqc_verified ? " • PQC ML-DSA-65 ✓" : ""})`);
                                },
                                "Lỗi tải GGUF"
                              )
                            }
                          >
                            {artifactBusyId === g.id ? "Đang tải..." : "⬇️ Tải Offline"}
                          </button>
                        </div>
                      ))}
                    </div>
                  )}
                </div>

                <div class="card" style="padding:11px;">
                  <strong style="font-size:13px;">🧬 Gói ONNX Embedding Air-Gapped ({studioArtifacts.onnx_bundles.length})</strong>
                  {studioArtifacts.onnx_bundles.length === 0 ? (
                    <p style="font-size:12px;color:var(--text-muted);margin-top:6px;">
                      Chưa có gói ONNX trong <code>data/models/embeddings/</code> của Studio.
                    </p>
                  ) : (
                    <div style="display:flex;flex-direction:column;gap:7px;margin-top:8px;">
                      {studioArtifacts.onnx_bundles.map((o) => (
                        <div key={o.id} style="display:flex;align-items:center;gap:8px;padding:7px 9px;border-radius:8px;background:var(--surface);border:1px solid var(--border);">
                          <div style="flex:1;">
                            <div style="font-weight:600;font-size:12.5px;">{o.name}</div>
                            <div style="font-size:11px;color:var(--text-muted);">
                              {(o.total_bytes / (1024 * 1024)).toFixed(1)} MB • {o.files.length} tệp (SHA-256)
                            </div>
                          </div>
                          <button
                            class="btn btn-sm btn-ok"
                            disabled={artifactBusyId === o.id}
                            onClick={() =>
                              void runBusy(
                                o.id,
                                async () => {
                                  const res = await bridge.enterpriseSyncOnnxBundle(o.id);
                                  await refreshHw();
                                  notify(`✓ Đã đồng bộ ONNX Air-Gapped '${o.id}' (${res.sha256_verified ? "SHA-256 khớp" : "ok"})!`);
                                },
                                "Lỗi đồng bộ ONNX"
                              )
                            }
                          >
                            {artifactBusyId === o.id ? "Đang đồng bộ..." : "⬇️ Đồng bộ ONNX"}
                          </button>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              </div>
            )}
          </div>
        )}

        {downloads.length > 0 && (
          <div class="card">
            <h3>⬇️ Tiến trình Tải xuống &amp; Xác minh SHA-256 / PQC ML-DSA-65</h3>
            <div style="display:flex;flex-direction:column;gap:8px;margin-top:8px;">
              {downloads.map((dl) => (
                <div key={dl.download_id} style="padding:9px 11px;border-radius:9px;background:var(--surface);border:1px solid var(--border);display:flex;flex-direction:column;gap:5px;">
                  <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;font-size:12.5px;">
                    <strong>{dl.label}</strong>
                    <div style="display:flex;gap:6px;align-items:center;">
                      <span class={`chip ${dl.status === "completed" ? "chip-ok" : dl.status === "failed" || dl.status === "cancelled" ? "chip-danger" : "chip-violet"}`}>
                        {dl.status === "downloading" ? `${dl.percent.toFixed(1)}% • ${dl.speed_mbps.toFixed(1)} MB/s` : dl.status.toUpperCase()}
                      </span>
                      {dl.sha256_verified && <span class="chip chip-ok">SHA-256 ✓</span>}
                      {dl.pqc_verified && <span class="chip chip-ok">ML-DSA-65 ✓</span>}
                      {(dl.status === "starting" || dl.status === "downloading") && (
                        <button class="btn btn-sm btn-danger" onClick={() => void bridge.cancelDownload(dl.download_id)}>✕ Hủy</button>
                      )}
                    </div>
                  </div>
                  <div style="height:6px;border-radius:4px;background:var(--border);overflow:hidden;">
                    <div style={`height:100%;width:${Math.min(100, Math.max(0, dl.percent))}%;background:var(--accent);transition:width 0.15s;`} />
                  </div>
                  <div style="font-size:11px;color:var(--text-muted);">
                    {(dl.downloaded_bytes / (1024 * 1024)).toFixed(1)} MB
                    {dl.total_bytes ? ` / ${(dl.total_bytes / (1024 * 1024)).toFixed(1)} MB` : ""}
                    {dl.sha256_hex ? ` • SHA256: ${dl.sha256_hex.slice(0, 14)}…` : ""}
                    {dl.error ? ` • ⚠️ ${dl.error}` : ""}
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}

        <div class="card">
          <h3>⚙️ Quản lý Managed Sidecar (<code>llama-server</code>) &amp; Tải ONNX Embedding Cục bộ</h3>
          <p style="font-size:12.5px;color:var(--text-muted);margin-bottom:10px;">
            Cài đặt 1-Click <code>llama-server</code> + tải model GGUF Tiếng Việt có thanh tiến trình và kiểm tra <strong>SHA-256 / ML-DSA-65</strong> (tự giải phóng RAM sau 10 phút không hoạt động).
          </p>
          <div class="grid-2">
            <div class="card" style="padding:11px;display:flex;flex-direction:column;gap:8px;">
              <div style="display:flex;justify-content:space-between;align-items:center;">
                <strong>🚀 Managed llama-server</strong>
                <span class={`chip ${hwBundle.sidecar?.running ? "chip-ok" : hwBundle.sidecar?.binary_installed ? "chip-violet" : "chip-warn"}`}>
                  {hwBundle.sidecar?.running ? `Đang chạy (PID ${hwBundle.sidecar.pid})` : hwBundle.sidecar?.binary_installed ? "Sẵn sàng" : "Chưa cài llama-server"}
                </span>
              </div>
              {!hwBundle.sidecar?.binary_installed && hwBundle.llama_binary_spec && (
                <div style="display:flex;flex-direction:column;gap:6px;padding:8px;border-radius:8px;background:rgba(124,58,237,0.08);border:1px solid var(--border);">
                  <div style="font-size:11.5px;color:var(--text-muted);">
                    Gói chính thức: <strong>{hwBundle.llama_binary_spec.platform_label}</strong> (~{hwBundle.llama_binary_spec.size_mb_approx} MB • {hwBundle.llama_binary_spec.version_tag})
                  </div>
                  <button
                    class="btn btn-sm btn-primary"
                    style="align-self:flex-start;"
                    disabled={artifactBusyId === "llama-server"}
                    onClick={() =>
                      void runBusy(
                        "llama-server",
                        async () => {
                          const ev = await bridge.installLlamaServer(undefined, onTrackDownload);
                          onTrackDownload(ev);
                          await refreshHw();
                          notify(`✓ Đã cài đặt xong llama-server tại ${ev.local_path}!`);
                        },
                        "Lỗi cài llama-server"
                      )
                    }
                  >
                    {artifactBusyId === "llama-server" ? "Đang tải & giải nén..." : "⬇️ Cài llama-server 1-Click"}
                  </button>
                </div>
              )}
              {hwBundle.sidecar?.running ? (
                <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;">
                  <span style="font-size:12px;">Model: <strong>{hwBundle.sidecar.active_model_name}</strong> (:{hwBundle.sidecar.port})</span>
                  <button
                    class="btn btn-sm btn-danger"
                    onClick={async () => {
                      await bridge.sidecarStopLlama();
                      await refreshHw();
                      notify("⏹ Đã dừng llama-server & giải phóng RAM/VRAM.");
                    }}
                  >
                    ⏹ Dừng &amp; Giải phóng RAM
                  </button>
                </div>
              ) : (hwBundle.sidecar?.local_gguf_files || []).length > 0 ? (
                <div style="display:flex;flex-direction:column;gap:6px;">
                  {(hwBundle.sidecar?.local_gguf_files || []).map((f) => (
                    <div key={f.path} style="display:flex;align-items:center;gap:8px;font-size:12px;">
                      <span style="flex:1;overflow:hidden;text-overflow:ellipsis;">{f.name} ({f.source})</span>
                      <button class="btn btn-sm btn-primary" onClick={() => void startLlamaWith(f.path, f.name, false)}>
                        ▶ Khởi chạy
                      </button>
                    </div>
                  ))}
                </div>
              ) : (
                <div style="font-size:12px;color:var(--text-muted);">
                  Chưa có file <code>.gguf</code> cục bộ. Hãy tải từ Kho Model Nội Bộ ở trên hoặc chép vào <code>models/gguf/</code>.
                </div>
              )}
            </div>

            <div class="card" style="padding:11px;display:flex;flex-direction:column;gap:8px;">
              <strong>🧬 Tải Gói ONNX Embedding (Cá nhân 100% Offline)</strong>
              {hwBundle.embeddings.map((emb) => (
                <div key={emb.id} style="display:flex;align-items:center;gap:8px;font-size:12px;">
                  <div style="flex:1;"><strong>{emb.id}</strong> ({emb.dim}d • {emb.size_mb} MB)</div>
                  <button
                    class="btn btn-sm btn-ok"
                    disabled={artifactBusyId === emb.id}
                    onClick={() =>
                      void runBusy(
                        emb.id,
                        async () => {
                          await bridge.downloadOnnxPreset(emb.id);
                          await refreshHw();
                          notify(`✓ Đã tải gói ONNX ${emb.id} thành công!`);
                        },
                        "Lỗi tải ONNX"
                      )
                    }
                  >
                    {artifactBusyId === emb.id ? "Đang tải..." : "⬇️ Tải ONNX"}
                  </button>
                </div>
              ))}
            </div>
          </div>
        </div>

        {(hwBundle.gguf_catalog || []).length > 0 && (
          <div class="card">
            <h3>⬇️ Tải 1-Click Model GGUF Tiếng Việt (Chạy 100% Offline qua <code>llama-server</code>)</h3>
            <p style="font-size:12px;color:var(--text-muted);margin:4px 0 10px;">
              Hỗ trợ tải trực tiếp có thanh tiến trình, nối tiếp khi rớt mạng (HTTP Range) và kiểm tra mã băm <strong>SHA-256</strong> tự động.
            </p>
            <div class="grid-2">
              {(hwBundle.gguf_catalog || []).map((g) => {
                const localMatch = (hwBundle.sidecar?.local_gguf_files || []).find((f) => f.name === g.filename);
                return (
                  <div key={g.id} class="card" style="padding:11px;display:flex;flex-direction:column;gap:6px;">
                    <div style="display:flex;justify-content:space-between;gap:6px;">
                      <strong style="font-size:12.5px;">{g.name}</strong>
                      <span class="chip chip-violet">{g.quantization}</span>
                    </div>
                    <div style="font-size:11.5px;color:var(--text-muted);">{g.description}</div>
                    <div style="display:flex;gap:6px;flex-wrap:wrap;font-size:11px;">
                      <span class="chip">{g.size_gb} GB</span>
                      <span class="chip">RAM ≥{g.min_ram_gb}GB</span>
                      <span class="chip chip-ok">TV: {g.vietnamese_score}</span>
                      {g.supports_vision && <span class="chip chip-violet">👁️ Vision/OCR</span>}
                    </div>
                    <div style="display:flex;gap:6px;margin-top:4px;flex-wrap:wrap;">
                      {localMatch ? (
                        <button class="btn btn-sm btn-ok" onClick={() => void startLlamaWith(localMatch.path, localMatch.name, true)}>
                          ✓ Đã tải — ▶ Khởi chạy ngay
                        </button>
                      ) : (
                        <button
                          class="btn btn-sm btn-primary"
                          disabled={artifactBusyId === g.id}
                          onClick={() =>
                            void runBusy(
                              g.id,
                              async () => {
                                const ev = await bridge.downloadCuratedGguf(g.id, undefined, onTrackDownload);
                                onTrackDownload(ev);
                                await refreshHw();
                                notify(`✓ Đã tải xong ${g.filename} (SHA256: ${ev.sha256_hex?.slice(0, 12)}…)`);
                              },
                              "Lỗi tải GGUF"
                            )
                          }
                        >
                          {artifactBusyId === g.id ? "Đang tải..." : "⬇️ Tải 1-Click (.gguf)"}
                        </button>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        )}

        <div class="card">
          <h3>🇻🇳 Danh mục Mô hình Tiếng Việt Offline (Tương thích EvoNet-Studio / vietnamese-ai)</h3>
          <div class="grid-2" style="margin-top:10px;">
            {hwBundle.models.map((m) => (
              <div key={m.id} class="card" style="padding:12px;display:flex;flex-direction:column;gap:6px;">
                <div style="display:flex;justify-content:space-between;gap:6px;">
                  <strong>{m.name}</strong>
                  <span class="chip chip-violet">{m.quantization}</span>
                </div>
                <div style="font-size:12px;color:var(--text-muted);">{m.description}</div>
                <div style="display:flex;gap:6px;flex-wrap:wrap;font-size:11.5px;">
                  <span class="chip">{m.size_gb} GB</span>
                  <span class="chip">RAM ≥{m.min_ram_gb}GB</span>
                  <span class="chip chip-ok">TV: {m.vietnamese_score}</span>
                </div>
                <button
                  class="btn btn-sm btn-primary"
                  style="margin-top:4px;align-self:flex-start;"
                  onClick={() => {
                    onSelectModel(m.runtime as LocalRuntime, m.id, true);
                    notify(`Đã chọn mô hình ${m.id} (${m.runtime})`);
                  }}
                >
                  Chọn mô hình này
                </button>
              </div>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
}
