use super::{BoxFut, MusicProvider, USER_AGENT};
use crate::model::{match_score, Source, Track};
use anyhow::Result;
use reqwest::Client;
use serde_json::Value;

/// Audius — free indie/electronic/hip-hop, public API, no key.
/// Only downloadable tracks are returned, and downloads use the
/// original uploaded file (often WAV = lossless), not the
/// 128kbps stream.
pub struct AudiusProvider;

const APP_NAME: &str = "LocalWave";

impl MusicProvider for AudiusProvider {
    fn name(&self) -> &'static str {
        "Audius"
    }

    fn search<'a>(&'a self, client: &'a Client, query: &'a str) -> BoxFut<'a, Result<Vec<Track>>> {
        Box::pin(async move {
            let resp: Value = client
                .get("https://api.audius.co/v1/tracks/search")
                .header(reqwest::header::USER_AGENT, USER_AGENT)
                .query(&[
                    ("query", query),
                    ("only_downloadable", "true"),
                    ("app_name", APP_NAME),
                ])
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;

            let mut tracks = Vec::new();
            if let Some(data) = resp["data"].as_array() {
                for r in data.iter().take(10) {
                    let downloadable = r["is_downloadable"]
                        .as_bool()
                        .or_else(|| r["downloadable"].as_bool())
                        .unwrap_or(false);
                    if !downloadable {
                        continue;
                    }
                    let Some(id) = r["id"].as_str() else {
                        continue;
                    };
                    let title = r["title"].as_str().unwrap_or("Untitled").to_string();
                    let artist = r["user"]["name"]
                        .as_str()
                        .unwrap_or("Unknown Artist")
                        .to_string();
                    let format = r["orig_filename"]
                        .as_str()
                        .and_then(|f| f.rsplit('.').next())
                        .map(|e| e.to_lowercase())
                        .filter(|e| {
                            ["flac", "wav", "mp3", "ogg", "opus", "m4a", "aiff"]
                                .contains(&e.as_str())
                        })
                        .unwrap_or_else(|| "mp3".to_string());
                    tracks.push(Track {
                        score: match_score(query, &title, &artist),
                        title,
                        artist,
                        album: None,
                        duration_secs: r["duration"].as_u64(),
                        format,
                        source: Source::Audius,
                        download_url: Some(format!(
                            "https://api.audius.co/v1/tracks/{id}/download?app_name={APP_NAME}"
                        )),
                        local_path: None,
                        license: None,
                    });
                }
            }
            Ok(tracks)
        })
    }
}
