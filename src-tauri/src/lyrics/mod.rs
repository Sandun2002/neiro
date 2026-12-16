pub mod lrc;

use std::sync::OnceLock;

use chrono::Utc;
use regex::Regex;
use serde::Deserialize;

use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::{LyricsResult, Track};
use crate::ytmusic::innertube::InnerTubeClient;

const CACHE_TTL_MS: i64 = 30 * 24 * 3600 * 1000;
const LRCLIB_USER_AGENT: &str = concat!("Neiro/", env!("CARGO_PKG_VERSION"), " (https://neiro.dev)");

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrclibEntry {
    track_name: Option<String>,
    artist_name: Option<String>,
    duration: Option<f64>,
    instrumental: Option<bool>,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

fn feat_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\s*[(\[]\s*(feat\.?|ft\.?|featuring|with)\s[^)\]]*[)\]]")
            .expect("valid feat regex")
    })
}

fn noise_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\s*[(\[][^)\]]*(official|video|audio|lyrics?|visuali[sz]er|hd|4k|remaster(ed)?)[^)\]]*[)\]]",
        )
        .expect("valid noise regex")
    })
}

pub fn clean_title(raw: &str) -> String {
    let step1 = feat_regex().replace_all(raw, "");
    let step2 = noise_regex().replace_all(&step1, "");
    let cleaned = step2.trim();
    if cleaned.is_empty() {
        raw.trim().to_string()
    } else {
        cleaned.to_string()
    }
}

pub async fn fetch_lyrics(
    client: &InnerTubeClient,
    db: &Database,
    track: &Track,
    force_refresh: bool,
) -> AppResult<LyricsResult> {
    let now = Utc::now().timestamp_millis();
    let existing = db.get_lyrics_cache(&track.id)?;

    if !force_refresh {
        if let Some(ref cached) = existing {
            let fresh = now - cached.fetched_at < CACHE_TTL_MS;
            if fresh && (cached.kind != "none" || now - cached.fetched_at < 24 * 3600 * 1000) {
                return Ok(cached.clone());
            }
        }
    }

    let preserved_offset = existing.as_ref().map(|e| e.offset_ms).unwrap_or(0);
    let artist = track
        .artists
        .first()
        .map(|a| a.name.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("Unknown Artist");
    let title = clean_title(&track.title);
    let album = track
        .album
        .as_ref()
        .map(|a| a.name.trim())
        .filter(|s| !s.is_empty());
    let duration_secs = track.duration_ms.map(|ms| (ms as f64 / 1000.0).round() as i64);

    let mut any_provider_error = false;

    // Source 1: LRCLIB exact match, then search fallback
    match query_lrclib(client, &track.id, &title, artist, album, duration_secs).await {
        Ok(Some(mut res)) => {
            res.offset_ms = preserved_offset;
            db.save_lyrics_cache(&res)?;
            return Ok(res);
        }
        Ok(None) => {}
        Err(_) => {
            any_provider_error = true;
        }
    }

    // Source 2: YouTube Music fallback for YTM tracks
    if track.provider == "ytmusic" && !track.provider_id.is_empty() {
        let cookies = db.get_ytm_cookies().unwrap_or_default();
        let account = db.get_ytm_account_status().unwrap_or_default();
        match client
            .fetch_ytm_lyrics(&track.provider_id, &cookies, &account)
            .await
        {
            Ok(Some(plain_text)) => {
                let res = LyricsResult {
                    track_id: track.id.clone(),
                    source: Some("YouTube Music".to_string()),
                    kind: "plain".to_string(),
                    lines: Vec::new(),
                    plain: Some(plain_text),
                    offset_ms: preserved_offset,
                    fetched_at: now,
                };
                db.save_lyrics_cache(&res)?;
                return Ok(res);
            }
            Ok(None) => {}
            Err(_) => {
                any_provider_error = true;
            }
        }
    }

    let empty = LyricsResult {
        track_id: track.id.clone(),
        source: None,
        kind: "none".to_string(),
        lines: Vec::new(),
        plain: None,
        offset_ms: preserved_offset,
        fetched_at: now,
    };
    if !any_provider_error {
        db.save_lyrics_cache(&empty)?;
    }
    Ok(empty)
}

async fn query_lrclib(
    client: &InnerTubeClient,
    track_id: &str,
    title: &str,
    artist: &str,
    album: Option<&str>,
    duration_secs: Option<i64>,
) -> Result<Option<LyricsResult>, String> {
    let url = {
        let mut url = url::Url::parse("https://lrclib.net/api/get").map_err(|e| e.to_string())?;
        {
            let mut qp = url.query_pairs_mut();
            qp.append_pair("track_name", title);
            qp.append_pair("artist_name", artist);
            if let Some(alb) = album {
                qp.append_pair("album_name", alb);
            }
            if let Some(dur) = duration_secs {
                if dur > 0 {
                    qp.append_pair("duration", &dur.to_string());
                }
            }
        }
        url
    };

    let mut get_errored = false;
    match client
        .http
        .get(url)
        .header("User-Agent", LRCLIB_USER_AGENT)
        .send()
        .await
    {
        Ok(resp) => {
            if resp.status().is_success() {
                match resp.json::<LrclibEntry>().await {
                    Ok(entry) => {
                        if let Some(result) = entry_to_result(track_id, entry) {
                            if result.kind == "synced" || result.kind == "instrumental" {
                                return Ok(Some(result));
                            }
                            // Only override an exact /api/get plain match if search finds a synced
                            // candidate matching both title and artist.
                            if let Ok(Some(searched)) =
                                search_lrclib(client, track_id, title, artist, duration_secs, true)
                                    .await
                            {
                                if searched.kind == "synced" {
                                    return Ok(Some(searched));
                                }
                            }
                            return Ok(Some(result));
                        }
                    }
                    Err(e) => {
                        get_errored = true;
                        let _ = e;
                    }
                }
            } else if resp.status() != reqwest::StatusCode::NOT_FOUND {
                get_errored = true;
            }
        }
        Err(_) => {
            get_errored = true;
        }
    }

    match search_lrclib(client, track_id, title, artist, duration_secs, false).await {
        Ok(Some(res)) => Ok(Some(res)),
        Ok(None) => {
            if get_errored {
                Err("lrclib /api/get failed".to_string())
            } else {
                Ok(None)
            }
        }
        Err(e) => Err(e),
    }
}

async fn search_lrclib(
    client: &InnerTubeClient,
    track_id: &str,
    title: &str,
    artist: &str,
    duration_secs: Option<i64>,
    require_artist_match: bool,
) -> Result<Option<LyricsResult>, String> {
    let mut url = url::Url::parse("https://lrclib.net/api/search").map_err(|e| e.to_string())?;
    let q = if artist.eq_ignore_ascii_case("Unknown Artist") {
        title.to_string()
    } else {
        format!("{artist} {title}")
    };
    url.query_pairs_mut().append_pair("q", &q);

    let resp = client
        .http
        .get(url)
        .header("User-Agent", LRCLIB_USER_AGENT)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("lrclib search HTTP {}", resp.status()));
    }

    let entries = resp
        .json::<Vec<LrclibEntry>>()
        .await
        .map_err(|e| e.to_string())?;

    let Some(best) = select_best_lrclib_candidate(
        entries,
        title,
        artist,
        duration_secs,
        require_artist_match,
    ) else {
        return Ok(None);
    };

    Ok(entry_to_result(track_id, best))
}

fn title_matches(candidate: &str, target_lower: &str) -> bool {
    let cand_clean = clean_title(candidate).to_lowercase();
    let cand_norm = cand_clean.trim();
    let targ_norm = target_lower.trim();
    if cand_norm.is_empty() || targ_norm.is_empty() {
        return false;
    }
    if cand_norm == targ_norm || cand_norm.contains(targ_norm) || targ_norm.contains(cand_norm) {
        return true;
    }
    let cand_tokens: std::collections::HashSet<&str> = cand_norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    let targ_tokens: std::collections::HashSet<&str> = targ_norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    if cand_tokens.is_empty() || targ_tokens.is_empty() {
        return false;
    }
    let inter = cand_tokens.intersection(&targ_tokens).count();
    let denom = cand_tokens.len().max(targ_tokens.len());
    (inter as f64 / denom as f64) >= 0.6
}

fn artist_matches(candidate: &str, target_lower: &str) -> bool {
    let cand_norm = candidate.trim().to_lowercase();
    let targ_norm = target_lower.trim();
    if cand_norm.is_empty() || targ_norm.is_empty() {
        return false;
    }
    cand_norm == targ_norm || cand_norm.contains(targ_norm) || targ_norm.contains(&cand_norm)
}

fn select_best_lrclib_candidate(
    entries: Vec<LrclibEntry>,
    title: &str,
    artist: &str,
    duration_secs: Option<i64>,
    require_artist_match: bool,
) -> Option<LrclibEntry> {
    let title_lower = clean_title(title).to_lowercase();
    let artist_lower = artist.trim().to_lowercase();
    let known_artist = !artist_lower.is_empty() && artist_lower != "unknown artist";

    entries
        .into_iter()
        .filter(|e| {
            let has_text = e
                .synced_lyrics
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false)
                || e.plain_lyrics
                    .as_deref()
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false)
                || e.instrumental == Some(true);
            if !has_text {
                return false;
            }
            if let (Some(target), Some(cand)) = (duration_secs, e.duration) {
                if (cand.round() as i64 - target).abs() > 15 {
                    return false;
                }
            }
            let title_ok = e
                .track_name
                .as_deref()
                .map(|t| title_matches(t, &title_lower))
                .unwrap_or(false);
            if !title_ok {
                return false;
            }
            if require_artist_match && known_artist {
                let artist_ok = e
                    .artist_name
                    .as_deref()
                    .map(|a| artist_matches(a, &artist_lower))
                    .unwrap_or(false);
                if !artist_ok {
                    return false;
                }
            }
            true
        })
        .max_by_key(|e| {
            let synced_bonus = if e
                .synced_lyrics
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false)
            {
                25
            } else {
                0
            };
            let title_match = e
                .track_name
                .as_deref()
                .map(|t| {
                    let clean = clean_title(t).to_lowercase();
                    if clean == title_lower {
                        80
                    } else if title_matches(t, &title_lower) {
                        60
                    } else {
                        0
                    }
                })
                .unwrap_or(0);
            let artist_match = if known_artist {
                e.artist_name
                    .as_deref()
                    .map(|a| if artist_matches(a, &artist_lower) { 40 } else { 0 })
                    .unwrap_or(0)
            } else {
                0
            };
            let dur_penalty = match (duration_secs, e.duration) {
                (Some(t), Some(c)) => -(c.round() as i64 - t).abs() as i32,
                _ => 0,
            };
            synced_bonus + title_match + artist_match + dur_penalty
        })
}

fn entry_to_result(track_id: &str, entry: LrclibEntry) -> Option<LyricsResult> {
    let now = Utc::now().timestamp_millis();

    if entry.instrumental == Some(true) {
        return Some(LyricsResult {
            track_id: track_id.to_string(),
            source: Some("LRCLIB".to_string()),
            kind: "instrumental".to_string(),
            lines: Vec::new(),
            plain: None,
            offset_ms: 0,
            fetched_at: now,
        });
    }

    if let Some(synced) = entry.synced_lyrics.filter(|s| !s.trim().is_empty()) {
        let lines = lrc::parse_lrc(&synced);
        if !lines.is_empty() {
            return Some(LyricsResult {
                track_id: track_id.to_string(),
                source: Some("LRCLIB".to_string()),
                kind: "synced".to_string(),
                lines,
                plain: entry.plain_lyrics.filter(|s| !s.trim().is_empty()),
                offset_ms: 0,
                fetched_at: now,
            });
        }
    }

    if let Some(plain) = entry.plain_lyrics.filter(|s| !s.trim().is_empty()) {
        return Some(LyricsResult {
            track_id: track_id.to_string(),
            source: Some("LRCLIB".to_string()),
            kind: "plain".to_string(),
            lines: Vec::new(),
            plain: Some(plain),
            offset_ms: 0,
            fetched_at: now,
        });
    }

    None
}

pub fn set_offset(db: &Database, track_id: &str, offset_ms: i64) -> AppResult<i64> {
    if track_id.trim().is_empty() {
        return Err(AppError::InvalidInput("track_id cannot be empty".into()));
    }
    db.set_lyrics_offset(track_id, offset_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_video_packaging_from_titles() {
        assert_eq!(
            clean_title("Midnight Signal (Official Music Video) [4K]"),
            "Midnight Signal"
        );
        assert_eq!(clean_title("Neon Drive (feat. Kairo)"), "Neon Drive");
    }

    #[test]
    fn unrelated_synced_candidate_does_not_beat_exact_plain() {
        let unrelated_synced = LrclibEntry {
            track_name: Some("Completely Different Song".into()),
            artist_name: Some("Other Artist".into()),
            duration: Some(200.0),
            instrumental: Some(false),
            plain_lyrics: Some("Wrong plain".into()),
            synced_lyrics: Some("[00:10.00] Wrong synced".into()),
        };
        let exact_plain = LrclibEntry {
            track_name: Some("Midnight Signal".into()),
            artist_name: Some("Kairo".into()),
            duration: Some(200.0),
            instrumental: Some(false),
            plain_lyrics: Some("Right plain lyrics".into()),
            synced_lyrics: None,
        };

        let chosen = select_best_lrclib_candidate(
            vec![unrelated_synced, exact_plain],
            "Midnight Signal",
            "Kairo",
            Some(200),
            false,
        )
        .expect("should pick exact plain match");
        assert_eq!(chosen.track_name.as_deref(), Some("Midnight Signal"));
        assert!(chosen.synced_lyrics.is_none());

        // Strict search override mode with only unrelated synced candidate returns None
        let strict_only_unrelated = select_best_lrclib_candidate(
            vec![LrclibEntry {
                track_name: Some("Completely Different Song".into()),
                artist_name: Some("Other Artist".into()),
                duration: Some(200.0),
                instrumental: Some(false),
                plain_lyrics: None,
                synced_lyrics: Some("[00:10.00] Wrong synced".into()),
            }],
            "Midnight Signal",
            "Kairo",
            Some(200),
            true,
        );
        assert!(strict_only_unrelated.is_none());
    }
}
