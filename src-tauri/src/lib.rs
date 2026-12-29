mod auth;
mod commands;
mod db;
mod download;
mod drive;
mod error;
mod viewer;

use std::sync::Arc;
use std::time::Duration;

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
            // Tiếp tục các video còn dở từ lần chạy trước
            downloader.pump();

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
            commands::get_settings,
            commands::set_settings,
        ])
        .run(tauri::generate_context!())
        .expect("không khởi động được ứng dụng");
}
