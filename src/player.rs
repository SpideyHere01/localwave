use anyhow::{Context, Result};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::time::Duration;

/// Controllable playback engine used by both the CLI and the TUI.
pub struct Player {
    _stream: rodio::OutputStream,
    handle: rodio::OutputStreamHandle,
    sink: rodio::Sink,
    volume: f32,
}

impl Player {
    pub fn new() -> Result<Self> {
        let (stream, handle) =
            rodio::OutputStream::try_default().context("no audio output device found")?;
        let sink = rodio::Sink::try_new(&handle).context("could not create audio sink")?;
        Ok(Self {
            _stream: stream,
            handle,
            sink,
            volume: 1.0,
        })
    }

    pub fn play_path(&mut self, path: &Path) -> Result<()> {
        let file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
        let source = rodio::Decoder::new(BufReader::new(file)).with_context(|| {
            format!("cannot decode {} (unsupported format?)", path.display())
        })?;
        self.sink.stop();
        self.sink = rodio::Sink::try_new(&self.handle)
            .context("could not create audio sink")?;
        self.sink.set_volume(self.volume);
        self.sink.append(source);
        self.sink.play();
        Ok(())
    }

    pub fn toggle_pause(&self) {
        if self.sink.is_paused() {
            self.sink.play();
        } else {
            self.sink.pause();
        }
    }

    pub fn is_paused(&self) -> bool {
        self.sink.is_paused()
    }

    pub fn is_finished(&self) -> bool {
        self.sink.empty()
    }

    pub fn position(&self) -> Duration {
        self.sink.get_pos()
    }

    /// Seek relative to the current position. Returns the new position.
    pub fn seek_relative(&self, delta_secs: i64) -> Result<Duration> {
        let pos = self.sink.get_pos().as_secs() as i64;
        let target = (pos + delta_secs).max(0) as u64;
        self.sink
            .try_seek(Duration::from_secs(target))
            .map_err(|e| anyhow::anyhow!("seek failed: {e}"))?;
        Ok(Duration::from_secs(target))
    }

    pub fn change_volume(&mut self, delta: f32) -> f32 {
        self.volume = (self.volume + delta).clamp(0.0, 1.5);
        self.sink.set_volume(self.volume);
        self.volume
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn wait_until_end(&self) {
        self.sink.sleep_until_end();
    }
}

/// Play a local audio file until it ends (Ctrl+C to stop). CLI helper.
pub fn play_file(path: &Path) -> Result<()> {
    let mut player = Player::new()?;
    println!(
        "▶ Now playing: {}  (Ctrl+C to stop)",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("track")
    );
    player.play_path(path)?;
    player.wait_until_end();
    Ok(())
}
