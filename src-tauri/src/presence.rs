use std::sync::Mutex;

use chrono::Utc;
use discord_rich_presence::{activity, DiscordIpc, DiscordIpcClient};

use crate::models::PresencePayload;

const DISCORD_APP_ID: &str = "1316375159537012798";

fn clamp_discord_str(s: &str, fallback: &str) -> String {
    let trimmed = s.trim();
    let base = if trimmed.is_empty() { fallback } else { trimmed };
    let mut out = if base.chars().count() < 2 {
        format!("{base} ")
    } else {
        base.to_string()
    };
    if out.len() > 128 {
        let mut end = 128;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
        if out.chars().count() < 2 {
            out.push(' ');
        }
    }
    out
}

#[derive(Default)]
pub struct PresenceManager {
    client: Mutex<Option<DiscordIpcClient>>,
}

impl PresenceManager {
    pub fn update_sync(&self, payload: Option<PresencePayload>, enabled: bool) {
        let Ok(mut guard) = self.client.lock() else {
            return;
        };

        if !enabled || payload.is_none() {
            if let Some(mut client) = guard.take() {
                let _ = client.clear_activity();
                let _ = client.close();
            }
            return;
        }

        let Some(info) = payload else {
            return;
        };

        if guard.is_none() {
            let Ok(mut client) = DiscordIpcClient::new(DISCORD_APP_ID) else {
                return;
            };
            if client.connect().is_ok() {
                *guard = Some(client);
            } else {
                return;
            }
        }

        if let Some(client) = guard.as_mut() {
            let details = clamp_discord_str(&info.title, "Listening on Neiro");
            let artist = clamp_discord_str(&info.artist, "Unknown Artist");
            let raw_state = if info.is_playing {
                format!("by {artist}")
            } else {
                format!("Paused · {artist}")
            };
            let state_line = clamp_discord_str(&raw_state, "Neiro");

            let mut act = activity::Activity::new()
                .details(&details)
                .state(&state_line);

            if info.is_playing {
                if let (Some(elapsed), Some(duration)) = (info.elapsed_secs, info.duration_secs) {
                    if duration > 0 {
                        let now = Utc::now().timestamp();
                        let start = now - elapsed.max(0);
                        let end = start + duration;
                        act = act.timestamps(activity::Timestamps::new().start(start).end(end));
                    }
                }
            }

            if client.set_activity(act).is_err() {
                // Reconnect cleanly next tick if Discord restarted
                let _ = client.close();
                *guard = None;
            }
        }
    }
}
