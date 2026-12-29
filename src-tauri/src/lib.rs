mod auth;
mod commands;
mod db;
mod download;
mod drive;
mod error;
mod playback;
mod viewer;

use std::sync::Arc;
use std::time::Duration;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::Manager;

use crate::auth::Auth;
use crate::commands::AppState;
use crate::db::Db;
use crate::download::Downloader;
use crate::drive::DriveClient;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "download_drive_io_lib=info".into()),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_window_state::Builder::new().build())
        // Đóng cửa sổ → ẩn xuống tray; thoát hẳn bằng menu tray "Thoát"
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let db = Arc::new(Db::open(&data_dir.join("app.db"))?);

            let http = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(15))
                // Không đặt timeout tổng: khúc lớn có thể tải lâu; chỉ giới hạn lúc im lặng
                .read_timeout(Duration::from_secs(60))
                .user_agent(concat!("DriveDownloader/", env!("CARGO_PKG_VERSION")))
                .build()?;

            let auth = Arc::new(Auth::from_env(http.clone()));
            let drive = Arc::new(DriveClient::new(http, Arc::clone(&auth)));
            let downloader = Downloader::new(app.handle().clone(), Arc::clone(&db), Arc::clone(&drive));

            let show = MenuItem::with_id(app, "show", "Hiện app", true, None::<&str>)?;
            let pause = MenuItem::with_id(app, "pause-all", "Tạm dừng tất cả", true, None::<&str>)?;
            let resume = MenuItem::with_id(app, "resume-all", "Tiếp tục tất cả", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let quit = MenuItem::with_id(app, "quit", "Thoát", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &pause, &resume, &sep, &quit])?;
            let tray = TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().cloned().ok_or("thiếu icon cửa sổ")?)
                .tooltip("Drive Downloader")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    "pause-all" => {
                        let n = app.state::<AppState>().downloader.pause_all().unwrap_or(0);
                        tracing::info!("tạm dừng {n} job từ tray");
                    }
                    "resume-all" => {
                        let n = app.state::<AppState>().downloader.resume_all().unwrap_or(0);
                        tracing::info!("tiếp tục {n} job từ tray");
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;
            downloader.set_tray(tray);

            // Tiếp tục các video còn dở từ lần chạy trước
            downloader.pump();
            downloader.update_tray();

            app.manage(AppState { auth, drive, db, downloader });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::auth_login,
            commands::auth_list,
            commands::auth_logout,
            commands::resolve_links,
            commands::enqueue,
            commands::list_jobs,
            commands::pause_job,
            commands::resume_job,
            commands::remove_job,
            commands::clear_finished,
            commands::reveal_path,
            commands::download_via_viewer,
            commands::download_file_smart,
            commands::get_settings,
            commands::set_settings,
        ])
        .run(tauri::generate_context!())
        .expect("không khởi động được ứng dụng");
}
