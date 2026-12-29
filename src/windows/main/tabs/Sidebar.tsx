import { useState } from "preact/hooks";
import type {
  AppMode,
  AppStateSummary,
  BootstrapPayload,
  ChatSession,
  HardwareBundleResponse,
} from "../../../lib/types";
import type { ActiveTab } from "./tabTypes";

export interface SidebarProps {
  tab: ActiveTab;
  isEnt: boolean;
  state: AppStateSummary | null;
  bootstrap: BootstrapPayload | null;
  hwBundle: HardwareBundleResponse | null;
  docsCount: number;
  promptsCount: number;
  sessions: ChatSession[];
  activeSessionId: string | null;
  onSelectTab: (tab: ActiveTab) => void;
  onModeSwitch: (mode: AppMode) => void | Promise<void>;
  onNewSession: () => void | Promise<void>;
  onSelectSession: (id: string) => void | Promise<void>;
  onDeleteSession: (id: string, ev: Event) => void | Promise<void>;
  onOpenConnectModal: () => void;
}

export function Sidebar({
  tab,
  isEnt,
  state,
  bootstrap,
  hwBundle,
  docsCount,
  promptsCount,
  sessions,
  activeSessionId,
  onSelectTab,
  onModeSwitch,
  onNewSession,
  onSelectSession,
  onDeleteSession,
  onOpenConnectModal,
}: SidebarProps) {
  const [sessionSearch, setSessionSearch] = useState("");
  const query = sessionSearch.trim().toLowerCase();
  const filteredSessions = query
    ? sessions.filter(
        (s) =>
          s.title.toLowerCase().includes(query) ||
          s.model.toLowerCase().includes(query)
      )
    : sessions;

  const anyLocalEngineRunning = Boolean(
    hwBundle?.engines.ollama_running ||
      hwBundle?.engines.llama_server_running ||
      hwBundle?.engines.mlx_server_running
  );

  return (
    <aside class="rail">
      <div class="brand-row">
        <div class="brand-badge">EN</div>
        <div>
          <div class="brand-title">EvoNet Desktop</div>
          <div class="brand-sub">Vietnamese AI Copilot • &lt;15MB</div>
        </div>
      </div>

      <div class="mode-switch">
        <button
          class={`mode-btn ${!isEnt ? "active" : ""}`}
          disabled={state?.allow_personal_mode === false}
          title={
            state?.allow_personal_mode === false
              ? "Quản trị viên đã khóa chế độ Cá nhân (MDM Policy)"
              : "Chuyển sang chế độ Cá nhân 100% Offline"
          }
          onClick={() => void onModeSwitch("personal")}
        >
          💻 Cá nhân
        </button>
        <button
          class={`mode-btn ${isEnt ? "active-ent" : ""}`}
          onClick={() => void onModeSwitch("enterprise")}
        >
          🏢 Doanh nghiệp
        </button>
      </div>

      <nav class="nav-list" aria-label="Điều hướng chính">
        <button
          class={`nav-item ${tab === "chat" ? "active" : ""}`}
          onClick={() => onSelectTab("chat")}
        >
          <span>💬</span> Chat Copilot
        </button>
        <button
          class={`nav-item ${tab === "rag" ? "active" : ""}`}
          onClick={() => onSelectTab("rag")}
        >
          <span>📄</span> Tài liệu RAG
          <span class="nav-badge">{docsCount}</span>
        </button>
        <button
          class={`nav-item ${tab === "solutions" ? "active" : ""}`}
          onClick={() => onSelectTab("solutions")}
        >
          <span>⚖️</span> Giải pháp VN
        </button>
        <button
          class={`nav-item ${tab === "vision" ? "active" : ""}`}
          onClick={() => onSelectTab("vision")}
        >
          <span>👁️</span> Edge Vision
        </button>
        <button
          class={`nav-item ${tab === "prompts" ? "active" : ""}`}
          onClick={() => onSelectTab("prompts")}
        >
          <span>⚡</span> Thư viện Prompt
          <span class="nav-badge">{promptsCount}</span>
        </button>
        <button
          class={`nav-item ${tab === "models" ? "active" : ""}`}
          onClick={() => onSelectTab("models")}
        >
          <span>🧠</span> Mô hình &amp; HAL
        </button>
        <button
          class={`nav-item ${tab === "settings" ? "active" : ""}`}
          onClick={() => onSelectTab("settings")}
        >
          <span>🛡️</span> Phím tắt &amp; Bảo mật
        </button>
      </nav>

      <div class="sessions-section">
        <div class="section-hdr">
          <span>Lịch sử ({isEnt ? "Doanh nghiệp" : "Cá nhân"})</span>
          <button
            class="btn btn-sm btn-primary"
            onClick={() => void onNewSession()}
          >
            + Mới
          </button>
        </div>
        {sessions.length > 0 && (
          <input
            class="input"
            style="padding:5px 8px;font-size:11.5px;"
            placeholder="🔍 Tìm cuộc trò chuyện..."
            aria-label="Tìm kiếm lịch sử trò chuyện"
            value={sessionSearch}
            onInput={(e) =>
              setSessionSearch((e.target as HTMLInputElement).value)
            }
          />
        )}
        <div class="sessions-scroll">
          {filteredSessions.map((s) => (
            <div
              key={s.id}
              class={`session-row ${activeSessionId === s.id ? "active" : ""}`}
              onClick={() => void onSelectSession(s.id)}
            >
              <span class="session-title">{s.title}</span>
              <button
                class="icon-btn-xs"
                title="Xóa"
                aria-label={`Xóa cuộc trò chuyện ${s.title}`}
                onClick={(e) => void onDeleteSession(s.id, e)}
              >
                ✕
              </button>
            </div>
          ))}
          {filteredSessions.length === 0 && (
            <div style="font-size:12px;color:var(--text-muted);padding:10px 6px;">
              {sessions.length === 0
                ? "Chưa có cuộc trò chuyện nào."
                : "Không tìm thấy cuộc trò chuyện phù hợp."}
            </div>
          )}
        </div>
      </div>

      <div class="rail-footer">
        {isEnt && bootstrap ? (
          <div class="status-pill">
            <span class="led led-ok" />
            <div style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">
              <strong style="color:var(--text);">{bootstrap.organization}</strong>
              <div style="font-size:10.5px;">
                {bootstrap.profile.username} ({bootstrap.profile.role})
              </div>
            </div>
          </div>
        ) : (
          <button
            class="btn btn-ok"
            style="width:100%;"
            onClick={onOpenConnectModal}
          >
            🏢 Nối 1-Click EvoNet-Studio
          </button>
        )}
        <div class="status-pill">
          <span
            class={`led ${anyLocalEngineRunning ? "led-ok" : "led-warn"}`}
          />
          <span>
            Quick Bar: <strong>{state?.shortcut || "Alt+Space"}</strong>
          </span>
        </div>
        {(state?.mdm_enforced || state?.allow_personal_mode === false) && (
          <div
            class="status-pill"
            title="Máy trạm đang chịu chính sách MDM Doanh nghiệp (policy.json)"
          >
            <span class="led led-warn" />
            <span>🔒 MDM Locked</span>
          </div>
        )}
        <div
          class="status-pill"
          title={
            state?.pqc?.enterprise_pqc_e2ee_active
              ? `Vault cục bộ AES-256-GCM • PQC E2EE X25519/ML-KEM-768 (DPO Feedback & PQC Tunnel, FP: ${state.pqc.studio_kem_fingerprint || ""}) • Chữ ký artifact Ed25519/ML-DSA-65 • Chat/RAG qua TLS`
              : "Kho dữ liệu cục bộ mã hóa AES-256-GCM • Sẵn sàng NIST FIPS 203/204 PQC"
          }
        >
          <span class="led led-ok" />
          <span>
            {state?.pqc?.enterprise_pqc_e2ee_active
              ? "🛡️ Vault AES-256 • PQC Tunnel/Sig"
              : "🔒 Vault AES-256 + PQC"}
          </span>
        </div>
      </div>
    </aside>
  );
}
