//! Pure-Rust local document parsers (ZERO Python/LibreOffice required):
//! - PDF (`.pdf`) via `lopdf` with page-level tracking, TCVN3 auto-fix & scanned-PDF warning
//! - Word (`.docx`) via `zip` + `quick-xml` preserving headings and Markdown tables
//! - Excel/Spreadsheets (`.xlsx`, `.xls`, `.ods`) via `calamine` exporting Markdown tables per sheet
//! - Plain text / Markdown / CSV / JSON

use crate::vn_text::clean_vietnamese_document_text;
use calamine::{open_workbook_auto, Reader};
use quick_xml::events::Event;
use quick_xml::Reader as XmlReader;
use std::fs;
use std::io::Read;
use std::path::Path;
use thiserror::Error;
use zip::ZipArchive;

#[derive(Debug, Error)]
pub enum ParseError {
    #[error("Không thể đọc tệp '{0}': {1}")]
    Io(String, String),
    #[error("Định dạng tệp chưa hỗ trợ: {0}")]
    UnsupportedFormat(String),
    #[error("Lỗi phân tích tài liệu: {0}")]
    Malformed(String),
}

#[derive(Debug, Clone)]
pub struct ParsedDocument {
    pub file_name: String,
    pub file_type: String,
    pub size_bytes: u64,
    /// `(location_label, markdown_or_text)` e.g. `("Trang 1", "...")` or `("Sheet DoanhThu", "|...|")`
    pub sections: Vec<(String, String)>,
    pub page_or_sheet_count: usize,
    pub needs_ocr: bool,
    pub legacy_font_converted: bool,
}

const MAX_PARSE_FILE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_DOCX_XML_BYTES: u64 = 25 * 1024 * 1024;

pub fn parse_document(path: &Path) -> Result<ParsedDocument, ParseError> {
    let meta = fs::metadata(path)
        .map_err(|e| ParseError::Io(path.display().to_string(), e.to_string()))?;
    if meta.len() > MAX_PARSE_FILE_BYTES {
        return Err(ParseError::Malformed(format!(
            "Tệp quá lớn ({} MB > giới hạn an toàn 50 MB).",
            meta.len() / (1024 * 1024)
        )));
    }
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "document".to_string());
    let ext = path
        .extension()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "txt" | "md" | "markdown" | "json" | "log" | "yaml" | "yml" => {
            parse_plain_text(path, file_name, ext, meta.len())
        }
        "csv" => parse_csv(path, file_name, meta.len()),
        "docx" => parse_docx(path, file_name, meta.len()),
        "xlsx" | "xls" | "ods" | "xlsm" => parse_spreadsheet(path, file_name, ext, meta.len()),
        "pdf" => parse_pdf(path, file_name, meta.len()),
        other => Err(ParseError::UnsupportedFormat(other.to_string())),
    }
}

fn parse_plain_text(
    path: &Path,
    file_name: String,
    ext: String,
    size_bytes: u64,
) -> Result<ParsedDocument, ParseError> {
    let raw = fs::read_to_string(path)
        .map_err(|e| ParseError::Io(path.display().to_string(), e.to_string()))?;
    let trimmed = raw.trim_start_matches('\u{feff}');
    let (clean, legacy) = clean_vietnamese_document_text(trimmed);
    Ok(ParsedDocument {
        file_name,
        file_type: ext,
        size_bytes,
        sections: vec![("Nội dung".to_string(), clean)],
        page_or_sheet_count: 1,
        needs_ocr: false,
        legacy_font_converted: legacy,
    })
}

fn parse_csv(path: &Path, file_name: String, size_bytes: u64) -> Result<ParsedDocument, ParseError> {
    let raw = fs::read_to_string(path)
        .map_err(|e| ParseError::Io(path.display().to_string(), e.to_string()))?;
    let (clean, legacy) = clean_vietnamese_document_text(raw.trim_start_matches('\u{feff}'));
    let rows: Vec<Vec<String>> = clean
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            line.split(',')
                .map(|c| c.trim().trim_matches('"').replace('|', "\\|"))
                .collect()
        })
        .collect();

    let md = rows_to_markdown_table("CSV", &rows);
    Ok(ParsedDocument {
        file_name,
        file_type: "csv".to_string(),
        size_bytes,
        sections: vec![("Bảng CSV".to_string(), md)],
        page_or_sheet_count: 1,
        needs_ocr: false,
        legacy_font_converted: legacy,
    })
}

fn rows_to_markdown_table(title: &str, rows: &[Vec<String>]) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let col_count = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    if col_count == 0 {
        return String::new();
    }
    let mut out = format!("### {} ({} dòng, {} cột)\n\n", title, rows.len(), col_count);
    for (r_idx, row) in rows.iter().enumerate() {
        out.push('|');
        for c in 0..col_count {
            let cell = row.get(c).map(|s| s.as_str()).unwrap_or("");
            out.push(' ');
            out.push_str(&cell.replace('\n', " "));
            out.push_str(" |");
        }
        out.push('\n');
        if r_idx == 0 {
            out.push('|');
            for _ in 0..col_count {
                out.push_str(" --- |");
            }
            out.push('\n');
        }
    }
    out
}

fn parse_spreadsheet(
    path: &Path,
    file_name: String,
    ext: String,
    size_bytes: u64,
) -> Result<ParsedDocument, ParseError> {
    let mut workbook = open_workbook_auto(path)
        .map_err(|e| ParseError::Malformed(format!("Không đọc được Excel: {}", e)))?;
    let sheet_names = workbook.sheet_names().to_vec();
    let mut sections = Vec::new();
    let mut legacy_any = false;

    for sname in &sheet_names {
        if let Ok(range) = workbook.worksheet_range(sname) {
            let mut rows: Vec<Vec<String>> = Vec::new();
            for row in range.rows() {
                let cells: Vec<String> = row
                    .iter()
                    .map(|c| c.to_string().trim().replace('|', "\\|"))
                    .collect();
                if cells.iter().any(|c| !c.is_empty()) {
                    rows.push(cells);
                }
            }
            if !rows.is_empty() {
                let md = rows_to_markdown_table(&format!("Sheet {}", sname), &rows);
                let (clean, leg) = clean_vietnamese_document_text(&md);
                legacy_any |= leg;
                sections.push((format!("Sheet {}", sname), clean));
            }
        }
    }

    Ok(ParsedDocument {
        file_name,
        file_type: ext,
        size_bytes,
        page_or_sheet_count: sheet_names.len().max(1),
        sections,
        needs_ocr: false,
        legacy_font_converted: legacy_any,
    })
}

fn parse_docx(
    path: &Path,
    file_name: String,
    size_bytes: u64,
) -> Result<ParsedDocument, ParseError> {
    let file = fs::File::open(path)
        .map_err(|e| ParseError::Io(path.display().to_string(), e.to_string()))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| ParseError::Malformed(format!("File DOCX không hợp lệ: {}", e)))?;

    let mut xml_bytes = Vec::new();
    {
        let doc_xml = archive
            .by_name("word/document.xml")
            .map_err(|e| ParseError::Malformed(format!("Thiếu word/document.xml: {}", e)))?;
        if doc_xml.size() > MAX_DOCX_XML_BYTES {
            return Err(ParseError::Malformed(
                "word/document.xml vượt quá giới hạn giải nén an toàn (25 MB).".to_string(),
            ));
        }
        doc_xml
            .take(MAX_DOCX_XML_BYTES + 1)
            .read_to_end(&mut xml_bytes)
            .map_err(|e| ParseError::Malformed(e.to_string()))?;
        if (xml_bytes.len() as u64) > MAX_DOCX_XML_BYTES {
            return Err(ParseError::Malformed(
                "word/document.xml vượt quá giới hạn giải nén an toàn (25 MB — chặn zip bomb).".to_string(),
            ));
        }
    }
    let xml_str = String::from_utf8(xml_bytes)
        .map_err(|e| ParseError::Malformed(format!("word/document.xml không phải UTF-8 hợp lệ: {}", e)))?;

    let mut reader = XmlReader::from_str(&xml_str);
    reader.config_mut().trim_text(false);

    let mut blocks: Vec<String> = Vec::new();
    let mut in_table = false;
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_cell = String::new();
    let mut current_para = String::new();
    let mut in_text = false;

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                match name.as_str() {
                    "tbl" => {
                        in_table = true;
                        table_rows.clear();
                    }
                    "tr" if in_table => current_row.clear(),
                    "tc" if in_table => current_cell.clear(),
                    "p" if !in_table => current_para.clear(),
                    "t" => in_text = true,
                    "br" => {
                        if in_table {
                            current_cell.push(' ');
                        } else {
                            current_para.push('\n');
                        }
                    }
                    "tab" => {
                        if in_table {
                            current_cell.push(' ');
                        } else {
                            current_para.push('\t');
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::End(ref e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                match name.as_str() {
                    "t" => in_text = false,
                    "p" => {
                        if in_table {
                            if !current_cell.is_empty() && !current_cell.ends_with(' ') {
                                current_cell.push(' ');
                            }
                        } else {
                            let trimmed = current_para.trim();
                            if !trimmed.is_empty() {
                                blocks.push(trimmed.to_string());
                            }
                            current_para.clear();
                        }
                    }
                    "tc" if in_table => {
                        current_row.push(current_cell.trim().replace('|', "\\|"));
                        current_cell.clear();
                    }
                    "tr" if in_table => {
                        if !current_row.is_empty() {
                            table_rows.push(current_row.clone());
                            current_row.clear();
                        }
                    }
                    "tbl" if in_table => {
                        if !table_rows.is_empty() {
                            blocks.push(rows_to_markdown_table("Bảng Word", &table_rows));
                        }
                        table_rows.clear();
                        in_table = false;
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(e)) if in_text => {
                if let Ok(t) = e.unescape() {
                    if in_table {
                        current_cell.push_str(&t);
                    } else {
                        current_para.push_str(&t);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(ParseError::Malformed(format!("XML DOCX error: {}", e))),
            _ => {}
        }
        buf.clear();
    }

    let joined = blocks.join("\n\n");
    let (clean, legacy) = clean_vietnamese_document_text(&joined);
    Ok(ParsedDocument {
        file_name,
        file_type: "docx".to_string(),
        size_bytes,
        sections: vec![("Tài liệu Word".to_string(), clean)],
        page_or_sheet_count: 1,
        needs_ocr: false,
        legacy_font_converted: legacy,
    })
}

fn parse_pdf(
    path: &Path,
    file_name: String,
    size_bytes: u64,
) -> Result<ParsedDocument, ParseError> {
    let doc = lopdf::Document::load(path)
        .map_err(|e| ParseError::Malformed(format!("Không đọc được PDF: {}", e)))?;
    let pages = doc.get_pages();
    let page_count = pages.len();
    let mut sections = Vec::new();
    let mut total_chars = 0usize;
    let mut legacy_any = false;

    let mut sorted_nums: Vec<u32> = pages.keys().copied().collect();
    sorted_nums.sort_unstable();

    for pnum in sorted_nums {
        if let Ok(raw_text) = doc.extract_text(&[pnum]) {
            let trimmed = raw_text.trim();
            if !trimmed.is_empty() {
                let (clean, leg) = clean_vietnamese_document_text(trimmed);
                legacy_any |= leg;
                total_chars += clean.chars().count();
                sections.push((format!("Trang {}", pnum), clean));
            }
        }
    }

    // Heuristic: PDF scan / image-only if average extracted chars per page < 25
    let needs_ocr = page_count > 0 && (total_chars / page_count.max(1)) < 25;
    if sections.is_empty() {
        sections.push((
            "Cảnh báo PDF Scan".to_string(),
            "[PDF này có thể là tài liệu scan dạng ảnh không có lớp văn bản. Hãy bật mô hình Vision cục bộ hoặc OCR để trích xuất.]".to_string(),
        ));
    }

    Ok(ParsedDocument {
        file_name,
        file_type: "pdf".to_string(),
        size_bytes,
        sections,
        page_or_sheet_count: page_count.max(1),
        needs_ocr,
        legacy_font_converted: legacy_any,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn test_parse_csv_vietnamese_to_markdown() {
        let mut tmp = tempfile::Builder::new().suffix(".csv").tempfile().unwrap();
        writeln!(tmp, "Phòng ban,Ngân sách (VNĐ),Trạng thái").unwrap();
        writeln!(tmp, "Pháp chế,500000000,Đã duyệt").unwrap();
        let parsed = parse_document(tmp.path()).unwrap();
        assert_eq!(parsed.file_type, "csv");
        assert!(parsed.sections[0].1.contains("| Pháp chế | 500000000 | Đã duyệt |"));
    }

    #[test]
    fn test_parse_docx_with_table() {
        let tmp = NamedTempFile::new().unwrap();
        let docx_path = tmp.path().with_extension("docx");
        {
            let file = fs::File::create(&docx_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file("word/document.xml", opts).unwrap();
            zip.write_all(
                r#"<?xml version="1.0" encoding="UTF-8"?>
                <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
                  <w:body>
                    <w:p><w:r><w:t>Hợp đồng dịch vụ AI</w:t></w:r></w:p>
                    <w:tbl>
                      <w:tr><w:tc><w:p><w:r><w:t>Hạng mục</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Giá trị</w:t></w:r></w:p></w:tc></w:tr>
                      <w:tr><w:tc><w:p><w:r><w:t>Bản quyền EvoNet</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>100 triệu</w:t></w:r></w:p></w:tc></w:tr>
                    </w:tbl>
                  </w:body>
                </w:document>"#
                    .as_bytes(),
            )
            .unwrap();
            zip.finish().unwrap();
        }
        let parsed = parse_document(&docx_path).unwrap();
        let _ = fs::remove_file(&docx_path);
        assert!(parsed.sections[0].1.contains("Hợp đồng dịch vụ AI"));
        assert!(parsed.sections[0].1.contains("| Bản quyền EvoNet | 100 triệu |"));
    }
}
