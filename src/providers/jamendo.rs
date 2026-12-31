use super::{BoxFut, MusicProvider, USER_AGENT};
use crate::model::{match_score, Source, Track};
use anyhow::{bail, Result};
use reqwest::Client;
use serde_json::Value;

/// Jamendo — free indie music, official API.
/// Needs a free client_id from https://devportal.jamendo.com
/// (set JAMENDO_CLIENT_ID). Only tracks the artist allows
/// downloading are returned.
pub struct JamendoProvider {
    pub client_id: String,
}

impl MusicProvider for JamendoProvider {
    fn name(&self) -> &'static str {
        "Jamendo"
    }

    fn search<'a>(&'a self, client: &'a Client, query: &'a str) -> BoxFut<'a, Result<Vec<Track>>> {
        Box::pin(async move {
            if self.client_id.trim().is_empty() {
                bail!("no Jamendo client_id configured");
            }
            let resp: Value = client
                .get("https://api.jamendo.com/v3.0/tracks/")
                .header(reqwest::header::USER_AGENT, USER_AGENT)
                .query(&[
                    ("client_id", self.client_id.as_str()),
                    ("format", "json"),
                    ("limit", "10"),
                    ("search", query),
                    ("audioformat", "mp32"), // higher-bitrate MP3
                    ("include", "musicinfo"),
                ])
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;

            let mut tracks = Vec::new();
            if let Some(results) = resp["results"].as_array() {
                for r in results {
                    let allowed = r["audiodownload_allowed"].as_bool().unwrap_or(false);
                    let download_url = r["audiodownload"].as_str().unwrap_or("");
                    if !allowed || download_url.is_empty() {
                        continue;
                    }
                    let title = r["name"].as_str().unwrap_or("Untitled").to_string();
                    let artist = r["artist_name"]
                        .as_str()
                        .unwrap_or("Unknown Artist")
                        .to_string();
                    tracks.push(Track {
                        score: match_score(query, &title, &artist),
                        title,
                        artist,
                        album: r["album_name"].as_str().map(|s| s.to_string()),
                        duration_secs: r["duration"].as_u64(),
                        format: "mp3".to_string(),
                        source: Source::Jamendo,
                        download_url: Some(download_url.to_string()),
                        local_path: None,
                        license: r["license_ccurl"].as_str().map(|s| s.to_string()),
                    });
                }
            }
            Ok(tracks)
        })
    }
}
