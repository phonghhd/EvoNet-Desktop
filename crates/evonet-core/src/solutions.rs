//! Vietnamese Specialized Business Solutions (Works BOTH 100% Offline in Pure Rust AND via EvoNet-Studio Enterprise):
//! 1. Vietnamese Legal Contract Risk Auditor (Luật Thương mại 2005, BLDS 2015, Nghị định 13/2023/NĐ-CP)
//! 2. Vietnamese Smart Structured Extractor (Hóa đơn GTGT/VAT, Hợp đồng -> Table + UTF-8 BOM CSV for Excel)

use crate::types::{ExtractedRecord, LegalRiskAlert, LegalReviewResult};
use crate::vn_text::normalize_nfc;
use regex::Regex;
use std::collections::BTreeMap;
use std::sync::OnceLock;

struct LegalPatterns {
    penalty_pct: Regex,
    unilateral_term: Regex,
    unlimited_liability: Regex,
    auto_renew: Regex,
    foreign_law: Regex,
    data_privacy_nd13: Regex,
    dispute_clause: Regex,
    force_majeure: Regex,
}

fn legal_patterns() -> &'static LegalPatterns {
    static PATS: OnceLock<LegalPatterns> = OnceLock::new();
    PATS.get_or_init(|| LegalPatterns {
        penalty_pct: Regex::new(r"(?i)(?:phạt vi phạm|mức phạt|tiền phạt)[^.\n]{0,80}?(\d+(?:[.,]\d+)?)\s*%").unwrap(),
        unilateral_term: Regex::new(r"(?i)đơn phương chấm dứt[^.\n]{0,100}(?:bất kỳ lúc nào|không cần báo trước|ngay lập tức|không cần lý do)").unwrap(),
        unlimited_liability: Regex::new(r"(?i)(?:miễn trừ toàn bộ trách nhiệm|không chịu bất kỳ trách nhiệm nào|bồi thường không giới hạn)").unwrap(),
        auto_renew: Regex::new(r"(?i)tự động gia hạn").unwrap(),
        foreign_law: Regex::new(r"(?i)(?:trọng tài quốc tế|luật singapore|luật anh|luật hoa kỳ|tòa án nước ngoài|SIAC|ICC)").unwrap(),
        data_privacy_nd13: Regex::new(r"(?i)(?:nghị định 13|dữ liệu cá nhân|bảo mật thông tin|bảo vệ dữ liệu)").unwrap(),
        dispute_clause: Regex::new(r"(?i)(?:giải quyết tranh chấp|tòa án nhân dân|trọng tài thương mại|VIAC)").unwrap(),
        force_majeure: Regex::new(r"(?i)(?:bất khả kháng|force majeure)").unwrap(),
    })
}

pub fn infer_vn_contract_type(text: &str) -> String {
    let low = text.to_ascii_lowercase();
    if low.contains("lao động") || low.contains("người lao động") || low.contains("thử việc") {
        "Hợp đồng Lao động".to_string()
    } else if low.contains("thuê nhà") || low.contains("thuê văn phòng") || low.contains("mặt bằng") {
        "Hợp đồng Thuê mặt bằng / Tài sản".to_string()
    } else if low.contains("mua bán") || low.contains("cung cấp hàng hóa") {
        "Hợp đồng Mua bán hàng hóa".to_string()
    } else if low.contains("phần mềm") || low.contains("dịch vụ") || low.contains("sla") {
        "Hợp đồng Cung cấp Dịch vụ / CNTT".to_string()
    } else {
        "Hợp đồng Thương mại / Dân sự".to_string()
    }
}

/// Offline pure-Rust Vietnamese Legal Contract Auditor (used in Personal mode or when Studio is offline).
pub fn review_contract_offline(partner_text: &str, contract_type: &str) -> LegalReviewResult {
    let clean = normalize_nfc(partner_text);
    let pats = legal_patterns();
    let detected_type = if contract_type.trim().is_empty() || contract_type == "tu_dong" {
        infer_vn_contract_type(&clean)
    } else {
        contract_type.to_string()
    };

    let mut alerts: Vec<LegalRiskAlert> = Vec::new();
    let mut risk_points: u32 = 0;

    // 1. Check penalty rate > 8% (Luật Thương mại 2005 Điều 301)
    for caps in pats.penalty_pct.captures_iter(&clean) {
        let excerpt = caps.get(0).map(|m| m.as_str()).unwrap_or("").trim().to_string();
        let pct_str = caps
            .get(1)
            .map(|m| m.as_str())
            .unwrap_or("0")
            .replace(',', ".");
        if let Ok(pct) = pct_str.parse::<f64>() {
            if pct > 8.0 {
                risk_points += 30;
                alerts.push(LegalRiskAlert {
                    severity: "high".to_string(),
                    title: format!("Mức phạt vi phạm {}% vượt trần 8% (Luật Thương mại 2005)", pct),
                    clause_excerpt: excerpt,
                    recommendation: "Điều 301 Luật Thương mại 2005 quy định mức phạt vi phạm không quá 8% giá trị phần nghĩa vụ bị vi phạm. Đề xuất điều chỉnh về tối đa 8%.".to_string(),
                });
            }
        }
    }

    // 2. Unilateral termination without notice
    if let Some(m) = pats.unilateral_term.find(&clean) {
        risk_points += 25;
        alerts.push(LegalRiskAlert {
            severity: "high".to_string(),
            title: "Điều khoản đơn phương chấm dứt không cần báo trước".to_string(),
            clause_excerpt: m.as_str().trim().to_string(),
            recommendation: "Yêu cầu bổ sung thời hạn báo trước bằng văn bản tối thiểu 15–30 ngày và quy định thanh toán cho phần khối lượng đã hoàn thành.".to_string(),
        });
    }

    // 3. Asymmetric liability waiver / unlimited indemnity
    if let Some(m) = pats.unlimited_liability.find(&clean) {
        risk_points += 25;
        alerts.push(LegalRiskAlert {
            severity: "high".to_string(),
            title: "Trách nhiệm bồi thường bất cân xứng / Miễn trừ toàn bộ trách nhiệm".to_string(),
            clause_excerpt: m.as_str().trim().to_string(),
            recommendation: "Đề xuất đặt trần trách nhiệm bồi thường (Liability Cap) bằng 100% giá trị hợp đồng và loại trừ thiệt hại gián tiếp.".to_string(),
        });
    }

    // 4. Automatic renewal
    if let Some(m) = pats.auto_renew.find(&clean) {
        risk_points += 10;
        alerts.push(LegalRiskAlert {
            severity: "medium".to_string(),
            title: "Hợp đồng có điều khoản tự động gia hạn".to_string(),
            clause_excerpt: m.as_str().trim().to_string(),
            recommendation: "Yêu cầu cơ chế xác nhận gia hạn bằng phụ lục văn bản hoặc thông báo nhắc trước tối thiểu 30 ngày.".to_string(),
        });
    }

    // 5. Foreign governing law / arbitration
    if let Some(m) = pats.foreign_law.find(&clean) {
        risk_points += 15;
        alerts.push(LegalRiskAlert {
            severity: "medium".to_string(),
            title: "Áp dụng luật / trọng tài nước ngoài (chi phí tranh chấp cao)".to_string(),
            clause_excerpt: m.as_str().trim().to_string(),
            recommendation: "Cân nhắc đề xuất luật Việt Nam và Trung tâm Trọng tài Quốc tế Việt Nam (VIAC) hoặc Tòa án nhân dân có thẩm quyền tại Việt Nam.".to_string(),
        });
    }

    // 6. Missing Decree 13/2023/NĐ-CP Data Privacy clause
    if clean.chars().count() >= 120 && !pats.data_privacy_nd13.is_match(&clean) {
        risk_points += 15;
        alerts.push(LegalRiskAlert {
            severity: "medium".to_string(),
            title: "Thiếu điều khoản Bảo vệ Dữ liệu Cá nhân (Nghị định 13/2023/NĐ-CP)".to_string(),
            clause_excerpt: "(Không tìm thấy trong văn bản hợp đồng)".to_string(),
            recommendation: "Bổ sung điều khoản cam kết bảo mật thông tin và xử lý dữ liệu cá nhân tuân thủ Nghị định 13/2023/NĐ-CP.".to_string(),
        });
    }

    // 7. Missing dispute resolution or force majeure
    if clean.chars().count() >= 120 && !pats.dispute_clause.is_match(&clean) {
        risk_points += 10;
        alerts.push(LegalRiskAlert {
            severity: "low".to_string(),
            title: "Chưa nêu rõ cơ quan giải quyết tranh chấp".to_string(),
            clause_excerpt: "(Không tìm thấy điều khoản giải quyết tranh chấp)".to_string(),
            recommendation: "Bổ sung điều khoản thương lượng trong 30 ngày và chỉ định Tòa án nhân dân hoặc VIAC giải quyết nếu thương lượng không thành.".to_string(),
        });
    }
    if clean.chars().count() >= 120 && !pats.force_majeure.is_match(&clean) {
        risk_points += 5;
        alerts.push(LegalRiskAlert {
            severity: "low".to_string(),
            title: "Thiếu điều khoản Sự kiện Bất khả kháng (BLDS 2015 Điều 156)".to_string(),
            clause_excerpt: "(Không tìm thấy điều khoản bất khả kháng)".to_string(),
            recommendation: "Bổ sung định nghĩa sự kiện bất khả kháng và nghĩa vụ thông báo trong vòng 05–07 ngày làm việc.".to_string(),
        });
    }

    let summary = if alerts.is_empty() {
        "Không phát hiện cảnh báo rủi ro pháp lý phổ biến nào bằng bộ kiểm tra cục bộ.".to_string()
    } else {
        let high = alerts.iter().filter(|a| a.severity == "high").count();
        format!(
            "Phát hiện {} điểm cần lưu ý ({} mức cao) trong {}.",
            alerts.len(),
            high,
            detected_type
        )
    };

    LegalReviewResult {
        contract_type: detected_type,
        alerts_count: alerts.len(),
        risk_score: risk_points.min(100),
        summary,
        alerts,
        source: "offline_rust".to_string(),
        ocr_used: false,
        ocr_engine: None,
    }
}

struct ExtractPatterns {
    invoice_no: Regex,
    invoice_series: Regex,
    date_vn: Regex,
    mst: Regex,
    vat_rate: Regex,
    vat_amount: Regex,
    subtotal: Regex,
    total_amount: Regex,
    contract_no: Regex,
    seller_name: Regex,
    buyer_name: Regex,
}

fn extract_patterns() -> &'static ExtractPatterns {
    static PATS: OnceLock<ExtractPatterns> = OnceLock::new();
    PATS.get_or_init(|| ExtractPatterns {
        invoice_no: Regex::new(r"(?i)(?:số hóa đơn|số hđ|số)[:\s#-]*([0-9]{4,10})\b").unwrap(),
        invoice_series: Regex::new(r"(?i)(?:ký hiệu|serial)[:\s#-]*([A-Z0-9/-]{4,14})\b").unwrap(),
        date_vn: Regex::new(r"(?i)(?:ngày\s*(\d{1,2})\s*tháng\s*(\d{1,2})\s*năm\s*(\d{4})|(\d{1,2}[/-]\d{1,2}[/-]\d{4}))").unwrap(),
        mst: Regex::new(r"(?i)(?:mst|mã số thuế)[:\s#-]*(\d{10}(?:-\d{3})?)\b").unwrap(),
        vat_rate: Regex::new(r"(?i)(?:thuế suất(?:\s*gtgt)?|vat)[:\s]*(\d{1,2}\s*%)").unwrap(),
        vat_amount: Regex::new(r"(?i)(?:tiền thuế(?:\s*gtgt)?|thuế gtgt)[:\s]*([0-9.,]+(?:\s*(?:đ|vnđ|vnd))?)").unwrap(),
        subtotal: Regex::new(r"(?i)(?:cộng tiền hàng|thành tiền chưa thuế|trước thuế)[:\s]*([0-9.,]+(?:\s*(?:đ|vnđ|vnd))?)").unwrap(),
        total_amount: Regex::new(r"(?i)(?:tổng cộng tiền thanh toán|tổng tiền thanh toán|tổng thanh toán|tổng giá trị)[:\s]*([0-9.,]+(?:\s*(?:đ|vnđ|vnd|triệu|tỷ))?)").unwrap(),
        contract_no: Regex::new(r"(?i)(?:hợp đồng số|số hợp đồng|số)[:\s#-]*([A-Z0-9/_-]{3,28})").unwrap(),
        seller_name: Regex::new(r"(?im)(?:đơn vị bán hàng|bên bán|bên cung cấp|bên a)[:\s]*([^\n]{4,120})").unwrap(),
        buyer_name: Regex::new(r"(?im)(?:tên đơn vị mua|đơn vị mua hàng|bên mua|bên b|khách hàng)[:\s]*([^\n]{4,120})").unwrap(),
    })
}

/// Offline pure-Rust Vietnamese VAT Invoice / Contract structured extractor.
pub fn extract_vn_document_offline(text: &str, preset: &str, source_name: &str) -> ExtractedRecord {
    let clean = normalize_nfc(text);
    let pats = extract_patterns();
    let mut fields = BTreeMap::new();

    let first_cap = |re: &Regex| -> Option<String> {
        re.captures(&clean)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().trim().to_string())
            .filter(|s| !s.is_empty())
    };

    if let Some(c) = pats.date_vn.captures(&clean) {
        if let (Some(d), Some(m), Some(y)) = (c.get(1), c.get(2), c.get(3)) {
            fields.insert("ngay_lap".to_string(), format!("{}/{}/{}", d.as_str(), m.as_str(), y.as_str()));
        } else if let Some(raw) = c.get(4) {
            fields.insert("ngay_lap".to_string(), raw.as_str().to_string());
        }
    }

    let msts: Vec<String> = pats
        .mst
        .captures_iter(&clean)
        .filter_map(|c| c.get(1).map(|m| m.as_str().trim().to_string()))
        .collect();
    if let Some(m1) = msts.first() {
        fields.insert("mst_ben_ban".to_string(), m1.clone());
    }
    if let Some(m2) = msts.get(1) {
        fields.insert("mst_ben_mua".to_string(), m2.clone());
    }

    if let Some(v) = first_cap(&pats.seller_name) {
        fields.insert("don_vi_ban".to_string(), v);
    }
    if let Some(v) = first_cap(&pats.buyer_name) {
        fields.insert("don_vi_mua".to_string(), v);
    }

    if preset == "hop_dong" {
        if let Some(v) = first_cap(&pats.contract_no) {
            fields.insert("so_hop_dong".to_string(), v);
        }
        if let Some(v) = first_cap(&pats.total_amount) {
            fields.insert("gia_tri_hop_dong".to_string(), v);
        }
    } else {
        // Default: Vietnamese VAT Invoice ("hoa_don")
        if let Some(v) = first_cap(&pats.invoice_no) {
            fields.insert("so_hoa_don".to_string(), v);
        }
        if let Some(v) = first_cap(&pats.invoice_series) {
            fields.insert("ky_hieu".to_string(), v);
        }
        if let Some(v) = first_cap(&pats.subtotal) {
            fields.insert("tien_truoc_thue".to_string(), v);
        }
        if let Some(v) = first_cap(&pats.vat_rate) {
            fields.insert("thue_suat_gtgt".to_string(), v);
        }
        if let Some(v) = first_cap(&pats.vat_amount) {
            fields.insert("tien_thue_gtgt".to_string(), v);
        }
        if let Some(v) = first_cap(&pats.total_amount) {
            fields.insert("tong_thanh_toan".to_string(), v);
        }
    }

    ExtractedRecord {
        source: source_name.to_string(),
        preset: preset.to_string(),
        fields,
        ocr_used: false,
        ocr_engine: None,
    }
}

/// Export extracted structured records to UTF-8 BOM CSV (Excel on Windows opens Vietnamese accents cleanly!).
pub fn records_to_utf8_bom_csv(records: &[ExtractedRecord]) -> String {
    let mut keys_set = std::collections::BTreeSet::new();
    for r in records {
        for k in r.fields.keys() {
            keys_set.insert(k.clone());
        }
    }
    let cols: Vec<String> = keys_set.into_iter().collect();

    let esc = |s: &str| -> String {
        // Neutralize CSV spreadsheet formula injection (=, +, -, @)
        let safe = if matches!(s.chars().next(), Some('=' | '+' | '-' | '@')) {
            format!("'{}", s)
        } else {
            s.to_string()
        };
        if safe.contains(',') || safe.contains('"') || safe.contains('\n') {
            format!("\"{}\"", safe.replace('"', "\"\""))
        } else {
            safe
        }
    };

    let mut out = String::from("\u{FEFF}source,preset");
    for c in &cols {
        out.push(',');
        out.push_str(&esc(c));
    }
    out.push('\n');

    for r in records {
        out.push_str(&esc(&r.source));
        out.push(',');
        out.push_str(&esc(&r.preset));
        for c in &cols {
            out.push(',');
            let val = r.fields.get(c).map(|s| s.as_str()).unwrap_or("");
            out.push_str(&esc(val));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vn_legal_contract_auditor_flags_high_penalty_and_nd13() {
        let contract = "HỢP ĐỒNG CUNG CẤP DỊCH VỤ PHẦN MỀM\nĐiều 5: Bên vi phạm chịu mức phạt vi phạm 15% giá trị hợp đồng.\nĐiều 6: Bên A có quyền đơn phương chấm dứt hợp đồng bất kỳ lúc nào mà không cần báo trước. Hợp đồng tự động gia hạn 12 tháng.";
        let res = review_contract_offline(contract, "tu_dong");
        assert!(res.alerts_count >= 3);
        assert!(res.risk_score >= 60);
        assert!(res.alerts.iter().any(|a| a.title.contains("15%")));
        assert!(res.alerts.iter().any(|a| a.title.contains("Nghị định 13")));
    }

    #[test]
    fn test_vn_vat_invoice_extraction_and_bom_csv() {
        let inv = "HÓA ĐƠN GIÁ TRỊ GIA TĂNG\nKý hiệu: 1C26TAA\nSố hóa đơn: 00001234\nNgày 15 tháng 12 năm 2026\nĐơn vị bán hàng: Công ty TNHH EvoNet Việt Nam\nMã số thuế: 0109876543\nTên đơn vị mua: Công ty CP ABC\nMST: 0312345678\nCộng tiền hàng: 10.000.000 VNĐ\nThuế suất GTGT: 10%\nTiền thuế GTGT: 1.000.000 VNĐ\nTổng cộng tiền thanh toán: 11.000.000 VNĐ";
        let rec = extract_vn_document_offline(inv, "hoa_don", "HoaDon_001234.pdf");
        assert_eq!(rec.fields.get("so_hoa_don").map(|s| s.as_str()), Some("00001234"));
        assert_eq!(rec.fields.get("ky_hieu").map(|s| s.as_str()), Some("1C26TAA"));
        assert_eq!(rec.fields.get("mst_ben_ban").map(|s| s.as_str()), Some("0109876543"));
        assert_eq!(rec.fields.get("mst_ben_mua").map(|s| s.as_str()), Some("0312345678"));
        assert_eq!(rec.fields.get("tong_thanh_toan").map(|s| s.as_str()), Some("11.000.000 VNĐ"));

        let csv = records_to_utf8_bom_csv(&[rec]);
        assert!(csv.starts_with('\u{FEFF}'));
        assert!(csv.contains("00001234"));
    }
}
