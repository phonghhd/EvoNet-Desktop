import { useEffect, useRef, useState } from "preact/hooks";
import { DpoFeedbackBar } from "../../../components/DpoFeedbackBar";
import { MarkdownView } from "../../../components/MarkdownView";
import { bridge, isTauriRuntime } from "../../../lib/bridge";
import type {
  AppStateSummary,
  BootstrapPayload,
  ChatMessage,
  Citation,
  DlpScanResult,
  PromptItem,
} from "../../../lib/types";
import type { ActiveTab, LiveToolEvent } from "./tabTypes";

export interface ChatTabProps {
  isEnt: boolean;
  state: AppStateSummary | null;
  bootstrap: BootstrapPayload | null;
  model: string;
  messages: ChatMessage[];
  prompts: PromptItem[];
  input: string;
  streaming: boolean;
  streamDraft: string;
  streamCitations: Citation[];
  liveTools: LiveToolEvent[];
  pendingHitls: LiveToolEvent[];
  dlpBanner: DlpScanResult | null;
  onInputChange: (val: string) => void;
  onSend: (customPrompt?: string) => void | Promise<void>;
  onCancelStream?: () => void | Promise<void>;
  onIngestDialog: () => void | Promise<void>;
  onSelectTab: (tab: ActiveTab) => void;
  onOpenConnectModal: () => void;
  onResolveHitl: (approvalId: string) => void;
  notify: (msg: string) => void;
}

export function ChatTab({
  isEnt,
  state,
  bootstrap,
  model,
  messages,
  prompts,
  input,
  streaming,
  streamDraft,
  streamCitations,
  liveTools,
  pendingHitls,
  dlpBanner,
  onInputChange,
  onSend,
  onCancelStream,
  onIngestDialog,
  onSelectTab,
  onOpenConnectModal,
  onResolveHitl,
  notify,
}: ChatTabProps) {
  const [activeCitation, setActiveCitation] = useState<Citation | null>(null);
  const chatEndRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    chatEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [messages, streamDraft, pendingHitls]);

  useEffect(() => {
    if (!activeCitation) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setActiveCitation(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [activeCitation]);

  // Slash command `/` autocomplete filtering
  const slashMatches =
    input.startsWith("/") && input.length >= 1
      ? prompts.filter((p) => {
          const q = input.slice(1).toLowerCase();
          return (
            !q ||
            p.title.toLowerCase().includes(q) ||
            p.department.toLowerCase().includes(q)
          );
        })
      : [];

  return (
    <>
      <div class="chat-scroll">
        {messages.length === 0 && !streaming && (
          <div class="welcome-card">
            <h2>
              {isEnt
                ? `Xin chào ${bootstrap?.profile.username || "bạn"} — Trợ lý AI Doanh nghiệp`
                : "EvoNet Desktop — AI Copilot Tiếng Việt 100% Offline"}
            </h2>
            <p style="color:var(--text-muted);font-size:13px;">
              {isEnt
                ? "Đã đồng bộ kho RAG phòng ban, Thư viện Prompt công ty, MCP Tools và lá chắn DLP Nghị định 13."
                : "Kéo thả PDF/Word/Excel hỏi đáp tức thì không cần Internet, hoặc nhấn phím tắt toàn hệ thống ngay trong Word, Outlook, Zalo."}
            </p>
            <div class="welcome-grid">
              <button
                class="starter-btn"
                onClick={() =>
                  void onSend(
                    "Tóm tắt các điểm chính trong tài liệu tôi vừa nạp và trích dẫn nguồn."
                  )
                }
              >
                <strong>📄 Hỏi đáp PDF / Word / Excel</strong>
                <div style="font-size:12px;color:var(--text-muted);margin-top:3px;">
                  Tìm kiếm Hybrid FTS5 + ONNX bge-m3/e5 có trích dẫn trang/sheet.
                </div>
              </button>
              <button
                class="starter-btn"
                onClick={() =>
                  void onSend(
                    "Soạn công văn đề xuất triển khai hệ thống AI nội bộ theo chuẩn Nghị định 30/2020/NĐ-CP."
                  )
                }
              >
                <strong>🏛️ Soạn Công văn chuẩn Việt Nam</strong>
                <div style="font-size:12px;color:var(--text-muted);margin-top:3px;">
                  Đúng thể thức hành chính, văn phong trang trọng, chuẩn dấu NFC.
                </div>
              </button>
              <button
                class="starter-btn"
                onClick={() => onSelectTab("rag")}
              >
                <strong>📥 Nạp tài liệu mới ngay</strong>
                <div style="font-size:12px;color:var(--text-muted);margin-top:3px;">
                  Hỗ trợ PDF (tự chuyển TCVN3), DOCX bảng biểu, XLSX nhiều sheet.
                </div>
              </button>
              <button
                class="starter-btn"
                onClick={onOpenConnectModal}
              >
                <strong>🏢 Nối 1-Click EvoNet-Studio Enterprise</strong>
                <div style="font-size:12px;color:var(--text-muted);margin-top:3px;">
                  SSO công ty, kho RAG phòng ban, MCP Tools &amp; dữ liệu DPO thật.
                </div>
              </button>
            </div>
          </div>
        )}

        {messages.map((m, idx) => {
          const prevUserPrompt =
            m.role === "assistant"
              ? [...messages.slice(0, idx)]
                  .reverse()
                  .find((x) => x.role === "user")?.content || ""
              : "";
          return (
            <div key={m.id} class={`msg-wrap ${m.role}`}>
              <div class="msg-meta">
                <span>
                  {m.role === "user" ? "Bạn" : `EvoNet AI (${m.model || model})`}
                </span>
                {m.dlp_masked_count > 0 && (
                  <span
                    class="chip chip-warn"
                    style="padding:1px 7px;font-size:10.5px;"
                  >
                    🛡️ Đã che {m.dlp_masked_count} PII (NĐ 13)
                  </span>
                )}
              </div>
              <div class="msg-bubble">
                {m.role === "assistant" ? (
                  <MarkdownView content={m.content} />
                ) : (
                  m.content
                )}
                {m.citations.length > 0 && (
                  <div class="citations-row">
                    {m.citations.map((c) => (
                      <button
                        key={`${m.id}-${c.index}`}
                        class="cite-pill"
                        onClick={() => setActiveCitation(c)}
                      >
                        [{c.index}] {c.doc_name} • {c.location}
                      </button>
                    ))}
                  </div>
                )}
                {m.role === "assistant" && (
                  <DpoFeedbackBar
                    messageId={m.id}
                    prompt={prevUserPrompt}
                    response={m.content}
                    model={m.model || model}
                    mode={state?.mode || "personal"}
                    tenantId={state?.active_tenant_id || null}
                    source="desktop_chat"
                    initialRating={m.rating}
                  />
                )}
              </div>
            </div>
          );
        })}

        {streaming && (
          <div class="msg-wrap assistant">
            <div class="msg-meta">EvoNet AI • Đang phản hồi...</div>
            <div class="msg-bubble">
              {liveTools
                .filter((t) => t.kind !== "hitl_pending")
                .map((t, i) => (
                  <div key={i} class="tool-card">
                    <strong>
                      {t.kind === "tool_call"
                        ? `🔧 Đang gọi MCP Tool: ${t.toolName}`
                        : `✓ Kết quả MCP Tool: ${t.toolName} (${t.status})`}
                    </strong>
                    {t.reason && (
                      <div style="margin-top:4px;color:var(--text-muted);">
                        {t.reason}
                      </div>
                    )}
                  </div>
                ))}
              <div style="margin-top:6px;">
                {streamDraft ? (
                  <MarkdownView content={`${streamDraft} ▍`} />
                ) : (
                  "▍"
                )}
              </div>
              {streamCitations.length > 0 && (
                <div class="citations-row">
                  {streamCitations.map((c) => (
                    <button
                      key={c.index}
                      class="cite-pill"
                      onClick={() => setActiveCitation(c)}
                    >
                      [{c.index}] {c.doc_name} • {c.location}
                    </button>
                  ))}
                </div>
              )}
            </div>
          </div>
        )}

        {/* Persistent MCP HITL Approval cards — remain actionable AFTER stream finishes! */}
        {pendingHitls.length > 0 && (
          <div class="msg-wrap assistant">
            <div class="msg-meta">
              ⚠️ Yêu cầu phê duyệt thao tác MCP (HITL)
            </div>
            <div class="msg-bubble">
              {pendingHitls.map((t, i) => (
                <div key={t.approvalId || i} class="tool-card">
                  <strong>⚠️ Chờ phê duyệt HITL: {t.toolName}</strong>
                  {t.reason && (
                    <div style="margin-top:4px;color:var(--text-muted);">
                      {t.reason}
                    </div>
                  )}
                  {t.approvalId && (
                    <div style="display:flex;gap:8px;margin-top:8px;">
                      <button
                        class="btn btn-sm btn-ok"
                        onClick={() =>
                          bridge
                            .decideMcpApproval(
                              t.approvalId!,
                              true,
                              "Approved from EvoNet Desktop"
                            )
                            .then(() => {
                              onResolveHitl(t.approvalId!);
                              notify("✓ Đã phê duyệt MCP Tool!");
                            })
                            .catch((e) => notify(String(e)))
                        }
                      >
                        ✓ Phê duyệt
                      </button>
                      <button
                        class="btn btn-sm btn-danger"
                        onClick={() =>
                          bridge
                            .decideMcpApproval(
                              t.approvalId!,
                              false,
                              "Rejected from EvoNet Desktop"
                            )
                            .then(() => {
                              onResolveHitl(t.approvalId!);
                              notify("Đã từ chối MCP Tool.");
                            })
                            .catch((e) => notify(String(e)))
                        }
                      >
                        ✕ Từ chối
                      </button>
                    </div>
                  )}
                </div>
              ))}
            </div>
          </div>
        )}
        <div ref={chatEndRef} />
      </div>

      {activeCitation && (
        <div class="modal-backdrop" onClick={() => setActiveCitation(null)}>
          <div
            class="modal-card"
            role="dialog"
            aria-modal="true"
            aria-label="Chi tiết nguồn trích dẫn"
            onClick={(e) => e.stopPropagation()}
          >
            <div style="display:flex;justify-content:space-between;align-items:center;">
              <h3>
                📖 Nguồn [{activeCitation.index}] — {activeCitation.doc_name}
              </h3>
              <button
                class="icon-btn-xs"
                aria-label="Đóng"
                onClick={() => setActiveCitation(null)}
              >
                ✕
              </button>
            </div>
            <div class="chip chip-violet">
              {activeCitation.location} • Điểm RRF:{" "}
              {activeCitation.score.toFixed(4)}
            </div>
            <div
              class="card"
              style="max-height:300px;overflow:auto;white-space:pre-wrap;font-size:13px;"
            >
              {activeCitation.text}
            </div>
          </div>
        </div>
      )}

      {/* SLASH PROMPT AUTOCOMPLETE */}
      {slashMatches.length > 0 && (
        <div class="slash-menu">
          <div style="font-size:11px;color:var(--text-muted);padding:4px 8px;">
            ⚡ Thư viện Prompt (chọn để chèn nhanh)
          </div>
          {slashMatches.slice(0, 8).map((p) => (
            <button
              key={p.id}
              class="slash-item"
              onClick={() => onInputChange(p.content)}
            >
              <div>
                <strong>/{p.title}</strong>
                <div style="font-size:11.5px;color:var(--text-muted);">
                  {p.content.slice(0, 80)}...
                </div>
              </div>
              <span class="chip">{p.department}</span>
            </button>
          ))}
        </div>
      )}

      {/* COMPOSER */}
      <div class="composer-area">
        <div class="composer-box">
          {dlpBanner?.has_violations && (
            <div
              class={`chip ${dlpBanner.action === "block" ? "chip-danger" : "chip-warn"}`}
              style="border-radius:9px;padding:6px 10px;"
            >
              🛡️ DLP Nghị định 13 ({dlpBanner.action.toUpperCase()}): Phát hiện{" "}
              {dlpBanner.total_matches} mục (
              {dlpBanner.matches.map((m) => m.rule_name).join(", ")}).
            </div>
          )}
          <div class="composer-row">
            <button
              class="btn"
              title="Nạp PDF / Word / Excel vào RAG cục bộ"
              onClick={() =>
                void (isTauriRuntime() ? onIngestDialog() : onSelectTab("rag"))
              }
            >
              📎
            </button>
            <textarea
              class="textarea composer-input"
              placeholder="Nhập câu hỏi tiếng Việt... (Gõ '/' để gọi nhanh Thư viện Prompt, Enter để gửi)"
              value={input}
              onInput={(e) =>
                onInputChange((e.target as HTMLTextAreaElement).value)
              }
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  void onSend();
                }
              }}
            />
            {streaming ? (
              <button
                class="btn btn-danger"
                type="button"
                onClick={() => void onCancelStream?.()}
              >
                ⏹ Dừng
              </button>
            ) : (
              <button
                class="btn btn-primary"
                disabled={!input.trim()}
                onClick={() => void onSend()}
              >
                Gửi ➤
              </button>
            )}
          </div>
        </div>
      </div>
    </>
  );
}
