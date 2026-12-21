//! Vietnamese Multi-Engine OCR for Scanned PDFs & Invoice/Contract Images.
//!
//! Tiered privacy-first OCR pipeline:
//! 1. Local Offline Tesseract (`tesseract -l vie+eng --psm 6`) + `pdftoppm` OR pure-Rust `lopdf` JPEG extraction
//! 2. Local Offline Vision LLM via Ollama (`/api/chat` with `gemma3`, `qwen2.5vl`, `llava`, `minicpm-v`)
//! 3. Enterprise Studio OCR (`POST /api/enterprise/solutions/ocr` with Decree 13 DLP masking & audit trail)

use crate::types::{OcrCapabilities, OcrResult};
use crate::vn_text::clean_vietnamese_document_text;
use base64::engine::general_purpose::STANDARD as B64_STD;
use base64::Engine as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use uuid::Uuid;

pub const OCR_IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff"];

pub fn is_ocr_image_extension(ext: &str) -> bool {
    let low = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    OCR_IMAGE_EXTENSIONS.contains(&low.as_str())
}

fn find_in_path_or_dir(bin_name: &str, extra_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(d) = extra_dir {
        let cand = d.join(bin_name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join(bin_name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn detect_tesseract_langs(tesseract_bin: &Path) -> Vec<String> {
    let Ok(out) = Command::new(tesseract_bin).arg("--list-langs").output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .skip(1)
        .map(|l| l.trim().to_ascii_lowercase())
        .filter(|l| !l.is_empty())
        .collect()
}

fn is_vision_model_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low.contains("gemma3")
        || low.contains("vl")
        || low.contains("vision")
        || low.contains("llava")
        || low.contains("minicpm-v")
        || low.contains("moondream")
        || low.contains("bakllava")
        || low.contains("pixtral")
}

/// Probe local offline OCR capabilities (Tesseract `vie+eng`, `pdftoppm`, Ollama Vision LLM, and Enterprise Studio OCR).
pub async fn detect_ocr_capabilities(
    sidecar_bin_dir: &Path,
    ollama_url: &str,
    enterprise_connected: bool,
) -> OcrCapabilities {
    let tess_bin_name = if cfg!(windows) { "tesseract.exe" } else { "tesseract" };
    let pdftoppm_name = if cfg!(windows) { "pdftoppm.exe" } else { "pdftoppm" };

    let tesseract_path = find_in_path_or_dir(tess_bin_name, Some(sidecar_bin_dir));
    let tesseract_installed = tesseract_path.is_some();
    let tesseract_vie_available = tesseract_path
        .as_deref()
        .map(|p| detect_tesseract_langs(p).iter().any(|l| l == "vie"))
        .unwrap_or(false);
    let pdftoppm_available = find_in_path_or_dir(pdftoppm_name, Some(sidecar_bin_dir)).is_some();

    let mut vision_llm_models = Vec::new();
    if let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(900))
        .build()
    {
        let tags_url = format!("{}/api/tags", ollama_url.trim_end_matches('/'));
        if let Ok(resp) = client.get(&tags_url).send().await {
            if resp.status().is_success() {
                if let Ok(body) = resp.json::<serde_json::Value>().await {
                    if let Some(arr) = body.get("models").and_then(|v| v.as_array()) {
                        for m in arr {
                            if let Some(name) = m.get("name").and_then(|v| v.as_str()) {
                                if is_vision_model_name(name) {
                                    vision_llm_models.push(name.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let preferred_engine = if tesseract_installed {
        "tesseract".to_string()
    } else if !vision_llm_models.is_empty() {
        "vision_llm".to_string()
    } else if enterprise_connected {
        "enterprise_studio".to_string()
    } else {
        "none".to_string()
    };

    let install_hint = if cfg!(target_os = "macos") {
        "brew install tesseract tesseract-lang poppler  (hoặc ollama pull gemma3:4b)".to_string()
    } else if cfg!(target_os = "windows") {
        "winget install UB-Mannheim.TesseractOCR  (hoặc ollama pull gemma3:4b)".to_string()
    } else {
        "sudo apt install -y tesseract-ocr tesseract-ocr-vie poppler-utils  (hoặc ollama pull gemma3:4b)".to_string()
    };

    OcrCapabilities {
        tesseract_installed,
        tesseract_path: tesseract_path.map(|p| p.display().to_string()),
        tesseract_vie_available,
        pdftoppm_available,
        vision_llm_models,
        enterprise_studio_ocr_available: enterprise_connected,
        preferred_engine,
        install_hint,
    }
}

/// Render or extract page images from a scanned PDF into `out_dir` (max `max_pages` pages).
/// Strategy 1: `pdftoppm -png -r 220` (full page layout render).
/// Strategy 2: Pure-Rust `lopdf` embedded JPEG (`/DCTDecode`) extractor (works even without Poppler!).
pub fn extract_pdf_page_images(
    pdf_path: &Path,
    out_dir: &Path,
    sidecar_bin_dir: &Path,
    max_pages: usize,
) -> Result<Vec<PathBuf>, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("Không tạo được thư mục tạm OCR: {}", e))?;
    let cap = max_pages.clamp(1, 20);
    let pdftoppm_name = if cfg!(windows) { "pdftoppm.exe" } else { "pdftoppm" };

    // Strategy 1: pdftoppm (best quality for vector+image scanned PDFs)
    if let Some(bin) = find_in_path_or_dir(pdftoppm_name, Some(sidecar_bin_dir)) {
        let prefix = out_dir.join("page");
        let status = Command::new(bin)
            .args(["-png", "-r", "220", "-f", "1", "-l", &cap.to_string()])
            .arg(pdf_path)
            .arg(&prefix)
            .status();
        if let Ok(st) = status {
            if st.success() {
                let mut imgs: Vec<PathBuf> = fs::read_dir(out_dir)
                    .ok()
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.eq_ignore_ascii_case("png"))
                            .unwrap_or(false)
                    })
                    .collect();
                imgs.sort();
                if !imgs.is_empty() {
                    return Ok(imgs);
                }
            }
        }
    }

    // Strategy 2: Pure-Rust `lopdf` extraction of embedded JPEG (/DCTDecode) scan images
    let doc = lopdf::Document::load(pdf_path)
        .map_err(|e| format!("Không mở được PDF scan để trích xuất ảnh: {}", e))?;
    let mut extracted = Vec::new();
    let mut idx = 0usize;
    for (_obj_id, obj) in doc.objects.iter() {
        if extracted.len() >= cap {
            break;
        }
        if let Ok(stream) = obj.as_stream() {
            let is_image = stream
                .dict
                .get(b"Subtype")
                .ok()
                .and_then(|o| o.as_name().ok())
                .map(|n| n == b"Image")
                .unwrap_or(false);
            if !is_image {
                continue;
            }
            let is_jpeg = match stream.dict.get(b"Filter") {
                Ok(lopdf::Object::Name(n)) => n == b"DCTDecode",
                Ok(lopdf::Object::Array(arr)) => arr.iter().any(|item| {
                    item.as_name().map(|n| n == b"DCTDecode").unwrap_or(false)
                }),
                _ => false,
            };
            if is_jpeg && !stream.content.is_empty() {
                idx += 1;
                let img_path = out_dir.join(format!("scan_page_{:03}.jpg", idx));
                if fs::write(&img_path, &stream.content).is_ok() {
                    extracted.push(img_path);
                }
            }
        }
    }

    if extracted.is_empty() {
        return Err("Không trích xuất được trang ảnh từ PDF scan (hãy cài poppler-utils / pdftoppm hoặc dùng Studio Enterprise OCR).".to_string());
    }
    Ok(extracted)
}

fn run_tesseract_on_image(tesseract_bin: &Path, img_path: &Path, has_vie: bool) -> Result<String, String> {
    let lang = if has_vie { "vie+eng" } else { "eng" };
    let out = Command::new(tesseract_bin)
        .arg(img_path)
        .arg("stdout")
        .args(["-l", lang, "--psm", "6"])
        .output()
        .map_err(|e| format!("Không chạy được tesseract OCR: {}", e))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Tesseract OCR lỗi: {}", stderr.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

async fn run_ollama_vision_ocr(
    ollama_url: &str,
    model_name: &str,
    img_path: &Path,
) -> Result<String, String> {
    let raw = fs::read(img_path).map_err(|e| format!("Không đọc được ảnh OCR: {}", e))?;
    let b64 = B64_STD.encode(&raw);
    let url = format!("{}/api/chat", ollama_url.trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(&url)
        .json(&serde_json::json!({
            "model": model_name,
            "stream": false,
            "options": { "temperature": 0.1 },
            "messages": [{
                "role": "user",
                "content": "Hãy trích xuất (OCR) chính xác toàn bộ văn bản tiếng Việt có dấu, con số, mã số thuế, ngày tháng và bảng biểu có trong hình ảnh này. Chỉ xuất ra văn bản gốc đã đọc được, không thêm lời bình luận.",
                "images": [b64]
            }]
        }))
        .send()
        .await
        .map_err(|e| format!("Lỗi gọi Vision LLM cục bộ ({}): {}", model_name, e))?;

    if !resp.status().is_success() {
        return Err(format!("Vision LLM trả về HTTP {}", resp.status().as_u16()));
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let content = body
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    Ok(content)
}

/// Run offline OCR (Tesseract `vie+eng` or local Ollama Vision LLM) on an image or scanned PDF.
pub async fn ocr_file_offline(
    path: &Path,
    sidecar_bin_dir: &Path,
    ollama_url: &str,
    preferred_engine: Option<&str>,
    max_pages: usize,
) -> Result<OcrResult, String> {
    if !path.is_file() {
        return Err(format!("Không tìm thấy tệp để OCR: {}", path.display()));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let source_name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "scan".to_string());

    let caps = detect_ocr_capabilities(sidecar_bin_dir, ollama_url, false).await;
    let engine = match preferred_engine.unwrap_or("auto") {
        "tesseract" => {
            if !caps.tesseract_installed {
                return Err(format!(
                    "Chưa cài đặt Tesseract OCR cục bộ. Gợi ý cài đặt: {}",
                    caps.install_hint
                ));
            }
            "tesseract"
        }
        "vision_llm" => {
            if caps.vision_llm_models.is_empty() {
                return Err("Chưa có mô hình Vision LLM (gemma3:4b / qwen2.5vl) chạy trên Ollama cục bộ.".to_string());
            }
            "vision_llm"
        }
        _ => {
            if caps.tesseract_installed {
                "tesseract"
            } else if !caps.vision_llm_models.is_empty() {
                "vision_llm"
            } else {
                return Err(format!(
                    "Chưa có công cụ OCR offline (Tesseract hoặc Ollama Vision LLM). Cài nhanh: {}",
                    caps.install_hint
                ));
            }
        }
    };

    struct TempDirGuard(Option<PathBuf>);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            if let Some(ref td) = self.0 {
                let _ = fs::remove_dir_all(td);
            }
        }
    }

    let mut temp_guard = TempDirGuard(None);
    let image_paths: Vec<PathBuf> = if ext == "pdf" {
        let dir = std::env::temp_dir().join(format!("evonet_ocr_{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).map_err(|e| format!("Không tạo được thư mục tạm OCR: {}", e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        }
        temp_guard.0 = Some(dir.clone());
        extract_pdf_page_images(path, &dir, sidecar_bin_dir, max_pages)?
    } else if is_ocr_image_extension(&ext) {
        vec![path.to_path_buf()]
    } else {
        return Err(format!("Định dạng '.{}' không hỗ trợ OCR.", ext));
    };

    let mut page_texts = Vec::new();
    let engine_label = if engine == "tesseract" {
        let bin = PathBuf::from(caps.tesseract_path.as_deref().unwrap_or("tesseract"));
        for (idx, img) in image_paths.iter().enumerate() {
            let raw = run_tesseract_on_image(&bin, img, caps.tesseract_vie_available)?;
            let (clean, _) = clean_vietnamese_document_text(&raw);
            if !clean.trim().is_empty() {
                if image_paths.len() > 1 {
                    page_texts.push(format!("--- Trang {} ---\n{}", idx + 1, clean.trim()));
                } else {
                    page_texts.push(clean.trim().to_string());
                }
            }
        }
        if caps.tesseract_vie_available {
            "tesseract_offline (vie+eng)".to_string()
        } else {
            "tesseract_offline (eng)".to_string()
        }
    } else {
        let model = caps.vision_llm_models[0].clone();
        for (idx, img) in image_paths.iter().enumerate() {
            let raw = run_ollama_vision_ocr(ollama_url, &model, img).await?;
            let (clean, _) = clean_vietnamese_document_text(&raw);
            if !clean.trim().is_empty() {
                if image_paths.len() > 1 {
                    page_texts.push(format!("--- Trang {} ---\n{}", idx + 1, clean.trim()));
                } else {
                    page_texts.push(clean.trim().to_string());
                }
            }
        }
        format!("vision_llm_offline ({})", model)
    };

    drop(temp_guard);

    let joined = page_texts.join("\n\n");
    let char_count = joined.chars().count();
    Ok(OcrResult {
        source_name,
        engine: engine_label,
        pages_processed: image_paths.len(),
        text: joined,
        char_count,
        dlp_masked: false,
        dlp_matches: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{dictionary, Document, Object, Stream};
    use tempfile::TempDir;

    #[test]
    fn test_ocr_image_extension_check_and_pure_rust_pdf_jpeg_extraction() {
        assert!(is_ocr_image_extension("PNG"));
        assert!(is_ocr_image_extension(".jpg"));
        assert!(is_ocr_image_extension("webp"));
        assert!(!is_ocr_image_extension("exe"));

        // Build a synthetic scanned PDF with an embedded /DCTDecode JPEG image stream
        let tmp = TempDir::new().unwrap();
        let pdf_path = tmp.path().join("scanned_invoice.pdf");
        let mut doc = Document::with_version("1.5");
        let fake_jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0xFF, 0xD9];
        let img_stream = Stream::new(
            dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => 100,
                "Height" => 100,
                "ColorSpace" => "DeviceRGB",
                "BitsPerComponent" => 8,
                "Filter" => "DCTDecode",
            },
            fake_jpeg.clone(),
        );
        let img_id = doc.add_object(img_stream);
        let pages_id = doc.new_object_id();
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => img_id } },
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page_id.into()],
                "Count" => 1,
            }),
        );
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);
        doc.save(&pdf_path).unwrap();

        let out_dir = tmp.path().join("extracted");
        // Pass an empty non-existent dir for pdftoppm fallback check (works whether or not system has pdftoppm)
        let imgs = extract_pdf_page_images(&pdf_path, &out_dir, tmp.path(), 5).unwrap();
        assert!(!imgs.is_empty());
        assert!(imgs[0].is_file());
    }

    #[tokio::test]
    async fn test_detect_ocr_capabilities_returns_valid_struct() {
        let tmp = TempDir::new().unwrap();
        let caps = detect_ocr_capabilities(tmp.path(), "http://127.0.0.1:19999", true).await;
        assert!(caps.enterprise_studio_ocr_available);
        assert!(!caps.install_hint.is_empty());
        assert!(matches!(
            caps.preferred_engine.as_str(),
            "tesseract" | "vision_llm" | "enterprise_studio" | "none"
        ));
    }
}
