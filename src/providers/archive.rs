use super::{BoxFut, MusicProvider, USER_AGENT};
use crate::model::{match_score, normalize, Source, Track};
use anyhow::Result;
use reqwest::Client;
use serde_json::Value;

/// Internet Archive — free FLAC/WAV/MP3, no API key.
/// Restricted to collections that are explicitly shareable
/// (live tapes, netlabels, public-domain / CC audio).
pub struct ArchiveProvider;

const AUDIO_EXTS: [&str; 7] = ["flac", "wav", "mp3", "ogg", "opus", "m4a", "aiff"];

fn quality_rank(ext: &str) -> i32 {
    match ext {
        "flac" | "wav" | "aiff" => 3,
        "ogg" | "opus" => 2,
        _ => 1,
    }
}

fn parse_duration(v: &Value) -> Option<u64> {
    match v {
        Value::String(s) => {
            if let Some((m, sec)) = s.split_once(':') {
                let m: u64 = m.trim().parse().ok()?;
                let sec: f64 = sec.trim().parse().ok()?;
                Some(m * 60 + sec as u64)
            } else {
                s.trim().parse::<f64>().ok().map(|f| f as u64)
            }
        }
        Value::Number(n) => n.as_f64().map(|f| f as u64),
        _ => None,
    }
}

fn creator_name(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .filter_map(|x| x.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        _ => "Unknown Artist".to_string(),
    }
}

fn encode_segment(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

impl MusicProvider for ArchiveProvider {
    fn name(&self) -> &'static str {
        "Archive"
    }

    fn search<'a>(&'a self, client: &'a Client, query: &'a str) -> BoxFut<'a, Result<Vec<Track>>> {
        Box::pin(async move {
            let q = format!(
                "({query}) AND mediatype:audio AND -access-restricted-item:true \
                 AND (collection:etree OR collection:netlabels OR collection:audio_music \
                 OR collection:georgeblood OR collection:78rpm OR collection:opensource_audio)"
            );
            let resp: Value = client
                .get("https://archive.org/advancedsearch.php")
                .header(reqwest::header::USER_AGENT, USER_AGENT)
                .query(&[
                    ("q", q.as_str()),
                    ("fl[]", "identifier"),
                    ("fl[]", "title"),
                    ("fl[]", "creator"),
                    ("fl[]", "licenseurl"),
                    ("rows", "8"),
                    ("output", "json"),
                ])
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;

            let docs = resp["response"]["docs"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let query_tokens: Vec<String> = normalize(query)
                .split_whitespace()
                .filter(|t| t.len() > 2)
                .map(|t| t.to_string())
                .collect();

            // Fetch item metadata in parallel; Archive can be slow.
            let meta_futures = docs.iter().map(|doc| {
                let id = doc["identifier"].as_str().unwrap_or("").to_string();
                async move {
                    if id.is_empty() {
                        return Value::Null;
                    }
                    match client
                        .get(format!("https://archive.org/metadata/{id}"))
                        .header(reqwest::header::USER_AGENT, USER_AGENT)
                        .send()
                        .await
                    {
                        Ok(r) => match r.error_for_status() {
                            Ok(r) => r.json().await.unwrap_or(Value::Null),
                            Err(_) => Value::Null,
                        },
                        Err(_) => Value::Null,
                    }
                }
            });
            let metas = futures::future::join_all(meta_futures).await;

            let mut tracks = Vec::new();
            for (doc, meta) in docs.iter().zip(metas.iter()) {
                if tracks.len() >= 12 {
                    break;
                }
                let Some(id) = doc["identifier"].as_str() else {
                    continue;
                };
                let item_title = doc["title"].as_str().unwrap_or(id).to_string();
                let artist = creator_name(&doc["creator"]);
                let license = doc["licenseurl"].as_str().map(|s| s.to_string());

                let mut files: Vec<(i32, Track)> = Vec::new();
                if let Some(arr) = meta["files"].as_array() {
                    for f in arr {
                        let Some(name) = f["name"].as_str() else {
                            continue;
                        };
                        let ext = name
                            .rsplit('.')
                            .next()
                            .unwrap_or("")
                            .to_lowercase();
                        if !AUDIO_EXTS.contains(&ext.as_str()) {
                            continue;
                        }
                        // Skip derivative previews that duplicate the original.
                        if name.contains("_64kb") || name.contains("_sample") {
                            continue;
                        }
                        let title = f["title"]
                            .as_str()
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| {
                                name.rsplit('/')
                                    .next()
                                    .unwrap_or(name)
                                    .rsplit_once('.')
                                    .map(|(stem, _)| stem.to_string())
                                    .unwrap_or_else(|| name.to_string())
                            });
                        let score = match_score(query, &title, &artist)
                            .max(match_score(query, &item_title, &artist) / 2);
                        files.push((
                            quality_rank(&ext),
                            Track {
                                title,
                                artist: artist.clone(),
                                album: Some(item_title.clone()),
                                duration_secs: parse_duration(&f["length"]),
                                format: ext,
                                source: Source::Archive,
                                download_url: Some(format!(
                                    "https://archive.org/download/{}/{}",
                                    encode_segment(id),
                                    name.split('/')
                                        .map(encode_segment)
                                        .collect::<Vec<_>>()
                                        .join("/")
                                )),
                                local_path: None,
                                license: license.clone(),
                                score,
                            },
                        ));
                    }
                }

                // Prefer files whose title matches the query; else best quality first.
                let matching: Vec<&(i32, Track)> = files
                    .iter()
                    .filter(|(_, t)| {
                        let hay = normalize(&t.title);
                        query_tokens.iter().any(|tok| hay.contains(tok.as_str()))
                    })
                    .collect();
                let mut chosen: Vec<Track> = if matching.is_empty() {
                    let mut all = files;
                    all.sort_by(|a, b| b.0.cmp(&a.0));
                    all.into_iter().take(2).map(|(_, t)| t).collect()
                } else {
                    let mut m: Vec<Track> =
                        matching.into_iter().map(|(_, t)| t.clone()).collect();
                    m.sort_by(|a, b| {
                        quality_rank(&b.format)
                            .cmp(&quality_rank(&a.format))
                            .then(b.score.cmp(&a.score))
                    });
                    // Keep the best-quality copy per title.
                    let mut seen = std::collections::HashSet::new();
                    m.retain(|t| seen.insert(normalize(&t.title)));
                    m.truncate(3);
                    m
                };
                tracks.append(&mut chosen);
            }
            Ok(tracks)
        })
    }
}
