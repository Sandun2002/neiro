pub mod auth;
pub mod innertube;
pub mod signin;
pub mod stream;

use crate::db::Database;
use crate::error::AppResult;
use crate::models::{
    AlbumDetail, AppSettings, ArtistDetail, HomeFeed, HomeShelf, PlaylistPage,
    RemotePlaylistDetail, SearchResults, StreamInfo, Track, YtmAccountStatus, YtmCookie,
};
use innertube::InnerTubeClient;
use stream::StreamCache;

pub struct YtMusicService {
    pub client: InnerTubeClient,
    pub stream_cache: StreamCache,
}

impl YtMusicService {
    pub fn new() -> Self {
        Self {
            client: InnerTubeClient::new(),
            stream_cache: StreamCache::default(),
        }
    }

    fn auth_context(&self, db: &Database) -> AppResult<(Vec<YtmCookie>, YtmAccountStatus)> {
        let cookies = db.get_ytm_cookies()?;
        let account = db.get_ytm_account_status()?;
        Ok((cookies, account))
    }

    pub async fn home(&self, db: &Database) -> AppResult<Vec<HomeShelf>> {
        let (cookies, account) = self.auth_context(db)?;
        self.client.fetch_home(&cookies, &account).await
    }

    pub async fn home_feed(
        &self,
        db: &Database,
        params: Option<&str>,
    ) -> AppResult<HomeFeed> {
        let (cookies, account) = self.auth_context(db)?;
        self.client.fetch_home_feed(params, &cookies, &account).await
    }

    pub async fn home_continuation(
        &self,
        db: &Database,
        continuation: &str,
    ) -> AppResult<HomeFeed> {
        let (cookies, account) = self.auth_context(db)?;
        self.client
            .fetch_home_continuation(continuation, &cookies, &account)
            .await
    }

    pub async fn search(
        &self,
        db: &Database,
        query: &str,
        filter: Option<&str>,
    ) -> AppResult<SearchResults> {
        let (cookies, account) = self.auth_context(db)?;
        self.client.search(query, filter, &cookies, &account).await
    }

    pub async fn suggest(&self, db: &Database, query: &str) -> AppResult<Vec<String>> {
        let (cookies, account) = self.auth_context(db)?;
        self.client.suggest(query, &cookies, &account).await
    }

    pub async fn album(&self, db: &Database, browse_id: &str) -> AppResult<AlbumDetail> {
        let (cookies, account) = self.auth_context(db)?;
        self.client.fetch_album(browse_id, &cookies, &account).await
    }

    pub async fn artist(&self, db: &Database, browse_id: &str) -> AppResult<ArtistDetail> {
        let (cookies, account) = self.auth_context(db)?;
        self.client.fetch_artist(browse_id, &cookies, &account).await
    }

    pub async fn playlist(
        &self,
        db: &Database,
        browse_id: &str,
    ) -> AppResult<RemotePlaylistDetail> {
        let (cookies, account) = self.auth_context(db)?;
        self.client.fetch_playlist(browse_id, &cookies, &account).await
    }

    pub async fn playlist_continuation(
        &self,
        db: &Database,
        continuation: &str,
        fallback_cover: Option<&str>,
    ) -> AppResult<PlaylistPage> {
        let (cookies, account) = self.auth_context(db)?;
        self.client
            .fetch_playlist_continuation(continuation, fallback_cover, &cookies, &account)
            .await
    }

    pub async fn library_playlists(
        &self,
        db: &Database,
    ) -> AppResult<Vec<crate::models::RemotePlaylistSummary>> {
        let (cookies, account) = self.auth_context(db)?;
        self.client.fetch_library_playlists(&cookies, &account).await
    }

    pub async fn report_playback(
        &self,
        db: &Database,
        video_id: &str,
        event: &str,
        elapsed_secs: f64,
        cpn: &str,
    ) -> AppResult<()> {
        let (cookies, account) = self.auth_context(db)?;
        self.client
            .report_playback(video_id, event, elapsed_secs, cpn, &cookies, &account)
            .await
    }

    pub async fn radio(&self, db: &Database, video_id: &str) -> AppResult<Vec<Track>> {
        let (cookies, account) = self.auth_context(db)?;
        self.client.fetch_radio(video_id, &cookies, &account).await
    }

    pub async fn set_like(&self, db: &Database, video_id: &str, liked: bool) -> AppResult<()> {
        let (cookies, account) = self.auth_context(db)?;
        if !account.signed_in || !auth::is_signed_in_cookies(&cookies) {
            return Ok(());
        }
        self.client
            .set_like_status(video_id, liked, &cookies, &account)
            .await
    }

    pub async fn verify_and_save_cookies(
        &self,
        db: &Database,
        cookies: Vec<YtmCookie>,
    ) -> AppResult<YtmAccountStatus> {
        if !auth::is_signed_in_cookies(&cookies) {
            return Err(crate::error::AppError::InvalidInput(
                "cookies do not include a valid YouTube Music session (__Secure-3PAPISID or SAPISID)".into(),
            ));
        }
        let status = self.client.fetch_account_info(&cookies).await?;
        db.save_ytm_cookies(&cookies)?;
        db.save_ytm_account(&status)?;
        self.stream_cache.clear().await;
        stream::clear_auth_cooldown();
        Ok(status)
    }

    pub async fn refresh_account(&self, db: &Database) -> AppResult<YtmAccountStatus> {
        let cookies = db.get_ytm_cookies()?;
        if !auth::is_signed_in_cookies(&cookies) {
            return db.clear_ytm_account();
        }
        let status = self.client.fetch_account_info(&cookies).await?;
        db.save_ytm_account(&status)
    }

    pub async fn resolve_stream(
        &self,
        video_id: &str,
        settings: &AppSettings,
        db: &Database,
    ) -> AppResult<StreamInfo> {
        self.resolve_stream_with_quality(video_id, settings, db, None)
            .await
    }

    pub async fn resolve_stream_with_quality(
        &self,
        video_id: &str,
        settings: &AppSettings,
        db: &Database,
        quality_override: Option<&str>,
    ) -> AppResult<StreamInfo> {
        let cookies = db.get_ytm_cookies()?;
        let account = db.get_ytm_account_status()?;
        let effective_quality = quality_override.unwrap_or(&settings.ytm_audio_quality);
        let with_account = effective_quality != "low"
            && settings.ytm_stream_with_account
            && account.signed_in
            && auth::is_signed_in_cookies(&cookies);
        stream::resolve_stream(
            &self.client.http,
            &self.client.http_fresh,
            &self.client.dns,
            &self.stream_cache,
            video_id,
            effective_quality,
            &cookies,
            with_account,
        )
        .await
    }

    pub async fn invalidate_stream(&self, video_id: &str) {
        self.stream_cache.invalidate_video(video_id).await;
    }
}
