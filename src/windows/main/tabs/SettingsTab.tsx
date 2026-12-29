import { useEffect, useState } from "preact/hooks";
import { SecurityOutboxCard } from "../../../components/SecurityOutboxCard";
import { bridge, isTauriRuntime } from "../../../lib/bridge";
import type {
  AppStateSummary,
  DlpScanResult,
  DpoOutboxStatus,
  OfficeBridgeStatus,
  PqcPinStatus,
  ShortcutCheckResult,
  UpdateCheckResult,
} from "../../../lib/types";
import type { UpdateProgress } from "./tabTypes";

export interface SettingsTabProps {
  state: AppStateSummary | null;
  theme: "dark" | "light";
  officeBridge: OfficeBridgeStatus | null;
  pqcPin?: PqcPinStatus | null;
  dpoOutbox?: DpoOutboxStatus | null;
  updateInfo: UpdateCheckResult | null;
  updateInstalling: boolean;
  updateProgress: UpdateProgress | null;
  onThemeToggle: () => void;
  onStateChange: (next: AppStateSummary) => void;
  onOfficeBridgeChange: (status: OfficeBridgeStatus) => void;
  onUpdateInfoChange: (info: UpdateCheckResult) => void;
  onInstallUpdate: () => void | Promise<void>;
  onEnterpriseDisconnected: (nextState: AppStateSummary) => void;
  onOpenConnectModal: () => void;
  notify: (msg: string) => void;
}

export function SettingsTab({
  state,
  theme,
  officeBridge,
  pqcPin,
  dpoOutbox,
  updateInfo,
  updateInstalling,
  updateProgress,
  onThemeToggle,
  onStateChange,
  onOfficeBridgeChange,
  onUpdateInfoChange,
  onInstallUpdate,
  onEnterpriseDisconnected,
  onOpenConnectModal,
  notify,
}: SettingsTabProps) {
  const [shortcutInput, setShortcutInput] = useState(
    state?.shortcut || "Alt+Space"
  );
  const [shortcutCheck, setShortcutCheck] =
    useState<ShortcutCheckResult | null>(null);
  const [dlpSandboxText, setDlpSandboxText] = useState("");
  const [dlpSandboxRes, setDlpSandboxRes] = useState<DlpScanResult | null>(null);
  const [updateBusy, setUpdateBusy] = useState(false);

  useEffect(() => {
    if (state?.shortcut) {
      setShortcutInput(state.shortcut);
    }
  }, [state?.shortcut]);

  async function handleSaveShortcut() {
    try {
      const res = await bridge.updateShortcut(shortcutInput);
      setShortcutCheck(res);
      onStateChange(await bridge.getAppState());
      notify(`✓ Đã cập nhật phím tắt toàn hệ thống: ${res.shortcut}`);
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e));
    }
  }

  return (
    <div class="panel-scroll">
      <div class="panel-inner">
        <div class="card">
          <h3>
            ⌨️ Giao diện &amp; Phím tắt Toàn hệ thống (Quick Copilot trong Word,
            Outlook, Zalo)
          </h3>
          <p style="font-size:12.5px;color:var(--text-muted);margin-bottom:10px;">
            Cơ chế chèn văn bản sử dụng Clipboard chuẩn Unicode dựng sẵn (NFC) +
            khôi phục clipboard gốc, tương thích 100% với Unikey / EVKey /
            OpenKey.
          </p>
          <div style="display:flex;gap:8px;align-items:center;flex-wrap:wrap;">
            <input
              class="input"
              value={shortcutInput}
              onInput={(e) =>
                setShortcutInput((e.target as HTMLInputElement).value)
              }
            />
            <button
              class="btn btn-primary"
              onClick={() => void handleSaveShortcut()}
            >
              Lưu phím tắt
            </button>
            <button
              class="btn"
              onClick={() => setShortcutInput("Ctrl+Space")}
            >
              Đặt Ctrl+Space
            </button>
            <button
              class="btn"
              onClick={() => setShortcutInput("Alt+Space")}
            >
              Đặt Alt+Space (Khuyến nghị)
            </button>
            <button class="btn" onClick={onThemeToggle}>
              {theme === "dark" ? "☀️ Chuyển nền Sáng" : "🌙 Chuyển nền Tối"}
            </button>
          </div>
          {shortcutCheck?.has_conflict_warning && (
            <div
              class="chip chip-warn"
              style="margin-top:10px;border-radius:9px;padding:8px 10px;white-space:normal;"
            >
              ⚠️ {shortcutCheck.warning_message}
            </div>
          )}
        </div>

        <SecurityOutboxCard
          state={state}
          initialPqcPin={pqcPin}
          initialDpoOutbox={dpoOutbox}
          onStateChange={onStateChange}
          notify={notify}
        />

        <div class="card">
          <h3>
            🛡️ Kiểm thử Lá chắn DLP Nghị định 13/2023/NĐ-CP (Rust Edge Engine
            &lt;2ms)
          </h3>
          <textarea
            class="textarea"
            style="width:100%;margin-bottom:8px;"
            rows={3}
            placeholder="Nhập hoặc dán văn bản cần kiểm tra nhận diện CCCD, SĐT, Email, Số tài khoản, MST theo Nghị định 13..."
            value={dlpSandboxText}
            onInput={(e) =>
              setDlpSandboxText((e.target as HTMLTextAreaElement).value)
            }
          />
          <button
            class="btn btn-primary"
            disabled={!dlpSandboxText.trim()}
            onClick={async () =>
              setDlpSandboxRes(await bridge.scanDlpPreview(dlpSandboxText, false))
            }
          >
            Chạy quét PII
          </button>
          {dlpSandboxRes && (
            <div class="card" style="margin-top:10px;padding:11px;">
              <div>
                <strong>Hành động:</strong> {dlpSandboxRes.action.toUpperCase()}{" "}
                • <strong>Số mục phát hiện:</strong>{" "}
                {dlpSandboxRes.total_matches}
              </div>
              <div style="margin-top:6px;color:var(--ok);font-family:monospace;">
                {dlpSandboxRes.sanitized_text}
              </div>
            </div>
          )}
        </div>

        <div class="card">
          <h3>
            🧩 Tích hợp trực tiếp MS Word / Outlook / Zalo Work (Office Bridge
            Cục bộ)
          </h3>
          <p style="font-size:12.5px;color:var(--text-muted);margin-bottom:10px;">
            Kết nối trực tiếp Add-in <strong>MS Word / Outlook</strong> (giữ
            nguyên định dạng hành chính Nghị định 30/2020/NĐ-CP &amp; rà soát
            hợp đồng) và tiện ích <strong>Zalo Work</strong> (chặn lộ PII Nghị
            định 13 trước khi gửi) qua cầu nối loopback an toàn.
          </p>
          <div style="display:flex;gap:8px;flex-wrap:wrap;align-items:center;margin-bottom:8px;">
            <span
              class={`chip ${officeBridge?.running ? "chip-ok" : "chip-warn"}`}
            >
              {officeBridge?.running
                ? `● Đang chạy (${officeBridge.bind_url})`
                : "○ Đang khởi động 127.0.0.1:17425"}
            </span>
            <span
              class={`chip ${officeBridge?.tls_enabled ? "chip-ok" : "chip-warn"}`}
              title={officeBridge?.tls_cert_path || undefined}
            >
              {officeBridge?.tls_enabled
                ? "🔒 HTTPS TLS"
                : "⚠️ HTTP (chạy setup_local_https.sh cho MS Word)"}
            </span>
            <span class="chip chip-violet">MS Word • Outlook • Zalo Work</span>
          </div>
          {officeBridge && (
            <div style="display:flex;gap:8px;align-items:center;flex-wrap:wrap;margin-bottom:8px;">
              <input
                class="input"
                type="password"
                style="flex:1;min-width:220px;"
                value={officeBridge.token}
                readOnly
              />
              <button
                class="btn btn-sm btn-primary"
                onClick={() => {
                  navigator.clipboard.writeText(officeBridge.token);
                  notify(
                    "✓ Đã sao chép Office Bridge Token (dán vào Word Add-in hoặc Zalo Work Extension)!"
                  );
                }}
              >
                📋 Sao chép Token
              </button>
              <button
                class="btn btn-sm"
                onClick={async () => {
                  try {
                    const fresh = await bridge.rotateOfficeBridgeToken();
                    onOfficeBridgeChange(fresh);
                    notify("✓ Đã xoay vòng (rotate) Office Bridge Token mới!");
                  } catch (e) {
                    notify(e instanceof Error ? e.message : String(e));
                  }
                }}
              >
                🔄 Xoay vòng Token
              </button>
            </div>
          )}
          <div style="font-size:11.5px;color:var(--text-muted);">
            Word/Outlook Manifest:{" "}
            <code>integrations/office-addin/manifest.xml</code> (hoặc{" "}
            <code>
              {officeBridge?.manifest_url ||
                "http://127.0.0.1:17425/addin/manifest.xml"}
            </code>
            ) • Zalo Work: nạp thư mục{" "}
            <code>integrations/zalo-work-extension/</code> trong
            Chrome/Edge/Cốc Cốc.
          </div>
        </div>

        <div class="card">
          <h3>🔄 Cập nhật Ứng dụng Ký số (Auto-Updater ↔ EvoNet Portal)</h3>
          <p style="font-size:12.5px;color:var(--text-muted);margin-bottom:10px;">
            Tự động xác minh chữ ký số <strong>Tauri Minisign</strong> &amp; hậu
            lượng tử <strong>PQC ML-DSA-65 (FIPS 204)</strong> trực tiếp từ
            EvoNet Portal (hoặc máy chủ Air-Gapped của EvoNet-Studio Enterprise).
          </p>
          <div style="display:flex;gap:8px;align-items:center;flex-wrap:wrap;">
            <button
              class="btn btn-primary"
              disabled={updateBusy}
              onClick={async () => {
                setUpdateBusy(true);
                try {
                  const info = await bridge.checkDesktopUpdate();
                  onUpdateInfoChange(info);
                  notify(
                    info.update_available
                      ? `🔔 Có phiên bản mới v${info.latest_version}!`
                      : `✓ Đang ở bản mới nhất (v${info.current_version}).`
                  );
                } catch (e) {
                  notify(
                    `Lỗi kiểm tra cập nhật: ${e instanceof Error ? e.message : String(e)}`
                  );
                } finally {
                  setUpdateBusy(false);
                }
              }}
            >
              {updateBusy ? "Đang kiểm tra Portal..." : "🔍 Kiểm tra bản cập nhật"}
            </button>
            {updateInfo?.update_available && isTauriRuntime() && (
              <button
                class="btn btn-ok"
                disabled={updateInstalling}
                onClick={() => void onInstallUpdate()}
              >
                {updateInstalling
                  ? updateProgress?.stage === "installing"
                    ? "Đang vá tại chỗ & khởi động lại..."
                    : updateProgress?.total
                      ? `Đang tải ${Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))}%...`
                      : "Đang tải & xác minh chữ ký..."
                  : `⬆️ Cập nhật tại chỗ v${updateInfo.latest_version} & Khởi động lại`}
              </button>
            )}
          </div>
          {updateInstalling && updateProgress && (
            <div style="margin-top:8px;">
              <div style="height:6px;border-radius:4px;background:rgba(148,163,184,0.2);overflow:hidden;">
                <div
                  style={`height:100%;background:var(--ok);transition:width 0.2s;width:${
                    updateProgress.stage === "installing"
                      ? 100
                      : updateProgress.total
                        ? Math.min(
                            100,
                            Math.round(
                              (updateProgress.downloaded / updateProgress.total) *
                                100
                            )
                          )
                        : 30
                  }%;`}
                />
              </div>
            </div>
          )}
          {updateInfo && (
            <div
              class="card"
              style="margin-top:10px;padding:10px;font-size:12px;display:flex;flex-direction:column;gap:5px;"
            >
              <div style="display:flex;gap:6px;flex-wrap:wrap;align-items:center;">
                <span class="chip">Hiện tại: v{updateInfo.current_version}</span>
                <span
                  class={`chip ${updateInfo.update_available ? "chip-warn" : "chip-ok"}`}
                >
                  Mới nhất: v{updateInfo.latest_version}
                </span>
                <span class="chip">Target: {updateInfo.target}</span>
                {updateInfo.pqc_verified && (
                  <span class="chip chip-ok">🛡️ PQC ML-DSA-65 ✓</span>
                )}
                <span
                  class={`chip ${updateInfo.signing_ready ? "chip-ok" : "chip-violet"}`}
                >
                  {updateInfo.signing_ready ? "🔐 Signed Release" : "Dev Build"}
                </span>
              </div>
              <div style="color:var(--text-muted);">{updateInfo.notes}</div>
              {updateInfo.sha256 && (
                <div style="font-family:monospace;font-size:11px;color:var(--text-muted);">
                  SHA-256: {updateInfo.sha256}
                </div>
              )}
            </div>
          )}
        </div>

        <div class="card">
          <h3>🔒 Cô lập Hồ sơ (Dual-Profile Isolation) &amp; Remote Wipe</h3>
          <p style="font-size:12.5px;color:var(--text-muted);margin-bottom:10px;">
            Hồ sơ hiện tại:{" "}
            <strong>{state?.active_profile_id || "personal"}</strong> • Mã thiết
            bị (Device Registry): <code>{state?.device_id || "-"}</code>. Dữ
            liệu Cá nhân và Doanh nghiệp lưu ở 2 cơ sở dữ liệu tách biệt hoàn
            toàn.
          </p>
          {state?.enterprise_connected ? (
            <button
              class="btn btn-danger"
              onClick={async () => {
                const next = await bridge.enterpriseDisconnect(true);
                onEnterpriseDisconnected(next);
                notify(
                  "✓ Đã đăng xuất Doanh nghiệp và xóa sạch cache cục bộ (Remote Wipe)."
                );
              }}
            >
              🗑️ Đăng xuất Doanh nghiệp &amp; Xóa sạch Cache công ty
            </button>
          ) : (
            <div style="display:flex;gap:8px;flex-wrap:wrap;">
              <button class="btn btn-ok" onClick={onOpenConnectModal}>
                🏢 Kết nối EvoNet-Studio Enterprise
              </button>
              <a
                href="https://evonet-studio-portal.founder-27e.workers.dev/account?trial=1&source=desktop"
                target="_blank"
                rel="noopener noreferrer"
                class="btn"
                style="text-decoration:none;"
              >
                🎁 Dùng thử Studio Enterprise 14 ngày (Portal)
              </a>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
