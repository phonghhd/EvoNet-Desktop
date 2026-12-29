//! OS-Level Integration for EvoNet Desktop:
//! - Global Hotkey (`Alt+Space` default / `Ctrl+Space` configurable)
//! - Vietnamese Unikey/EVKey-Safe Selection Capture & Paste-and-Restore (UTF-8 NFC)
//! - Floating Quick Copilot Overlay Window management

use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use evonet_core::vn_text::normalize_nfc;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

/// Holds the user's original clipboard text while Quick Copilot temporarily uses clipboard for copy/paste.
#[derive(Default)]
pub struct QuickbarClipboardBackup {
    pub original_text: Mutex<Option<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickbarOpenedPayload {
    pub selected_text: String,
    pub active_app: String,
}

/// Capture currently selected text from Word / Outlook / Gmail / Zalo PC safely without permanently
/// overwriting the user's clipboard.
pub fn capture_selection_safe(app: &AppHandle) -> String {
    let prev_clip = app.clipboard().read_text().ok();
    if let Some(backup) = app.try_state::<QuickbarClipboardBackup>() {
        if let Ok(mut g) = backup.original_text.lock() {
            *g = prev_clip.clone();
        }
    }

    // Clear clipboard sentinel briefly, synthesize Cmd+C (macOS) or Ctrl+C (Win/Linux)
    let sentinel = "__EVONET_EMPTY_SELECTION__";
    let _ = app.clipboard().write_text(sentinel);

    if let Ok(mut enigo) = Enigo::new(&Settings::default()) {
        #[cfg(target_os = "macos")]
        let modifier = Key::Meta;
        #[cfg(not(target_os = "macos"))]
        let modifier = Key::Control;

        let _ = enigo.key(modifier, Direction::Press);
        let _ = enigo.key(Key::Unicode('c'), Direction::Click);
        let _ = enigo.key(modifier, Direction::Release);
    }

    std::thread::sleep(Duration::from_millis(95));
    let copied = app.clipboard().read_text().unwrap_or_default();

    // Restore original clipboard immediately after reading selection, or clear cleanly instead of leaving sentinel!
    if let Some(orig) = prev_clip {
        let _ = app.clipboard().write_text(orig);
    } else {
        let _ = app.clipboard().clear();
    }

    if copied == sentinel {
        String::new()
    } else {
        normalize_nfc(&copied)
    }
}

/// Insert AI result into Word / Email / Zalo using NFC UTF-8 Clipboard Paste (`Ctrl+V` / `Cmd+V`),
/// completely avoiding Unikey / EVKey / OpenKey Telex/VNI corruption, then restore original clipboard!
pub fn paste_result_and_restore(
    app: &AppHandle,
    result_text: &str,
    mode: &str, // "replace" | "insert_below" | "copy_only"
) -> Result<(), String> {
    let nfc_text = normalize_nfc(result_text);
    if mode == "copy_only" {
        app.clipboard()
            .write_text(nfc_text)
            .map_err(|e| e.to_string())?;
        return Ok(());
    }

    let orig_clip = app.clipboard().read_text().ok();

    // Hide Quick Bar first so OS returns keyboard focus directly to Word / Zalo / Outlook
    if let Some(win) = app.get_webview_window("quickbar") {
        let _ = win.hide();
    }
    std::thread::sleep(Duration::from_millis(110));

    let text_to_paste = if mode == "insert_below" {
        format!("\n\n{}", nfc_text)
    } else {
        nfc_text
    };
    app.clipboard()
        .write_text(text_to_paste)
        .map_err(|e| e.to_string())?;

    if let Ok(mut enigo) = Enigo::new(&Settings::default()) {
        if mode == "insert_below" {
            let _ = enigo.key(Key::RightArrow, Direction::Click);
        }
        #[cfg(target_os = "macos")]
        let modifier = Key::Meta;
        #[cfg(not(target_os = "macos"))]
        let modifier = Key::Control;

        let _ = enigo.key(modifier, Direction::Press);
        let _ = enigo.key(Key::Unicode('v'), Direction::Click);
        let _ = enigo.key(modifier, Direction::Release);
    }

    // Restore user's original clipboard after paste completes in target app
    let app_clone = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(180));
        if let Some(orig) = orig_clip {
            let _ = app_clone.clipboard().write_text(orig);
        }
    });

    Ok(())
}

/// Detect the currently focused application/window title so Quick Copilot ranks
/// Zalo / Word / Outlook / VS Code presets accurately on Windows, macOS, and Linux.
pub fn detect_active_window_title() -> String {
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("osascript")
            .args([
                "-e",
                "tell application \"System Events\" to get name of first application process whose frontmost is true",
            ])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return s;
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        #[link(name = "user32")]
        extern "system" {
            fn GetForegroundWindow() -> *mut std::ffi::c_void;
            fn GetWindowTextW(hwnd: *mut std::ffi::c_void, lp_string: *mut u16, n_max_count: i32) -> i32;
        }
        unsafe {
            let hwnd = GetForegroundWindow();
            if !hwnd.is_null() {
                let mut buf = [0u16; 256];
                let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                if len > 0 {
                    let title = String::from_utf16_lossy(&buf[..len as usize]).trim().to_string();
                    if !title.is_empty() {
                        return title;
                    }
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = std::process::Command::new("xdotool")
            .args(["getactivewindow", "getwindowname"])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return s;
                }
            }
        }
    }

    std::env::consts::OS.to_string()
}

/// Toggle Quick Copilot Spotlight Overlay (< 50ms popup) and emit selected text + real active window context.
pub fn toggle_quickbar(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("quickbar") {
        if win.is_visible().unwrap_or(false) {
            let _ = win.hide();
            return;
        }
        let active_app = detect_active_window_title();
        let selected_text = capture_selection_safe(app);
        let _ = win.center();
        let _ = win.show();
        let _ = win.set_focus();
        let _ = app.emit(
            "quickbar:opened",
            QuickbarOpenedPayload {
                selected_text,
                active_app,
            },
        );
    }
}

/// Register (or re-register) the system-wide Quick Copilot hotkey.
pub fn register_quickbar_shortcut(app: &AppHandle, shortcut_str: &str) -> Result<(), String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let app_handle = app.clone();
    gs.on_shortcut(shortcut_str, move |_app, _shortcut, event| {
        if event.state() == ShortcutState::Pressed {
            toggle_quickbar(&app_handle);
        }
    })
    .map_err(|e| format!("Không đăng ký được phím tắt '{}': {}", shortcut_str, e))
}
