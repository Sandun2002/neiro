use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use base64::Engine as _;
use chrono::Utc;
use sha1::{Digest, Sha1};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::models::YtmCookie;

pub const ORIGIN: &str = "https://music.youtube.com";
pub const DPAPI_PREFIX: &str = "dpapi:v1:";

static COOKIE_TEMP_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn protect_secret(plaintext: &[u8]) -> AppResult<Vec<u8>> {
    #[cfg(target_os = "windows")]
    {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{
            CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        };

        if plaintext.is_empty() {
            return Ok(DPAPI_PREFIX.as_bytes().to_vec());
        }

        let mut in_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(plaintext.len())
                .map_err(|_| AppError::InvalidInput("secret too large for DPAPI".into()))?,
            pbData: plaintext.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };

        let ok = unsafe {
            CryptProtectData(
                &mut in_blob,
                null(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 {
            return Err(AppError::Internal(format!(
                "DPAPI CryptProtectData failed: {}",
                std::io::Error::last_os_error()
            )));
        }

        let encrypted = if out_blob.cbData == 0 || out_blob.pbData.is_null() {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) }.to_vec()
        };
        if !out_blob.pbData.is_null() {
            unsafe {
                LocalFree(out_blob.pbData as *mut _);
            }
        }

        let encoded = base64::engine::general_purpose::STANDARD.encode(encrypted);
        let mut out = Vec::with_capacity(DPAPI_PREFIX.len() + encoded.len());
        out.extend_from_slice(DPAPI_PREFIX.as_bytes());
        out.extend_from_slice(encoded.as_bytes());
        Ok(out)
    }

    #[cfg(not(target_os = "windows"))]
    {
        // Non-Windows targets currently lack DPAPI/keyring encryption; warn explicitly.
        eprintln!(
            "[neiro][security] warning: protect_secret is storing cookies unencrypted on non-Windows target"
        );
        Ok(plaintext.to_vec())
    }
}

pub fn unprotect_secret(blob: &[u8]) -> AppResult<Vec<u8>> {
    #[cfg(target_os = "windows")]
    {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{
            CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        };

        let raw_b64 = blob
            .strip_prefix(DPAPI_PREFIX.as_bytes())
            .ok_or_else(|| AppError::InvalidInput("missing dpapi:v1: prefix".into()))?;
        if raw_b64.is_empty() {
            return Ok(Vec::new());
        }
        let encrypted = base64::engine::general_purpose::STANDARD
            .decode(raw_b64)
            .map_err(|e| AppError::Internal(format!("invalid DPAPI base64 payload: {e}")))?;
        if encrypted.is_empty() {
            return Ok(Vec::new());
        }

        let mut in_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(encrypted.len())
                .map_err(|_| AppError::InvalidInput("encrypted secret too large".into()))?,
            pbData: if encrypted.is_empty() {
                null_mut()
            } else {
                encrypted.as_ptr() as *mut u8
            },
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };

        let ok = unsafe {
            CryptUnprotectData(
                &mut in_blob,
                null_mut(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 {
            return Err(AppError::Internal(format!(
                "DPAPI CryptUnprotectData failed: {}",
                std::io::Error::last_os_error()
            )));
        }

        let plaintext = if out_blob.cbData == 0 || out_blob.pbData.is_null() {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) }.to_vec()
        };
        if !out_blob.pbData.is_null() {
            unsafe {
                LocalFree(out_blob.pbData as *mut _);
            }
        }
        Ok(plaintext)
    }

    #[cfg(not(target_os = "windows"))]
    {
        eprintln!(
            "[neiro][security] warning: unprotect_secret is reading unencrypted cookies on non-Windows target"
        );
        Ok(blob.to_vec())
    }
}

fn sha1_hex(input: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(input.as_bytes());
    let bytes = hasher.finalize();
    let mut out = String::with_capacity(40);
    for b in bytes {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

fn domain_priority(domain: &str) -> Option<u8> {
    let host = domain.trim().trim_start_matches('.').to_ascii_lowercase();
    if host == "music.youtube.com" {
        Some(3)
    } else if host == "youtube.com" {
        Some(2)
    } else if host.ends_with(".youtube.com") {
        Some(1)
    } else {
        None
    }
}

pub fn filter_youtube_cookies(cookies: &[YtmCookie]) -> Vec<YtmCookie> {
    let now = Utc::now().timestamp();
    let mut out: Vec<YtmCookie> = Vec::new();
    let mut index_by_name_domain: HashMap<(String, String), usize> = HashMap::new();

    for cookie in cookies {
        let name = cookie.name.trim();
        if name.is_empty() {
            continue;
        }
        if domain_priority(&cookie.domain).is_none() {
            continue;
        }
        if let Some(exp) = cookie.expires {
            if exp > 0 && exp < now {
                continue;
            }
        }

        let domain = cookie.domain.trim().to_string();
        let normalized = YtmCookie {
            name: name.to_string(),
            value: cookie.value.clone(),
            domain: domain.clone(),
            path: if cookie.path.trim().is_empty() {
                "/".to_string()
            } else {
                cookie.path.trim().to_string()
            },
            secure: cookie.secure,
            expires: cookie.expires,
        };

        let key = (name.to_string(), domain.to_ascii_lowercase());
        if let Some(&idx) = index_by_name_domain.get(&key) {
            let is_older = matches!(
                (normalized.expires, out[idx].expires),
                (Some(new_exp), Some(cur_exp)) if new_exp < cur_exp
            );
            if !is_older {
                out[idx] = normalized;
            }
        } else {
            let idx = out.len();
            out.push(normalized);
            index_by_name_domain.insert(key, idx);
        }
    }

    out
}

pub fn normalize_youtube_cookies(cookies: &[YtmCookie]) -> Vec<YtmCookie> {
    let now = Utc::now().timestamp();
    let mut out: Vec<YtmCookie> = Vec::new();
    let mut index_by_name: HashMap<String, (usize, u8)> = HashMap::new();

    for cookie in cookies {
        let name = cookie.name.trim();
        if name.is_empty() {
            continue;
        }
        let Some(rank) = domain_priority(&cookie.domain) else {
            continue;
        };
        if let Some(exp) = cookie.expires {
            if exp > 0 && exp < now {
                continue;
            }
        }

        let normalized = YtmCookie {
            name: name.to_string(),
            value: cookie.value.clone(),
            domain: cookie.domain.trim().to_string(),
            path: if cookie.path.trim().is_empty() {
                "/".to_string()
            } else {
                cookie.path.trim().to_string()
            },
            secure: cookie.secure,
            expires: cookie.expires,
        };

        if let Some(&(idx, cur_rank)) = index_by_name.get(name) {
            if rank > cur_rank {
                out[idx] = normalized;
                index_by_name.insert(name.to_string(), (idx, rank));
            } else if rank == cur_rank {
                let is_older = matches!(
                    (normalized.expires, out[idx].expires),
                    (Some(new_exp), Some(cur_exp)) if new_exp < cur_exp
                );
                if !is_older {
                    out[idx] = normalized;
                }
            }
        } else {
            let idx = out.len();
            out.push(normalized);
            index_by_name.insert(name.to_string(), (idx, rank));
        }
    }

    out
}

pub fn compute_sapisidhash(cookies: &[YtmCookie], origin: &str) -> Option<String> {
    let normalized = normalize_youtube_cookies(cookies);
    let ts = Utc::now().timestamp();
    let sapisid = normalized
        .iter()
        .find(|c| c.name == "SAPISID" && !c.value.is_empty())
        .map(|c| c.value.as_str());
    let p3 = normalized
        .iter()
        .find(|c| c.name == "__Secure-3PAPISID" && !c.value.is_empty())
        .map(|c| c.value.as_str());
    let p1 = normalized
        .iter()
        .find(|c| c.name == "__Secure-1PAPISID" && !c.value.is_empty())
        .map(|c| c.value.as_str());

    let mut parts = Vec::new();
    if let Some(val) = sapisid.or(p3) {
        parts.push(format!("SAPISIDHASH {ts}_{}", sha1_hex(&format!("{ts} {val} {origin}"))));
    }
    if let Some(val) = p1 {
        parts.push(format!("SAPISID1PHASH {ts}_{}", sha1_hex(&format!("{ts} {val} {origin}"))));
    }
    if let Some(val) = p3 {
        parts.push(format!("SAPISID3PHASH {ts}_{}", sha1_hex(&format!("{ts} {val} {origin}"))));
    }

    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" "))
    }
}

pub fn cookie_header(cookies: &[YtmCookie]) -> String {
    let normalized = normalize_youtube_cookies(cookies);
    let mut pairs: Vec<String> = normalized
        .into_iter()
        .map(|c| format!("{}={}", c.name, c.value))
        .collect();
    pairs.sort();
    pairs.join("; ")
}

pub fn is_signed_in_cookies(cookies: &[YtmCookie]) -> bool {
    normalize_youtube_cookies(cookies).iter().any(|c| {
        (c.name == "__Secure-3PAPISID" || c.name == "SAPISID") && !c.value.trim().is_empty()
    })
}

pub fn parse_cookies_input(raw: &str) -> Vec<YtmCookie> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    if trimmed.contains('\t') {
        let mut out = Vec::new();
        for line in trimmed.lines() {
            let mut l = line.trim();
            if l.is_empty() {
                continue;
            }
            if let Some(rest) = l.strip_prefix("#HttpOnly_") {
                l = rest;
            } else if l.starts_with('#') {
                continue;
            }
            let cols: Vec<&str> = l.split('\t').collect();
            if cols.len() < 7 {
                continue;
            }
            let domain = cols[0].trim();
            let path = cols[2].trim();
            let secure = cols[3].trim().eq_ignore_ascii_case("true");
            let expires = cols[4].trim().parse::<i64>().ok().filter(|&v| v > 0);
            let name = cols[5].trim();
            let value = cols[6].trim();
            if !name.is_empty() {
                out.push(YtmCookie {
                    name: name.to_string(),
                    value: value.to_string(),
                    domain: if domain.is_empty() {
                        ".youtube.com".to_string()
                    } else {
                        domain.to_string()
                    },
                    path: if path.is_empty() {
                        "/".to_string()
                    } else {
                        path.to_string()
                    },
                    secure,
                    expires,
                });
            }
        }
        return filter_youtube_cookies(&out);
    }

    // Raw Cookie header format: "NAME=VALUE; NAME2=VALUE2"
    let header_body = trimmed
        .strip_prefix("Cookie:")
        .or_else(|| trimmed.strip_prefix("cookie:"))
        .unwrap_or(trimmed);

    let mut out = Vec::new();
    for pair in header_body.split(';') {
        let item = pair.trim();
        let Some((name, value)) = item.split_once('=') else {
            continue;
        };
        let clean_name = name.trim();
        let clean_value = value.trim();
        if !clean_name.is_empty() {
            out.push(YtmCookie {
                name: clean_name.to_string(),
                value: clean_value.to_string(),
                domain: ".youtube.com".to_string(),
                path: "/".to_string(),
                secure: true,
                expires: None,
            });
        }
    }
    filter_youtube_cookies(&out)
}

pub fn to_netscape_cookies(cookies: &[YtmCookie]) -> String {
    let filtered = filter_youtube_cookies(cookies);
    let mut out = String::from("# Netscape HTTP Cookie File\n");
    for c in &filtered {
        if c.name.is_empty() {
            continue;
        }
        let domain = if c.domain.is_empty() {
            ".youtube.com"
        } else {
            c.domain.as_str()
        };
        let include_subdomains = if domain.starts_with('.') { "TRUE" } else { "FALSE" };
        let path = if c.path.is_empty() { "/" } else { c.path.as_str() };
        let secure = if c.secure { "TRUE" } else { "FALSE" };
        let expires = c.expires.unwrap_or(0).max(0);
        out.push_str(&format!(
            "{domain}\t{include_subdomains}\t{path}\t{secure}\t{expires}\t{}\t{}\n",
            c.name, c.value
        ));
    }
    out
}

pub fn init_temp_cookie_dir(dir: &Path) {
    let _ = ensure_private_dir(dir);
    cleanup_cookie_files_in(dir);
    cleanup_cookie_files_in(&std::env::temp_dir());
    let _ = COOKIE_TEMP_DIR.set(dir.to_path_buf());
}

fn ensure_private_dir(dir: &Path) -> AppResult<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

fn cleanup_cookie_files_in(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_cookie_tmp = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("neiro-ck-") && n.ends_with(".txt"));
        if is_cookie_tmp {
            let _ = std::fs::remove_file(&path);
        }
    }
}

pub struct TempCookieFile {
    path: PathBuf,
}

impl TempCookieFile {
    pub fn write(cookies: &[YtmCookie]) -> AppResult<Self> {
        let dir = COOKIE_TEMP_DIR
            .get()
            .cloned()
            .unwrap_or_else(|| std::env::temp_dir().join("neiro-tmp"));
        Self::write_in(&dir, cookies)
    }

    pub fn write_in(dir: &Path, cookies: &[YtmCookie]) -> AppResult<Self> {
        use std::io::Write;
        ensure_private_dir(dir)?;
        let path = dir.join(format!("neiro-ck-{}.txt", Uuid::new_v4()));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&path)?;
        file.write_all(to_netscape_cookies(cookies).as_bytes())?;
        file.flush()?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempCookieFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_sapisidhash_headers() {
        let cookies = vec![
            YtmCookie {
                name: "SAPISID".into(),
                value: "abc123".into(),
                domain: ".youtube.com".into(),
                path: "/".into(),
                secure: true,
                expires: None,
            },
            YtmCookie {
                name: "__Secure-3PAPISID".into(),
                value: "xyz789".into(),
                domain: ".youtube.com".into(),
                path: "/".into(),
                secure: true,
                expires: None,
            },
        ];
        let header = compute_sapisidhash(&cookies, ORIGIN).expect("hash");
        assert!(header.contains("SAPISIDHASH "));
        assert!(header.contains("SAPISID3PHASH "));
        assert!(is_signed_in_cookies(&cookies));
    }

    #[test]
    fn parses_netscape_with_httponly_and_raw_header() {
        let netscape = "\
# Netscape HTTP Cookie File
#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t1893456000\t__Secure-3PSID\tsecret1
.youtube.com\tTRUE\t/\tTRUE\t1893456000\t__Secure-3PAPISID\tsecret2
";
        let parsed = parse_cookies_input(netscape);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].domain, ".youtube.com");
        assert_eq!(parsed[1].name, "__Secure-3PAPISID");
        assert!(is_signed_in_cookies(&parsed));

        let exported = to_netscape_cookies(&parsed);
        assert!(exported.starts_with("# Netscape HTTP Cookie File\n"));
        assert!(exported.contains("__Secure-3PAPISID\tsecret2"));

        let raw = "Cookie: SAPISID=foo; SID=bar";
        let raw_parsed = parse_cookies_input(raw);
        assert_eq!(raw_parsed.len(), 2);
        assert!(is_signed_in_cookies(&raw_parsed));
    }

    #[test]
    fn protect_and_unprotect_secret_round_trip() {
        let payload = br#"[{"name":"SAPISID","value":"secret-cookie"}]"#;
        let protected = protect_secret(payload).expect("protect secret");
        #[cfg(target_os = "windows")]
        {
            assert!(protected.starts_with(DPAPI_PREFIX.as_bytes()));
            assert_ne!(protected.as_slice(), payload);
        }
        let restored = unprotect_secret(&protected).expect("unprotect secret");
        assert_eq!(restored, payload);
    }

    #[test]
    fn empty_secret_round_trip_without_ub() {
        let protected = protect_secret(&[]).expect("protect empty");
        let restored = unprotect_secret(&protected).expect("unprotect empty");
        assert!(restored.is_empty());
    }

    #[test]
    fn normalizes_youtube_cookies_and_aligns_headers() {
        let now = Utc::now().timestamp();
        let cookies = vec![
            YtmCookie {
                name: "SAPISID".into(),
                value: "expired_val".into(),
                domain: ".youtube.com".into(),
                path: "/".into(),
                secure: true,
                expires: Some(now - 3600),
            },
            YtmCookie {
                name: "SAPISID".into(),
                value: "youtube_root_val".into(),
                domain: ".youtube.com".into(),
                path: "/".into(),
                secure: true,
                expires: Some(now + 3600),
            },
            YtmCookie {
                name: "SAPISID".into(),
                value: "music_yt_val".into(),
                domain: "music.youtube.com".into(),
                path: "/".into(),
                secure: true,
                expires: Some(now + 3600),
            },
            YtmCookie {
                name: "NID".into(),
                value: "google_only".into(),
                domain: ".google.com".into(),
                path: "/".into(),
                secure: true,
                expires: None,
            },
        ];

        let normalized = normalize_youtube_cookies(&cookies);
        assert_eq!(normalized.len(), 1);
        assert_eq!(normalized[0].name, "SAPISID");
        assert_eq!(normalized[0].value, "music_yt_val");

        let hdr = cookie_header(&cookies);
        assert_eq!(hdr, "SAPISID=music_yt_val");

        let auth = compute_sapisidhash(&cookies, ORIGIN).expect("sapisidhash");
        let expected_part = auth.strip_prefix("SAPISIDHASH ").expect("prefix");
        let (ts_str, digest) = expected_part.split_once('_').expect("ts_digest");
        assert_eq!(digest, sha1_hex(&format!("{ts_str} music_yt_val {ORIGIN}")));
    }

    #[test]
    fn netscape_export_preserves_both_music_and_root_youtube_domains() {
        let now = Utc::now().timestamp();
        let netscape = format!(
            "# Netscape HTTP Cookie File\n\
             .youtube.com\tTRUE\t/\tTRUE\t{exp}\t__Secure-3PSID\troot_sid\n\
             music.youtube.com\tFALSE\t/\tTRUE\t{exp}\t__Secure-3PSID\tmusic_sid\n\
             .google.com\tTRUE\t/\tTRUE\t{exp}\tNID\tignored_google\n",
            exp = now + 3600
        );
        let parsed = parse_cookies_input(&netscape);
        assert_eq!(parsed.len(), 2);
        let exported = to_netscape_cookies(&parsed);
        assert!(exported.contains(".youtube.com\tTRUE\t/\tTRUE"));
        assert!(exported.contains("music.youtube.com\tFALSE\t/\tTRUE"));
        assert!(!exported.contains(".google.com"));
    }
}
