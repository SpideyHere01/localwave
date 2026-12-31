use crate::model::{sanitize_filename, Track};
use crate::providers::USER_AGENT;
use anyhow::{bail, Context, Result};
use futures::StreamExt;
use reqwest::Client;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Download a track into the music folder (or return its local path).
/// Writes to a `.part` file first, then renames, so a failed
/// download never leaves a broken song in the library.
pub async fn download_track(client: &Client, track: &Track, music_dir: &Path) -> Result<PathBuf> {
    if let Some(path) = &track.local_path {
        return Ok(path.clone());
    }
    let url = track
        .download_url
        .as_deref()
        .context("track has no download URL")?;

    std::fs::create_dir_all(music_dir)?;
    let ext: String = track
        .format
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    let ext = if ext.is_empty() { "mp3".to_string() } else { ext };
    let base = sanitize_filename(&format!("{} - {}", track.artist, track.title));
    let mut dest = music_dir.join(format!("{base}.{ext}"));
    let mut n = 2;
    while dest.exists() {
        dest = music_dir.join(format!("{base} ({n}).{ext}"));
        n += 1;
    }
    let part = dest.with_extension(format!("{ext}.part"));

    println!("Downloading {} {} ...", track.badge(), track.title);
    let resp = client
        .get(url)
        .header(reqwest::header::USER_AGENT, USER_AGENT)
        .send()
        .await?
        .error_for_status()
        .with_context(|| format!("download failed from {}", track.source.name()))?;

    let total = resp.content_length();
    let mut stream = resp.bytes_stream();
    let mut file = std::fs::File::create(&part)?;
    let mut done: u64 = 0;
    let mut last_print = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        file.write_all(&chunk)?;
        done += chunk.len() as u64;
        if done - last_print >= 1024 * 1024 {
            last_print = done;
            match total {
                Some(t) if t > 0 => {
                    print!("\r  {:.1} / {:.1} MB", done as f64 / 1e6, t as f64 / 1e6)
                }
                _ => print!("\r  {:.1} MB", done as f64 / 1e6),
            }
            let _ = std::io::stdout().flush();
        }
    }
    file.flush()?;
    drop(file);
    if done == 0 {
        let _ = std::fs::remove_file(&part);
        bail!("downloaded file was empty");
    }
    std::fs::rename(&part, &dest)?;
    println!("\rSaved to {}", dest.display());
    Ok(dest)
}
