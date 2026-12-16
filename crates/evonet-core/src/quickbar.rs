//! System-Wide Quick Copilot (`Ctrl+Space` / `Alt+Space`) Presets & Shortcut Conflict Advisor.
//!
//! Context-aware Vietnamese action presets tailored for Word, Outlook/Gmail, Zalo PC, Teams/Slack,
//! and IDE editors.

use crate::types::{QuickActionPreset, ShortcutCheckResult};

pub fn default_quick_presets() -> Vec<QuickActionPreset> {
    vec![
        QuickActionPreset {
            id: "summarize".to_string(),
            label: "Tóm tắt ý chính".to_string(),
            icon: "📝".to_string(),
            app_contexts: vec!["all".to_string(), "word".to_string(), "zalo".to_string(), "email".to_string()],
            system_instruction: "Hãy tóm tắt ngắn gọn, súc tích bằng tiếng Việt (gạch đầu dòng rõ ràng, giữ nguyên số liệu/ngày tháng quan trọng) cho đoạn văn bản sau:".to_string(),
        },
        QuickActionPreset {
            id: "translate_vi_en".to_string(),
            label: "Dịch Việt ↔ Anh".to_string(),
            icon: "🌐".to_string(),
            app_contexts: vec!["all".to_string(), "word".to_string(), "zalo".to_string(), "email".to_string()],
            system_instruction: "Tự động nhận diện ngôn ngữ: nếu là tiếng Việt hãy dịch sang tiếng Anh tự nhiên chuẩn thương mại; nếu là tiếng Anh (hoặc ngoại ngữ khác) hãy dịch sang tiếng Việt chuẩn xác, mượt mà. Chỉ trả về bản dịch:".to_string(),
        },
        QuickActionPreset {
            id: "formal_doc_nd30".to_string(),
            label: "Văn phong Công văn (NĐ 30)".to_string(),
            icon: "🏛️".to_string(),
            app_contexts: vec!["word".to_string(), "email".to_string(), "all".to_string()],
            system_instruction: "Hãy biên tập lại đoạn văn sau theo văn phong hành chính, công văn Việt Nam chuẩn mực (Nghị định 30/2020/NĐ-CP), trang trọng, mạch lạc, đúng chính tả tiếng Việt:".to_string(),
        },
        QuickActionPreset {
            id: "reply_zalo_polite".to_string(),
            label: "Trả lời Zalo lịch sự".to_string(),
            icon: "💬".to_string(),
            app_contexts: vec!["zalo".to_string(), "chat".to_string(), "all".to_string()],
            system_instruction: "Hãy soạn câu trả lời tin nhắn Zalo/Chat chuyên nghiệp, thân thiện, ngắn gọn bằng tiếng Việt (xưng hô phù hợp môi trường công sở Việt Nam) cho nội dung sau:".to_string(),
        },
        QuickActionPreset {
            id: "reply_email".to_string(),
            label: "Soạn Email phản hồi".to_string(),
            icon: "📧".to_string(),
            app_contexts: vec!["email".to_string(), "all".to_string()],
            system_instruction: "Hãy soạn email phản hồi chuyên nghiệp bằng tiếng Việt (có Tiêu đề gợi ý, lời chào, nội dung rõ ràng, lời kết) cho email dưới đây:".to_string(),
        },
        QuickActionPreset {
            id: "fix_vn_spelling".to_string(),
            label: "Sửa chính tả & dấu TV".to_string(),
            icon: "✨".to_string(),
            app_contexts: vec!["word".to_string(), "email".to_string(), "zalo".to_string(), "all".to_string()],
            system_instruction: "Sửa toàn bộ lỗi chính tả, lỗi gõ dấu tiếng Việt, lỗi diễn đạt lủng củng nhưng giữ nguyên ý gốc. Chỉ trả về văn bản đã sửa:".to_string(),
        },
        QuickActionPreset {
            id: "explain_code".to_string(),
            label: "Giải thích / Review Code".to_string(),
            icon: "💻".to_string(),
            app_contexts: vec!["code".to_string()],
            system_instruction: "Giải thích ngắn gọn đoạn mã nguồn sau bằng tiếng Việt, chỉ ra bug tiềm ẩn hoặc lỗ hổng bảo mật (nếu có) và gợi ý cách tối ưu:".to_string(),
        },
    ]
}

/// Map active desktop process/window title into a normalized context tag.
pub fn classify_app_context(process_or_title: &str) -> &'static str {
    let low = process_or_title.to_ascii_lowercase();
    if low.contains("zalo") || low.contains("teams") || low.contains("slack") || low.contains("telegram") {
        "zalo"
    } else if low.contains("outlook") || low.contains("gmail") || low.contains("thunderbird") || low.contains("mail") {
        "email"
    } else if low.contains("winword") || low.contains("microsoft word") || low.contains("libreoffice writer") || low.contains("google docs") {
        "word"
    } else if low.contains("code") || low.contains("cursor") || low.contains("idea") || low.contains("terminal") {
        "code"
    } else {
        "all"
    }
}

/// Return presets sorted with app-context matches first.
pub fn presets_for_app(process_or_title: &str) -> Vec<QuickActionPreset> {
    let ctx = classify_app_context(process_or_title);
    let mut presets = default_quick_presets();
    presets.sort_by_key(|p| {
        if p.app_contexts.iter().any(|c| c == ctx && ctx != "all") {
            0
        } else {
            1
        }
    });
    presets
}

/// Detect common OS / Vietnamese IME / IDE shortcut conflicts and advise safe defaults.
pub fn check_shortcut_conflict(shortcut: &str, os: &str) -> ShortcutCheckResult {
    let norm = shortcut.trim().to_ascii_lowercase().replace(' ', "");
    let os_low = os.to_ascii_lowercase();

    if norm == "ctrl+space" || norm == "control+space" {
        if os_low == "macos" {
            return ShortcutCheckResult {
                shortcut: shortcut.to_string(),
                has_conflict_warning: true,
                warning_message: Some(
                    "Trên macOS, Ctrl+Space thường trùng phím chuyển bộ gõ tiếng Việt (Input Source). Khuyến nghị dùng Option+Space hoặc tắt phím Input Source trong System Settings."
                        .to_string(),
                ),
                recommended_alternative: Some("Alt+Space".to_string()),
            };
        }
        return ShortcutCheckResult {
            shortcut: shortcut.to_string(),
            has_conflict_warning: true,
            warning_message: Some(
                "Ctrl+Space có thể trùng gợi ý mã (IntelliSense) trong VS Code / JetBrains. Nếu bạn là lập trình viên, hãy cân nhắc dùng Alt+Space."
                    .to_string(),
            ),
            recommended_alternative: Some("Alt+Space".to_string()),
        };
    }

    if (norm == "cmd+space" || norm == "super+space") && os_low == "macos" {
        return ShortcutCheckResult {
            shortcut: shortcut.to_string(),
            has_conflict_warning: true,
            warning_message: Some(
                "Cmd+Space là phím mặc định của macOS Spotlight. Khuyến nghị dùng Option+Space hoặc Cmd+Shift+Space."
                    .to_string(),
            ),
            recommended_alternative: Some("Alt+Space".to_string()),
        };
    }

    ShortcutCheckResult {
        shortcut: shortcut.to_string(),
        has_conflict_warning: false,
        warning_message: None,
        recommended_alternative: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_app_context_classification_and_shortcut_advisor() {
        assert_eq!(classify_app_context("Zalo.exe - Nhóm Dự án"), "zalo");
        assert_eq!(classify_app_context("HopDong.docx - Microsoft Word"), "word");
        assert_eq!(classify_app_context("Inbox - Outlook"), "email");

        let mac_chk = check_shortcut_conflict("Ctrl+Space", "macos");
        assert!(mac_chk.has_conflict_warning);
        let alt_chk = check_shortcut_conflict("Alt+Space", "macos");
        assert!(!alt_chk.has_conflict_warning);
    }
}
