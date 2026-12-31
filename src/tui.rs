use crate::download;
use crate::library;
use crate::model::Track;
use crate::player::Player;
use crate::App;
use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, Borders, Gauge, List, ListItem, ListState, Paragraph};
use ratatui::Frame;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(PartialEq)]
enum Mode {
    Normal,
    SearchInput,
}

#[derive(PartialEq, Clone, Copy)]
enum Focus {
    Results,
    Queue,
}

enum Msg {
    SearchDone(Vec<Track>),
    Downloaded {
        queue_idx: Option<usize>,
        result_idx: Option<usize>,
        result: std::result::Result<PathBuf, String>,
    },
}

struct State {
    mode: Mode,
    focus: Focus,
    search_input: String,
    status: String,
    loading: bool,
    downloading: bool,
    started: bool,
    results: Vec<Track>,
    result_state: ListState,
    queue: Vec<Track>,
    queue_state: ListState,
    current: Option<usize>,
    player: Option<Player>,
}

impl State {
    fn new(results: Vec<Track>) -> Self {
        let mut result_state = ListState::default();
        if !results.is_empty() {
            result_state.select(Some(0));
        }
        Self {
            mode: Mode::Normal,
            focus: Focus::Results,
            search_input: String::new(),
            status: "Library loaded. Press / to search online.".to_string(),
            loading: false,
            downloading: false,
            started: false,
            results,
            result_state,
            queue: Vec::new(),
            queue_state: ListState::default(),
            current: None,
            player: None,
        }
    }

    fn selected_result(&self) -> Option<usize> {
        self.result_state.selected()
    }

    fn move_selection(&mut self, delta: i32) {
        let (len, state) = match self.focus {
            Focus::Results => (self.results.len(), &mut self.result_state),
            Focus::Queue => (self.queue.len(), &mut self.queue_state),
        };
        if len == 0 {
            return;
        }
        let cur = state.selected().unwrap_or(0) as i32;
        let next = (cur + delta).clamp(0, len as i32 - 1) as usize;
        state.select(Some(next));
    }

    fn now_playing(&self) -> Option<&Track> {
        self.current.and_then(|i| self.queue.get(i))
    }
}

fn app_clone(app: &App) -> App {
    App {
        music_dir: app.music_dir.clone(),
        jamendo_client_id: app.jamendo_client_id.clone(),
        client: app.client.clone(),
    }
}

fn spawn_search(app: &App, query: String, tx: mpsc::UnboundedSender<Msg>) {
    let app = app_clone(app);
    tokio::spawn(async move {
        let tracks = app.find(&query, false).await;
        let _ = tx.send(Msg::SearchDone(tracks));
    });
}

fn spawn_download(
    app: &App,
    track: Track,
    queue_idx: Option<usize>,
    result_idx: Option<usize>,
    tx: mpsc::UnboundedSender<Msg>,
) {
    let client = app.client.clone();
    let music_dir = app.music_dir.clone();
    tokio::spawn(async move {
        let result = download::download_track(&client, &track, &music_dir)
            .await
            .map_err(|e| format!("{e:#}"));
        let _ = tx.send(Msg::Downloaded {
            queue_idx,
            result_idx,
            result,
        });
    });
}

fn start_queue_track(state: &mut State, app: &App, tx: &mpsc::UnboundedSender<Msg>, idx: usize) {
    let Some(track) = state.queue.get(idx).cloned() else {
        return;
    };
    state.current = Some(idx);
    state.queue_state.select(Some(idx));
    state.started = false;
    match &track.local_path {
        Some(path) => match &mut state.player {
            Some(player) => match player.play_path(path) {
                Ok(()) => {
                    state.started = true;
                    state.status = format!("▶ {} — {}", track.title, track.artist);
                }
                Err(e) => state.status = format!("Playback error: {e:#}"),
            },
            None => {
                state.status = "No audio device found — cannot play.".to_string();
            }
        },
        None => {
            state.downloading = true;
            state.status = format!("⬇ Downloading {} {} ...", track.badge(), track.title);
            spawn_download(app, track, Some(idx), None, tx.clone());
        }
    }
}

fn play_selected_result(state: &mut State, app: &App, tx: &mpsc::UnboundedSender<Msg>) {
    let Some(idx) = state.selected_result() else {
        return;
    };
    let track = state.results[idx].clone();
    state.queue.push(track);
    let qidx = state.queue.len() - 1;
    start_queue_track(state, app, tx, qidx);
}

fn handle_msg(state: &mut State, app: &App, tx: &mpsc::UnboundedSender<Msg>, msg: Msg) {
    match msg {
        Msg::SearchDone(tracks) => {
            state.loading = false;
            state.status = if tracks.is_empty() {
                "No results found.".to_string()
            } else {
                format!("{} result(s). Enter = play, a = add to queue.", tracks.len())
            };
            state.results = tracks;
            state.focus = Focus::Results;
            state
                .result_state
                .select(if state.results.is_empty() { None } else { Some(0) });
        }
        Msg::Downloaded {
            queue_idx,
            result_idx,
            result,
        } => {
            state.downloading = false;
            match result {
                Ok(path) => {
                    if let Some(ri) = result_idx {
                        if let Some(t) = state.results.get_mut(ri) {
                            t.local_path = Some(path.clone());
                        }
                    }
                    if let Some(qi) = queue_idx {
                        if let Some(t) = state.queue.get_mut(qi) {
                            t.local_path = Some(path.clone());
                        }
                        if state.current == Some(qi) {
                            start_queue_track(state, app, tx, qi);
                            return;
                        }
                    }
                    state.status = format!("Saved to {}", path.display());
                }
                Err(e) => {
                    state.status = format!("Download failed: {e}");
                }
            }
        }
    }
}

fn handle_key(
    state: &mut State,
    app: &App,
    tx: &mpsc::UnboundedSender<Msg>,
    code: KeyCode,
    modifiers: KeyModifiers,
) -> bool {
    // Returns true to quit.
    if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('c') {
        return true;
    }
    match state.mode {
        Mode::SearchInput => match code {
            KeyCode::Esc => state.mode = Mode::Normal,
            KeyCode::Backspace => {
                state.search_input.pop();
            }
            KeyCode::Enter => {
                let query = state.search_input.trim().to_string();
                state.mode = Mode::Normal;
                if !query.is_empty() {
                    state.loading = true;
                    state.status = format!("Searching local + Archive + Audius + Jamendo for \"{query}\" ...");
                    spawn_search(app, query, tx.clone());
                }
            }
            KeyCode::Char(c) => state.search_input.push(c),
            _ => {}
        },
        Mode::Normal => match code {
            KeyCode::Char('q') => return true,
            KeyCode::Char('/') => {
                state.mode = Mode::SearchInput;
                state.search_input.clear();
            }
            KeyCode::Tab => {
                state.focus = match state.focus {
                    Focus::Results => Focus::Queue,
                    Focus::Queue => Focus::Results,
                };
            }
            KeyCode::Down | KeyCode::Char('j') => state.move_selection(1),
            KeyCode::Up | KeyCode::Char('k') => state.move_selection(-1),
            KeyCode::Enter => match state.focus {
                Focus::Results => play_selected_result(state, app, tx),
                Focus::Queue => {
                    if let Some(idx) = state.queue_state.selected() {
                        start_queue_track(state, app, tx, idx);
                    }
                }
            },
            KeyCode::Char('a') => {
                if let Some(idx) = state.selected_result() {
                    let track = state.results[idx].clone();
                    state.status = format!("Added to queue: {} — {}", track.title, track.artist);
                    state.queue.push(track);
                    state.queue_state.select(Some(state.queue.len() - 1));
                }
            }
            KeyCode::Char('d') => {
                if let Some(idx) = state.selected_result() {
                    let track = state.results[idx].clone();
                    if track.local_path.is_some() {
                        state.status = "Already in your library.".to_string();
                    } else {
                        state.downloading = true;
                        state.status = format!("⬇ Downloading {} ...", track.title);
                        spawn_download(app, track, None, Some(idx), tx.clone());
                    }
                }
            }
            KeyCode::Char('x') => {
                if state.focus == Focus::Queue {
                    if let Some(idx) = state.queue_state.selected() {
                        if idx < state.queue.len() {
                            let removed = state.queue.remove(idx);
                            state.status = format!("Removed from queue: {}", removed.title);
                            if let Some(cur) = state.current {
                                if cur == idx {
                                    state.current = None;
                                    state.started = false;
                                } else if cur > idx {
                                    state.current = Some(cur - 1);
                                }
                            }
                            if state.queue.is_empty() {
                                state.queue_state.select(None);
                            } else {
                                state
                                    .queue_state
                                    .select(Some(idx.min(state.queue.len() - 1)));
                            }
                        }
                    }
                }
            }
            KeyCode::Char('l') => {
                state.results = library::scan_library(&app.music_dir);
                state.focus = Focus::Results;
                state
                    .result_state
                    .select(if state.results.is_empty() { None } else { Some(0) });
                state.status = format!("Library: {} song(s).", state.results.len());
            }
            KeyCode::Char(' ') => {
                if let Some(player) = &state.player {
                    player.toggle_pause();
                    state.status = if player.is_paused() {
                        "⏸ Paused".to_string()
                    } else {
                        "▶ Playing".to_string()
                    };
                }
            }
            KeyCode::Char('n') => {
                if let Some(cur) = state.current {
                    if cur + 1 < state.queue.len() {
                        start_queue_track(state, app, tx, cur + 1);
                    } else {
                        state.status = "End of queue.".to_string();
                    }
                }
            }
            KeyCode::Char('b') => {
                if let Some(cur) = state.current {
                    if cur > 0 {
                        start_queue_track(state, app, tx, cur - 1);
                    }
                }
            }
            KeyCode::Right | KeyCode::Char('.') => seek(state, 10),
            KeyCode::Left | KeyCode::Char(',') => seek(state, -10),
            KeyCode::Char('+') | KeyCode::Char('=') => change_volume(state, 0.1),
            KeyCode::Char('-') | KeyCode::Char('_') => change_volume(state, -0.1),
            _ => {}
        },
    }
    false
}

fn seek(state: &mut State, delta: i64) {
    if let Some(player) = &state.player {
        match player.seek_relative(delta) {
            Ok(pos) => {
                state.status = format!("⏩ {}:{:02}", pos.as_secs() / 60, pos.as_secs() % 60)
            }
            Err(e) => state.status = format!("{e:#}"),
        }
    }
}

fn change_volume(state: &mut State, delta: f32) {
    if let Some(player) = &mut state.player {
        let v = player.change_volume(delta);
        state.status = format!("🔊 Volume {}%", (v * 100.0) as i32);
    }
}

fn track_label(t: &Track) -> String {
    format!(
        "{} {} — {}  ({})",
        t.badge(),
        t.title,
        t.artist,
        t.duration_label()
    )
}

fn draw(frame: &mut Frame, state: &mut State) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(5),
            Constraint::Length(1),
        ])
        .split(frame.area());

    // Search / status bar
    let search_text = match state.mode {
        Mode::SearchInput => format!("Search: {}█", state.search_input),
        Mode::Normal => {
            if state.loading {
                format!("⏳ {}", state.status)
            } else {
                state.status.clone()
            }
        }
    };
    let search = Paragraph::new(search_text)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" ♪ LocalWave — press / to search "),
        )
        .style(Style::default().fg(Color::Cyan));
    frame.render_widget(search, chunks[0]);

    // Results + Queue
    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
        .split(chunks[1]);

    let border = |focused: bool| {
        if focused {
            Style::default().fg(Color::Cyan)
        } else {
            Style::default().fg(Color::DarkGray)
        }
    };
    let highlight = Style::default()
        .bg(Color::DarkGray)
        .fg(Color::White)
        .add_modifier(Modifier::BOLD);

    let result_items: Vec<ListItem> = state
        .results
        .iter()
        .map(|t| ListItem::new(track_label(t)))
        .collect();
    let results = List::new(result_items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(border(state.focus == Focus::Results))
                .title(" Results / Library "),
        )
        .highlight_style(highlight)
        .highlight_symbol("➤ ");
    frame.render_stateful_widget(results, body[0], &mut state.result_state);

    let queue_items: Vec<ListItem> = state
        .queue
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let marker = if state.current == Some(i) { "▶ " } else { "  " };
            ListItem::new(format!("{marker}{}", track_label(t)))
        })
        .collect();
    let queue = List::new(queue_items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(border(state.focus == Focus::Queue))
                .title(" Queue "),
        )
        .highlight_style(highlight)
        .highlight_symbol("➤ ");
    frame.render_stateful_widget(queue, body[1], &mut state.queue_state);

    // Now playing
    let now_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Length(2)])
        .split(chunks[2]);
    let (now_text, ratio) = match (state.now_playing(), &state.player) {
        (Some(t), Some(player)) => {
            let pos = player.position().as_secs();
            let icon = if player.is_paused() { "⏸" } else { "▶" };
            let ratio = match t.duration_secs {
                Some(d) if d > 0 => (pos as f64 / d as f64).clamp(0.0, 1.0),
                _ => 0.0,
            };
            (
                format!(
                    "{icon} {} — {}  {}  {}:{:02} / {}   🔊 {}%",
                    t.title,
                    t.artist,
                    t.badge(),
                    pos / 60,
                    pos % 60,
                    t.duration_label(),
                    (player.volume() * 100.0) as i32
                ),
                ratio,
            )
        }
        (Some(t), None) => (format!("{} — {}", t.title, t.artist), 0.0),
        _ => ("Nothing playing. Search with / and press Enter.".to_string(), 0.0),
    };
    let now = Paragraph::new(now_text)
        .block(Block::default().borders(Borders::ALL).title(" Now Playing "))
        .style(Style::default().fg(Color::Green));
    frame.render_widget(now, now_chunks[0]);
    let gauge = Gauge::default()
        .gauge_style(Style::default().fg(Color::Cyan))
        .ratio(ratio);
    frame.render_widget(gauge, now_chunks[1]);

    // Help
    let help = Paragraph::new(
        "/ search · Enter play · a queue · d download · Space pause · ←/→ seek 10s · n/b next/prev · +/- volume · Tab switch panel · l library · x remove · q quit",
    )
    .style(Style::default().fg(Color::DarkGray));
    frame.render_widget(help, chunks[3]);
}

pub async fn run(app: App) -> Result<()> {
    use std::io::IsTerminal;
    if !std::io::stdout().is_terminal() {
        anyhow::bail!(
            "the TUI needs a real terminal. Try: localwave search <song> / play <song> / list"
        );
    }
    let mut state = State::new(library::scan_library(&app.music_dir));
    match Player::new() {
        Ok(player) => state.player = Some(player),
        Err(e) => {
            state.status = format!("No audio device ({e:#}). Browsing/downloading still works.")
        }
    }
    let (tx, mut rx) = mpsc::unbounded_channel::<Msg>();

    let mut terminal = ratatui::init();
    let result = run_loop(&mut terminal, &mut state, &app, &tx, &mut rx).await;
    ratatui::restore();
    result
}

async fn run_loop(
    terminal: &mut ratatui::DefaultTerminal,
    state: &mut State,
    app: &App,
    tx: &mpsc::UnboundedSender<Msg>,
    rx: &mut mpsc::UnboundedReceiver<Msg>,
) -> Result<()> {
    loop {
        terminal.draw(|frame| draw(frame, state))?;

        while let Ok(msg) = rx.try_recv() {
            handle_msg(state, app, tx, msg);
        }

        // Auto-advance when a track finishes.
        if state.started && !state.downloading {
            let finished = state
                .player
                .as_ref()
                .map(|p| p.is_finished())
                .unwrap_or(false);
            if finished {
                state.started = false;
                if let Some(cur) = state.current {
                    if cur + 1 < state.queue.len() {
                        start_queue_track(state, app, tx, cur + 1);
                    } else {
                        state.status = "Queue finished.".to_string();
                    }
                }
            }
        }

        if event::poll(Duration::from_millis(100))? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press
                    && handle_key(state, app, tx, key.code, key.modifiers)
                {
                    break;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Source;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn demo_track(title: &str) -> Track {
        Track {
            title: title.to_string(),
            artist: "Demo Artist".to_string(),
            album: None,
            duration_secs: Some(180),
            format: "flac".to_string(),
            source: Source::Local,
            download_url: None,
            local_path: Some(PathBuf::from("music/demo.flac")),
            license: None,
            score: 0,
        }
    }

    #[test]
    fn tui_renders_panels() {
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = State::new(vec![demo_track("Midnight Drive")]);
        state.queue.push(demo_track("Queued Song"));
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let text: String = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(text.contains("LocalWave"), "title missing: {text}");
        assert!(text.contains("Queue"), "queue panel missing");
        assert!(text.contains("Now Playing"), "now playing missing");
        assert!(text.contains("Midnight Drive"), "result missing");
    }

    #[test]
    fn selection_moves_and_clamps() {
        let mut state = State::new(vec![demo_track("One"), demo_track("Two")]);
        state.move_selection(1);
        assert_eq!(state.selected_result(), Some(1));
        state.move_selection(5);
        assert_eq!(state.selected_result(), Some(1));
        state.move_selection(-1);
        assert_eq!(state.selected_result(), Some(0));
    }
}
