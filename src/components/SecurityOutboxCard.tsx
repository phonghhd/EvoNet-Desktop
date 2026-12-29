import { useEffect, useState } from "preact/hooks";
import { bridge } from "../lib/bridge";
import type {
  AppStateSummary,
  DpoOutboxStatus,
  PqcPinStatus,
} from "../lib/types";

export interface SecurityOutboxCardProps {
  state: AppStateSummary | null;
  initialPqcPin?: PqcPinStatus | null;
  initialDpoOutbox?: DpoOutboxStatus | null;
  onStateChange: (next: AppStateSummary) => void;
  notify: (msg: string) => void;
}

export function SecurityOutboxCard({
  state,
  initialPqcPin,
  initialDpoOutbox,
  onStateChange,
  notify,
}: SecurityOutboxCardProps) {
  const [pqcPin, setPqcPin] = useState<PqcPinStatus | null>(
    initialPqcPin ?? null
  );
  const [dpoOutbox, setDpoOutbox] = useState<DpoOutboxStatus | null>(
    initialDpoOutbox ?? null
  );
  const [pqcBusy, setPqcBusy] = useState(false);
  const [dpoBusy, setDpoBusy] = useState(false);

  useEffect(() => {
    if (initialPqcPin !== undefined) {
      setPqcPin(initialPqcPin);
    } else {
      bridge.getPqcPinStatus().then(setPqcPin).catch(() => {});
    }
  }, [initialPqcPin, state?.enterprise_server_url, state?.enterprise_connected]);

  useEffect(() => {
    if (initialDpoOutbox !== undefined) {
      setDpoOutbox(initialDpoOutbox);
    } else {
      bridge.getDpoOutboxStatus().then(setDpoOutbox).catch(() => {});
    }
  }, [initialDpoOutbox, state?.pending_dpo_outbox, state?.enterprise_connected]);

  const isMdmLocked = Boolean(
    state?.mdm_enforced ||
      state?.allow_personal_mode === false ||
      pqcPin?.mdm_locked
  );
  const pinSourceLabel =
    pqcPin?.source === "mdm"
      ? "MDM (Khóa bởi IT)"
      : pqcPin?.source === "tofu"
        ? "TOFU (Ghim tự động)"
        : "Chưa ghim";
  const resetDisabled = pqcBusy || Boolean(pqcPin?.mdm_locked) || !pqcPin?.can_reset;
  const resetTooltip = pqcPin?.mdm_locked
    ? "Khóa PQC đang bị khóa bởi chính sách MDM của IT Admin — không thể đặt lại."
    : !pqcPin?.can_reset
      ? "Không có TOFU PQC Pin cần đặt lại."
      : "Xóa PQC Pin TOFU đã lưu để học lại khóa mới khi máy chủ xoay khóa.";
  const pendingCount = dpoOutbox?.pending_count ?? state?.pending_dpo_outbox ?? 0;

  async function handleResetPqcPin() {
    setPqcBusy(true);
    try {
      const next = await bridge.resetPqcPin();
      setPqcPin(next);
      notify("✓ Đã đặt lại PQC Pin (TOFU). Kết nối tiếp theo sẽ xác minh & ghim khóa mới.");
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e));
    } finally {
      setPqcBusy(false);
    }
  }

  async function handleRetryDpoOutbox() {
    setDpoBusy(true);
    try {
      const res = await bridge.retryDpoOutbox();
      const [freshOutbox, freshState] = await Promise.all([
        bridge.getDpoOutboxStatus().catch(() => null),
        bridge.getAppState().catch(() => null),
      ]);
      if (freshOutbox) setDpoOutbox(freshOutbox);
      if (freshState) onStateChange(freshState);
      if (res.error) {
        notify(`DPO Outbox: đã đồng bộ ${res.flushed}, còn ${res.remaining} (${res.error})`);
      } else {
        notify(`✓ Đã đồng bộ ${res.flushed} phản hồi DPO (còn ${res.remaining} chờ).`);
      }
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e));
    } finally {
      setDpoBusy(false);
    }
  }

  return (
    <div class="card">
      <h3>
        🛡️ Chính sách MDM, Mật mã Hậu lượng tử (PQC) &amp; Hàng đợi DPO
      </h3>
      <div style="display:flex;gap:8px;flex-wrap:wrap;margin-bottom:10px;">
        {isMdmLocked && (
          <span class="chip chip-warn">🔒 MDM Locked</span>
        )}
        <span
          class={`chip ${state?.pqc?.local_vault_aes256_gcm !== false ? "chip-ok" : "chip-warn"}`}
        >
          🔒 Vault AES-256-GCM
        </span>
        <span
          class={`chip ${state?.pqc?.fips_203_mlkem768_ready ? "chip-ok" : "chip-violet"}`}
        >
          FIPS 203 ML-KEM-768
        </span>
        <span
          class={`chip ${state?.pqc?.fips_204_mldsa65_ready ? "chip-ok" : "chip-violet"}`}
        >
          FIPS 204 ML-DSA-65
        </span>
        <span
          class={`chip ${state?.pqc?.enterprise_pqc_e2ee_active ? "chip-ok" : ""}`}
        >
          {state?.pqc?.enterprise_pqc_e2ee_active
            ? "🛡️ PQC E2EE Tunnel: Hoạt động"
            : "PQC E2EE: Chế độ cục bộ"}
        </span>
        <span
          class={`chip ${state?.allow_personal_mode === false ? "chip-warn" : "chip-ok"}`}
        >
          MDM Cá nhân: {state?.allow_personal_mode === false ? "Đã khóa" : "Cho phép"}
        </span>
        <span
          class={`chip ${state?.allow_local_fallback === false ? "chip-warn" : "chip-ok"}`}
        >
          Local Fallback: {state?.allow_local_fallback === false ? "Tắt" : "Bật"}
        </span>
      </div>

      {/* PQC Pin Inspection & Explicit Reset */}
      <div class="card" style="padding:10px;margin-bottom:10px;font-size:12px;">
        <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">
          <div>
            <strong>🔐 Kiểm tra PQC Key Pin:</strong>{" "}
            <span class={`chip ${pqcPin?.mdm_locked ? "chip-warn" : pqcPin?.pinned ? "chip-ok" : ""}`}>
              Nguồn pin: {pinSourceLabel}
            </span>
          </div>
          <button
            class="btn btn-sm btn-danger"
            disabled={resetDisabled}
            title={resetTooltip}
            onClick={() => void handleResetPqcPin()}
          >
            {pqcBusy ? "Đang đặt lại..." : "🔓 Đặt lại PQC Pin (TOFU)"}
          </button>
        </div>
        {(pqcPin?.ed25519_fingerprint || pqcPin?.mldsa65_fingerprint || state?.pqc?.studio_kem_fingerprint) && (
          <div style="margin-top:6px;font-size:11.5px;color:var(--text-muted);font-family:monospace;word-break:break-all;">
            {pqcPin?.ed25519_fingerprint && (
              <div>Ed25519 Pin: {pqcPin.ed25519_fingerprint}</div>
            )}
            {pqcPin?.mldsa65_fingerprint && (
              <div>ML-DSA-65 FP: {pqcPin.mldsa65_fingerprint}</div>
            )}
            {state?.pqc?.studio_kem_fingerprint && (
              <div>Studio KEM FP: {state.pqc.studio_kem_fingerprint}</div>
            )}
          </div>
        )}
      </div>

      {/* DPO Outbox Viewer & Retry */}
      <div class="card" style="padding:10px;font-size:12px;">
        <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">
          <span class={`chip ${pendingCount > 0 ? "chip-warn" : "chip-ok"}`}>
            📬 DPO Outbox: {pendingCount} bản ghi chờ đồng bộ
          </span>
          <button
            class="btn btn-sm btn-primary"
            disabled={dpoBusy}
            onClick={() => void handleRetryDpoOutbox()}
          >
            {dpoBusy ? "Đang đồng bộ..." : "🔄 Đồng bộ lại DPO Outbox"}
          </button>
        </div>
        {(dpoOutbox?.items?.length || 0) > 0 && (
          <div style="margin-top:8px;display:flex;flex-direction:column;gap:4px;">
            {dpoOutbox!.items.map((item) => (
              <div
                key={item.id}
                style="display:flex;justify-content:space-between;gap:8px;flex-wrap:wrap;padding:5px 8px;border:1px solid var(--border);border-radius:7px;font-size:11.5px;"
              >
                <span>
                  #{item.id} • {item.rating === "up" ? "👍" : "👎"} •{" "}
                  <code>{item.model}</code> • Thử lại: {item.attempts}
                </span>
                <span style="color:var(--text-muted);">
                  {item.last_error ? `Lỗi: ${item.last_error}` : item.created_at}
                </span>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
