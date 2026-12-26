mod audio_cache;
mod commands;
mod db;
mod downloads;
mod error;
mod local;
mod lyrics;
mod media_protocol;
mod models;
mod net_dns;
mod presence;
mod taskbar;
mod tools;
mod tray;
mod window;
mod ytmusic;

use serde_json::{Map, Value};
use tauri::{Emitter, Manager, WindowEvent};

use crate::db::Database;
use crate::downloads::DownloadManager;
use crate::presence::PresenceManager;
use crate::tray::AppLifecycle;
use crate::window::WindowManager;
use crate::ytmusic::YtMusicService;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("neiro-media", |ctx, request, responder| {
            media_protocol::handle_media_request_async(
                ctx.app_handle().clone(),
                request,
                responder,
            );
        })
        .setup(|app| {
            let app_data = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("failed to resolve app data dir: {e}"))?;
            let db_path = app_data.join("neiro.db");
            let database = Database::open(&db_path)?;
            let _ = database.recover_interrupted_downloads();

            let mut settings = database.get_settings()?;
            ytmusic::auth::init_temp_cookie_dir(&app_data.join("tmp"));
            tools::init_bin_dir(app_data.join("bin"));
            downloads::cleanup_orphaned_parts(app.handle(), settings.download_dir.as_deref());
            if !settings.onboarded {
                let threads = std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(4);
                let suggested = commands::suggested_performance_mode(threads);
                let mut patch = Map::new();
                patch.insert("performance".into(), Value::String(suggested));
                patch.insert("onboarded".into(), Value::Bool(true));
                settings = database.update_settings(patch)?;
            }

            let saved_bounds = database.get_window_state()?;
            app.manage(database);
            app.manage(WindowManager::default());
            app.manage(YtMusicService::new());
            app.manage(media_protocol::AudioBufferCache::default());
            app.manage(audio_cache::DiskAudioCache::new(app_data.join("audio-cache")));
            app.manage(DownloadManager::default());
            app.manage(local::LocalScanLock::default());
            app.manage(PresenceManager::default());
            app.manage(tools::ToolsUpdateLock::default());
            app.manage(AppLifecycle::default());

            tray::setup_tray(app.handle())?;

            if let Some(win) = app.get_webview_window("main") {
                if let Some(icon) = app.default_window_icon().cloned() {
                    let _ = win.set_icon(icon);
                }
                if let Some(ref bounds) = saved_bounds {
                    window::restore_window_bounds(&win, bounds);
                }
                window::apply_mica(&win, settings.mica);

                if let Ok(mut guard) = app.state::<WindowManager>().state.lock() {
                    guard.maximized = win.is_maximized().unwrap_or(false);
                }

                let _ = win.show();
                let _ = win.set_focus();
                taskbar::init_taskbar_controls(app.handle(), &win);
            }

            // Deferred startup rescan (4s) so initial UI paint stays instantaneous
            let app_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(4)).await;
                let scan_lock = app_handle.state::<local::LocalScanLock>();
                let _guard = scan_lock.0.lock().await;
                let scan_app = app_handle.clone();
                if let Ok(Ok(summary)) = tokio::task::spawn_blocking(move || {
                    let db = scan_app.state::<Database>();
                    let data_dir = scan_app
                        .path()
                        .app_data_dir()
                        .map_err(|e| error::AppError::Internal(e.to_string()))?;
                    local::scan_all_folders(&db, &data_dir)
                })
                .await
                {
                    if summary.added > 0 || summary.updated > 0 || summary.removed > 0 {
                        let _ = app_handle.emit("neiro:local-library", summary);
                    }
                }
            });

            // Deferred background tool auto-updater (12s) so startup playback stays snappy
            let update_app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(12)).await;
                let auto_enabled = update_app
                    .try_state::<Database>()
                    .and_then(|db| db.get_settings().ok())
                    .map(|s| s.auto_update_tools)
                    .unwrap_or(true);
                if auto_enabled {
                    let _ = tools::check_and_update_tools(&update_app, false).await;
                }
            });

            Ok(())
        })
        .on_window_event(|win, event| {
            if win.label() != "main" {
                return;
            }
            let app = win.app_handle();
            match event {
                WindowEvent::Focused(focused) => {
                    if let Some(mgr) = app.try_state::<WindowManager>() {
                        if let Ok(mut state) = mgr.state.lock() {
                            state.focused = *focused;
                        }
                        window::emit_window_state(app);
                    }
                }
                WindowEvent::Resized(_) => {
                    if let (Some(mgr), Some(web_win)) =
                        (app.try_state::<WindowManager>(), app.get_webview_window("main"))
                    {
                        let is_mini = mgr.state.lock().map(|s| s.mini).unwrap_or(false);
                        let minimized = web_win.is_minimized().unwrap_or(false);
                        let maximized = web_win.is_maximized().unwrap_or(false);
                        if let Ok(mut state) = mgr.state.lock() {
                            state.visible = !minimized;
                            state.maximized = maximized;
                        }
                        window::emit_window_state(app);
                        if !is_mini && !minimized {
                            if let Some(bounds) = window::capture_window_bounds(&web_win) {
                                window::schedule_bounds_save(app, bounds);
                            }
                        }
                    }
                }
                WindowEvent::Moved(_) => {
                    if let (Some(mgr), Some(web_win)) =
                        (app.try_state::<WindowManager>(), app.get_webview_window("main"))
                    {
                        let is_mini = mgr.state.lock().map(|s| s.mini).unwrap_or(false);
                        let minimized = web_win.is_minimized().unwrap_or(false);
                        if !is_mini && !minimized {
                            if let Some(bounds) = window::capture_window_bounds(&web_win) {
                                window::schedule_bounds_save(app, bounds);
                            }
                        }
                    }
                }
                WindowEvent::CloseRequested { api, .. } => {
                    window::flush_bounds_save(app);
                    let quitting = app
                        .try_state::<AppLifecycle>()
                        .map(|l| l.is_quitting())
                        .unwrap_or(false);
                    let close_to_tray = app
                        .try_state::<Database>()
                        .and_then(|db| db.get_settings().ok())
                        .map(|s| s.close_to_tray)
                        .unwrap_or(false);
                    if !quitting && close_to_tray {
                        api.prevent_close();
                        let _ = win.hide();
                        if let Some(mgr) = app.try_state::<WindowManager>() {
                            if let Ok(mut state) = mgr.state.lock() {
                                state.visible = false;
                                state.focused = false;
                            }
                            window::emit_window_state(app);
                        }
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_get_info,
            commands::app_check_tools,
            commands::app_update_tools,
            commands::settings_get,
            commands::settings_update,
            commands::window_set_mini_mode,
            commands::window_get_state,
            commands::playlists_list,
            commands::playlist_get,
            commands::playlist_create,
            commands::playlist_rename,
            commands::playlist_delete,
            commands::playlist_add_track,
            commands::playlist_remove_track,
            commands::playlist_reorder_track,
            commands::library_liked_ids,
            commands::library_liked,
            commands::library_toggle_like,
            commands::library_set_like,
            commands::library_history,
            commands::library_record_play,
            commands::library_clear_history,
            commands::library_search,
            commands::provider_home,
            commands::ytm_get_home_feed,
            commands::ytm_get_home_continuation,
            commands::provider_search,
            commands::provider_suggest,
            commands::provider_album,
            commands::provider_artist,
            commands::provider_playlist,
            commands::provider_playlist_continuation,
            commands::provider_library_playlists,
            commands::provider_radio,
            commands::player_resolve_stream,
            commands::player_get_network_status,
            commands::player_warm_stream,
            commands::cache_get_stats,
            commands::cache_clear,
            commands::cache_check_available,
            commands::ytm_report_playback,
            commands::ytm_account_status,
            commands::ytm_open_signin,
            commands::ytm_finish_signin,
            commands::ytm_import_cookies,
            commands::ytm_refresh_account,
            commands::ytm_account_disconnect,
            commands::lyrics_get,
            commands::lyrics_set_offset,
            commands::local_folders,
            commands::local_pick_folder,
            commands::local_add_folder,
            commands::local_remove_folder,
            commands::local_rescan,
            commands::local_tracks,
            commands::downloads_list,
            commands::downloads_start,
            commands::downloads_cancel,
            commands::downloads_remove,
            commands::downloads_choose_folder,
            commands::loudness_get,
            commands::loudness_save,
            commands::presence_update,
            commands::queue_get,
            commands::queue_save,
            commands::set_taskbar_playback_state,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Neiro application");
}
