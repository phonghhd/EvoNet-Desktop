import { useState } from "preact/hooks";
import { bridge, isTauriRuntime } from "../../../lib/bridge";
import type { LocalDocument, RagSearchHit } from "../../../lib/types";

export interface DocumentsTabProps {
  docs: LocalDocument[];
  isEnt: boolean;
  activeTenantName: string | null;
  draggingFile: boolean;
  onDocsChange: (updater: (prev: LocalDocument[]) => LocalDocument[]) => void;
  onIngestDialog: () => void | Promise<void>;
  notify: (msg: string) => void;
}

export function DocumentsTab({
  docs,
  isEnt,
  activeTenantName,
  draggingFile,
  onDocsChange,
  onIngestDialog,
  notify,
}: DocumentsTabProps) {
  const [manualFilePath, setManualFilePath] = useState("");
  const [ragQuery, setRagQuery] = useState("");
  const [ragHits, setRagHits] = useState<RagSearchHit[]>([]);

  async function handleIngestManualPath() {
    if (!manualFilePath.trim()) return;
    try {
      const doc = await bridge.ingestLocalFilePath(manualFilePath.trim());
      onDocsChange((prev) => [doc, ...prev]);
      setManualFilePath("");
      notify(`✓ Đã nạp "${doc.name}" (${doc.chunk_count} đoạn) thành công!`);
    } catch (e) {
      notify(`Lỗi nạp tệp: ${e instanceof Error ? e.message : String(e)}`);
    }
  }

  async function handleRagSearch() {
    if (!ragQuery.trim()) return;
    try {
      const hits = await bridge.searchLocalRag(ragQuery.trim(), 5);
      setRagHits(hits);
    } catch (e) {
      notify(`Lỗi tìm kiếm RAG: ${e instanceof Error ? e.message : String(e)}`);
    }
  }

  return (
    <div class="panel-scroll">
      <div class="panel-inner">
        <div class={`dropzone ${draggingFile ? "dragging" : ""}`}>
          <h3>
            📄 Kho Tài liệu RAG{" "}
            {isEnt
              ? `(Doanh nghiệp • ${activeTenantName || "Toàn công ty"} + Cục bộ)`
              : "Cục bộ (100% Offline • Pure Rust)"}
          </h3>
          <p style="font-size:12.5px;color:var(--text-muted);margin:6px 0 12px;">
            Kéo thả trực tiếp tệp vào cửa sổ hoặc chọn tệp bên dưới. Hỗ trợ{" "}
            <strong>PDF</strong> (tự chuyển font cũ TCVN3 + phát hiện PDF scan),{" "}
            <strong>Word (.docx)</strong> giữ bảng biểu,{" "}
            <strong>Excel (.xlsx/.xls)</strong> &amp; CSV — tìm kiếm Hybrid
            FTS5 tiếng Việt không dấu + ONNX Dense Vector RRF.
          </p>
          <div style="display:flex;gap:8px;justify-content:center;flex-wrap:wrap;">
            {isTauriRuntime() && (
              <button
                class="btn btn-primary"
                onClick={() => void onIngestDialog()}
              >
                📂 Chọn tệp PDF / Word / Excel
              </button>
            )}
            <input
              class="input"
              style="width:360px;"
              placeholder="Hoặc dán đường dẫn tệp cục bộ (/path/to/HopDong.docx)"
              value={manualFilePath}
              onInput={(e) =>
                setManualFilePath((e.target as HTMLInputElement).value)
              }
            />
            <button
              class="btn btn-ok"
              onClick={() => void handleIngestManualPath()}
            >
              + Nạp vào RAG
            </button>
          </div>
        </div>

        <div class="card">
          <h3>🔍 Thử tìm kiếm Hybrid Search (FTS5 + Vector RRF)</h3>
          <div style="display:flex;gap:8px;margin-bottom:10px;">
            <input
              class="input"
              style="flex:1;"
              placeholder="Thử gõ tiếng Việt có dấu hoặc không dấu (vd: nghi dinh 13 bao ve du lieu)..."
              value={ragQuery}
              onInput={(e) => setRagQuery((e.target as HTMLInputElement).value)}
              onKeyDown={(e) => e.key === "Enter" && void handleRagSearch()}
            />
            <button
              class="btn btn-primary"
              onClick={() => void handleRagSearch()}
            >
              Tìm kiếm
            </button>
          </div>
          {ragHits.map((h) => (
            <div key={h.chunk_id} class="card" style="margin-top:8px;padding:10px;">
              <div style="display:flex;gap:8px;align-items:center;margin-bottom:4px;font-size:12px;">
                <strong>{h.doc_name}</strong>
                <span class="chip chip-violet">{h.location}</span>
                <span style="color:var(--text-muted);margin-left:auto;">
                  RRF {h.rrf_score.toFixed(4)}{" "}
                  {h.bm25_rank ? `• BM25 #${h.bm25_rank}` : ""}{" "}
                  {h.vector_rank ? `• Vector #${h.vector_rank}` : ""}
                </span>
              </div>
              <div style="font-size:12.5px;white-space:pre-wrap;">{h.text}</div>
            </div>
          ))}
        </div>

        <div class="card">
          <h3>📚 Danh sách tài liệu đã nạp ({docs.length})</h3>
          {docs.length === 0 ? (
            <p style="color:var(--text-muted);font-size:13px;">
              Chưa có tài liệu nào trong hồ sơ{" "}
              {isEnt ? "Doanh nghiệp cục bộ" : "Cá nhân"}.
            </p>
          ) : (
            <div style="display:flex;flex-direction:column;gap:8px;">
              {docs.map((d) => (
                <div
                  key={d.id}
                  style="display:flex;align-items:center;gap:10px;padding:10px;border-radius:10px;background:var(--surface);border:1px solid var(--border);"
                >
                  <span class="chip chip-violet">
                    {d.file_type.toUpperCase()}
                  </span>
                  <div style="flex:1;">
                    <strong>{d.name}</strong>
                    <div style="font-size:11.5px;color:var(--text-muted);">
                      {d.chunk_count} đoạn • {d.page_or_sheet_count} trang/sheet
                      • {(d.size_bytes / 1024).toFixed(1)} KB
                      {d.legacy_font_converted &&
                        " • ✓ Đã tự động chuyển TCVN3→Unicode"}
                      {d.needs_ocr &&
                        " • ⚠️ Nghi PDF scan (khuyến nghị Vision/OCR)"}
                    </div>
                  </div>
                  <button
                    class="btn btn-sm btn-danger"
                    onClick={async () => {
                      await bridge.deleteLocalDocument(d.id);
                      onDocsChange((prev) => prev.filter((x) => x.id !== d.id));
                    }}
                  >
                    Xóa
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
