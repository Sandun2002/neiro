use std::error::Error as StdError;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use regex::Regex;
use reqwest::Client;
use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::models::{
    AlbumDetail, AlbumRef, AlbumSummary, ArtistDetail, ArtistRef, ArtistSummary, HomeChip,
    HomeFeed, HomeShelf, PlaylistPage, RemotePlaylistDetail, RemotePlaylistSummary,
    SearchResults, ShelfItem, Track, YtmAccountStatus, YtmCookie,
};
use crate::ytmusic::auth::{compute_sapisidhash, cookie_header, is_signed_in_cookies, ORIGIN};

const INNERTUBE_BASE: &str = "https://music.youtube.com/youtubei/v1";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

pub struct InnerTubeClient {
    pub http: Client,
    pub http_fresh: Client,
    pub media_http: Client,
    pub media_http_fresh: Client,
    pub dns: Arc<crate::net_dns::ResilientDnsResolver>,
    http_no_redirect: Client,
}

impl InnerTubeClient {
    fn build_http_client(
        pooled: bool,
        follow_redirects: bool,
        dns: Arc<crate::net_dns::ResilientDnsResolver>,
    ) -> Client {
        let mut builder = Client::builder()
            .user_agent(USER_AGENT)
            .dns_resolver(dns)
            .tcp_keepalive(Duration::from_secs(20));

        if !follow_redirects {
            builder = builder.redirect(reqwest::redirect::Policy::none());
        }

        if pooled {
            builder = builder
                .connect_timeout(Duration::from_secs(12))
                .read_timeout(Duration::from_secs(20))
                .timeout(Duration::from_secs(35))
                .http2_keep_alive_interval(Some(Duration::from_secs(15)))
                .http2_keep_alive_timeout(Duration::from_secs(10))
                .http2_keep_alive_while_idle(true)
                .pool_idle_timeout(Duration::from_secs(10));
        } else {
            builder = builder
                .http1_only()
                .connect_timeout(Duration::from_secs(6))
                .read_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(15))
                .pool_max_idle_per_host(0);
        }

        builder.build().unwrap_or_else(|_| Client::new())
    }

    fn build_media_client(
        pooled: bool,
        dns: Arc<crate::net_dns::ResilientDnsResolver>,
    ) -> Client {
        let mut builder = Client::builder()
            .user_agent(USER_AGENT)
            .dns_resolver(dns)
            .http1_only()
            .connect_timeout(Duration::from_secs(6))
            .read_timeout(Duration::from_secs(8))
            .tcp_keepalive(Duration::from_secs(10))
            .no_gzip()
            .no_brotli();

        if pooled {
            builder = builder.pool_idle_timeout(Duration::from_secs(5));
        } else {
            builder = builder.pool_max_idle_per_host(0);
        }

        builder.build().unwrap_or_else(|_| Client::new())
    }

    pub fn new() -> Self {
        let dns = Arc::new(crate::net_dns::ResilientDnsResolver::new());
        Self {
            http: Self::build_http_client(true, true, dns.clone()),
            http_fresh: Self::build_http_client(false, true, dns.clone()),
            media_http: Self::build_media_client(true, dns.clone()),
            media_http_fresh: Self::build_media_client(false, dns.clone()),
            http_no_redirect: Self::build_http_client(true, false, dns.clone()),
            dns,
        }
    }

    fn base_context() -> Value {
        json!({
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": "1.20251201.03.00",
                "hl": "en",
                "gl": "US"
            }
        })
    }

    pub async fn post(
        &self,
        endpoint: &str,
        mut body: Value,
        cookies: &[YtmCookie],
        account: Option<&YtmAccountStatus>,
    ) -> AppResult<Value> {
        if let Some(obj) = body.as_object_mut() {
            obj.insert("context".to_string(), Self::base_context());
        }

        let url = format!("{INNERTUBE_BASE}/{endpoint}?prettyPrint=false");
        let signed_in = is_signed_in_cookies(cookies);
        let cookies_hdr = if signed_in {
            Some(cookie_header(cookies))
        } else {
            None
        };
        let auth_hdr = if signed_in {
            compute_sapisidhash(cookies, ORIGIN)
        } else {
            None
        };
        let page_id = if signed_in {
            account
                .and_then(|acc| acc.channel_id.as_deref())
                .filter(|id| is_valid_page_id(id))
                .map(|id| id.to_string())
        } else {
            None
        };

        let mut retry_after_override: Option<Duration> = None;

        for attempt in 0..4u32 {
            let client = if attempt == 0 {
                &self.http
            } else {
                let delay = retry_after_override
                    .take()
                    .unwrap_or_else(|| Duration::from_millis(retry_backoff_ms(attempt)));
                tokio::time::sleep(delay).await;
                &self.http_fresh
            };

            let mut req = client
                .post(&url)
                .header("Content-Type", "application/json")
                .header("Origin", ORIGIN)
                .header("Referer", format!("{ORIGIN}/"))
                .header("X-Origin", ORIGIN)
                .header("X-YouTube-Client-Name", "67")
                .header("X-YouTube-Client-Version", "1.20251201.03.00");

            if let Some(ref c) = cookies_hdr {
                req = req.header("Cookie", c).header("X-Goog-AuthUser", "0");
            }
            if let Some(ref auth_header) = auth_hdr {
                req = req.header("Authorization", auth_header);
            }
            if let Some(ref pid) = page_id {
                req = req.header("X-Goog-PageId", pid);
            }

            let resp = match req.json(&body).send().await {
                Ok(r) => r,
                Err(e) => {
                    if attempt < 3 {
                        if e.is_connect() || e.is_timeout() {
                            self.dns.evict_host("music.youtube.com").await;
                        }
                        continue;
                    }
                    return Err(AppError::Internal(format!(
                        "InnerTube {endpoint} request failed: {}",
                        format_reqwest_error(&e)
                    )));
                }
            };

            let status = resp.status();
            if is_retryable_status(status) && attempt < 3 {
                if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                    retry_after_override = resp
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.trim().parse::<u64>().ok())
                        .filter(|&secs| secs <= 5)
                        .map(Duration::from_secs);
                }
                continue;
            }

            let text = match resp.text().await {
                Ok(t) => t,
                Err(e) => {
                    if attempt < 3 {
                        continue;
                    }
                    return Err(AppError::Internal(format!(
                        "InnerTube {endpoint} read failed: {}",
                        format_reqwest_error(&e)
                    )));
                }
            };

            if !status.is_success() {
                return Err(AppError::Internal(format!(
                    "InnerTube {endpoint} returned HTTP {status}"
                )));
            }

            return serde_json::from_str::<Value>(&text).map_err(AppError::from);
        }

        unreachable!("retry loop always returns on final attempt")
    }

    pub async fn fetch_account_info(&self, cookies: &[YtmCookie]) -> AppResult<YtmAccountStatus> {
        let data = self
            .post("account/account_menu", json!({}), cookies, None)
            .await?;

        let mut display_name: Option<String> = None;
        let mut handle: Option<String> = None;
        let mut email: Option<String> = None;
        let mut avatar_url: Option<String> = None;
        let mut channel_id: Option<String> = None;

        if let Some(header) = find_first_object(&data, "activeAccountHeaderRenderer") {
            display_name = runs_text(&header["accountName"]);
            handle = runs_text(&header["channelHandle"]);
            email = runs_text(&header["email"]);
            avatar_url = best_thumbnail(&header["accountPhoto"], 256);
            channel_id = header["manageAccountTitle"]["runs"][0]["navigationEndpoint"]
                ["browseEndpoint"]["browseId"]
                .as_str()
                .map(|s| s.to_string());
        }

        if display_name.is_none() && handle.is_none() && email.is_none() {
            return Err(AppError::InvalidInput(
                "YouTube Music rejected the session cookies (sign-in expired or invalid)".into(),
            ));
        }

        let mut is_premium = detect_premium_from_account_menu(&data);
        if !is_premium {
            if let Ok(memberships) = self
                .post(
                    "browse",
                    json!({ "browseId": "FEmemberships_and_purchases" }),
                    cookies,
                    None,
                )
                .await
            {
                is_premium = detect_premium_from_memberships_browse(&memberships);
            }
        }

        Ok(YtmAccountStatus {
            signed_in: true,
            display_name,
            handle,
            email,
            avatar_url,
            is_premium,
            channel_id,
            data_sync_id: None,
        })
    }

    pub async fn fetch_home(
        &self,
        cookies: &[YtmCookie],
        account: &YtmAccountStatus,
    ) -> AppResult<Vec<HomeShelf>> {
        let data = self
            .post(
                "browse",
                json!({ "browseId": "FEmusic_home" }),
                cookies,
                Some(account),
            )
            .await?;
        Ok(parse_home_shelves(&data))
    }

    pub async fn fetch_home_feed(
        &self,
        params: Option<&str>,
        cookies: &[YtmCookie],
        account: &YtmAccountStatus,
    ) -> AppResult<HomeFeed> {
        let mut body = json!({ "browseId": "FEmusic_home" });
        if let Some(p) = params.filter(|s| !s.trim().is_empty()) {
            body["params"] = json!(p);
        }

        let data = self.post("browse", body, cookies, Some(account)).await?;
        let chips = parse_home_chips(&data);
        let mut shelves = parse_home_shelves(&data);
        let mut continuation = extract_home_continuation(&data);

        // Auto-fetch up to 3 continuation pages so Home matches music.youtube.com
        let mut seen_tokens = std::collections::HashSet::new();
        for _ in 0..3 {
            let Some(token) = continuation.clone() else {
                break;
            };
            if !seen_tokens.insert(token.clone()) {
                break;
            }
            let Ok(page) = self
                .post(
                    "browse",
                    json!({ "continuation": token }),
                    cookies,
                    Some(account),
                )
                .await
            else {
                break;
            };
            let more = parse_home_shelves(&page);
            for shelf in more {
                if !shelves.iter().any(|s| s.title == shelf.title) {
                    shelves.push(shelf);
                }
            }
            continuation = extract_home_continuation(&page);
        }

        Ok(HomeFeed {
            chips,
            shelves,
            continuation,
        })
    }

    pub async fn fetch_home_continuation(
        &self,
        continuation: &str,
        cookies: &[YtmCookie],
        account: &YtmAccountStatus,
    ) -> AppResult<HomeFeed> {
        let page = self
            .post(
                "browse",
                json!({ "continuation": continuation }),
                cookies,
                Some(account),
            )
            .await?;
        Ok(HomeFeed {
            chips: Vec::new(),
            shelves: parse_home_shelves(&page),
            continuation: extract_home_continuation(&page),
        })
    }

    pub async fn search(
        &self,
        query: &str,
        filter: Option<&str>,
        cookies: &[YtmCookie],
        account: &YtmAccountStatus,
    ) -> AppResult<SearchResults> {
        let clean = query.trim();
        if clean.is_empty() {
            return Ok(SearchResults::default());
        }

        let params = match filter.unwrap_or("all") {
            "songs" => Some("EgWKAQIIAWoKEAMQBBAJEAoQBQ=="),
            "albums" => Some("EgWKAQIYAWoKEAMQBBAJEAoQBQ=="),
            "artists" => Some("EgWKAQIgAWoKEAMQBBAJEAoQBQ=="),
            "playlists" => Some("EgeKAQQoAEABagoQAxAEEAkQChAF"),
            _ => None,
        };

        let mut body = json!({ "query": clean });
        if let Some(p) = params {
            body["params"] = json!(p);
        }

        let data = self.post("search", body, cookies, Some(account)).await?;
        Ok(parse_search_results(&data))
    }

    pub async fn suggest(
        &self,
        query: &str,
        cookies: &[YtmCookie],
        account: &YtmAccountStatus,
    ) -> AppResult<Vec<String>> {
        let clean = query.trim();
        if clean.is_empty() {
            return Ok(Vec::new());
        }
        let data = self
            .post(
                "music/get_search_suggestions",
                json!({ "input": clean }),
                cookies,
                Some(account),
            )
            .await?;

        let mut out = Vec::new();
        let mut nodes = Vec::new();
        collect_objects(&data, "searchSuggestionRenderer", &mut nodes);
        for node in nodes {
            if let Some(text) = runs_text(&node["suggestion"]) {
                if !text.is_empty() && !out.contains(&text) {
                    out.push(text);
                }
            }
        }
        Ok(out)
    }

    pub async fn fetch_album(
        &self,
        browse_id: &str,
        cookies: &[YtmCookie],
        account: &YtmAccountStatus,
    ) -> AppResult<AlbumDetail> {
        let data = self
            .post(
                "browse",
                json!({ "browseId": browse_id }),
                cookies,
                Some(account),
            )
            .await?;
        Ok(parse_album_detail(browse_id, &data))
    }

    pub async fn fetch_artist(
        &self,
        browse_id: &str,
        cookies: &[YtmCookie],
        account: &YtmAccountStatus,
    ) -> AppResult<ArtistDetail> {
        let data = self
            .post(
                "browse",
                json!({ "browseId": browse_id }),
                cookies,
                Some(account),
            )
            .await?;
        Ok(parse_artist_detail(browse_id, &data))
    }

    pub async fn fetch_playlist(
        &self,
        browse_id: &str,
        cookies: &[YtmCookie],
        account: &YtmAccountStatus,
    ) -> AppResult<RemotePlaylistDetail> {
        let normalized_id = normalize_playlist_browse_id(browse_id);

        let data = self
            .post(
                "browse",
                json!({ "browseId": normalized_id }),
                cookies,
                Some(account),
            )
            .await?;

        let mut detail = parse_playlist_detail(&normalized_id, &data);
        detail.continuation = extract_playlist_page1_token(&data);

        // Fallback: some YTM accounts return Liked Music under FEmusic_liked_videos
        if detail.tracks.is_empty() && normalized_id == "VLLM" {
            if let Ok(fallback_data) = self
                .post(
                    "browse",
                    json!({ "browseId": "FEmusic_liked_videos" }),
                    cookies,
                    Some(account),
                )
                .await
            {
                let mut fallback_detail =
                    parse_playlist_detail("FEmusic_liked_videos", &fallback_data);
                fallback_detail.continuation = extract_playlist_page1_token(&fallback_data);
                if !fallback_detail.tracks.is_empty() {
                    detail = fallback_detail;
                }
            }
        }

        Ok(detail)
    }

    pub async fn fetch_playlist_continuation(
        &self,
        continuation: &str,
        fallback_cover: Option<&str>,
        cookies: &[YtmCookie],
        account: &YtmAccountStatus,
    ) -> AppResult<PlaylistPage> {
        let page = self
            .post(
                "browse",
                json!({ "continuation": continuation }),
                cookies,
                Some(account),
            )
            .await?;
        let (tracks, next) = parse_playlist_continuation_page(&page, fallback_cover);
        Ok(PlaylistPage {
            tracks,
            continuation: next,
        })
    }

    pub async fn fetch_library_playlists(
        &self,
        cookies: &[YtmCookie],
        account: &YtmAccountStatus,
    ) -> AppResult<Vec<RemotePlaylistSummary>> {
        if !account.signed_in || !is_signed_in_cookies(cookies) {
            return Ok(Vec::new());
        }

        let data = self
            .post(
                "browse",
                json!({ "browseId": "FEmusic_liked_playlists" }),
                cookies,
                Some(account),
            )
            .await?;

        let mut playlists = Vec::new();
        let mut two_row_items = Vec::new();
        collect_objects(&data, "musicTwoRowItemRenderer", &mut two_row_items);
        for item in two_row_items {
            if let Some(ShelfItem::Playlist { playlist }) = parse_two_row_item(item) {
                if playlist.id.is_empty()
                    || playlist.id == "LM"
                    || playlist.id == "VLLM"
                    || playlist.id == "SE"
                    || playlist.id == "VLSE"
                {
                    continue;
                }
                if !playlists.iter().any(|p: &RemotePlaylistSummary| p.id == playlist.id) {
                    playlists.push(playlist);
                }
            }
        }
        Ok(playlists)
    }

    pub async fn report_playback(
        &self,
        video_id: &str,
        event: &str,
        elapsed_secs: f64,
        cpn: &str,
        cookies: &[YtmCookie],
        account: &YtmAccountStatus,
    ) -> AppResult<()> {
        if !account.signed_in || !is_signed_in_cookies(cookies) {
            return Ok(());
        }

        let player_data = self
            .post(
                "player",
                json!({
                    "videoId": video_id,
                    "playbackContext": {
                        "contentPlaybackContext": {
                            "html5Preference": "HTML5_PREF_WANTS"
                        }
                    }
                }),
                cookies,
                Some(account),
            )
            .await?;

        let key = if event == "watchtime" {
            "videostatsWatchtimeUrl"
        } else {
            "videostatsPlaybackUrl"
        };
        let Some(base_url) = player_data["playbackTracking"][key]["baseUrl"]
            .as_str()
            .filter(|u| !u.is_empty())
        else {
            return Ok(());
        };

        let Ok(mut parsed) = url::Url::parse(base_url) else {
            return Ok(());
        };
        let allowed_host = matches!(
            parsed.host_str(),
            Some("s.youtube.com" | "music.youtube.com" | "www.youtube.com")
        );
        if parsed.scheme() != "https" || !allowed_host {
            return Ok(());
        }

        {
            let mut qp = parsed.query_pairs_mut();
            qp.append_pair("cpn", cpn)
                .append_pair("ver", "2")
                .append_pair("c", "WEB_REMIX")
                .append_pair("cver", "1.20251201.03.00")
                .append_pair("hl", "en")
                .append_pair("gl", "US");
            if event == "watchtime" {
                let et = format!("{:.3}", elapsed_secs.max(1.0));
                qp.append_pair("st", "0")
                    .append_pair("et", &et)
                    .append_pair("cmt", &et)
                    .append_pair("state", "playing");
            }
        }

        let mut req = self
            .http_no_redirect
            .get(parsed.as_str())
            .header("Origin", ORIGIN)
            .header("Referer", format!("{ORIGIN}/"))
            .header("Cookie", cookie_header(cookies))
            .header("X-Goog-AuthUser", "0");
        if let Some(auth_header) = compute_sapisidhash(cookies, ORIGIN) {
            req = req.header("Authorization", auth_header);
        }
        if let Some(ref page_id) = account.channel_id {
            if is_valid_page_id(page_id) {
                req = req.header("X-Goog-PageId", page_id);
            }
        }

        let _ = req.send().await;
        Ok(())
    }

    pub async fn fetch_radio(
        &self,
        video_id: &str,
        cookies: &[YtmCookie],
        account: &YtmAccountStatus,
    ) -> AppResult<Vec<Track>> {
        let data = self
            .post(
                "next",
                json!({
                    "videoId": video_id,
                    "playlistId": format!("RDAMVM{video_id}"),
                    "isAudioOnly": true
                }),
                cookies,
                Some(account),
            )
            .await?;
        Ok(parse_radio_tracks(&data))
    }

    pub async fn set_like_status(
        &self,
        video_id: &str,
        liked: bool,
        cookies: &[YtmCookie],
        account: &YtmAccountStatus,
    ) -> AppResult<()> {
        let endpoint = if liked { "like/like" } else { "like/removelike" };
        self.post(
            endpoint,
            json!({ "target": { "videoId": video_id } }),
            cookies,
            Some(account),
        )
        .await?;
        Ok(())
    }

    pub async fn fetch_ytm_lyrics(
        &self,
        video_id: &str,
        cookies: &[YtmCookie],
        account: &YtmAccountStatus,
    ) -> AppResult<Option<String>> {
        let next = self
            .post(
                "next",
                json!({
                    "videoId": video_id,
                    "isAudioOnly": true
                }),
                cookies,
                Some(account),
            )
            .await?;

        let mut tabs = Vec::new();
        collect_objects(&next, "tabRenderer", &mut tabs);
        let lyrics_browse_id = tabs
            .into_iter()
            .filter_map(|t| {
                t["endpoint"]["browseEndpoint"]["browseId"]
                    .as_str()
                    .map(|s| s.to_string())
            })
            .find(|id| id.starts_with("MPLYt"));

        let Some(browse_id) = lyrics_browse_id else {
            return Ok(None);
        };

        let browse = self
            .post(
                "browse",
                json!({ "browseId": browse_id }),
                cookies,
                Some(account),
            )
            .await?;

        let text = find_first_object(&browse, "musicDescriptionShelfRenderer")
            .and_then(|shelf| runs_text(&shelf["description"]));

        Ok(text.filter(|t| !t.trim().is_empty()))
    }
}

pub(crate) fn is_retryable_status(status: reqwest::StatusCode) -> bool {
    matches!(status.as_u16(), 408 | 429 | 500 | 502 | 503 | 504)
}

pub(crate) fn retry_backoff_ms(attempt: u32) -> u64 {
    match attempt {
        0 => 0,
        1 => 350,
        2 => 900,
        3 => 2000,
        _ => 4000,
    }
}

fn format_reqwest_error(err: &reqwest::Error) -> String {
    let mut parts = vec![err.to_string()];
    let mut src = err.source();
    while let Some(cause) = src {
        parts.push(cause.to_string());
        src = cause.source();
    }
    parts.join(": ")
}

fn is_valid_page_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())
}

fn detect_premium_from_account_menu(data: &Value) -> bool {
    let raw_lower = data.to_string().to_ascii_lowercase();
    let has_upsell = raw_lower.contains("get music premium")
        || raw_lower.contains("get youtube premium")
        || raw_lower.contains("try music premium")
        || raw_lower.contains("upgrade to premium")
        || raw_lower.contains("try it free")
        || raw_lower.contains("start free trial");
    if has_upsell {
        return raw_lower.contains("manage membership")
            || raw_lower.contains("membership_status_active");
    }
    raw_lower.contains("manage membership")
        || raw_lower.contains("membership_status_active")
        || raw_lower.contains("activemembership")
        || raw_lower.contains("ytmusicpremium")
        || raw_lower.contains("music premium")
        || raw_lower.contains("youtube premium")
}

fn detect_premium_from_memberships_browse(data: &Value) -> bool {
    let raw_lower = data.to_string().to_ascii_lowercase();
    let has_active_signal = raw_lower.contains("manage membership")
        || raw_lower.contains("next billing")
        || raw_lower.contains("your membership")
        || raw_lower.contains("membership_status_active")
        || raw_lower.contains("activemembership")
        || raw_lower.contains("ytmusicpremium");
    if has_active_signal {
        return true;
    }
    let has_upsell_only = raw_lower.contains("get music premium")
        || raw_lower.contains("get youtube premium")
        || raw_lower.contains("try it free")
        || raw_lower.contains("start free trial")
        || raw_lower.contains("upgrade to premium");
    if has_upsell_only {
        return false;
    }
    false
}

fn extract_playlist_page1_token(data: &Value) -> Option<String> {
    let shelf = find_first_object(data, "musicPlaylistShelfRenderer")?;

    if let Some(token) = find_first_object(shelf, "continuationItemRenderer")
        .and_then(|o| o["continuationEndpoint"]["continuationCommand"]["token"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(token.to_string());
    }

    find_first_object(shelf, "nextContinuationData")
        .and_then(|o| o["continuation"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn parse_playlist_continuation_page(
    page: &Value,
    fallback_cover: Option<&str>,
) -> (Vec<Track>, Option<String>) {
    let mut tracks = Vec::new();
    let mut next_token: Option<String> = None;

    let mut items: Vec<&Value> = Vec::new();
    if let Some(actions) = page["onResponseReceivedActions"].as_array() {
        for action in actions {
            if let Some(arr) = action["appendContinuationItemsAction"]["continuationItems"].as_array()
            {
                items.extend(arr.iter());
            }
        }
    }
    if items.is_empty() {
        if let Some(arr) =
            page["continuationContents"]["musicPlaylistShelfContinuation"]["contents"].as_array()
        {
            items.extend(arr.iter());
        }
    }

    for entry in items {
        if let Some(resp) = entry.get("musicResponsiveListItemRenderer") {
            if let Some(trk) = parse_responsive_track(resp, None, fallback_cover) {
                tracks.push(trk);
            }
        } else if let Some(ci) = entry.get("continuationItemRenderer") {
            if next_token.is_none() {
                next_token = ci["continuationEndpoint"]["continuationCommand"]["token"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
            }
        }
    }

    if next_token.is_none() {
        next_token = page["continuationContents"]["musicPlaylistShelfContinuation"]
            ["continuations"]
            .as_array()
            .and_then(|arr| {
                arr.iter().find_map(|c| {
                    c["nextContinuationData"]["continuation"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                })
            });
    }

    (tracks, next_token)
}

fn size_suffix_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"=w\d+-h\d+[^&\s]*").expect("valid regex"))
}

pub fn best_thumbnail(val: &Value, target_size: u32) -> Option<String> {
    let arr = val
        .as_array()
        .or_else(|| val["thumbnails"].as_array())
        .or_else(|| val["musicThumbnailRenderer"]["thumbnail"]["thumbnails"].as_array())
        .or_else(|| val["thumbnail"]["thumbnails"].as_array())?;

    let best = arr.iter().max_by_key(|t| {
        let w = t["width"].as_u64().unwrap_or(0);
        let h = t["height"].as_u64().unwrap_or(0);
        w * h
    })?;

    let url = best["url"].as_str()?.trim();
    if url.is_empty() {
        return None;
    }

    if url.contains("googleusercontent.com") || url.contains("ggpht.com") {
        let replaced = size_suffix_regex()
            .replace(url, format!("=w{target_size}-h{target_size}-l90-rj"))
            .into_owned();
        Some(replaced)
    } else {
        Some(url.to_string())
    }
}

pub fn runs_text(val: &Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        let t = s.trim();
        return if t.is_empty() {
            None
        } else {
            Some(t.to_string())
        };
    }
    if let Some(s) = val["simpleText"].as_str() {
        let t = s.trim();
        return if t.is_empty() {
            None
        } else {
            Some(t.to_string())
        };
    }
    let runs = val["runs"].as_array()?;
    let joined: String = runs
        .iter()
        .filter_map(|r| r["text"].as_str())
        .collect();
    let t = joined.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

pub fn parse_duration_ms(text: &str) -> Option<i64> {
    let clean = text.trim();
    let parts: Vec<&str> = clean.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let mut total_secs: i64 = 0;
    for part in parts {
        let n = part.trim().parse::<i64>().ok()?;
        if n < 0 {
            return None;
        }
        total_secs = total_secs * 60 + n;
    }
    Some(total_secs * 1000)
}

fn find_first_object<'a>(val: &'a Value, key: &str) -> Option<&'a Value> {
    match val {
        Value::Object(map) => {
            if let Some(found) = map.get(key) {
                return Some(found);
            }
            for v in map.values() {
                if let Some(found) = find_first_object(v, key) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for v in arr {
                if let Some(found) = find_first_object(v, key) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn collect_objects<'a>(val: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match val {
        Value::Object(map) => {
            if let Some(found) = map.get(key) {
                out.push(found);
            }
            for v in map.values() {
                collect_objects(v, key, out);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_objects(v, key, out);
            }
        }
        _ => {}
    }
}

fn extract_artists_from_runs(runs: &[Value]) -> (Vec<ArtistRef>, Option<AlbumRef>, Option<String>) {
    let mut artists = Vec::new();
    let mut album: Option<AlbumRef> = None;
    let mut year: Option<String> = None;

    for run in runs {
        let text = run["text"].as_str().unwrap_or("").trim();
        if text.is_empty() || text == "•" || text == "," || text == "&" || text == "·" {
            continue;
        }
        let browse = &run["navigationEndpoint"]["browseEndpoint"];
        if browse.is_object() {
            let id = browse["browseId"].as_str().map(|s| s.to_string());
            let page_type = browse["browseEndpointContextSupportedConfigs"]
                ["browseEndpointContextMusicConfig"]["pageType"]
                .as_str()
                .unwrap_or("");
            if page_type.contains("ALBUM") || id.as_deref().unwrap_or("").starts_with("MPREb_") {
                if album.is_none() {
                    album = Some(AlbumRef {
                        id,
                        name: text.to_string(),
                    });
                }
            } else if page_type.contains("ARTIST") || id.as_deref().unwrap_or("").starts_with("UC") {
                artists.push(ArtistRef {
                    id,
                    name: text.to_string(),
                });
            }
        } else if text.len() == 4 && text.chars().all(|c| c.is_ascii_digit()) {
            year = Some(text.to_string());
        }
    }

    if artists.is_empty() {
        // Fall back to plain-text runs before the first bullet/duration
        for run in runs {
            let text = run["text"].as_str().unwrap_or("").trim();
            if text == "•" || text == "·" {
                break;
            }
            if text.is_empty()
                || text == ","
                || text.eq_ignore_ascii_case("Song")
                || text.eq_ignore_ascii_case("Video")
                || text.eq_ignore_ascii_case("Single")
                || text.eq_ignore_ascii_case("Album")
                || text.eq_ignore_ascii_case("EP")
            {
                continue;
            }
            if parse_duration_ms(text).is_none()
                && !(text.len() == 4 && text.chars().all(|c| c.is_ascii_digit()))
            {
                artists.push(ArtistRef {
                    id: None,
                    name: text.to_string(),
                });
                break;
            }
        }
    }

    (artists, album, year)
}

fn parse_responsive_track(
    item: &Value,
    fallback_album: Option<&AlbumRef>,
    fallback_cover: Option<&str>,
) -> Option<Track> {
    let video_id = item["playlistItemData"]["videoId"]
        .as_str()
        .or_else(|| {
            item["flexColumns"][0]["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"][0]
                ["navigationEndpoint"]["watchEndpoint"]["videoId"]
                .as_str()
        })
        .or_else(|| item["overlay"]["musicItemThumbnailOverlayRenderer"]["content"]["musicPlayButtonRenderer"]["playNavigationEndpoint"]["watchEndpoint"]["videoId"].as_str())?;

    if video_id.is_empty() {
        return None;
    }

    let title = runs_text(
        &item["flexColumns"][0]["musicResponsiveListItemFlexColumnRenderer"]["text"],
    )
    .unwrap_or_else(|| "Untitled".to_string());

    let mut subtitle_runs = Vec::new();
    if let Some(cols) = item["flexColumns"].as_array() {
        for col in cols.iter().skip(1) {
            if let Some(runs) =
                col["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"].as_array()
            {
                subtitle_runs.extend(runs.iter().cloned());
            }
        }
    }

    let (artists, parsed_album, _) = extract_artists_from_runs(&subtitle_runs);

    let mut duration_ms = item["fixedColumns"]
        .as_array()
        .and_then(|cols| cols.first())
        .and_then(|c| runs_text(&c["musicResponsiveListItemFixedColumnRenderer"]["text"]))
        .and_then(|s| parse_duration_ms(&s));

    if duration_ms.is_none() {
        for run in subtitle_runs.iter().rev() {
            if let Some(text) = run["text"].as_str() {
                if let Some(ms) = parse_duration_ms(text) {
                    duration_ms = Some(ms);
                    break;
                }
            }
        }
    }

    let cover_url = best_thumbnail(&item["thumbnail"], 544)
        .or_else(|| fallback_cover.map(|s| s.to_string()))
        .or_else(|| Some(format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg")));

    Some(Track {
        id: video_id.to_string(),
        provider: "ytmusic".to_string(),
        provider_id: video_id.to_string(),
        title,
        artists,
        album: parsed_album.or_else(|| fallback_album.cloned()),
        duration_ms,
        cover_url,
        is_local: false,
        local_path: None,
    })
}

fn normalize_playlist_browse_id(browse_id: &str) -> String {
    let trimmed = browse_id.trim();
    if trimmed == "LM" {
        "VLLM".to_string()
    } else if trimmed.starts_with("VL") || trimmed.starts_with("FEmusic_") {
        trimmed.to_string()
    } else {
        format!("VL{trimmed}")
    }
}

fn parse_two_row_item(item: &Value) -> Option<ShelfItem> {
    let title = runs_text(&item["title"])?;
    let cover_url = best_thumbnail(&item["thumbnailRenderer"], 544);
    let nav = &item["navigationEndpoint"];
    let subtitle_runs = item["subtitle"]["runs"].as_array().cloned().unwrap_or_default();
    let subtitle_text = runs_text(&item["subtitle"]);

    if let Some(video_id) = nav["watchEndpoint"]["videoId"].as_str() {
        let (artists, album, _) = extract_artists_from_runs(&subtitle_runs);
        return Some(ShelfItem::Track {
            track: Track {
                id: video_id.to_string(),
                provider: "ytmusic".to_string(),
                provider_id: video_id.to_string(),
                title,
                artists,
                album,
                duration_ms: None,
                cover_url: cover_url
                    .or_else(|| Some(format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"))),
                is_local: false,
                local_path: None,
            },
        });
    }

    let browse_id = nav["browseEndpoint"]["browseId"].as_str()?;
    let page_type = nav["browseEndpoint"]["browseEndpointContextSupportedConfigs"]
        ["browseEndpointContextMusicConfig"]["pageType"]
        .as_str()
        .unwrap_or("");

    if page_type.contains("ARTIST") || browse_id.starts_with("UC") {
        return Some(ShelfItem::Artist {
            artist: ArtistSummary {
                id: browse_id.to_string(),
                name: title,
                subscribers: subtitle_text,
                cover_url,
            },
        });
    }

    if page_type.contains("PLAYLIST") || browse_id.starts_with("VL") || browse_id.starts_with("RDCLAK") {
        return Some(ShelfItem::Playlist {
            playlist: RemotePlaylistSummary {
                id: browse_id.to_string(),
                title,
                author: subtitle_text,
                track_count: None,
                cover_url,
            },
        });
    }

    let (artists, _, mut year) = extract_artists_from_runs(&subtitle_runs);
    let raw_kind = subtitle_runs
        .first()
        .and_then(|r| r["text"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let kind = match raw_kind {
        Some(token) if token.len() == 4 && token.chars().all(|c| c.is_ascii_digit()) => {
            if year.is_none() {
                year = Some(token.to_string());
            }
            Some("Album".to_string())
        }
        Some(token) => Some(token.to_string()),
        None => None,
    };
    Some(ShelfItem::Album {
        album: AlbumSummary {
            id: browse_id.to_string(),
            title,
            artists,
            year,
            cover_url,
            kind,
        },
    })
}

fn parse_responsive_shelf_item(item: &Value) -> Option<ShelfItem> {
    if let Some(track) = parse_responsive_track(item, None, None) {
        return Some(ShelfItem::Track { track });
    }

    let nav = &item["navigationEndpoint"];
    let browse_id = nav["browseEndpoint"]["browseId"].as_str()?;
    let page_type = nav["browseEndpoint"]["browseEndpointContextSupportedConfigs"]
        ["browseEndpointContextMusicConfig"]["pageType"]
        .as_str()
        .unwrap_or("");

    let title = runs_text(&item["flexColumns"][0]["musicResponsiveListItemFlexColumnRenderer"]["text"])?;
    let cover_url = best_thumbnail(&item["thumbnail"], 544);
    let subtitle_runs = item["flexColumns"][1]["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let subtitle_text = runs_text(&item["flexColumns"][1]["musicResponsiveListItemFlexColumnRenderer"]["text"]);

    if page_type.contains("ARTIST") || browse_id.starts_with("UC") {
        return Some(ShelfItem::Artist {
            artist: ArtistSummary {
                id: browse_id.to_string(),
                name: title,
                subscribers: subtitle_text,
                cover_url,
            },
        });
    }

    if page_type.contains("PLAYLIST") || browse_id.starts_with("VL") || browse_id.starts_with("PL") {
        return Some(ShelfItem::Playlist {
            playlist: RemotePlaylistSummary {
                id: browse_id.to_string(),
                title,
                author: subtitle_text,
                track_count: None,
                cover_url,
            },
        });
    }

    let (artists, _, mut year) = extract_artists_from_runs(&subtitle_runs);
    let raw_kind = subtitle_runs
        .first()
        .and_then(|r| r["text"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let kind = match raw_kind {
        Some(token) if token.len() == 4 && token.chars().all(|c| c.is_ascii_digit()) => {
            if year.is_none() {
                year = Some(token.to_string());
            }
            Some("Album".to_string())
        }
        Some(token) => Some(token.to_string()),
        None => None,
    };
    Some(ShelfItem::Album {
        album: AlbumSummary {
            id: browse_id.to_string(),
            title,
            artists,
            year,
            cover_url,
            kind,
        },
    })
}

pub fn parse_home_shelves(data: &Value) -> Vec<HomeShelf> {
    let mut shelves = Vec::new();
    let mut carousels = Vec::new();
    collect_objects(data, "musicCarouselShelfRenderer", &mut carousels);

    for shelf in carousels {
        let title = runs_text(
            &shelf["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"],
        )
        .unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let mut items = Vec::new();
        if let Some(contents) = shelf["contents"].as_array() {
            for entry in contents {
                if let Some(two_row) = entry.get("musicTwoRowItemRenderer") {
                    if let Some(parsed) = parse_two_row_item(two_row) {
                        items.push(parsed);
                    }
                } else if let Some(resp) = entry.get("musicResponsiveListItemRenderer") {
                    if let Some(parsed) = parse_responsive_shelf_item(resp) {
                        items.push(parsed);
                    }
                }
            }
        }
        if !items.is_empty() {
            shelves.push(HomeShelf { title, items });
        }
    }

    let mut flat_shelves = Vec::new();
    collect_objects(data, "musicShelfRenderer", &mut flat_shelves);
    for shelf in flat_shelves {
        let title = runs_text(&shelf["title"]).unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let mut items = Vec::new();
        if let Some(contents) = shelf["contents"].as_array() {
            for entry in contents {
                if let Some(resp) = entry.get("musicResponsiveListItemRenderer") {
                    if let Some(parsed) = parse_responsive_shelf_item(resp) {
                        items.push(parsed);
                    }
                }
            }
        }
        if !items.is_empty() {
            shelves.push(HomeShelf { title, items });
        }
    }

    shelves
}

pub fn parse_home_chips(data: &Value) -> Vec<HomeChip> {
    let mut chip_clouds = Vec::new();
    collect_objects(data, "chipCloudRenderer", &mut chip_clouds);
    let mut chips = Vec::new();
    for cloud in chip_clouds {
        let Some(arr) = cloud["chips"].as_array() else {
            continue;
        };
        for entry in arr {
            let Some(chip) = entry.get("chipCloudChipRenderer") else {
                continue;
            };
            let Some(title) = runs_text(&chip["text"]) else {
                continue;
            };
            let params = chip["navigationEndpoint"]["browseEndpoint"]["params"]
                .as_str()
                .map(|s| s.to_string())
                .unwrap_or_default();
            if title.is_empty() || params.is_empty() {
                continue;
            }
            let selected = chip["isSelected"].as_bool().unwrap_or(false);
            if !chips.iter().any(|c: &HomeChip| c.title == title) {
                chips.push(HomeChip {
                    title,
                    params,
                    selected,
                });
            }
        }
    }
    chips
}

pub fn extract_home_continuation(data: &Value) -> Option<String> {
    let mut tokens = Vec::new();
    collect_objects(data, "nextContinuationData", &mut tokens);
    for tok in tokens {
        if let Some(c) = tok["continuation"].as_str() {
            if !c.is_empty() {
                return Some(c.to_string());
            }
        }
    }
    None
}

pub fn parse_search_results(data: &Value) -> SearchResults {
    let mut results = SearchResults::default();

    // Parse Top Result card ("musicCardShelfRenderer") first so the exact #1 match surfaces at index 0.
    let mut cards = Vec::new();
    collect_objects(data, "musicCardShelfRenderer", &mut cards);
    for card in cards {
        if let Some(item) = parse_search_card_item(card) {
            match item {
                ShelfItem::Track { track } => {
                    if !results.tracks.iter().any(|t| t.id == track.id) {
                        results.tracks.insert(0, track);
                    }
                }
                ShelfItem::Album { album } => {
                    if !results.albums.iter().any(|a| a.id == album.id) {
                        results.albums.insert(0, album);
                    }
                }
                ShelfItem::Artist { artist } => {
                    if !results.artists.iter().any(|a| a.id == artist.id) {
                        results.artists.insert(0, artist);
                    }
                }
                ShelfItem::Playlist { playlist } => {
                    if !results.playlists.iter().any(|p| p.id == playlist.id) {
                        results.playlists.insert(0, playlist);
                    }
                }
            }
        }
    }

    let mut shelves = Vec::new();
    collect_objects(data, "musicShelfRenderer", &mut shelves);

    for shelf in shelves {
        let Some(contents) = shelf["contents"].as_array() else {
            continue;
        };
        for entry in contents {
            let Some(resp) = entry.get("musicResponsiveListItemRenderer") else {
                continue;
            };
            if let Some(item) = parse_responsive_shelf_item(resp) {
                match item {
                    ShelfItem::Track { track } => {
                        if !results.tracks.iter().any(|t| t.id == track.id) {
                            results.tracks.push(track);
                        }
                    }
                    ShelfItem::Album { album } => {
                        if !results.albums.iter().any(|a| a.id == album.id) {
                            results.albums.push(album);
                        }
                    }
                    ShelfItem::Artist { artist } => {
                        if !results.artists.iter().any(|a| a.id == artist.id) {
                            results.artists.push(artist);
                        }
                    }
                    ShelfItem::Playlist { playlist } => {
                        if !results.playlists.iter().any(|p| p.id == playlist.id) {
                            results.playlists.push(playlist);
                        }
                    }
                }
            }
        }
    }

    results
}

fn parse_search_card_item(card: &Value) -> Option<ShelfItem> {
    let title = runs_text(&card["title"])?;
    let cover_url = best_thumbnail(&card["thumbnail"], 544);
    let subtitle_runs = card["subtitle"]["runs"].as_array().cloned().unwrap_or_default();
    let subtitle_text = runs_text(&card["subtitle"]);

    let title_nav = card["title"]["runs"]
        .as_array()
        .and_then(|runs| runs.iter().find(|r| r["navigationEndpoint"].is_object()))
        .map(|r| &r["navigationEndpoint"]);

    let nav = title_nav
        .or_else(|| {
            card["onTap"].is_object().then_some(&card["onTap"])
        })
        .unwrap_or(&card["navigationEndpoint"]);

    if let Some(video_id) = nav["watchEndpoint"]["videoId"].as_str() {
        let (artists, album, _) = extract_artists_from_runs(&subtitle_runs);
        return Some(ShelfItem::Track {
            track: Track {
                id: video_id.to_string(),
                provider: "ytmusic".to_string(),
                provider_id: video_id.to_string(),
                title,
                artists,
                album,
                duration_ms: None,
                cover_url: cover_url
                    .or_else(|| Some(format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"))),
                is_local: false,
                local_path: None,
            },
        });
    }

    let browse_id = nav["browseEndpoint"]["browseId"].as_str()?;
    let page_type = nav["browseEndpoint"]["browseEndpointContextSupportedConfigs"]
        ["browseEndpointContextMusicConfig"]["pageType"]
        .as_str()
        .unwrap_or("");

    if page_type.contains("ARTIST") || browse_id.starts_with("UC") {
        return Some(ShelfItem::Artist {
            artist: ArtistSummary {
                id: browse_id.to_string(),
                name: title,
                subscribers: subtitle_text,
                cover_url,
            },
        });
    }

    if page_type.contains("PLAYLIST")
        || browse_id.starts_with("VL")
        || browse_id.starts_with("PL")
        || browse_id.starts_with("RDCLAK")
    {
        return Some(ShelfItem::Playlist {
            playlist: RemotePlaylistSummary {
                id: browse_id.to_string(),
                title,
                author: subtitle_text,
                track_count: None,
                cover_url,
            },
        });
    }

    let (artists, _, mut year) = extract_artists_from_runs(&subtitle_runs);
    let raw_kind = subtitle_runs
        .first()
        .and_then(|r| r["text"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let kind = match raw_kind {
        Some(token) if token.len() == 4 && token.chars().all(|c| c.is_ascii_digit()) => {
            if year.is_none() {
                year = Some(token.to_string());
            }
            Some("Album".to_string())
        }
        Some(token) => Some(token.to_string()),
        None => None,
    };
    Some(ShelfItem::Album {
        album: AlbumSummary {
            id: browse_id.to_string(),
            title,
            artists,
            year,
            cover_url,
            kind,
        },
    })
}

fn parse_album_detail(browse_id: &str, data: &Value) -> AlbumDetail {
    let header = find_first_object(data, "musicResponsiveHeaderRenderer")
        .or_else(|| find_first_object(data, "musicDetailHeaderRenderer"));

    let title = header
        .and_then(|h| runs_text(&h["title"]))
        .unwrap_or_else(|| "Album".to_string());
    let cover_url = header.and_then(|h| best_thumbnail(&h["thumbnail"], 800));
    let description = header.and_then(|h| {
        runs_text(&h["description"]["musicDescriptionShelfRenderer"]["description"])
            .or_else(|| runs_text(&h["description"]))
    });

    let mut sub_runs = Vec::new();
    if let Some(h) = header {
        if let Some(runs) = h["straplineTextOne"]["runs"].as_array() {
            sub_runs.extend(runs.iter().cloned());
        }
        if let Some(runs) = h["subtitle"]["runs"].as_array() {
            sub_runs.extend(runs.iter().cloned());
        }
    }
    let (artists, _, year) = extract_artists_from_runs(&sub_runs);

    let album_ref = AlbumRef {
        id: Some(browse_id.to_string()),
        name: title.clone(),
    };

    let mut tracks = Vec::new();
    let mut rows = Vec::new();
    collect_objects(data, "musicResponsiveListItemRenderer", &mut rows);
    for row in rows {
        if let Some(mut trk) =
            parse_responsive_track(row, Some(&album_ref), cover_url.as_deref())
        {
            if trk.artists.is_empty() {
                trk.artists = artists.clone();
            }
            tracks.push(trk);
        }
    }

    AlbumDetail {
        id: browse_id.to_string(),
        title,
        artists,
        year,
        description,
        cover_url,
        tracks,
    }
}

fn parse_artist_detail(browse_id: &str, data: &Value) -> ArtistDetail {
    let header = find_first_object(data, "musicImmersiveHeaderRenderer")
        .or_else(|| find_first_object(data, "musicVisualHeaderRenderer"));

    let name = header
        .and_then(|h| runs_text(&h["title"]))
        .unwrap_or_else(|| "Artist".to_string());
    let description = header.and_then(|h| runs_text(&h["description"]));
    let cover_url = header.and_then(|h| best_thumbnail(&h["thumbnail"], 800));
    let subscribers = header.and_then(|h| {
        runs_text(&h["subscriptionButton"]["subscribeButtonRenderer"]["subscriberCountText"])
    });

    let mut top_songs = Vec::new();
    let mut flat_shelves = Vec::new();
    collect_objects(data, "musicShelfRenderer", &mut flat_shelves);
    for shelf in flat_shelves {
        if let Some(contents) = shelf["contents"].as_array() {
            for entry in contents {
                if let Some(resp) = entry.get("musicResponsiveListItemRenderer") {
                    if let Some(trk) = parse_responsive_track(resp, None, None) {
                        top_songs.push(trk);
                    }
                }
            }
        }
    }

    let mut albums = Vec::new();
    let mut singles = Vec::new();
    let mut carousels = Vec::new();
    collect_objects(data, "musicCarouselShelfRenderer", &mut carousels);
    for shelf in carousels {
        let title = runs_text(
            &shelf["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"],
        )
        .unwrap_or_default()
        .to_ascii_lowercase();
        let is_single = title.contains("single");
        if let Some(contents) = shelf["contents"].as_array() {
            for entry in contents {
                if let Some(two_row) = entry.get("musicTwoRowItemRenderer") {
                    if let Some(ShelfItem::Album { album }) = parse_two_row_item(two_row) {
                        if is_single {
                            singles.push(album);
                        } else if title.contains("album") {
                            albums.push(album);
                        }
                    }
                }
            }
        }
    }

    ArtistDetail {
        id: browse_id.to_string(),
        name,
        description,
        subscribers,
        cover_url,
        top_songs,
        albums,
        singles,
    }
}

fn parse_playlist_detail(browse_id: &str, data: &Value) -> RemotePlaylistDetail {
    let header = find_first_object(data, "musicResponsiveHeaderRenderer")
        .or_else(|| find_first_object(data, "musicDetailHeaderRenderer"));

    let title = header
        .and_then(|h| runs_text(&h["title"]))
        .unwrap_or_else(|| "Playlist".to_string());
    let author = header.and_then(|h| {
        runs_text(&h["straplineTextOne"]).or_else(|| runs_text(&h["subtitle"]))
    });
    let description = header.and_then(|h| {
        runs_text(&h["description"]["musicDescriptionShelfRenderer"]["description"])
            .or_else(|| runs_text(&h["description"]))
    });
    let cover_url = header.and_then(|h| best_thumbnail(&h["thumbnail"], 800));

    let mut tracks = Vec::new();
    let mut rows = Vec::new();
    let scope = find_first_object(data, "musicPlaylistShelfRenderer").unwrap_or(data);
    collect_objects(scope, "musicResponsiveListItemRenderer", &mut rows);
    for row in rows {
        if let Some(trk) = parse_responsive_track(row, None, cover_url.as_deref()) {
            tracks.push(trk);
        }
    }

    RemotePlaylistDetail {
        id: browse_id.to_string(),
        title,
        author,
        description,
        cover_url,
        tracks,
        continuation: None,
    }
}

fn parse_radio_tracks(data: &Value) -> Vec<Track> {
    let mut tracks = Vec::new();
    let mut items = Vec::new();
    collect_objects(data, "playlistPanelVideoRenderer", &mut items);

    for item in items {
        let Some(video_id) = item["videoId"].as_str() else {
            continue;
        };
        let title = runs_text(&item["title"]).unwrap_or_else(|| "Untitled".to_string());
        let runs = item["longBylineText"]["runs"]
            .as_array()
            .or_else(|| item["shortBylineText"]["runs"].as_array())
            .cloned()
            .unwrap_or_default();
        let (artists, album, _) = extract_artists_from_runs(&runs);
        let duration_ms = runs_text(&item["lengthText"]).and_then(|s| parse_duration_ms(&s));
        let cover_url = best_thumbnail(&item["thumbnail"], 544)
            .or_else(|| Some(format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg")));

        tracks.push(Track {
            id: video_id.to_string(),
            provider: "ytmusic".to_string(),
            provider_id: video_id.to_string(),
            title,
            artists,
            album,
            duration_ms,
            cover_url,
            is_local: false,
            local_path: None,
        });
    }

    tracks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_home_chips_and_continuation() {
        let sample = json!({
            "contents": {
                "singleColumnBrowseResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "header": {
                                        "chipCloudRenderer": {
                                            "chips": [
                                                {
                                                    "chipCloudChipRenderer": {
                                                        "text": { "runs": [{ "text": "Energize" }] },
                                                        "isSelected": false,
                                                        "navigationEndpoint": {
                                                            "browseEndpoint": { "browseId": "FEmusic_home", "params": "ggMPOg1uX1JOQWZFeDByc2Jm" }
                                                        }
                                                    }
                                                },
                                                {
                                                    "chipCloudChipRenderer": {
                                                        "text": { "runs": [{ "text": "Relax" }] },
                                                        "isSelected": true,
                                                        "navigationEndpoint": {
                                                            "browseEndpoint": { "browseId": "FEmusic_home", "params": "ggMPOg1uX1NPTUVfUkVMQVhfUEFSQU0=" }
                                                        }
                                                    }
                                                }
                                            ]
                                        }
                                    },
                                    "continuations": [{
                                        "nextContinuationData": { "continuation": "4qmFsgI_HOME_TOKEN" }
                                    }]
                                }
                            }
                        }
                    }]
                }
            }
        });

        let chips = parse_home_chips(&sample);
        assert_eq!(chips.len(), 2);
        assert_eq!(chips[0].title, "Energize");
        assert!(!chips[0].selected);
        assert_eq!(chips[1].title, "Relax");
        assert!(chips[1].selected);
        assert_eq!(
            extract_home_continuation(&sample).as_deref(),
            Some("4qmFsgI_HOME_TOKEN")
        );
    }

    #[test]
    fn normalize_playlist_browse_id_maps_lm_to_vllm() {
        assert_eq!(normalize_playlist_browse_id("LM"), "VLLM");
        assert_eq!(normalize_playlist_browse_id("VLLM"), "VLLM");
        assert_eq!(
            normalize_playlist_browse_id("FEmusic_liked_videos"),
            "FEmusic_liked_videos"
        );
        assert_eq!(normalize_playlist_browse_id("PL12345"), "VLPL12345");
    }

    #[test]
    fn resizes_googleusercontent_thumbnails_and_parses_durations() {
        let thumbs = json!({
            "thumbnails": [
                { "url": "https://lh3.googleusercontent.com/abc=w120-h120-l90-rj", "width": 120, "height": 120 },
                { "url": "https://lh3.googleusercontent.com/abc=w226-h226-l90-rj", "width": 226, "height": 226 }
            ]
        });
        let resized = best_thumbnail(&thumbs, 544).expect("resized url");
        assert!(resized.contains("=w544-h544-l90-rj"));

        assert_eq!(parse_duration_ms("3:45"), Some(225_000));
        assert_eq!(parse_duration_ms("1:02:05"), Some(3_725_000));
        assert_eq!(parse_duration_ms("bad"), None);
    }

    #[test]
    fn parses_home_shelf_and_search_items() {
        let sample = json!({
            "contents": {
                "singleColumnBrowseResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [{
                                        "musicCarouselShelfRenderer": {
                                            "header": {
                                                "musicCarouselShelfBasicHeaderRenderer": {
                                                    "title": { "runs": [{ "text": "Quick picks" }] }
                                                }
                                            },
                                            "contents": [{
                                                "musicResponsiveListItemRenderer": {
                                                    "playlistItemData": { "videoId": "dQw4w9WgXcQ" },
                                                    "thumbnail": {
                                                        "musicThumbnailRenderer": {
                                                            "thumbnail": {
                                                                "thumbnails": [{ "url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg", "width": 480, "height": 360 }]
                                                            }
                                                        }
                                                    },
                                                    "flexColumns": [
                                                        {
                                                            "musicResponsiveListItemFlexColumnRenderer": {
                                                                "text": { "runs": [{ "text": "Midnight Signal" }] }
                                                            }
                                                        },
                                                        {
                                                            "musicResponsiveListItemFlexColumnRenderer": {
                                                                "text": {
                                                                    "runs": [
                                                                        {
                                                                            "text": "Kairo",
                                                                            "navigationEndpoint": {
                                                                                "browseEndpoint": { "browseId": "UC12345" }
                                                                            }
                                                                        },
                                                                        { "text": " • " },
                                                                        { "text": "3:32" }
                                                                    ]
                                                                }
                                                            }
                                                        }
                                                    ]
                                                }
                                            }]
                                        }
                                    }]
                                }
                            }
                        }
                    }]
                }
            }
        });

        let shelves = parse_home_shelves(&sample);
        assert_eq!(shelves.len(), 1);
        assert_eq!(shelves[0].title, "Quick picks");
        assert_eq!(shelves[0].items.len(), 1);
        match &shelves[0].items[0] {
            ShelfItem::Track { track } => {
                assert_eq!(track.id, "dQw4w9WgXcQ");
                assert_eq!(track.title, "Midnight Signal");
                assert_eq!(track.artists[0].name, "Kairo");
                assert_eq!(track.duration_ms, Some(212_000));
            }
            other => panic!("expected track, got {other:?}"),
        }
    }

    #[test]
    fn validates_numeric_page_id() {
        assert!(is_valid_page_id("1234567890"));
        assert!(!is_valid_page_id(""));
        assert!(!is_valid_page_id("UC12345"));
        assert!(!is_valid_page_id("abc"));
    }

    #[test]
    fn detects_premium_from_account_menu_and_memberships_browse() {
        let menu_paid_no_upsell = json!({
            "actions": [{
                "openPopupAction": {
                    "popup": {
                        "multiPageMenuRenderer": {
                            "sections": [{
                                "multiPageMenuSectionRenderer": {
                                    "items": [{
                                        "compactLinkRenderer": {
                                            "title": { "runs": [{ "text": "Paid memberships" }] },
                                            "navigationEndpoint": {
                                                "browseEndpoint": {
                                                    "browseId": "FEmemberships_and_purchases"
                                                }
                                            }
                                        }
                                    }]
                                }
                            }]
                        }
                    }
                }
            }]
        });
        assert!(!detect_premium_from_account_menu(&menu_paid_no_upsell));

        let menu_active = json!({
            "items": [{ "text": "YouTube Music Premium" }]
        });
        assert!(detect_premium_from_account_menu(&menu_active));

        let menu_with_upsell = json!({
            "items": [
                { "text": "Paid memberships" },
                { "text": "Get Music Premium" }
            ]
        });
        assert!(!detect_premium_from_account_menu(&menu_with_upsell));

        let browse_active = json!({
            "contents": [{
                "text": "YouTube Premium",
                "button": { "text": "Manage membership" }
            }]
        });
        assert!(detect_premium_from_memberships_browse(&browse_active));

        let browse_upsell = json!({
            "contents": [{
                "text": "Get Music Premium",
                "subtitle": "Premium Individual • $10.99/mo",
                "button": { "text": "Try it free" }
            }]
        });
        assert!(!detect_premium_from_memberships_browse(&browse_upsell));
    }

    #[test]
    fn extracts_playlist_continuation_tokens() {
        // Page 1 has BOTH a playlist shelf continuationItemRenderer and a document-level
        // "Suggestions" nextContinuationData; we must pick only the playlist shelf token.
        let page1 = json!({
            "contents": {
                "twoColumnBrowseResultsRenderer": {
                    "secondaryContents": {
                        "sectionListRenderer": {
                            "contents": [{
                                "musicPlaylistShelfRenderer": {
                                    "contents": [{
                                        "continuationItemRenderer": {
                                            "continuationEndpoint": {
                                                "continuationCommand": { "token": "tok_playlist_page2" }
                                            }
                                        }
                                    }]
                                }
                            }],
                            "continuations": [{
                                "nextContinuationData": { "continuation": "tok_suggestions_wrong" }
                            }]
                        }
                    }
                }
            }
        });
        assert_eq!(
            extract_playlist_page1_token(&page1).as_deref(),
            Some("tok_playlist_page2")
        );

        let page2 = json!({
            "onResponseReceivedActions": [{
                "appendContinuationItemsAction": {
                    "continuationItems": [
                        {
                            "musicResponsiveListItemRenderer": {
                                "playlistItemData": { "videoId": "abc123def45" },
                                "flexColumns": [{
                                    "musicResponsiveListItemFlexColumnRenderer": {
                                        "text": { "runs": [{ "text": "Song 101" }] }
                                    }
                                }]
                            }
                        },
                        {
                            "continuationItemRenderer": {
                                "continuationEndpoint": {
                                    "continuationCommand": { "token": "tok_playlist_page3" }
                                }
                            }
                        }
                    ]
                }
            }]
        });
        let (tracks, next_tok) = parse_playlist_continuation_page(&page2, None);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].id, "abc123def45");
        assert_eq!(next_tok.as_deref(), Some("tok_playlist_page3"));
        assert_eq!(extract_playlist_page1_token(&json!({})), None);
    }

    #[test]
    fn parses_search_top_result_card() {
        let search_payload = json!({
            "contents": {
                "tabbedSearchResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [{
                                        "musicCardShelfRenderer": {
                                            "title": {
                                                "runs": [{
                                                    "text": "New Divide",
                                                    "navigationEndpoint": {
                                                        "watchEndpoint": { "videoId": "ysSxxIqKNN0" }
                                                    }
                                                }]
                                            },
                                            "subtitle": {
                                                "runs": [
                                                    { "text": "Song" },
                                                    { "text": " • " },
                                                    {
                                                        "text": "Linkin Park",
                                                        "navigationEndpoint": {
                                                            "browseEndpoint": { "browseId": "UCZU9T1ceaOgwfLRq7OKFU4Q" }
                                                        }
                                                    }
                                                ]
                                            }
                                        }
                                    }]
                                }
                            }
                        }
                    }]
                }
            }
        });
        let res = parse_search_results(&search_payload);
        assert_eq!(res.tracks.len(), 1);
        assert_eq!(res.tracks[0].id, "ysSxxIqKNN0");
        assert_eq!(res.tracks[0].title, "New Divide");
        assert_eq!(res.tracks[0].artists[0].name, "Linkin Park");
    }

    #[test]
    fn retryable_status_classification() {
        for code in [408, 429, 500, 502, 503, 504] {
            assert!(
                is_retryable_status(reqwest::StatusCode::from_u16(code).unwrap()),
                "expected {code} to be retryable"
            );
        }
        for code in [200, 400, 401, 403, 404] {
            assert!(
                !is_retryable_status(reqwest::StatusCode::from_u16(code).unwrap()),
                "expected {code} not to be retryable"
            );
        }
    }

    #[test]
    fn retry_backoff_increases_and_caps() {
        assert_eq!(retry_backoff_ms(1), 350);
        assert_eq!(retry_backoff_ms(2), 900);
        assert_eq!(retry_backoff_ms(3), 2000);
        assert!(retry_backoff_ms(1) < retry_backoff_ms(2));
        assert!(retry_backoff_ms(2) < retry_backoff_ms(3));
        assert!(retry_backoff_ms(3) <= 4000);
        assert_eq!(retry_backoff_ms(10), 4000);
    }
}
