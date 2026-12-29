import { useEffect, useState } from "preact/hooks";
import { bridge, isTauriRuntime } from "../lib/bridge";
import type { BootstrapPayload, EnterpriseConnectInfo } from "../lib/types";

interface Props {
  initialServerUrl?: string;
  onClose: () => void;
  onConnected: (bootstrap: BootstrapPayload) => void;
}

export function EnterpriseConnectModal({ initialServerUrl, onClose, onConnected }: Props) {
  const [serverUrl, setServerUrl] = useState(initialServerUrl || "http://127.0.0.1:7860");
  const [info, setInfo] = useState<EnterpriseConnectInfo | null>(null);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [totp, setTotp] = useState("");
  const [needMfa, setNeedMfa] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  async function probeServer() {
    setBusy(true);
    setError(null);
    try {
      const res = await bridge.enterpriseConnectInfo(serverUrl);
      setInfo(res);
    } catch (e) {
      setError(`Không kết nối được EvoNet-Studio Enterprise: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  async function handleOidcLogin() {
    setBusy(true);
    setError(null);
    try {
      const boot = await bridge.enterpriseLoginOidc(serverUrl);
      onConnected(boot);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  async function handlePasswordLogin(ev: Event) {
    ev.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const boot = await bridge.enterpriseLoginPassword(serverUrl, username, password, totp || undefined);
      onConnected(boot);
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      if (msg.includes("2FA") || msg.includes("TOTP")) {
        setNeedMfa(true);
      }
      setError(msg);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div class="modal-backdrop" onClick={onClose}>
      <div
        class="modal-card"
        role="dialog"
        aria-modal="true"
        aria-label="Nối 1-Click vào EvoNet-Studio Enterprise"
        onClick={(e) => e.stopPropagation()}
      >
        <div style="display:flex;justify-content:space-between;align-items:center;">
          <h3>🏢 Nối 1-Click vào EvoNet-Studio Enterprise</h3>
          <button class="icon-btn-xs" aria-label="Đóng" onClick={onClose}>✕</button>
        </div>
        <p style="font-size:12.5px;color:var(--text-muted);">
          Đăng nhập SSO công ty để tự động nhận Kho RAG phòng ban, Thư viện Prompt, MCP Tools, chính sách DLP Nghị định 13 và vòng lặp DPO thật.
        </p>

        <div style="display:flex;gap:8px;">
          <input
            class="input"
            style="flex:1;"
            placeholder="https://ai.congty.vn hoặc http://127.0.0.1:7860"
            value={serverUrl}
            onInput={(e) => setServerUrl((e.target as HTMLInputElement).value)}
          />
          <button class="btn" disabled={busy || !serverUrl.trim()} onClick={probeServer}>
            {busy ? "Đang kiểm tra..." : "Kiểm tra"}
          </button>
        </div>

        {info && (
          <div class="card" style="padding:11px;display:flex;flex-direction:column;gap:6px;">
            <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">
              <span class="chip chip-ok">✓ {info.organization}</span>
              <span class="chip chip-violet">vietnamese-ai {info.vietnamese_ai_version}</span>
              {info.oidc_enabled && (
                <span class="chip chip-ok">SSO: {info.oidc_provider_label || info.oidc_provider_preset}</span>
              )}
            </div>
            {info.oidc_enabled && (
              <button
                class="btn btn-primary"
                style="margin-top:6px;width:100%;"
                disabled={busy || !isTauriRuntime()}
                onClick={handleOidcLogin}
              >
                🔐 Đăng nhập 1-Click SSO ({info.oidc_provider_label || "OIDC"})
              </button>
            )}
          </div>
        )}

        <form onSubmit={handlePasswordLogin} style="display:flex;flex-direction:column;gap:8px;">
          <input
            class="input"
            placeholder="Email / Tài khoản công ty (vd: nv01@congty.vn)"
            value={username}
            onInput={(e) => setUsername((e.target as HTMLInputElement).value)}
            required
          />
          <input
            class="input"
            type="password"
            placeholder="Mật khẩu"
            value={password}
            onInput={(e) => setPassword((e.target as HTMLInputElement).value)}
            required
          />
          {needMfa && (
            <input
              class="input"
              placeholder="Mã xác thực 2FA TOTP (6 chữ số)"
              value={totp}
              onInput={(e) => setTotp((e.target as HTMLInputElement).value)}
            />
          )}

          {error && (
            <div class="chip chip-danger" style="border-radius:9px;padding:8px 10px;white-space:normal;">
              ⚠️ {error}
            </div>
          )}

          <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;margin-top:4px;flex-wrap:wrap;">
            <a
              href="https://evonet-studio-portal.founder-27e.workers.dev/account?trial=1&source=desktop"
              target="_blank"
              rel="noopener noreferrer"
              class="btn btn-sm"
              style="text-decoration:none;"
            >
              🎁 Dùng thử Studio Enterprise 14 ngày
            </a>
            <div style="display:flex;gap:8px;">
              <button type="button" class="btn" onClick={onClose}>Hủy</button>
              <button type="submit" class="btn btn-ok" disabled={busy}>
                {busy ? "Đang đồng bộ..." : "Kết nối & Đồng bộ 1-Click"}
              </button>
            </div>
          </div>
        </form>
      </div>
    </div>
  );
}
