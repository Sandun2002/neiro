use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use url::Url;

use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::{YtmAccountStatus, YtmCookie};
use crate::ytmusic::auth::is_signed_in_cookies;
use crate::ytmusic::YtMusicService;

pub const SIGNIN_WINDOW_LABEL: &str = "ytm-signin";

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
        .append_pair("continue", continue_url.as_str());
    url
}

pub async fn open_signin_window(app: AppHandle) -> AppResult<()> {
    if let Some(existing) = app.get_webview_window(SIGNIN_WINDOW_LABEL) {
        let _ = existing.unminimize();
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

    let build_app = app.clone();
    let win = tokio::task::spawn_blocking(move || {
        WebviewWindowBuilder::new(
            &build_app,
            SIGNIN_WINDOW_LABEL,
            WebviewUrl::External(signin_url()),
        )
        .title("Sign in to YouTube Music")
        .inner_size(500.0, 740.0)
        .min_inner_size(380.0, 560.0)
        .center()
        .decorations(true)
        .resizable(true)
        .visible(true)
        .focused(true)
        .data_directory(profile_dir)
        .build()
        .map_err(|e| AppError::Window(format!("could not open sign-in window: {e}")))
    })
    .await
    .map_err(|e| AppError::Window(format!("sign-in window task failed: {e}")))??;

    let _ = win.show();
    let _ = win.set_focus();

    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut consecutive_failures: u32 = 0;
        let mut last_cookie_sig: Option<String> = None;
        loop {
            let delay_ms = if consecutive_failures == 0 {
                1200
            } else {
                1200u64.saturating_mul(2u64.pow(consecutive_failures.min(4)))
            };
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            let Some(w) = app_handle.get_webview_window(SIGNIN_WINDOW_LABEL) else {
                break;
            };

            let current_host = w
                .url()
                .ok()
                .and_then(|u| u.host_str().map(|h| h.to_string()))
                .unwrap_or_default();

            if current_host == "music.youtube.com" {
                let win_clone = w.clone();
                if let Ok(Ok(cookies)) =
                    tokio::task::spawn_blocking(move || collect_webview_cookies(&win_clone)).await
                {
                    let sig = crate::ytmusic::auth::cookie_header(&cookies);
                    if last_cookie_sig.as_deref() != Some(sig.as_str()) {
                        consecutive_failures = 0;
                        last_cookie_sig = Some(sig);
                    }
                    if is_signed_in_cookies(&cookies) {
                        match capture_and_finish_signin(&app_handle).await {
                            Ok(_) => break,
                            Err(_) => {
                                consecutive_failures += 1;
                                if consecutive_failures >= 5 {
                                    break;
                                }
                            }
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
        let domain = c.domain().unwrap_or(".youtube.com").to_string();
        if name.is_empty()
            || out.iter().any(|existing: &YtmCookie| {
                existing.name == name && existing.domain.eq_ignore_ascii_case(&domain)
            })
        {
            continue;
        }
        out.push(YtmCookie {
            name,
            value,
            domain,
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

    let win_clone = win.clone();
    let cookies = tokio::task::spawn_blocking(move || collect_webview_cookies(&win_clone))
        .await
        .map_err(|e| AppError::Window(format!("cookie read task failed: {e}")))??;
    if !is_signed_in_cookies(&cookies) {
        return Err(AppError::InvalidInput(
            "Sign-in is not finished yet — complete login in the Google window first".into(),
        ));
    }

    let db = app.state::<Database>();
    let ytm = app.state::<YtMusicService>();
    let status = ytm.verify_and_save_cookies(&db, cookies).await?;
    if let Some(buf) = app.try_state::<crate::media_protocol::AudioBufferCache>() {
        buf.clear().await;
    }
    if status.is_premium {
        if let Some(disk_cache) = app.try_state::<crate::audio_cache::DiskAudioCache>() {
            disk_cache.purge_non_premium_best().await;
        }
    }

    let _ = app.emit("neiro:ytm-account", &status);
    let _ = win.close();
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::signin_url;

    #[test]
    fn signin_url_targets_interactive_youtube_service_login() {
        let url = signin_url();
        assert_eq!(url.scheme(), "https");
        assert_eq!(url.host_str(), Some("accounts.google.com"));
        assert_eq!(url.path(), "/ServiceLogin");

        let params: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(params.get("service").map(String::as_str), Some("youtube"));
        assert!(!params.contains_key("passive"));
        assert!(params
            .get("continue")
            .is_some_and(|c| c.contains("music.youtube.com")));
    }
}
