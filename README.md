# LocalWave 🎵

A local-first music player in Rust. Your songs live in a `music/` folder.
Search checks your folder first; if the song isn't there, it searches free
providers in parallel, lets you pick, downloads the file into `music/`,
and plays it. Next time, it's local forever.

## Providers (all free)

| Provider | Best for | Quality | Setup |
|---|---|---|---|
| Internet Archive | Live concerts, classical, CC / public-domain | FLAC / WAV / MP3 | None |
| Audius | EDM, phonk, hip-hop, indie electronic | Original file (often WAV) | None |
| Jamendo | Indie pop / rock / electronic | High-bitrate MP3 | Free `client_id` |

Only tracks the artist/rights-holder allows downloading are offered.
Mainstream chart music (Bollywood, major-label pop) is not on free legal
providers — drop those files into `music/` yourself and the player indexes
them automatically.

## Run

```bash
cargo run --release            # TUI (default)
cargo run --release -- tui     # same thing
cargo run --release -- list
cargo run --release -- search "lofi beats"
cargo run --release -- play "jazz piano"
cargo run --release -- download "ambient guitar"
```

## TUI keys

| Key | Action |
|---|---|
| `/` | Search (local first, then providers) |
| `Enter` | Play selected (downloads first if online) |
| `a` | Add selected to queue |
| `d` | Download selected without playing |
| `Space` | Pause / resume |
| `←` / `→` | Seek -10s / +10s |
| `n` / `b` | Next / previous in queue |
| `+` / `-` | Volume up / down |
| `Tab` | Switch between Results and Queue panels |
| `j`/`k` or `↑`/`↓` | Move selection |
| `l` | Show local library |
| `x` | Remove selected from queue |
| `q` | Quit |

The queue auto-advances when a track finishes.

## Enable Jamendo

1. Register free at https://devportal.jamendo.com and create an app.
2. Set your client id:

```powershell
# Windows PowerShell
$env:JAMENDO_CLIENT_ID = "your-client-id"
```

```bash
# macOS / Linux
export JAMENDO_CLIENT_ID="your-client-id"
```

## Options

- `--music-dir <path>` or `MUSIC_DIR` env — where songs are stored (default `music/`)
- `search --all` — search online even if the song exists locally

## Architecture

```
src/
  main.rs            CLI + interactive mode, provider orchestration
  model.rs           Track, ranking, dedupe
  library.rs         scan + fuzzy-search the local music/ folder
  download.rs        stream to .part file, then rename into music/
  player.rs          rodio playback engine (pause/seek/volume)
  tui.rs             ratatui interface: search, results, queue, now-playing
  providers/
    mod.rs           MusicProvider trait
    archive.rs       Internet Archive
    jamendo.rs       Jamendo
    audius.rs        Audius
```

Adding a new site = one new file implementing `MusicProvider`.
Results from all providers are merged, deduped, and ranked by
match quality + format (FLAC/WAV first) + source.

## Roadmap ideas

- Shuffle / repeat modes
- Playlists + SQLite index
- ccMixter provider, Bandcamp manual import helper
- Cover art + lyrics
