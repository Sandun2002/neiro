use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use chrono::Utc;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager};

use crate::error::{AppError, AppResult};
use crate::models::ToolsUpdateResult;
use crate::ytmusic::YtMusicService;

static MANAGED_BIN_DIR: OnceLock<PathBuf> = OnceLock::new();

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const CHECK_INTERVAL_MS: i64 = 24 * 3600 * 1000;

#[derive(Default)]
pub struct ToolsUpdateLock(pub tokio::sync::Mutex<()>);

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ToolsMeta {
    #[serde(default)]
    last_checked_ms: i64,
    #[serde(default)]
    ytdlp_version: Option<String>,
    #[serde(default)]
    ffmpeg_version: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}

pub fn init_bin_dir(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let _ = MANAGED_BIN_DIR.set(dir);
}

fn ytdlp_filename() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "yt-dlp.exe"
    }
    #[cfg(not(target_os = "windows"))]
    {
        "yt-dlp"
    }
}

fn ffmpeg_filename() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "ffmpeg.exe"
    }
    #[cfg(not(target_os = "windows"))]
    {
        "ffmpeg"
    }
}

pub fn ytdlp_binary_in(dir: &Path) -> PathBuf {
    let candidate = dir.join(ytdlp_filename());
    if candidate.is_file() {
        candidate
    } else {
        PathBuf::from("yt-dlp")
    }
}

pub fn ffmpeg_binary_in(dir: &Path) -> PathBuf {
    let candidate = dir.join(ffmpeg_filename());
    if candidate.is_file() {
        candidate
    } else {
        PathBuf::from("ffmpeg")
    }
}

pub fn ytdlp_binary() -> PathBuf {
    MANAGED_BIN_DIR
        .get()
        .map(|d| ytdlp_binary_in(d))
        .unwrap_or_else(|| PathBuf::from("yt-dlp"))
}

pub fn ffmpeg_binary() -> PathBuf {
    MANAGED_BIN_DIR
        .get()
        .map(|d| ffmpeg_binary_in(d))
        .unwrap_or_else(|| PathBuf::from("ffmpeg"))
}

pub fn is_managed_binary(path: &Path) -> bool {
    MANAGED_BIN_DIR
        .get()
        .is_some_and(|dir| path.starts_with(dir))
}

pub fn normalize_version_tag(raw: &str) -> String {
    let mut s = raw.trim();
    if let Some(rest) = s.strip_prefix("ffmpeg version ") {
        s = rest.trim_start();
    } else if let Some(rest) = s.strip_prefix("FFmpeg version ") {
        s = rest.trim_start();
    }
    let token = s.split_whitespace().next().unwrap_or("");
    let token = token.trim_start_matches(['v', 'V']);
    for marker in ["-essentials", "-full", "-shared", "-static"] {
        if let Some((prefix, _)) = token.split_once(marker) {
            return prefix.to_string();
        }
    }
    token.to_string()
}

pub fn parse_sha256_for_asset(sums_text: &str, asset_name: &str) -> Option<String> {
    for line in sums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(raw_name) = parts.next() else {
            continue;
        };
        let clean_name = raw_name.trim_start_matches('*').trim_start_matches("./");
        if clean_name == asset_name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn parse_standalone_sha256(text: &str) -> Option<String> {
    let token = text.split_whitespace().next()?;
    if token.len() == 64 && token.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(token.to_ascii_lowercase())
    } else {
        None
    }
}

fn extract_asset_digest_sha256(asset: &GitHubAsset) -> Option<String> {
    let digest = asset.digest.as_deref()?;
    let hex = digest
        .strip_prefix("sha256:")
        .or_else(|| digest.strip_prefix("SHA256:"))?;
    if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

async fn resolve_asset_expected_sha256(
    client: &Client,
    release: &GitHubRelease,
    asset: &GitHubAsset,
) -> AppResult<String> {
    if let Some(digest_hash) = extract_asset_digest_sha256(asset) {
        return Ok(digest_hash);
    }

    let standalone_name = format!("{}.sha256", asset.name);
    if let Some(sha_asset) = release.assets.iter().find(|a| a.name == standalone_name) {
        let resp = client
            .get(&sha_asset.browser_download_url)
            .send()
            .await
            .map_err(|e| AppError::Internal(format!("Failed to fetch {standalone_name}: {e}")))?;
        if !resp.status().is_success() {
            return Err(AppError::Internal(format!(
                "{standalone_name} HTTP {}",
                resp.status()
            )));
        }
        let text = resp
            .text()
            .await
            .map_err(|e| AppError::Internal(format!("Failed to read {standalone_name}: {e}")))?;
        return parse_standalone_sha256(&text).ok_or_else(|| {
            AppError::Internal(format!("Invalid SHA-256 format in {standalone_name}"))
        });
    }

    if let Some(sums_asset) = release
        .assets
        .iter()
        .find(|a| a.name == "SHA2-256SUMS" || a.name == "SHA256SUMS")
    {
        let resp = client
            .get(&sums_asset.browser_download_url)
            .send()
            .await
            .map_err(|e| AppError::Internal(format!("Failed to fetch {}: {e}", sums_asset.name)))?;
        if !resp.status().is_success() {
            return Err(AppError::Internal(format!(
                "{} HTTP {}",
                sums_asset.name,
                resp.status()
            )));
        }
        let sums_text = resp
            .text()
            .await
            .map_err(|e| AppError::Internal(format!("Failed to read {}: {e}", sums_asset.name)))?;
        return parse_sha256_for_asset(&sums_text, &asset.name).ok_or_else(|| {
            AppError::Internal(format!(
                "SHA-256 entry missing for {} in {}",
                asset.name, sums_asset.name
            ))
        });
    }

    Err(AppError::Internal(format!(
        "No SHA-256 checksum available for release asset {}",
        asset.name
    )))
}

async fn probe_binary_version(bin: &Path, arg: &str) -> Option<String> {
    let mut cmd = tokio::process::Command::new(bin);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.arg(arg);

    match tokio::time::timeout(Duration::from_secs(3), cmd.output()).await {
        Ok(Ok(out)) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            stdout
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(str::to_string)
        }
        _ => None,
    }
}

fn atomic_swap(tmp: &Path, target: &Path) -> std::io::Result<()> {
    let bak = target.with_extension("bak");
    if bak.exists() {
        let _ = std::fs::remove_file(&bak);
    }
    if target.exists() {
        std::fs::rename(target, &bak)?;
        if let Err(err) = std::fs::rename(tmp, target) {
            let _ = std::fs::rename(&bak, target);
            return Err(err);
        }
        let _ = std::fs::remove_file(&bak);
    } else {
        std::fs::rename(tmp, target)?;
    }
    Ok(())
}

fn read_meta(bin_dir: &Path) -> ToolsMeta {
    let path = bin_dir.join("tools-meta.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<ToolsMeta>(&s).ok())
        .unwrap_or_default()
}

fn write_meta(bin_dir: &Path, meta: &ToolsMeta) -> std::io::Result<()> {
    let path = bin_dir.join("tools-meta.json");
    let tmp = bin_dir.join("tools-meta.json.tmp");
    let payload = serde_json::to_string_pretty(meta)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    std::fs::write(&tmp, payload)?;
    atomic_swap(&tmp, &path)
}

async fn fetch_latest_release(client: &Client, repo: &str) -> AppResult<GitHubRelease> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("GitHub API request failed ({repo}): {e}")))?;

    if !resp.status().is_success() {
        return Err(AppError::Internal(format!(
            "GitHub API HTTP {} for {repo}",
            resp.status()
        )));
    }

    resp.json::<GitHubRelease>()
        .await
        .map_err(|e| AppError::Internal(format!("Invalid GitHub release JSON ({repo}): {e}")))
}

#[cfg(unix)]
fn set_executable_permissions(path: &Path) -> AppResult<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = std::fs::metadata(path)?.permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms)?;
    Ok(())
}

async fn update_ytdlp(
    client: &Client,
    bin_dir: &Path,
    force: bool,
) -> AppResult<(bool, Option<String>, String)> {
    let release = fetch_latest_release(client, "yt-dlp/yt-dlp").await?;
    let latest_tag = normalize_version_tag(&release.tag_name);

    let current_bin = ytdlp_binary_in(bin_dir);
    let target_path = bin_dir.join(ytdlp_filename());
    let current_ver = probe_binary_version(&current_bin, "--version").await;
    let current_norm = current_ver.as_deref().map(normalize_version_tag);

    if current_norm.as_deref() == Some(latest_tag.as_str()) && (!force || target_path.is_file()) {
        return Ok((false, Some(latest_tag), "Up to date".to_string()));
    }

    #[cfg(target_os = "windows")]
    let asset_name = "yt-dlp.exe";
    #[cfg(target_os = "macos")]
    let asset_name = "yt-dlp_macos";
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let asset_name = "yt-dlp_linux";

    let asset = release
        .assets
        .iter()
        .find(|a| a.name == asset_name)
        .ok_or_else(|| {
            AppError::NotFound(format!("Release asset {asset_name} not found for yt-dlp"))
        })?;

    let resp = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("yt-dlp download failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Internal(format!(
            "yt-dlp download HTTP {}",
            resp.status()
        )));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| AppError::Internal(format!("yt-dlp download read failed: {e}")))?;

    let tmp_path = bin_dir.join("yt-dlp.tmp");
    tokio::fs::write(&tmp_path, &bytes).await?;

    let Some(sums_asset) = release.assets.iter().find(|a| a.name == "SHA2-256SUMS") else {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(AppError::Internal(
            "SHA2-256SUMS asset missing for yt-dlp release (refusing unverified binary)".to_string(),
        ));
    };
    let sums_resp = client
        .get(&sums_asset.browser_download_url)
        .send()
        .await
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp_path);
            AppError::Internal(format!("Failed to fetch SHA2-256SUMS: {e}"))
        })?;
    if !sums_resp.status().is_success() {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(AppError::Internal(format!(
            "SHA2-256SUMS HTTP {}",
            sums_resp.status()
        )));
    }
    let sums_text = sums_resp.text().await.map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        AppError::Internal(format!("Failed to read SHA2-256SUMS: {e}"))
    })?;
    let Some(expected) = parse_sha256_for_asset(&sums_text, asset_name) else {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(AppError::Internal(format!(
            "SHA-256 entry missing for {asset_name}"
        )));
    };
    let actual = format!("{:x}", Sha256::digest(&bytes));
    if actual != expected {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(AppError::Internal(format!(
            "SHA-256 mismatch for {asset_name}"
        )));
    }

    #[cfg(unix)]
    if let Err(e) = set_executable_permissions(&tmp_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }

    let Some(verified_ver) = probe_binary_version(&tmp_path, "--version").await else {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(AppError::Internal(
            "Downloaded yt-dlp binary failed --version smoke test".to_string(),
        ));
    };

    if let Err(e) = atomic_swap(&tmp_path, &target_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(AppError::Internal(format!(
            "Failed to install yt-dlp binary: {e}"
        )));
    }

    let norm = normalize_version_tag(&verified_ver);
    Ok((true, Some(norm.clone()), format!("Updated to {norm}")))
}

#[cfg(not(target_os = "windows"))]
async fn update_ffmpeg(
    _client: &Client,
    bin_dir: &Path,
    _meta: &ToolsMeta,
    _force: bool,
) -> AppResult<(bool, Option<String>, String)> {
    let ver = probe_binary_version(&ffmpeg_binary_in(bin_dir), "-version")
        .await
        .map(|v| normalize_version_tag(&v));
    Ok((false, ver, "Managed via system package manager".to_string()))
}

#[cfg(target_os = "windows")]
async fn update_ffmpeg(
    client: &Client,
    bin_dir: &Path,
    meta: &ToolsMeta,
    force: bool,
) -> AppResult<(bool, Option<String>, String)> {
    let release = fetch_latest_release(client, "GyanD/codexffmpeg").await?;
    let latest_tag = normalize_version_tag(&release.tag_name);

    let current_bin = ffmpeg_binary_in(bin_dir);
    let target_path = bin_dir.join(ffmpeg_filename());
    let current_ver = probe_binary_version(&current_bin, "-version").await;
    let current_norm = current_ver.as_deref().map(normalize_version_tag);
    let meta_norm = meta.ffmpeg_version.as_deref().map(normalize_version_tag);

    let matches_version = current_norm.as_deref() == Some(latest_tag.as_str())
        || (target_path.is_file() && meta_norm.as_deref() == Some(latest_tag.as_str()));

    if matches_version && (!force || target_path.is_file()) {
        return Ok((false, Some(latest_tag), "Up to date".to_string()));
    }

    let asset = release
        .assets
        .iter()
        .find(|a| a.name.starts_with("ffmpeg-") && a.name.ends_with("-essentials_build.zip"))
        .ok_or_else(|| {
            AppError::NotFound("essentials_build.zip asset not found for ffmpeg".to_string())
        })?;

    let resp = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("ffmpeg download failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Internal(format!(
            "ffmpeg download HTTP {}",
            resp.status()
        )));
    }
    let zip_bytes = resp
        .bytes()
        .await
        .map_err(|e| AppError::Internal(format!("ffmpeg download read failed: {e}")))?;

    let expected_sha = resolve_asset_expected_sha256(client, &release, asset).await?;
    let actual_sha = format!("{:x}", Sha256::digest(&zip_bytes));
    if actual_sha != expected_sha {
        return Err(AppError::Internal(format!(
            "SHA-256 mismatch for {}",
            asset.name
        )));
    }

    let zip_tmp = bin_dir.join("ffmpeg.zip.tmp");
    let exe_tmp = bin_dir.join("ffmpeg.exe.tmp");
    tokio::fs::write(&zip_tmp, &zip_bytes).await?;

    let zip_tmp_clone = zip_tmp.clone();
    let exe_tmp_clone = exe_tmp.clone();
    let extract_res = tokio::task::spawn_blocking(move || -> AppResult<()> {
        let zip_file = File::open(&zip_tmp_clone)?;
        let mut archive = zip::ZipArchive::new(zip_file)
            .map_err(|e| AppError::Internal(format!("Invalid ffmpeg zip archive: {e}")))?;

        let mut found = false;
        for idx in 0..archive.len() {
            let mut entry = archive
                .by_index(idx)
                .map_err(|e| AppError::Internal(format!("Zip entry read failed: {e}")))?;
            if !entry.is_file() {
                continue;
            }
            let name = entry.name().replace('\\', "/");
            if name.ends_with("/bin/ffmpeg.exe") || name.eq_ignore_ascii_case("ffmpeg.exe") {
                let mut out_file = File::create(&exe_tmp_clone)?;
                std::io::copy(&mut entry, &mut out_file)?;
                found = true;
                break;
            }
        }
        if !found {
            return Err(AppError::NotFound(
                "ffmpeg.exe not found inside release archive".to_string(),
            ));
        }
        Ok(())
    })
    .await
    .map_err(|e| AppError::Internal(format!("ffmpeg extraction task failed: {e}")))?;

    let _ = tokio::fs::remove_file(&zip_tmp).await;
    if let Err(e) = extract_res {
        let _ = tokio::fs::remove_file(&exe_tmp).await;
        return Err(e);
    }

    let Some(verified_ver) = probe_binary_version(&exe_tmp, "-version").await else {
        let _ = tokio::fs::remove_file(&exe_tmp).await;
        return Err(AppError::Internal(
            "Extracted ffmpeg binary failed -version smoke test".to_string(),
        ));
    };

    if let Err(e) = atomic_swap(&exe_tmp, &target_path) {
        let _ = tokio::fs::remove_file(&exe_tmp).await;
        return Err(AppError::Internal(format!(
            "Failed to install ffmpeg binary: {e}"
        )));
    }

    let ver_norm = Some(normalize_version_tag(&verified_ver)).filter(|s| !s.is_empty());
    let final_ver = ver_norm.unwrap_or(latest_tag);
    Ok((
        true,
        Some(final_ver.clone()),
        format!("Updated to {final_ver}"),
    ))
}

pub async fn check_and_update_tools(app: &AppHandle, force: bool) -> AppResult<ToolsUpdateResult> {
    let bin_dir = MANAGED_BIN_DIR
        .get()
        .cloned()
        .ok_or_else(|| AppError::Internal("Managed tools directory not initialized".into()))?;

    let lock_state = app.try_state::<ToolsUpdateLock>();
    let _guard = match lock_state {
        Some(ref lock) => Some(lock.0.lock().await),
        None => None,
    };

    let mut meta = read_meta(&bin_dir);
    let now = Utc::now().timestamp_millis();
    if !force && meta.last_checked_ms > 0 && now.saturating_sub(meta.last_checked_ms) < CHECK_INTERVAL_MS
    {
        return Ok(ToolsUpdateResult {
            ytdlp_updated: false,
            ytdlp_version: meta.ytdlp_version,
            ytdlp_message: "Up to date (checked recently)".to_string(),
            ffmpeg_updated: false,
            ffmpeg_version: meta.ffmpeg_version,
            ffmpeg_message: "Up to date (checked recently)".to_string(),
        });
    }

    let client = Client::builder()
        .user_agent(format!("Neiro/{}", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| AppError::Internal(format!("HTTP client init failed: {e}")))?;

    let ytdlp_res = update_ytdlp(&client, &bin_dir, force).await;
    let ffmpeg_res = update_ffmpeg(&client, &bin_dir, &meta, force).await;

    let any_ok = ytdlp_res.is_ok() || ffmpeg_res.is_ok();

    let (ytdlp_updated, ytdlp_version, ytdlp_message) = match ytdlp_res {
        Ok(val) => val,
        Err(e) => (false, meta.ytdlp_version.clone(), format!("Error: {e}")),
    };

    let (ffmpeg_updated, ffmpeg_version, ffmpeg_message) = match ffmpeg_res {
        Ok(val) => val,
        Err(e) => (false, meta.ffmpeg_version.clone(), format!("Error: {e}")),
    };

    if any_ok {
        meta.last_checked_ms = now;
    }
    if let Some(ref v) = ytdlp_version {
        meta.ytdlp_version = Some(v.clone());
    }
    if let Some(ref v) = ffmpeg_version {
        meta.ffmpeg_version = Some(v.clone());
    }
    let _ = write_meta(&bin_dir, &meta);

    let result = ToolsUpdateResult {
        ytdlp_updated,
        ytdlp_version,
        ytdlp_message,
        ffmpeg_updated,
        ffmpeg_version,
        ffmpeg_message,
    };

    if result.ytdlp_updated || result.ffmpeg_updated {
        if let Some(ytm) = app.try_state::<YtMusicService>() {
            ytm.stream_cache.clear().await;
        }
        let _ = app.emit("neiro:tools-updated", &result);
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_sha256sums_matches_exact_asset_name() {
        let sums = "\
d3b07384d113edec49eaa6238ad5ff0000000000000000000000000000000001  yt-dlp
e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  yt-dlp.exe
abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789 *yt-dlp_linux
";
        assert_eq!(
            parse_sha256_for_asset(sums, "yt-dlp.exe").as_deref(),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
        assert_eq!(
            parse_sha256_for_asset(sums, "yt-dlp_linux").as_deref(),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
        );
        assert!(parse_sha256_for_asset(sums, "yt-dlp.exe.sig").is_none());
        assert!(parse_sha256_for_asset("not_a_valid_hash  yt-dlp.exe\n", "yt-dlp.exe").is_none());
    }

    #[test]
    fn managed_binary_prefers_existing_file_over_path() {
        let unique = format!(
            "neiro-tools-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(1)
        );
        let dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&dir).expect("create test bin dir");

        assert_eq!(ytdlp_binary_in(&dir), PathBuf::from("yt-dlp"));
        assert_eq!(ffmpeg_binary_in(&dir), PathBuf::from("ffmpeg"));

        let managed_ytdlp = dir.join(ytdlp_filename());
        std::fs::write(&managed_ytdlp, b"stub").expect("write stub binary");
        assert_eq!(ytdlp_binary_in(&dir), managed_ytdlp);

        let managed_ffmpeg = dir.join(ffmpeg_filename());
        std::fs::write(&managed_ffmpeg, b"stub").expect("write stub ffmpeg");
        assert_eq!(ffmpeg_binary_in(&dir), managed_ffmpeg);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn version_normalization_compares_tags_accurately() {
        assert_eq!(normalize_version_tag("v2026.06.19"), "2026.06.19");
        assert_eq!(normalize_version_tag("2026.06.19"), "2026.06.19");
        assert_eq!(
            normalize_version_tag(
                "ffmpeg version 7.1.1-essentials_build-www.gyan.dev Copyright (c) 2000-2025"
            ),
            "7.1.1"
        );
        assert_eq!(normalize_version_tag("7.1.1"), "7.1.1");
    }

    #[test]
    fn parses_standalone_sha256_and_github_digest() {
        let h = "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd";
        assert_eq!(parse_standalone_sha256(h).as_deref(), Some(h));
        assert_eq!(
            parse_standalone_sha256(&format!("{h}  ffmpeg.zip\n")).as_deref(),
            Some(h)
        );
        assert!(parse_standalone_sha256("invalid").is_none());

        let asset = GitHubAsset {
            name: "ffmpeg-essentials.zip".to_string(),
            browser_download_url: "https://example.invalid/ffmpeg.zip".to_string(),
            digest: Some(format!("sha256:{h}")),
        };
        assert_eq!(extract_asset_digest_sha256(&asset).as_deref(), Some(h));
    }
}
