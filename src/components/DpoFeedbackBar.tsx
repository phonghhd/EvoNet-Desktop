import { useEffect, useState } from "preact/hooks";
import { bridge } from "../lib/bridge";
import type { AppMode, DlpScanResult } from "../lib/types";

interface Props {
  messageId: string | null;
  prompt: string;
  response: string;
  model: string;
  mode: AppMode;
  tenantId: string | null;
  source: "desktop_chat" | "desktop_quickbar";
  initialRating?: "up" | "down" | null;
}

export function DpoFeedbackBar({
  messageId,
  prompt,
  response,
  model,
  mode,
  tenantId,
  source,
  initialRating,
}: Props) {
  const [rating, setRating] = useState<"up" | "down" | null>(initialRating || null);
  const [editing, setEditing] = useState(false);
  const [corrected, setCorrected] = useState(response);
  const [dlpCheck, setDlpCheck] = useState<DlpScanResult | null>(null);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [statusError, setStatusError] = useState(false);
  const [busy, setBusy] = useState(false);

  // Sync editor buffer whenever `response` or `messageId` changes (e.g. QuickBar reuse or streaming completion)
  useEffect(() => {
    setCorrected(response);
    setRating(initialRating || null);
    setStatusMsg(null);
    setStatusError(false);
  }, [response, messageId, initialRating]);

  async function submit(nextRating: "up" | "down", correctedText?: string) {
    setBusy(true);
    setStatusMsg(null);
    setStatusError(false);
    try {
      const res = await bridge.submitDpoFeedback(messageId, {
        prompt,
        response,
        rating: nextRating,
        corrected_answer: correctedText,
        model,
        tenant_id: tenantId,
        source,
      });
      setRating(nextRating);
      setEditing(false);
      setStatusError(false);
      setStatusMsg(res.message);
    } catch (e) {
      setStatusError(true);
      setStatusMsg(`Lỗi gửi phản hồi: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  async function previewDlp(text: string) {
    setCorrected(text);
    try {
      const scan = await bridge.scanDlpPreview(text, false);
      setDlpCheck(scan);
    } catch {
      setDlpCheck(null);
    }
  }

  return (
    <div>
      <div class="dpo-bar">
        <button
          class={`btn btn-sm ${rating === "up" ? "btn-ok" : ""}`}
          disabled={busy}
          title="Câu trả lời tốt"
          onClick={() => submit("up")}
        >
          👍 Tốt
        </button>
        <button
          class={`btn btn-sm ${rating === "down" ? "btn-danger" : ""}`}
          disabled={busy}
          title="Chưa chính xác — bấm để sửa làm dữ liệu DPO"
          onClick={() => {
            setRating("down");
            setEditing(true);
            void previewDlp(response);
          }}
        >
          👎 Chưa chuẩn
        </button>
        <button
          class="btn btn-sm"
          disabled={busy}
          title="Chỉnh sửa trực tiếp câu trả lời để huấn luyện DPO trên EvoNet-Studio"
          onClick={() => {
            setEditing((v) => !v);
            if (!editing) void previewDlp(corrected);
          }}
        >
          ✏️ {mode === "enterprise" ? "Sửa để dạy AI (DPO)" : "Ghi chú bản chuẩn"}
        </button>
        {statusMsg && (
          <span
            role={statusError ? "alert" : "status"}
            style={`font-size:11.5px;color:${statusError ? "var(--danger)" : "var(--ok)"};margin-left:4px;`}
          >
            {statusMsg}
          </span>
        )}
      </div>

      {editing && (
        <div class="dpo-editor">
          <div style="display:flex;justify-content:space-between;align-items:center;font-size:12px;">
            <strong>✏️ Chỉnh sửa câu trả lời chuẩn (DPO Chosen Pair)</strong>
            <span class="chip chip-ok" style="font-size:11px;">
              🛡️ Tự động che PII Nghị định 13 trước khi gửi
            </span>
          </div>
          <textarea
            class="textarea"
            rows={4}
            value={corrected}
            onInput={(e) => void previewDlp((e.target as HTMLTextAreaElement).value)}
          />
          {dlpCheck?.has_violations && (
            <div class="chip chip-warn" style="border-radius:8px;padding:6px 10px;white-space:normal;">
              🛡️ Phát hiện {dlpCheck.total_matches} thông tin nhạy cảm ({dlpCheck.matches.map((m) => m.rule_name).join(", ")}) — sẽ được ẩn tự động thành placeholder trước khi lưu vào tập DPO.
            </div>
          )}
          <div style="display:flex;justify-content:flex-end;gap:8px;">
            <button class="btn btn-sm" onClick={() => setEditing(false)}>Hủy</button>
            <button
              class="btn btn-sm btn-primary"
              disabled={busy || !corrected.trim()}
              onClick={() => submit("down", corrected.trim())}
            >
              {busy ? "Đang gửi..." : mode === "enterprise" ? "Gửi cặp DPO về Studio" : "Lưu bản chỉnh sửa"}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
