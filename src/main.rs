mod download;
mod library;
mod model;
mod player;
mod providers;
mod tui;

use anyhow::Result;
use clap::{Parser, Subcommand};
use model::{rank_and_dedupe, Track};
use providers::archive::ArchiveProvider;
use providers::audius::AudiusProvider;
use providers::jamendo::JamendoProvider;
use providers::MusicProvider;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Parser)]
#[command(
    name = "localwave",
    about = "Local-first music player: search your music/ folder first, then free providers (Internet Archive, Jamendo, Audius), download, and play."
)]
struct Cli {
    /// Folder where songs are stored
    #[arg(long, env = "MUSIC_DIR", default_value = "music")]
    music_dir: PathBuf,

    /// Free Jamendo API client_id (https://devportal.jamendo.com)
    #[arg(long, env = "JAMENDO_CLIENT_ID")]
    jamendo_client_id: Option<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Search local library first, then online providers
    Search {
        /// Song / artist to search for
        query: Vec<String>,
        /// Search online even if found locally
        #[arg(long)]
        all: bool,
    },
    /// Play a song: local if you have it, else download then play
    Play { query: Vec<String> },
    /// Download a song into the music folder without playing
    Download { query: Vec<String> },
    /// List songs in your local library
    List,
    /// Launch the terminal UI (queue, pause, seek) — also the default
    Tui,
}

pub(crate) struct App {
    pub(crate) music_dir: PathBuf,
    pub(crate) jamendo_client_id: Option<String>,
    pub(crate) client: reqwest::Client,
}

impl App {
    fn providers(&self) -> Vec<Box<dyn MusicProvider>> {
        let mut providers: Vec<Box<dyn MusicProvider>> = vec![
            Box::new(ArchiveProvider),
            Box::new(AudiusProvider),
        ];
        match &self.jamendo_client_id {
            Some(id) if !id.trim().is_empty() => {
                providers.push(Box::new(JamendoProvider {
                    client_id: id.clone(),
                }));
            }
            _ => {
                eprintln!(
                    "note: Jamendo skipped (set JAMENDO_CLIENT_ID, free at devportal.jamendo.com)"
                );
            }
        }
        providers
    }

    pub(crate) async fn search_online(&self, query: &str) -> Vec<Track> {
        let providers = self.providers();
        let futures = providers.iter().map(|p| {
            let client = &self.client;
            async move {
                let name = p.name();
                match tokio::time::timeout(Duration::from_secs(15), p.search(client, query)).await
                {
                    Ok(Ok(tracks)) => (name, tracks),
                    Ok(Err(e)) => {
                        eprintln!("note: {name} search failed: {e:#}");
                        (name, Vec::new())
                    }
                    Err(_) => {
                        eprintln!("note: {name} search timed out");
                        (name, Vec::new())
                    }
                }
            }
        });
        let results = futures::future::join_all(futures).await;
        let all: Vec<Track> = results.into_iter().flat_map(|(_, t)| t).collect();
        rank_and_dedupe(all, 15)
    }

    pub(crate) async fn find(&self, query: &str, force_online: bool) -> Vec<Track> {
        let local = library::search_local(&self.music_dir, query);
        if !local.is_empty() && !force_online {
            return rank_and_dedupe(local, 15);
        }
        let mut online = self.search_online(query).await;
        let mut merged = local;
        merged.append(&mut online);
        rank_and_dedupe(merged, 15)
    }
}

fn print_tracks(tracks: &[Track]) {
    for (i, t) in tracks.iter().enumerate() {
        println!(
            "{:>2}. {} {} — {}  ({})",
            i + 1,
            t.badge(),
            t.title,
            t.artist,
            t.duration_label()
        );
    }
}

fn prompt_pick(tracks: &[Track]) -> Option<usize> {
    if tracks.is_empty() {
        return None;
    }
    if tracks.len() == 1 {
        return Some(0);
    }
    print!("Pick a number (Enter = 1, q = cancel): ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line).is_err() {
        return None;
    }
    let line = line.trim();
    if line.is_empty() {
        return Some(0);
    }
    if line.eq_ignore_ascii_case("q") {
        return None;
    }
    match line.parse::<usize>() {
        Ok(n) if n >= 1 && n <= tracks.len() => Some(n - 1),
        _ => {
            println!("Invalid choice.");
            None
        }
    }
}

impl App {
    async fn cmd_search(&self, query: &str, all: bool) -> Result<()> {
        let tracks = self.find(query, all).await;
        if tracks.is_empty() {
            println!("No results for \"{query}\".");
        } else {
            print_tracks(&tracks);
        }
        Ok(())
    }

    async fn cmd_play(&self, query: &str) -> Result<()> {
        let tracks = self.find(query, false).await;
        if tracks.is_empty() {
            println!("No results for \"{query}\" locally or online.");
            return Ok(());
        }
        print_tracks(&tracks);
        let Some(idx) = prompt_pick(&tracks) else {
            return Ok(());
        };
        let path = download::download_track(&self.client, &tracks[idx], &self.music_dir).await?;
        player::play_file(&path)
    }

    async fn cmd_download(&self, query: &str) -> Result<()> {
        let tracks = self.search_online(query).await;
        if tracks.is_empty() {
            println!("No online results for \"{query}\".");
            return Ok(());
        }
        print_tracks(&tracks);
        let Some(idx) = prompt_pick(&tracks) else {
            return Ok(());
        };
        download::download_track(&self.client, &tracks[idx], &self.music_dir).await?;
        Ok(())
    }

    fn cmd_list(&self) {
        let tracks = library::scan_library(&self.music_dir);
        if tracks.is_empty() {
            println!(
                "Your library is empty. Songs you download land in {}",
                self.music_dir.display()
            );
        } else {
            print_tracks(&tracks);
            println!("{} song(s) in {}", tracks.len(), self.music_dir.display());
        }
    }

}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    library::ensure_music_dir(&cli.music_dir)?;
    let app = App {
        music_dir: cli.music_dir,
        jamendo_client_id: cli.jamendo_client_id,
        client: reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()?,
    };

    match cli.command {
        Some(Command::Search { query, all }) => app.cmd_search(&query.join(" "), all).await,
        Some(Command::Play { query }) => app.cmd_play(&query.join(" ")).await,
        Some(Command::Download { query }) => app.cmd_download(&query.join(" ")).await,
        Some(Command::List) => {
            app.cmd_list();
            Ok(())
        }
        Some(Command::Tui) | None => tui::run(app).await,
    }
}
