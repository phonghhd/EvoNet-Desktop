//! Tauri v2 Application Bootstrap: System Tray, Dual Windows (Main + Quick Bar),
//! Global Hotkey, and `evonet://` 1-Click Deep Link Provisioning.

mod commands;
mod os_integration;

use crate::commands::SharedCore;
use crate::os_integration::{register_quickbar_shortcut, toggle_quickbar, QuickbarClipboardBackup};
use evonet_core::{enterprise::parse_deep_link, types::AppMode, EvoNetCore};
use std::sync::Arc;
use tauri::{
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    Emitter, Manager, WindowEvent,
};
use tauri_plugin_deep_link::DeepLinkExt;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .manage(QuickbarClipboardBackup::default())
        .setup(move |app| {
            // Register auto-updater plugin only when `plugins.updater` is configured in bundle
            // (unsigned/dev builds omit `tauri.updater.conf.json` and must boot cleanly without failing).
            if app
                .config()
                .plugins
                .0
                .get("updater")
                .and_then(|v| v.as_object())
                .is_some()
            {
                if let Err(err) = app
                    .handle()
                    .plugin(tauri_plugin_updater::Builder::new().build())
                {
                    eprintln!(
                        "[EvoNet Desktop] Cảnh báo khởi tạo updater plugin (bỏ qua): {}",
                        err
                    );
                }
            }

            // P0-1: Graceful EvoNetCore initialization — log clearly & return Err to Tauri setup instead of blind .expect() panic!
            let core: SharedCore = match EvoNetCore::new(None) {
                Ok(c) => Arc::new(c),
                Err(err) => {
                    eprintln!(
                        "[EvoNet Desktop] FATAL: Không khởi tạo được EvoNetCore (lưu trữ cục bộ / Vault DEK): {}",
                        err
                    );
                    return Err(Box::new(err));
                }
            };
            let initial_shortcut = core.state_summary().shortcut;
            let core_reaper = Arc::clone(&core);
            let core_office = Arc::clone(&core);
            let core_heartbeat = Arc::clone(&core);
            app.manage(core);

            // 0. Background idle reaper: auto-unload managed llama-server after 10 min idle to save RAM/battery
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
                loop {
                    interval.tick().await;
                    let _ = core_reaper.sidecar.reap_if_idle(600);
                }
            });
            // 0B. Wave 3: Local Secure Office Bridge (127.0.0.1:17425) for MS Word, Outlook & Zalo Work plugins
            tauri::async_runtime::spawn(async move {
                let _ = evonet_core::office_bridge::spawn_office_bridge_server(
                    core_office,
                    evonet_core::office_bridge::DEFAULT_OFFICE_BRIDGE_PORT,
                )
                .await;
            });
            // 0C. P0-12 Enterprise Heartbeat & Offline TTL Enforcement: run IMMEDIATELY on startup + every 5 minutes!
            let app_hb = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(300));
                loop {
                    interval.tick().await;
                    if let Ok(false) = core_heartbeat.enterprise_heartbeat().await {
                        let _ = app_hb.emit("state:changed", core_heartbeat.state_summary());
                    }
                }
            });
            // 1. System Tray Menu (Quick switch Personal <-> Enterprise & Quick Copilot)
            let open_item = MenuItem::with_id(app, "open_main", "Mở EvoNet Desktop", true, None::<&str>)?;
            let quick_item = MenuItem::with_id(
                app,
                "open_quick",
                format!("Quick Copilot ({})", initial_shortcut),
                true,
                None::<&str>,
            )?;
            let personal_item = MenuItem::with_id(app, "mode_personal", "💻 Chế độ Cá nhân (Offline)", true, None::<&str>)?;
            let ent_item = MenuItem::with_id(app, "mode_enterprise", "🏢 Chế độ Doanh nghiệp (Studio)", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Thoát hoàn toàn", true, None::<&str>)?;

            let tray_menu = Menu::with_items(
                app,
                &[&open_item, &quick_item, &personal_item, &ent_item, &quit_item],
            )?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&tray_menu)
                .tooltip("EvoNet Desktop — Vietnamese AI Copilot")
                .on_menu_event(|app_handle, event| match event.id.as_ref() {
                    "open_main" => {
                        if let Some(w) = app_handle.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    "open_quick" => toggle_quickbar(app_handle),
                    "mode_personal" => {
                        if let Some(c) = app_handle.try_state::<SharedCore>() {
                            if let Ok(summary) = c.switch_mode(AppMode::Personal) {
                                let _ = app_handle.emit("state:changed", summary);
                            }
                        }
                    }
                    "mode_enterprise" => {
                        if let Some(c) = app_handle.try_state::<SharedCore>() {
                            match c.switch_mode(AppMode::Enterprise) {
                                Ok(summary) => {
                                    let _ = app_handle.emit("state:changed", summary);
                                }
                                Err(_) => {
                                    if let Some(w) = app_handle.get_webview_window("main") {
                                        let _ = w.show();
                                        let _ = w.set_focus();
                                    }
                                    let _ = app_handle.emit("enterprise:prompt_connect", serde_json::json!({}));
                                }
                            }
                        }
                    }
                    "quit" => {
                        if let Some(c) = app_handle.try_state::<SharedCore>() {
                            let _ = c.sidecar.stop_llama_server();
                        }
                        app_handle.exit(0);
                    }
                    _ => {}
                });
            if let Some(icon) = app.default_window_icon().cloned() {
                tray_builder = tray_builder.icon(icon);
            }
            let _tray = tray_builder.build(app)?;

            // 2. Register System-Wide Quick Copilot Shortcut
            let _ = register_quickbar_shortcut(app.handle(), &initial_shortcut);

            // 3. Register `evonet://` 1-Click IT Provisioning Deep Link Handler
            let app_dl = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                for url in event.urls() {
                    if let Ok(action) = parse_deep_link(url.as_str()) {
                        if let Some(w) = app_dl.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                        let _ = app_dl.emit("deeplink:action", action);
                    }
                }
            });

            // 4. Keep resident in System Tray when user closes main window
            if let Some(main_win) = app.get_webview_window("main") {
                let win_clone = main_win.clone();
                main_win.on_window_event(move |event| {
                    if let WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = win_clone.hide();
                    }
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_state,
            commands::switch_app_mode,
            commands::select_enterprise_tenant,
            commands::get_hardware_and_engines,
            commands::list_sessions,
            commands::create_session,
            commands::delete_session,
            commands::get_session_messages,
            commands::send_chat_message,
            commands::cancel_chat_stream,
            commands::ingest_local_file,
            commands::list_local_documents,
            commands::delete_local_document,
            commands::search_local_rag,
            commands::get_embedding_status,
            commands::list_prompts,
            commands::save_personal_prompt,
            commands::scan_dlp_preview,
            commands::get_quick_presets,
            commands::quickbar_apply_result,
            commands::quickbar_toggle,
            commands::quickbar_hide,
            commands::update_global_shortcut,
            commands::enterprise_connect_info,
            commands::enterprise_login_password,
            commands::enterprise_login_oidc,
            commands::enterprise_complete_oidc_handoff,
            commands::enterprise_get_bootstrap,
            commands::enterprise_disconnect,
            commands::enterprise_decide_mcp_approval,
            commands::enterprise_list_artifacts,
            commands::enterprise_sync_onnx_bundle,
            commands::enterprise_download_gguf_model,
            commands::sidecar_start_llama,
            commands::sidecar_stop_llama,
            commands::download_onnx_embedding_preset,
            commands::solution_review_vn_contract,
            commands::solution_extract_vn_document,
            commands::submit_dpo_feedback,
            commands::list_download_tasks,
            commands::cancel_download_task,
            commands::install_llama_server_sidecar,
            commands::download_curated_gguf,
            commands::get_ocr_capabilities,
            commands::ocr_document_file,
            commands::vision_analyze_document,
            commands::vision_redact_image_pii,
            commands::check_desktop_update,
            commands::install_signed_update,
            commands::get_office_bridge_status,
            commands::rotate_office_bridge_token,
            commands::get_pqc_pin_status,
            commands::reset_pqc_pin,
            commands::get_dpo_outbox_status,
            commands::retry_dpo_outbox,
        ])
        .run(tauri::generate_context!());

    if let Err(err) = result {
        eprintln!("[EvoNet Desktop] Lỗi khởi chạy ứng dụng: {}", err);
        std::process::exit(1);
    }
}
