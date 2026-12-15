use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use url::Url;

use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::{YtmAccountStatus, YtmCookie};
use crate::ytmusic::auth::is_signed_in_cookies;
use crate::ytmusic::YtMusicService;

pub const SIGNIN_WINDOW_LABEL: &str = "ytm-signin";
const FIREFOX_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:135.0) Gecko/20100101 Firefox/135.0";

fn signin_url() -> Url {
    let mut url = Url::parse("https://accounts.google.com/ServiceLogin").expect("valid base url");
    let mut continue_url =
        Url::parse("https://www.youtube.com/signin").expect("valid continue url");
    continue_url
        .query_pairs_mut()
        .append_pair("action_handle_signin", "true")
        .append_pair("app", "desktop")
        .append_pair("next", "https://music.youtube.com/");

    url.query_pairs_mut()
        .append_pair("service", "youtube")
        .append_pair("uilel", "3")
        .append_pair("passive", "true")
        .append_pair("continue", continue_url.as_str());
    url
}

pub fn open_signin_window(app: &AppHandle) -> AppResult<()> {
    if let Some(existing) = app.get_webview_window(SIGNIN_WINDOW_LABEL) {
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }

    let profile_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::Internal(format!("app_data_dir unavailable: {e}")))?
        .join("ytm-auth-profile");
    std::fs::create_dir_all(&profile_dir)?;

    let win = WebviewWindowBuilder::new(
        app,
        SIGNIN_WINDOW_LABEL,
        WebviewUrl::External(signin_url()),
    )
    .title("Sign in to YouTube Music")
    .inner_size(480.0, 720.0)
    .min_inner_size(380.0, 560.0)
    .center()
    .user_agent(FIREFOX_UA)
    .data_directory(profile_dir)
    .build()
    .map_err(|e| AppError::Window(format!("could not open sign-in window: {e}")))?;

    let _ = win.show();
    let _ = win.set_focus();

    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(1200)).await;
            let Some(w) = app_handle.get_webview_window(SIGNIN_WINDOW_LABEL) else {
                break;
            };

            let current_host = w
                .url()
                .ok()
                .and_then(|u| u.host_str().map(|h| h.to_string()))
                .unwrap_or_default();

            if current_host == "music.youtube.com" {
                if let Ok(cookies) = collect_webview_cookies(&w) {
                    if is_signed_in_cookies(&cookies) {
                        if capture_and_finish_signin(&app_handle).await.is_ok() {
                            break;
                        }
                    }
                }
            }
        }
    });

    Ok(())
}

fn collect_webview_cookies(win: &tauri::WebviewWindow) -> AppResult<Vec<YtmCookie>> {
    let mut raw = Vec::new();
    for target in ["https://music.youtube.com", "https://www.youtube.com"] {
        if let Ok(url) = Url::parse(target) {
            if let Ok(list) = win.cookies_for_url(url) {
                raw.extend(list);
            }
        }
    }

    let mut out = Vec::new();
    for c in raw {
        let name = c.name().to_string();
        let value = c.value().to_string();
        if name.is_empty() || out.iter().any(|existing: &YtmCookie| existing.name == name) {
            continue;
        }
        out.push(YtmCookie {
            name,
            value,
            domain: c.domain().unwrap_or(".youtube.com").to_string(),
            path: c.path().unwrap_or("/").to_string(),
            secure: c.secure().unwrap_or(true),
            expires: c.expires_datetime().map(|dt| dt.unix_timestamp()),
        });
    }
    Ok(out)
}

pub async fn capture_and_finish_signin(app: &AppHandle) -> AppResult<YtmAccountStatus> {
    let win = app
        .get_webview_window(SIGNIN_WINDOW_LABEL)
        .ok_or_else(|| AppError::NotFound("YouTube Music sign-in window is not open".into()))?;

    let cookies = collect_webview_cookies(&win)?;
    if !is_signed_in_cookies(&cookies) {
        return Err(AppError::InvalidInput(
            "Sign-in is not finished yet — complete login in the Google window first".into(),
        ));
    }

    let db = app.state::<Database>();
    let ytm = app.state::<YtMusicService>();
    let status = ytm.verify_and_save_cookies(&db, cookies).await?;

    let _ = app.emit("neiro:ytm-account", &status);
    let _ = win.close();
    Ok(status)
}
