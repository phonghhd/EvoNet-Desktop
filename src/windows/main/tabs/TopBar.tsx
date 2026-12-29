import { bridge, isTauriRuntime } from "../../../lib/bridge";
import type {
  AppStateSummary,
  BootstrapPayload,
  HardwareBundleResponse,
  UpdateCheckResult,
} from "../../../lib/types";
import type { ActiveTab, LocalRuntime, UpdateProgress } from "./tabTypes";

export interface TopBarProps {
  isEnt: boolean;
  state: AppStateSummary | null;
  bootstrap: BootstrapPayload | null;
  hwBundle: HardwareBundleResponse | null;
  docsCount: number;
  runtime: LocalRuntime;
  model: string;
  enterpriseModel?: string;
  enableRag: boolean;
  useMcpTools: boolean;
  toast: string | null;
  theme: "dark" | "light";
  draggingFile: boolean;
  updateInfo: UpdateCheckResult | null;
  updateInstalling: boolean;
  updateProgress: UpdateProgress | null;
  updateBannerDismissed: boolean;
  onStateChange: (next: AppStateSummary) => void;
  onRuntimeChange: (rt: LocalRuntime) => void;
  onModelChange: (model: string) => void;
  onEnterpriseModelChange?: (model: string) => void;
  onEnableRagChange: (enabled: boolean) => void;
  onUseMcpToolsChange: (enabled: boolean) => void;
  onThemeToggle: () => void;
  onInstallUpdate: () => void | Promise<void>;
  onDismissUpdateBanner: () => void;
  onSelectTab: (tab: ActiveTab) => void;
}

export function TopBar({
  isEnt,
  state,
  bootstrap,
  hwBundle,
  docsCount,
  runtime,
  model,
  enterpriseModel,
  enableRag,
  useMcpTools,
  toast,
  theme,
  draggingFile,
  updateInfo,
  updateInstalling,
  updateProgress,
  updateBannerDismissed,
  onStateChange,
  onRuntimeChange,
  onModelChange,
  onEnterpriseModelChange,
  onEnableRagChange,
  onUseMcpToolsChange,
  onThemeToggle,
  onInstallUpdate,
  onDismissUpdateBanner,
  onSelectTab,
}: TopBarProps) {
  return (
    <>
      {draggingFile && (
        <div class="drag-overlay">
          <div style="font-size:32px;">📄</div>
          <strong>Thả tệp PDF / Word (.docx) / Excel (.xlsx) vào đây</strong>
          <span style="font-size:12.5px;color:#cbd5e1;">
            Tự động phân tích thuần Rust &amp; nạp vào kho RAG 100% Offline
          </span>
        </div>
      )}

      <header class="topbar">
        {isEnt ? (
          <>
            <span class="chip chip-ok">
              🏢 {bootstrap?.organization || "EvoNet Enterprise"}
            </span>
            <select
              class="select"
              style="padding:5px 9px;font-size:12px;"
              value={state?.active_tenant_id || ""}
              onChange={async (e) => {
                const val = (e.target as HTMLSelectElement).value || null;
                onStateChange(await bridge.selectTenant(val));
              }}
            >
              <option value="">Kho RAG Toàn công ty</option>
              {(bootstrap?.tenants || []).map((t) => (
                <option key={t.tenant_id} value={t.tenant_id}>
                  📁 Phòng ban: {t.name}
                </option>
              ))}
            </select>
            {(bootstrap?.models?.length || 0) > 0 && (
              <select
                class="select"
                aria-label="Chọn mô hình Enterprise"
                style="padding:5px 9px;font-size:12px;"
                value={enterpriseModel || bootstrap?.models?.[0]?.id || ""}
                onChange={(e) =>
                  onEnterpriseModelChange?.(
                    (e.target as HTMLSelectElement).value
                  )
                }
              >
                {(bootstrap?.models || []).map((m) => (
                  <option key={m.id} value={m.id}>
                    🤖 {m.name ? `${m.name} (${m.id})` : m.id}
                  </option>
                ))}
              </select>
            )}
            <label class="chip" style="cursor:pointer;">
              <input
                type="checkbox"
                checked={useMcpTools}
                onChange={(e) =>
                  onUseMcpToolsChange((e.target as HTMLInputElement).checked)
                }
              />
              🔧 MCP Tools ({bootstrap?.mcp_tools?.length || 0})
            </label>
            <span class="chip chip-ok">🛡️ DLP Nghị định 13: Bật</span>
            {(state?.pending_dpo_outbox || 0) > 0 && (
              <span class="chip chip-warn">
                ⏳ {state?.pending_dpo_outbox} DPO chờ đồng bộ
              </span>
            )}
          </>
        ) : (
          <>
            <span class="chip chip-violet">
              💻 100% Offline • Bảo mật trên máy
            </span>
            <select
              class="select"
              style="padding:5px 9px;font-size:12px;"
              value={runtime}
              onChange={(e) =>
                onRuntimeChange(
                  (e.target as HTMLSelectElement).value as LocalRuntime
                )
              }
            >
              <option value="ollama">
                Ollama Local {hwBundle?.engines.ollama_running ? "●" : "○"}
              </option>
              <option value="llama_cpp">
                llama.cpp Sidecar{" "}
                {hwBundle?.engines.llama_server_running ? "●" : "○"}
              </option>
              <option value="apple_mlx">
                Apple MLX (M1–M4){" "}
                {hwBundle?.engines.mlx_server_running ? "●" : "○"}
              </option>
            </select>
            <input
              class="input"
              style="padding:5px 9px;font-size:12px;width:190px;"
              value={model}
              onInput={(e) =>
                onModelChange((e.target as HTMLInputElement).value)
              }
              placeholder="Tên mô hình (vd: qwen2.5:7b)"
            />
            <label class="chip" style="cursor:pointer;">
              <input
                type="checkbox"
                checked={enableRag}
                onChange={(e) =>
                  onEnableRagChange((e.target as HTMLInputElement).checked)
                }
              />
              📄 Hỏi đáp tài liệu cục bộ ({docsCount})
            </label>
          </>
        )}
        {toast && (
          <span class="chip chip-violet" style="margin-left:auto;">
            {toast}
          </span>
        )}
        <button
          class="btn btn-sm"
          style={toast ? "" : "margin-left:auto;"}
          title="Chuyển giao diện Sáng / Tối (đồng bộ EvoNet-Studio)"
          onClick={onThemeToggle}
        >
          {theme === "dark" ? "☀️ Sáng" : "🌙 Tối"}
        </button>
      </header>

      {updateInfo?.update_available && !updateBannerDismissed && (
        <div style="display:flex;align-items:center;gap:10px;flex-wrap:wrap;padding:8px 14px;background:rgba(16,185,129,0.12);border-bottom:1px solid rgba(16,185,129,0.35);font-size:12.5px;">
          <span class="chip chip-ok">
            🔔 Có bản mới v{updateInfo.latest_version}
          </span>
          <span class="chip chip-violet">
            {updateInfo.source === "enterprise_mirror"
              ? "🏢 Mirror Nội bộ LAN"
              : "🌐 EvoNet Portal"}
          </span>
          {updateInfo.pqc_verified && (
            <span class="chip chip-ok">🛡️ PQC ML-DSA-65 ✓</span>
          )}
          <span style="color:var(--text-muted);flex:1;min-width:180px;">
            {updateInstalling
              ? updateProgress?.stage === "installing"
                ? "Đang xác minh chữ ký số & vá tại chỗ, chuẩn bị khởi động lại..."
                : updateProgress?.total
                  ? `Đang tải bản vá ký số: ${Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))}% (${(updateProgress.downloaded / 1048576).toFixed(1)} / ${(updateProgress.total / 1048576).toFixed(1)} MB)`
                  : `Đang tải bản vá ký số (${((updateProgress?.downloaded || 0) / 1048576).toFixed(1)} MB)...`
              : `Đang chạy v${updateInfo.current_version} — hỗ trợ cập nhật tại chỗ không cần tải lại bộ cài.`}
          </span>
          {isTauriRuntime() ? (
            <button
              class="btn btn-sm btn-ok"
              disabled={updateInstalling}
              onClick={() => void onInstallUpdate()}
            >
              {updateInstalling
                ? "⏳ Đang cập nhật..."
                : `⬆️ Cập nhật v${updateInfo.latest_version} & Khởi động lại`}
            </button>
          ) : (
            <button
              class="btn btn-sm btn-primary"
              onClick={() => onSelectTab("settings")}
            >
              Xem chi tiết bản mới
            </button>
          )}
          <button
            class="icon-btn-xs"
            title="Ẩn thông báo này"
            onClick={onDismissUpdateBanner}
          >
            ✕
          </button>
        </div>
      )}
    </>
  );
}
