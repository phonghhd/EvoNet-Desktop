//! Vietnamese NLP utilities: Unicode NFC normalization, accent folding for FTS5,
//! legacy TCVN3 (ABC) / VNI-Windows to Unicode conversion, and Vietnamese structural chunking.

use regex::Regex;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

/// Normalize any text into Unicode NFC (dựng sẵn) — prevents Unikey/macOS NFD glitches.
pub fn normalize_nfc(input: &str) -> String {
    input.nfc().collect::<String>()
}

/// Remove Vietnamese diacritics for accent-insensitive search (e.g. "Nghị định 13" -> "nghi dinh 13").
pub fn fold_vietnamese_accents(input: &str) -> String {
    let nfc = normalize_nfc(input);
    let mut out = String::with_capacity(nfc.len());
    for ch in nfc.chars() {
        let mapped = match ch {
            'à' | 'á' | 'ạ' | 'ả' | 'ã' | 'â' | 'ầ' | 'ấ' | 'ậ' | 'ẩ' | 'ẫ' | 'ă' | 'ằ' | 'ắ'
            | 'ặ' | 'ẳ' | 'ẵ' => 'a',
            'À' | 'Á' | 'Ạ' | 'Ả' | 'Ã' | 'Â' | 'Ầ' | 'Ấ' | 'Ậ' | 'Ẩ' | 'Ẫ' | 'Ă' | 'Ằ' | 'Ắ'
            | 'Ặ' | 'Ẳ' | 'Ẵ' => 'a',
            'è' | 'é' | 'ẹ' | 'ẻ' | 'ẽ' | 'ê' | 'ề' | 'ế' | 'ệ' | 'ể' | 'ễ' => 'e',
            'È' | 'É' | 'Ẹ' | 'Ẻ' | 'Ẽ' | 'Ê' | 'Ề' | 'Ế' | 'Ệ' | 'Ể' | 'Ễ' => 'e',
            'ì' | 'í' | 'ị' | 'ỉ' | 'ĩ' | 'Ì' | 'Í' | 'Ị' | 'Ỉ' | 'Ĩ' => 'i',
            'ò' | 'ó' | 'ọ' | 'ỏ' | 'õ' | 'ô' | 'ồ' | 'ố' | 'ộ' | 'ổ' | 'ỗ' | 'ơ' | 'ờ' | 'ớ'
            | 'ợ' | 'ở' | 'ỡ' => 'o',
            'Ò' | 'Ó' | 'Ọ' | 'Ỏ' | 'Õ' | 'Ô' | 'Ồ' | 'Ố' | 'Ộ' | 'Ổ' | 'Ỗ' | 'Ơ' | 'Ờ' | 'Ớ'
            | 'Ợ' | 'Ở' | 'Ỡ' => 'o',
            'ù' | 'ú' | 'ụ' | 'ủ' | 'ũ' | 'ư' | 'ừ' | 'ứ' | 'ự' | 'ử' | 'ữ' => 'u',
            'Ù' | 'Ú' | 'Ụ' | 'Ủ' | 'Ũ' | 'Ư' | 'Ừ' | 'Ứ' | 'Ự' | 'Ử' | 'Ữ' => 'u',
            'ỳ' | 'ý' | 'ỵ' | 'ỷ' | 'ỹ' | 'Ỳ' | 'Ý' | 'Ỵ' | 'Ỷ' | 'Ỹ' => 'y',
            'đ' | 'Đ' => 'd',
            other => other.to_ascii_lowercase(),
        };
        out.push(mapped);
    }
    out
}

/// Heuristic detector for legacy TCVN3 (ABC) encoded Vietnamese documents (common in older PDFs/Word).
pub fn looks_like_tcvn3(text: &str) -> bool {
    // If modern Vietnamese Unicode chars already dominate, it's already Unicode.
    let unicode_vn = text
        .chars()
        .filter(|&c| {
            matches!(
                c,
                'ă' | 'đ' | 'ư' | 'ơ' | 'ả' | 'ạ' | 'ấ' | 'ầ' | 'ẩ' | 'ẫ' | 'ậ' | 'ắ' | 'ằ'
                    | 'ẳ' | 'ẵ' | 'ặ' | 'ế' | 'ề' | 'ể' | 'ễ' | 'ệ' | 'ố' | 'ồ' | 'ổ' | 'ỗ'
                    | 'ộ' | 'ớ' | 'ờ' | 'ở' | 'ỡ' | 'ợ' | 'ứ' | 'ừ' | 'ử' | 'ữ' | 'ự'
                    | 'Ă' | 'Đ' | 'Ư' | 'Ơ'
            )
        })
        .count();
    if unicode_vn >= 3 {
        return false;
    }

    // TCVN3 characteristic codepoints (e.g., ®=đ, µ=à, ¸=á, ¶=ả, ·=ã, ¹=ạ, ¨=ă, ©=â, ª=ê, «=ô, ¬=ơ, ­=ư)
    let tcvn3_markers = text
        .chars()
        .filter(|&c| {
            matches!(
                c,
                '®' | 'µ' | '¸' | '¶' | '·' | '¹' | '¨' | '©' | 'ª' | '«' | '¬' | '»' | '¼'
                    | '½' | '¾' | 'Æ' | 'Ç' | 'È' | 'É' | 'Ê' | 'Ë' | 'Ì' | 'Í' | 'Î' | 'Ï'
                    | 'Ñ' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | '×' | 'Ø' | 'Ü' | 'Þ' | 'ß' | 'á'
                    | 'â' | 'ã' | 'ä' | 'å' | 'æ' | 'ç' | 'è' | 'é' | 'ê' | 'ë' | 'ì' | 'í'
                    | 'î' | 'ï' | 'ó' | 'ô' | 'õ' | 'ö' | '÷' | 'ø' | 'ù' | 'ú' | 'û' | 'ü'
                    | 'ý' | 'þ'
            )
        })
        .count();
    // Require strong TCVN3 non-Latin/rare-symbol signatures to avoid false positives on Western European text.
    let strong_tcvn3 = text
        .chars()
        .filter(|&c| {
            matches!(
                c,
                '®' | '§' | '©' | 'ª' | '«' | '¬' | 'µ' | '¸' | '¹' | '¶' | '·' | '¨' | '»'
                    | '¼' | '½' | '¾' | 'Æ' | 'Ë' | 'Ö' | 'Ü' | 'Þ' | 'ß'
            )
        })
        .count();
    tcvn3_markers >= 4 && strong_tcvn3 >= 2
}

/// Convert legacy TCVN3 (ABC) string to Unicode NFC.
pub fn convert_tcvn3_to_unicode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for ch in text.chars() {
        let mapped = match ch {
            '¸' => 'á',
            'µ' => 'à',
            '¶' => 'ả',
            '·' => 'ã',
            '¹' => 'ạ',
            '¨' => 'ă',
            '¾' => 'ắ',
            '»' => 'ằ',
            '¼' => 'ẳ',
            '½' => 'ẵ',
            'Æ' => 'ặ',
            '©' => 'â',
            'Ê' => 'ấ',
            'Ç' => 'ầ',
            'È' => 'ẩ',
            'É' => 'ẫ',
            'Ë' => 'ậ',
            '®' => 'đ',
            '§' => 'Đ',
            'Ð' => 'é',
            'Ì' => 'è',
            'Î' => 'ẻ',
            'Ï' => 'ẽ',
            'Ñ' => 'ẹ',
            'ª' => 'ê',
            'Õ' => 'ế',
            'Ò' => 'ề',
            'Ó' => 'ể',
            'Ô' => 'ễ',
            'Ö' => 'ệ',
            'Ý' => 'í',
            '×' => 'ì',
            'Ø' => 'ỉ',
            'Ü' => 'ĩ',
            'Þ' => 'ị',
            'ã' => 'ó',
            'ß' => 'ò',
            'á' => 'ỏ',
            'â' => 'õ',
            'ä' => 'ọ',
            '«' => 'ô',
            'è' => 'ố',
            'å' => 'ồ',
            'æ' => 'ổ',
            'ç' => 'ỗ',
            'é' => 'ộ',
            '¬' => 'ơ',
            'í' => 'ớ',
            'ê' => 'ờ',
            'ë' => 'ở',
            'ì' => 'ỡ',
            'î' => 'ợ',
            'ó' => 'ú',
            'ï' => 'ù',
            'ñ' => 'ủ',
            'ò' => 'ũ',
            'ô' => 'ụ',
            '­' => 'ư',
            'ø' => 'ứ',
            'õ' => 'ừ',
            'ö' => 'ử',
            '÷' => 'ữ',
            'ù' => 'ự',
            'ý' => 'ý',
            'ú' => 'ỳ',
            'û' => 'ỷ',
            'ü' => 'ỹ',
            'þ' => 'ỵ',
            '¡' => 'Ă',
            '¢' => 'Â',
            '£' => 'Ê',
            '¤' => 'Ô',
            '¥' => 'Ơ',
            '¦' => 'Ư',
            other => other,
        };
        out.push(mapped);
    }
    normalize_nfc(&out)
}

/// Auto-normalize extracted document text (converts TCVN3 if detected, then NFC).
pub fn clean_vietnamese_document_text(raw: &str) -> (String, bool) {
    if looks_like_tcvn3(raw) {
        (convert_tcvn3_to_unicode(raw), true)
    } else {
        (normalize_nfc(raw), false)
    }
}

#[derive(Debug, Clone)]
pub struct TextChunk {
    pub index: usize,
    pub location: String,
    pub text: String,
}

fn vn_heading_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(#{1,4}\s+|chương\s+[ivxlcdm0-9]+|mục\s+[0-9]+|điều\s+[0-9]+[a-z]?\.?)")
            .expect("valid heading regex")
    })
}

/// Structure-aware Vietnamese chunker mirroring EvoNet-Studio's `rag_chunking.py`.
/// Respects legal headings (`Chương`, `Mục`, `Điều`), Markdown tables, and paragraph boundaries.
pub fn chunk_vietnamese_sections(
    sections: &[(String, String)],
    max_chars: usize,
    overlap_chars: usize,
) -> Vec<TextChunk> {
    let max_c = max_chars.max(200);
    let overlap_c = overlap_chars.min(max_c / 3);
    let heading_re = vn_heading_regex();
    let mut chunks = Vec::new();
    let mut global_idx = 0usize;

    for (location, raw_text) in sections {
        let text = normalize_nfc(raw_text);
        let paragraphs: Vec<&str> = text
            .split("\n\n")
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .collect();

        let mut current = String::new();
        for para in paragraphs {
            let is_heading = heading_re.is_match(para);
            let is_table = para.starts_with('|') && para.contains("|---");

            // Flush before major Vietnamese legal heading if current chunk is already substantial
            if is_heading && current.chars().count() >= max_c / 2 {
                chunks.push(TextChunk {
                    index: global_idx,
                    location: location.clone(),
                    text: current.trim().to_string(),
                });
                global_idx += 1;
                current.clear();
            }

            let cur_len = current.chars().count();
            let para_len = para.chars().count();

            if cur_len + para_len + 2 <= max_c {
                if !current.is_empty() {
                    current.push_str("\n\n");
                }
                current.push_str(para);
                continue;
            }

            if !current.is_empty() {
                chunks.push(TextChunk {
                    index: global_idx,
                    location: location.clone(),
                    text: current.trim().to_string(),
                });
                global_idx += 1;

                // Keep tail overlap unless next block is a Markdown table header
                if !is_table && overlap_c > 0 {
                    let tail: String = current
                        .chars()
                        .rev()
                        .take(overlap_c)
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect();
                    current = tail.trim().to_string();
                } else {
                    current.clear();
                }
            }

            // If a single paragraph or large table exceeds max_c, split by lines / sentences
            if para_len > max_c {
                let mut sub = String::new();
                let split_unit = if is_table { '\n' } else { ' ' };
                let table_header: Option<String> = if is_table {
                    let lines: Vec<&str> = para.lines().collect();
                    if lines.len() >= 2 {
                        Some(format!("{}\n{}", lines[0], lines[1]))
                    } else {
                        None
                    }
                } else {
                    None
                };

                for piece in para.split(split_unit) {
                    if sub.chars().count() + piece.chars().count() + 1 > max_c && !sub.is_empty() {
                        chunks.push(TextChunk {
                            index: global_idx,
                            location: location.clone(),
                            text: sub.trim().to_string(),
                        });
                        global_idx += 1;
                        sub.clear();
                        if let Some(ref hdr) = table_header {
                            sub.push_str(hdr);
                            sub.push('\n');
                        }
                    }
                    if !sub.is_empty() {
                        sub.push(split_unit);
                    }
                    sub.push_str(piece);
                }
                if !sub.trim().is_empty() {
                    current = sub;
                }
            } else {
                if !current.is_empty() {
                    current.push_str("\n\n");
                }
                current.push_str(para);
            }
        }

        if !current.trim().is_empty() {
            chunks.push(TextChunk {
                index: global_idx,
                location: location.clone(),
                text: current.trim().to_string(),
            });
            global_idx += 1;
        }
    }

    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_accent_folding_vietnamese() {
        assert_eq!(
            fold_vietnamese_accents("Nghị định 13/2023/NĐ-CP về Bảo vệ Dữ liệu Cá nhân"),
            "nghi dinh 13/2023/nd-cp ve bao ve du lieu ca nhan"
        );
    }

    #[test]
    fn test_tcvn3_detection_and_conversion() {
        let tcvn3 = "Céng hßa x· héi chñ nghÜa ViÖt Nam - ®éc lËp";
        assert!(looks_like_tcvn3(tcvn3));
        let converted = convert_tcvn3_to_unicode(tcvn3);
        assert!(converted.contains("đ"));
        assert!(converted.contains("ệ"));
        assert!(!looks_like_tcvn3("Cộng hòa xã hội chủ nghĩa Việt Nam"));
    }

    #[test]
    fn test_vietnamese_legal_chunking() {
        let doc = "Điều 1. Phạm vi điều chỉnh\nNghị định này quy định về bảo vệ dữ liệu cá nhân.\n\nĐiều 2. Đối tượng áp dụng\nCơ quan, tổ chức, cá nhân Việt Nam và nước ngoài tại Việt Nam.";
        let chunks = chunk_vietnamese_sections(&[("Trang 1".to_string(), doc.to_string())], 250, 40);
        assert!(!chunks.is_empty());
        assert_eq!(chunks[0].location, "Trang 1");
    }
}
