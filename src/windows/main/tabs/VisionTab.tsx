import { useState } from "preact/hooks";
import { bridge, isTauriRuntime } from "../../../lib/bridge";
import type {
  OcrCapabilities,
  OcrResult,
  RagSearchHit,
} from "../../../lib/types";

export interface VisionTabProps {
  ocrCapabilities?: OcrCapabilities;
  notify: (msg: string) => void;
}

export function VisionTab({ ocrCapabilities, notify }: VisionTabProps) {
  const [visionFilePath, setVisionFilePath] = useState("");
  const [visionMethod, setVisionMethod] = useState<
    "pixelate" | "gaussian" | "box"
  >("pixelate");
  const [maskFaces, setMaskFaces] = useState(true);
  const [maskStamps, setMaskStamps] = useState(true);
  const [maskSignatures, setMaskSignatures] = useState(true);
  const [maskQr, setMaskQr] = useState(false);
  const [visionBusy, setVisionBusy] = useState(false);
  const [visionSummary, setVisionSummary] = useState("");
  const [visionRedactedB64, setVisionRedactedB64] = useState("");

  const [ocrBusy, setOcrBusy] = useState(false);
  const [ocrResult, setOcrResult] = useState<OcrResult | null>(null);

  const [mmQuery, setMmQuery] = useState("");
  const [mmHits, setMmHits] = useState<RagSearchHit[]>([]);
  const [mmBusy, setMmBusy] = useState(false);

  async function handleMultimodalSearch() {
    if (!mmQuery.trim()) return;
    setMmBusy(true);
    try {
      const hits = await bridge.searchLocalRag(mmQuery.trim(), 6);
      setMmHits(hits);
    } catch (e) {
      notify(
        `Lỗi tìm kiếm đa phương thức: ${e instanceof Error ? e.message : String(e)}`
      );
    } finally {
      setMmBusy(false);
    }
  }

  return (
    <div class="panel-scroll">
      <div class="panel-inner">
        <div class="card">
          <h3>
            👁️ Edge Vision: Che PII Hình Ảnh (NĐ 13/2023) &amp; Phân tích Bố cục
            Tài liệu
          </h3>
          <p style="font-size:12.5px;color:var(--text-muted);margin-bottom:10px;">
            Tự động nhận diện{" "}
            <strong>
              dấu đỏ hành chính, chữ ký mực xanh, bảng biểu, khuôn mặt
            </strong>{" "}
            và che mờ PII theo Nghị định 13 qua EvoNet-Studio Enterprise (kết
            nối có Bearer + Remote-Wipe).
          </p>
          <div style="display:flex;gap:8px;margin-bottom:8px;flex-wrap:wrap;align-items:center;">
            <input
              class="input"
              style="flex:1;min-width:220px;"
              placeholder="Đường dẫn ảnh CCCD / hợp đồng (.png / .jpg / .webp)"
              value={visionFilePath}
              onInput={(e) =>
                setVisionFilePath((e.target as HTMLInputElement).value)
              }
            />
            {isTauriRuntime() && (
              <button
                class="btn btn-sm"
                onClick={async () => {
                  try {
                    const picked = await bridge.pickSolutionFile();
                    if (picked) setVisionFilePath(picked);
                  } catch (e) {
                    notify(e instanceof Error ? e.message : String(e));
                  }
                }}
              >
                📂 Chọn ảnh
              </button>
            )}
            <select
              class="select"
              value={visionMethod}
              onChange={(e) =>
                setVisionMethod(
                  (e.target as HTMLSelectElement).value as
                    | "pixelate"
                    | "gaussian"
                    | "box"
                )
              }
            >
              <option value="pixelate">Pixelate (Mosaic)</option>
              <option value="gaussian">Gaussian Blur</option>
              <option value="box">Che đen (Box)</option>
            </select>
            <button
              class="btn btn-sm"
              disabled={visionBusy || !visionFilePath.trim()}
              onClick={async () => {
                setVisionBusy(true);
                try {
                  const res = await bridge.visionAnalyzeDocument(
                    visionFilePath.trim(),
                    true,
                    true
                  );
                  const stamp = res.co_dau_do ? "Có dấu đỏ" : "Không dấu đỏ";
                  const sig = res.co_chu_ky_xanh
                    ? "Có chữ ký xanh"
                    : "Không chữ ký xanh";
                  const msg = `✓ Phân tích xong (${res.filename || "ảnh"}): Góc ${res.goc_nghieng_do ?? 0}° • ${stamp} • ${sig} • ${res.so_bang ?? 0} bảng • ${res.so_dong_bfs ?? 0} dòng`;
                  setVisionSummary(msg);
                  notify(msg);
                } catch (e) {
                  notify(
                    `Lỗi Edge Vision: ${e instanceof Error ? e.message : String(e)}`
                  );
                } finally {
                  setVisionBusy(false);
                }
              }}
            >
              🔍 Phân tích Bố cục
            </button>
            <button
              class="btn btn-sm btn-primary"
              disabled={visionBusy || !visionFilePath.trim()}
              onClick={async () => {
                setVisionBusy(true);
                try {
                  const res = await bridge.visionRedactImagePii(
                    visionFilePath.trim(),
                    {
                      maskFaces,
                      maskStamps,
                      maskSignatures,
                      maskQr,
                      method: visionMethod,
                    }
                  );
                  const bc = (res.bao_cao as Record<string, unknown>) || {};
                  const b64 =
                    typeof res.image_png_b64 === "string"
                      ? res.image_png_b64
                      : "";
                  setVisionRedactedB64(b64);
                  const msg = `🛡️ Đã che ${bc.tong_so_vung_da_che ?? 0} vùng PII (${bc.tieu_chuan || "NĐ 13/2023"} • ${bc.thoi_gian_ms ?? 0} ms)`;
                  setVisionSummary(msg);
                  notify(msg);
                } catch (e) {
                  notify(
                    `Lỗi Che PII Ảnh: ${e instanceof Error ? e.message : String(e)}`
                  );
                } finally {
                  setVisionBusy(false);
                }
              }}
            >
              🛡️ Che PII NĐ 13
            </button>
          </div>

          <div style="display:flex;gap:8px;flex-wrap:wrap;margin-bottom:8px;">
            <label class="chip" style="cursor:pointer;">
              <input
                type="checkbox"
                checked={maskFaces}
                onChange={(e) =>
                  setMaskFaces((e.target as HTMLInputElement).checked)
                }
              />
              Che khuôn mặt
            </label>
            <label class="chip" style="cursor:pointer;">
              <input
                type="checkbox"
                checked={maskStamps}
                onChange={(e) =>
                  setMaskStamps((e.target as HTMLInputElement).checked)
                }
              />
              Che dấu đỏ
            </label>
            <label class="chip" style="cursor:pointer;">
              <input
                type="checkbox"
                checked={maskSignatures}
                onChange={(e) =>
                  setMaskSignatures((e.target as HTMLInputElement).checked)
                }
              />
              Che chữ ký
            </label>
            <label class="chip" style="cursor:pointer;">
              <input
                type="checkbox"
                checked={maskQr}
                onChange={(e) =>
                  setMaskQr((e.target as HTMLInputElement).checked)
                }
              />
              Che mã QR
            </label>
            <button
              class="btn btn-sm"
              disabled={ocrBusy || !visionFilePath.trim()}
              onClick={async () => {
                setOcrBusy(true);
                try {
                  const res = await bridge.ocrDocumentFile(
                    visionFilePath.trim()
                  );
                  setOcrResult(res);
                  notify(
                    `✓ OCR xong ${res.source_name} (${res.char_count} ký tự • ${res.engine})`
                  );
                } catch (e) {
                  notify(
                    `Lỗi OCR: ${e instanceof Error ? e.message : String(e)}`
                  );
                } finally {
                  setOcrBusy(false);
                }
              }}
            >
              {ocrBusy ? "Đang OCR..." : "📷 OCR Văn bản từ Ảnh"}
            </button>
          </div>

          {visionSummary && (
            <div style="font-size:12px;color:var(--ok);margin-top:6px;">
              {visionSummary}
            </div>
          )}
          {visionRedactedB64 && (
            <div style="margin-top:8px;display:flex;align-items:flex-start;gap:10px;flex-wrap:wrap;">
              <img
                src={`data:image/png;base64,${visionRedactedB64}`}
                alt="Ảnh đã che PII NĐ 13"
                style="max-width:280px;max-height:200px;border-radius:8px;border:1px solid var(--border);"
              />
              <a
                class="btn btn-sm"
                href={`data:image/png;base64,${visionRedactedB64}`}
                download="evonet_redacted_nd13.png"
                style="text-decoration:none;"
              >
                ⬇️ Tải ảnh đã che (.png)
              </a>
            </div>
          )}
          {ocrResult && (
            <div class="card" style="margin-top:10px;padding:10px;">
              <div style="font-size:11.5px;color:var(--ok);margin-bottom:4px;">
                ✓ OCR: <strong>{ocrResult.source_name}</strong> (
                {ocrResult.pages_processed} trang • {ocrResult.char_count} ký tự
                • {ocrResult.engine}
                {ocrResult.dlp_masked
                  ? ` • 🛡️ Đã che ${ocrResult.dlp_matches} PII NĐ13`
                  : ""}
                )
              </div>
              <pre
                class="md-pre"
                style="max-height:180px;overflow:auto;white-space:pre-wrap;margin:0;"
              >
                {ocrResult.text}
              </pre>
            </div>
          )}
        </div>

        <div class="card">
          <h3>🔎 Tìm kiếm Đa phương thức &amp; Tài liệu Scan (OCR + Hybrid RAG)</h3>
          <div style="display:flex;gap:6px;flex-wrap:wrap;margin-bottom:10px;">
            <span
              class={`chip ${ocrCapabilities?.tesseract_installed ? "chip-ok" : ""}`}
            >
              {ocrCapabilities?.tesseract_installed
                ? ocrCapabilities.tesseract_vie_available
                  ? "✓ Tesseract Offline (vie+eng)"
                  : "✓ Tesseract (eng)"
                : "Chưa có Tesseract"}
            </span>
            <span
              class={`chip ${(ocrCapabilities?.vision_llm_models?.length || 0) > 0 ? "chip-ok" : ""}`}
            >
              Vision LLM: {ocrCapabilities?.vision_llm_models?.length || 0}
            </span>
            {ocrCapabilities?.enterprise_studio_ocr_available && (
              <span class="chip chip-violet">🏢 Studio OCR + DLP NĐ13</span>
            )}
          </div>
          <div style="display:flex;gap:8px;margin-bottom:10px;">
            <input
              class="input"
              style="flex:1;"
              placeholder="Tìm nội dung ảnh scan, bảng biểu, dấu đỏ hoặc văn bản đã nạp RAG..."
              value={mmQuery}
              onInput={(e) => setMmQuery((e.target as HTMLInputElement).value)}
              onKeyDown={(e) => e.key === "Enter" && void handleMultimodalSearch()}
            />
            <button
              class="btn btn-primary"
              disabled={mmBusy || !mmQuery.trim()}
              onClick={() => void handleMultimodalSearch()}
            >
              {mmBusy ? "Đang tìm..." : "Tìm kiếm"}
            </button>
          </div>
          {mmHits.map((h) => (
            <div key={h.chunk_id} class="card" style="margin-top:8px;padding:10px;">
              <div style="display:flex;gap:8px;align-items:center;margin-bottom:4px;font-size:12px;">
                <strong>{h.doc_name}</strong>
                <span class="chip chip-violet">{h.location}</span>
                <span style="color:var(--text-muted);margin-left:auto;">
                  RRF {h.rrf_score.toFixed(4)}
                </span>
              </div>
              <div style="font-size:12.5px;white-space:pre-wrap;">{h.text}</div>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
