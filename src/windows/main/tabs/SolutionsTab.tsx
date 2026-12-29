import { useState } from "preact/hooks";
import { bridge, isTauriRuntime } from "../../../lib/bridge";
import type {
  ExtractResponse,
  LegalReviewResult,
  OcrCapabilities,
  OcrResult,
} from "../../../lib/types";

export interface SolutionsTabProps {
  isEnt: boolean;
  ocrCapabilities?: OcrCapabilities;
  notify: (msg: string) => void;
}

export function SolutionsTab({
  isEnt,
  ocrCapabilities,
  notify,
}: SolutionsTabProps) {
  const [legalText, setLegalText] = useState("");
  const [legalFilePath, setLegalFilePath] = useState("");
  const [legalType, setLegalType] = useState("tu_dong");
  const [legalBusy, setLegalBusy] = useState(false);
  const [legalResult, setLegalResult] = useState<LegalReviewResult | null>(null);

  const [extractText, setExtractText] = useState("");
  const [extractFilePath, setExtractFilePath] = useState("");
  const [extractPreset, setExtractPreset] = useState("hoa_don");
  const [extractBusy, setExtractBusy] = useState(false);
  const [extractResult, setExtractResult] = useState<ExtractResponse | null>(
    null
  );

  const [ocrBusy, setOcrBusy] = useState(false);
  const [ocrLastResult, setOcrLastResult] = useState<OcrResult | null>(null);

  return (
    <div class="panel-scroll">
      <div class="panel-inner">
        <div class="card" style="padding:11px 14px;">
          <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">
            <strong>
              📷 Trạng thái OCR Tiếng Việt (PDF Scan &amp; Ảnh Hóa đơn / Hợp
              đồng)
            </strong>
            <div style="display:flex;gap:6px;flex-wrap:wrap;">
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
                <span class="chip chip-violet">
                  🏢 Studio OCR + DLP NĐ13
                </span>
              )}
            </div>
          </div>
          {ocrCapabilities?.preferred_engine === "none" && (
            <div style="font-size:11.5px;color:var(--text-muted);margin-top:6px;">
              Gợi ý cài OCR 100% offline:{" "}
              <code>{ocrCapabilities.install_hint}</code>
            </div>
          )}
          {ocrLastResult && (
            <div style="font-size:11.5px;color:var(--ok);margin-top:6px;">
              ✓ OCR gần nhất: <strong>{ocrLastResult.source_name}</strong> (
              {ocrLastResult.pages_processed} trang • {ocrLastResult.char_count}{" "}
              ký tự • {ocrLastResult.engine}
              {ocrLastResult.dlp_masked
                ? ` • 🛡️ Đã che ${ocrLastResult.dlp_matches} PII NĐ13`
                : ""}
              )
            </div>
          )}
        </div>

        <div class="card">
          <h3>
            ⚖️ Rà soát Rủi ro Hợp đồng Pháp lý Việt Nam (
            {isEnt ? "EvoNet-Studio Enterprise" : "Pure-Rust 100% Offline"})
          </h3>
          <p style="font-size:12.5px;color:var(--text-muted);margin-bottom:10px;">
            Tự động rà soát phạt vi phạm &gt; 8% (Luật Thương mại 2005), đơn
            phương chấm dứt, trách nhiệm bồi thường, thiếu điều khoản Bảo vệ Dữ
            liệu Cá nhân (Nghị định 13/2023/NĐ-CP) — hỗ trợ cả{" "}
            <strong>PDF Scan &amp; Ảnh chụp hợp đồng</strong> qua OCR tiếng
            Việt.
          </p>
          <div style="display:flex;gap:8px;margin-bottom:8px;flex-wrap:wrap;">
            <select
              class="select"
              value={legalType}
              onChange={(e) =>
                setLegalType((e.target as HTMLSelectElement).value)
              }
            >
              <option value="tu_dong">Tự động nhận diện loại hợp đồng</option>
              <option value="Hợp đồng Cung cấp Dịch vụ / CNTT">
                Hợp đồng Dịch vụ / CNTT
              </option>
              <option value="Hợp đồng Mua bán hàng hóa">
                Hợp đồng Mua bán
              </option>
              <option value="Hợp đồng Lao động">Hợp đồng Lao động</option>
              <option value="Hợp đồng Thuê mặt bằng / Tài sản">
                Hợp đồng Thuê mặt bằng
              </option>
            </select>
            <input
              class="input"
              style="flex:1;min-width:220px;"
              placeholder="Đường dẫn tệp (.docx / .pdf / PDF scan / .png / .jpg) hoặc dán nội dung bên dưới"
              value={legalFilePath}
              onInput={(e) =>
                setLegalFilePath((e.target as HTMLInputElement).value)
              }
            />
            {isTauriRuntime() && (
              <button
                class="btn btn-sm"
                onClick={async () => {
                  try {
                    const picked = await bridge.pickSolutionFile();
                    if (picked) setLegalFilePath(picked);
                  } catch (e) {
                    notify(e instanceof Error ? e.message : String(e));
                  }
                }}
              >
                📂 Chọn file / Ảnh
              </button>
            )}
            <button
              class="btn btn-sm"
              disabled={ocrBusy || !legalFilePath.trim()}
              onClick={async () => {
                setOcrBusy(true);
                try {
                  const res = await bridge.ocrDocumentFile(
                    legalFilePath.trim()
                  );
                  setOcrLastResult(res);
                  setLegalText(res.text);
                  notify(
                    `✓ OCR xong ${res.source_name} (${res.char_count} ký tự bằng ${res.engine})`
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
              {ocrBusy ? "Đang OCR..." : "📷 OCR Ảnh/PDF Scan"}
            </button>
          </div>
          <textarea
            class="textarea"
            style="width:100%;margin-bottom:8px;"
            rows={4}
            placeholder="Hoặc dán điều khoản hợp đồng đối tác tại đây để kiểm tra tức thì..."
            value={legalText}
            onInput={(e) =>
              setLegalText((e.target as HTMLTextAreaElement).value)
            }
          />
          <div style="display:flex;gap:8px;align-items:center;">
            <button
              class="btn btn-primary"
              disabled={legalBusy}
              onClick={async () => {
                setLegalBusy(true);
                try {
                  const res = await bridge.reviewVnContract({
                    text: legalText || undefined,
                    filePath: legalFilePath || undefined,
                    contractType: legalType,
                  });
                  setLegalResult(res);
                } catch (e) {
                  notify(
                    `Lỗi rà soát hợp đồng: ${e instanceof Error ? e.message : String(e)}`
                  );
                } finally {
                  setLegalBusy(false);
                }
              }}
            >
              {legalBusy ? "Đang rà soát..." : "⚖️ Rà soát Hợp đồng ngay"}
            </button>
          </div>

          {legalResult && (
            <div style="margin-top:12px;display:flex;flex-direction:column;gap:8px;">
              <div style="display:flex;gap:8px;flex-wrap:wrap;align-items:center;">
                <span class="chip chip-violet">
                  {legalResult.contract_type}
                </span>
                <span
                  class={`chip ${legalResult.risk_score >= 50 ? "chip-danger" : legalResult.risk_score >= 20 ? "chip-warn" : "chip-ok"}`}
                >
                  Điểm rủi ro: {legalResult.risk_score}/100 (
                  {legalResult.alerts_count} cảnh báo)
                </span>
                <span class="chip">Nguồn: {legalResult.source}</span>
                {legalResult.ocr_used && (
                  <span class="chip chip-ok">
                    📷 OCR: {legalResult.ocr_engine || "auto"}
                  </span>
                )}
              </div>
              <div style="font-size:13px;font-weight:600;">
                {legalResult.summary}
              </div>
              {legalResult.alerts.map((a, i) => (
                <div
                  key={i}
                  class="card"
                  style="padding:10px;border-left:3px solid var(--warn);"
                >
                  <div style="display:flex;gap:8px;align-items:center;margin-bottom:4px;">
                    <span
                      class={`chip ${a.severity === "high" ? "chip-danger" : a.severity === "medium" ? "chip-warn" : "chip-violet"}`}
                    >
                      {a.severity.toUpperCase()}
                    </span>
                    <strong>{a.title}</strong>
                  </div>
                  {a.clause_excerpt && (
                    <div style="font-size:12px;color:var(--text-muted);font-style:italic;margin-bottom:4px;">
                      Trích dẫn: "{a.clause_excerpt}"
                    </div>
                  )}
                  <div style="font-size:12.5px;">
                    💡 <strong>Khuyến nghị:</strong> {a.recommendation}
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>

        <div class="card">
          <h3>
            🧾 Bóc tách Hóa đơn VAT &amp; Chứng từ Việt Nam → Excel CSV (UTF-8
            BOM)
          </h3>
          <div style="display:flex;gap:8px;margin-bottom:8px;flex-wrap:wrap;">
            <select
              class="select"
              value={extractPreset}
              onChange={(e) =>
                setExtractPreset((e.target as HTMLSelectElement).value)
              }
            >
              <option value="hoa_don">🧾 Hóa đơn GTGT / VAT</option>
              <option value="hop_dong">📑 Thông tin Hợp đồng</option>
            </select>
            <input
              class="input"
              style="flex:1;min-width:220px;"
              placeholder="Đường dẫn tệp PDF / PDF scan / Ảnh hóa đơn (.png/.jpg) / Excel / Word"
              value={extractFilePath}
              onInput={(e) =>
                setExtractFilePath((e.target as HTMLInputElement).value)
              }
            />
            {isTauriRuntime() && (
              <button
                class="btn btn-sm"
                onClick={async () => {
                  try {
                    const picked = await bridge.pickSolutionFile();
                    if (picked) setExtractFilePath(picked);
                  } catch (e) {
                    notify(e instanceof Error ? e.message : String(e));
                  }
                }}
              >
                📂 Chọn ảnh / PDF
              </button>
            )}
            <button
              class="btn btn-sm"
              disabled={ocrBusy || !extractFilePath.trim()}
              onClick={async () => {
                setOcrBusy(true);
                try {
                  const res = await bridge.ocrDocumentFile(
                    extractFilePath.trim()
                  );
                  setOcrLastResult(res);
                  setExtractText(res.text);
                  notify(
                    `✓ OCR xong hóa đơn/chứng từ ${res.source_name} (${res.engine})`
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
              {ocrBusy ? "Đang OCR..." : "📷 OCR Đọc ảnh"}
            </button>
          </div>
          <textarea
            class="textarea"
            style="width:100%;margin-bottom:8px;"
            rows={4}
            placeholder="Dán nội dung Hóa đơn GTGT / Chứng từ tại đây..."
            value={extractText}
            onInput={(e) =>
              setExtractText((e.target as HTMLTextAreaElement).value)
            }
          />
          <div style="display:flex;gap:8px;align-items:center;flex-wrap:wrap;">
            <button
              class="btn btn-ok"
              disabled={extractBusy}
              onClick={async () => {
                setExtractBusy(true);
                try {
                  const res = await bridge.extractVnDocument({
                    text: extractText || undefined,
                    filePath: extractFilePath || undefined,
                    preset: extractPreset,
                  });
                  setExtractResult(res);
                } catch (e) {
                  notify(
                    `Lỗi bóc tách: ${e instanceof Error ? e.message : String(e)}`
                  );
                } finally {
                  setExtractBusy(false);
                }
              }}
            >
              {extractBusy ? "Đang bóc tách..." : "🧾 Bóc tách Dữ liệu"}
            </button>
            {extractResult && (
              <button
                class="btn btn-primary btn-sm"
                onClick={() => {
                  const blob = new Blob([extractResult.csv], {
                    type: "text/csv;charset=utf-8;",
                  });
                  const url = URL.createObjectURL(blob);
                  const a = document.createElement("a");
                  a.href = url;
                  a.download = `evonet_${extractPreset}.csv`;
                  document.body.appendChild(a);
                  a.click();
                  a.remove();
                  URL.revokeObjectURL(url);
                  notify(
                    "✓ Đã xuất tệp CSV chuẩn Excel tiếng Việt (UTF-8 BOM)!"
                  );
                }}
              >
                ⬇️ Xuất CSV mở bằng Excel
              </button>
            )}
          </div>

          {extractResult && (
            <div class="md-table-wrap" style="margin-top:10px;">
              {extractResult.record.ocr_used && (
                <div style="margin-bottom:6px;">
                  <span class="chip chip-ok">
                    📷 Đã tự động OCR (
                    {extractResult.record.ocr_engine || "auto"})
                  </span>
                </div>
              )}
              <table class="md-table">
                <thead>
                  <tr>
                    <th>Trường dữ liệu</th>
                    <th>Giá trị bóc tách</th>
                  </tr>
                </thead>
                <tbody>
                  {Object.entries(extractResult.record.fields).map(([k, v]) => (
                    <tr key={k}>
                      <td>
                        <code>{k}</code>
                      </td>
                      <td>
                        <strong>{v}</strong>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
