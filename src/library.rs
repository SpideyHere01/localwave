use crate::model::{match_score, Source, Track};
use anyhow::Result;
use std::path::{Path, PathBuf};

const AUDIO_EXTS: [&str; 8] = ["mp3", "flac", "wav", "ogg", "opus", "m4a", "aac", "aiff"];

pub fn scan_library(music_dir: &Path) -> Vec<Track> {
    let mut tracks = Vec::new();
    let mut stack: Vec<PathBuf> = vec![music_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let Some(ext) = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_lowercase())
            else {
                continue;
            };
            if !AUDIO_EXTS.contains(&ext.as_str()) {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("untitled")
                .to_string();
            // "Artist - Title" convention, else whole stem is the title.
            let (artist, title) = match stem.split_once(" - ") {
                Some((a, t)) => (a.trim().to_string(), t.trim().to_string()),
                None => ("Unknown Artist".to_string(), stem),
            };
            tracks.push(Track {
                title,
                artist,
                album: None,
                duration_secs: None,
                format: ext,
                source: Source::Local,
                download_url: None,
                local_path: Some(path),
                license: None,
                score: 0,
            });
        }
    }
    tracks.sort_by(|a, b| {
        a.artist
            .to_lowercase()
            .cmp(&b.artist.to_lowercase())
            .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    tracks
}

pub fn search_local(music_dir: &Path, query: &str) -> Vec<Track> {
    let mut hits: Vec<Track> = scan_library(music_dir)
        .into_iter()
        .filter_map(|mut t| {
            let s = match_score(query, &t.title, &t.artist);
            if s > 0 {
                t.score = s;
                Some(t)
            } else {
                None
            }
        })
        .collect();
    hits.sort_by(|a, b| b.score.cmp(&a.score));
    hits
}

pub fn ensure_music_dir(music_dir: &Path) -> Result<()> {
    std::fs::create_dir_all(music_dir)?;
    Ok(())
}
