import { useState } from "preact/hooks";
import { bridge } from "../../../lib/bridge";
import type { PromptItem } from "../../../lib/types";

export interface PromptsTabProps {
  prompts: PromptItem[];
  onPromptCreated: (saved: PromptItem) => void;
  onUsePrompt: (content: string) => void;
  notify: (msg: string) => void;
}

export function PromptsTab({
  prompts,
  onPromptCreated,
  onUsePrompt,
  notify,
}: PromptsTabProps) {
  const [newPromptTitle, setNewPromptTitle] = useState("");
  const [newPromptDept, setNewPromptDept] = useState("Cá nhân");
  const [newPromptContent, setNewPromptContent] = useState("");

  async function handleCreatePrompt(ev: Event) {
    ev.preventDefault();
    if (!newPromptTitle.trim() || !newPromptContent.trim()) return;
    try {
      const saved = await bridge.savePersonalPrompt({
        id: "",
        title: newPromptTitle.trim(),
        department: newPromptDept.trim() || "Cá nhân",
        content: newPromptContent.trim(),
        tags: [],
        source: "personal",
      });
      onPromptCreated(saved);
      setNewPromptTitle("");
      setNewPromptContent("");
      notify("✓ Đã lưu Prompt vào thư viện cá nhân!");
    } catch (e) {
      notify(`Lỗi lưu Prompt: ${e instanceof Error ? e.message : String(e)}`);
    }
  }

  return (
    <div class="panel-scroll">
      <div class="panel-inner">
        <form
          class="card"
          onSubmit={(e) => void handleCreatePrompt(e)}
          style="display:flex;flex-direction:column;gap:8px;"
        >
          <h3>➕ Tạo Prompt Cá nhân mới (gọi bằng dấu '/' trong ô chat)</h3>
          <div class="grid-2">
            <input
              class="input"
              placeholder="Tiêu đề Prompt (vd: Tóm tắt hợp đồng lao động)"
              value={newPromptTitle}
              onInput={(e) =>
                setNewPromptTitle((e.target as HTMLInputElement).value)
              }
              required
            />
            <input
              class="input"
              placeholder="Nhóm / Phòng ban (vd: Pháp chế, HR, Cá nhân)"
              value={newPromptDept}
              onInput={(e) =>
                setNewPromptDept((e.target as HTMLInputElement).value)
              }
            />
          </div>
          <textarea
            class="textarea"
            rows={3}
            placeholder="Nội dung mẫu prompt..."
            value={newPromptContent}
            onInput={(e) =>
              setNewPromptContent((e.target as HTMLTextAreaElement).value)
            }
            required
          />
          <div style="display:flex;justify-content:flex-end;">
            <button type="submit" class="btn btn-primary">
              Lưu Prompt
            </button>
          </div>
        </form>

        <div class="grid-2">
          {prompts.map((p) => (
            <div
              key={p.id}
              class="card"
              style="display:flex;flex-direction:column;gap:8px;"
            >
              <div style="display:flex;justify-content:space-between;align-items:center;">
                <strong>{p.title}</strong>
                <span
                  class={`chip ${p.source === "enterprise" ? "chip-ok" : "chip-violet"}`}
                >
                  {p.source === "enterprise"
                    ? `🏢 ${p.department}`
                    : p.department}
                </span>
              </div>
              <p style="font-size:12.5px;color:var(--text-muted);white-space:pre-wrap;flex:1;">
                {p.content}
              </p>
              <button
                class="btn btn-sm btn-primary"
                onClick={() => onUsePrompt(p.content)}
              >
                ⚡ Dùng ngay trong Chat
              </button>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
