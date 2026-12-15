use std::collections::HashMap;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use chrono::Utc;
use sha1::{Digest, Sha1};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::models::YtmCookie;

pub const ORIGIN: &str = "https://music.youtube.com";
pub const DPAPI_PREFIX: &str = "dpapi:v1:";

pub fn protect_secret(plaintext: &[u8]) -> AppResult<Vec<u8>> {
    #[cfg(target_os = "windows")]
    {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{
            CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        };

        let mut in_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(plaintext.len())
                .map_err(|_| AppError::InvalidInput("secret too large for DPAPI".into()))?,
            pbData: if plaintext.is_empty() {
                null_mut()
            } else {
                plaintext.as_ptr() as *mut u8
            },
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

        let encrypted =
            unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) }
                .to_vec();
        unsafe {
            LocalFree(out_blob.pbData as *mut _);
        }

        let encoded = base64::engine::general_purpose::STANDARD.encode(encrypted);
        let mut out = Vec::with_capacity(DPAPI_PREFIX.len() + encoded.len());
        out.extend_from_slice(DPAPI_PREFIX.as_bytes());
        out.extend_from_slice(encoded.as_bytes());
        Ok(out)
    }

    #[cfg(not(target_os = "windows"))]
    {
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
        let encrypted = base64::engine::general_purpose::STANDARD
            .decode(raw_b64)
            .map_err(|e| AppError::Internal(format!("invalid DPAPI base64 payload: {e}")))?;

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

        let plaintext =
            unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) }
                .to_vec();
        unsafe {
            LocalFree(out_blob.pbData as *mut _);
        }
        Ok(plaintext)
    }

    #[cfg(not(target_os = "windows"))]
    {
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

pub fn compute_sapisidhash(cookies: &[YtmCookie], origin: &str) -> Option<String> {
    let ts = Utc::now().timestamp();
    let sapisid = cookies
        .iter()
        .find(|c| c.name == "SAPISID" && !c.value.is_empty())
        .map(|c| c.value.as_str());
    let p3 = cookies
        .iter()
        .find(|c| c.name == "__Secure-3PAPISID" && !c.value.is_empty())
        .map(|c| c.value.as_str());
    let p1 = cookies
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
    let mut dedup: HashMap<&str, &str> = HashMap::new();
    for c in cookies {
        if !c.name.is_empty() {
            dedup.insert(c.name.as_str(), c.value.as_str());
        }
    }
    let mut pairs: Vec<String> = dedup.into_iter().map(|(k, v)| format!("{k}={v}")).collect();
    pairs.sort();
    pairs.join("; ")
}

pub fn is_signed_in_cookies(cookies: &[YtmCookie]) -> bool {
    cookies.iter().any(|c| {
        (c.name == "__Secure-3PAPISID" || c.name == "SAPISID")
            && !c.value.trim().is_empty()
            && (c.domain.contains("youtube.com") || c.domain.is_empty())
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
        return out;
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
    out
}

pub fn to_netscape_cookies(cookies: &[YtmCookie]) -> String {
    let mut out = String::from("# Netscape HTTP Cookie File\n");
    for c in cookies {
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

pub struct TempCookieFile {
    path: PathBuf,
}

impl TempCookieFile {
    pub fn write(cookies: &[YtmCookie]) -> AppResult<Self> {
        let path = std::env::temp_dir().join(format!("neiro-ck-{}.txt", Uuid::new_v4()));
        std::fs::write(&path, to_netscape_cookies(cookies))?;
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
}
