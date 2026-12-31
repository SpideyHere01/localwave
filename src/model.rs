use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Local,
    Archive,
    Jamendo,
    Audius,
}

impl Source {
    pub fn name(&self) -> &'static str {
        match self {
            Source::Local => "Local",
            Source::Archive => "Archive",
            Source::Jamendo => "Jamendo",
            Source::Audius => "Audius",
        }
    }

    pub fn priority_bonus(&self) -> i32 {
        match self {
            Source::Local => 100,
            Source::Archive => 6,
            Source::Audius => 4,
            Source::Jamendo => 2,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: Option<u64>,
    /// Lowercase extension-style format: "flac", "wav", "mp3", "ogg", ...
    pub format: String,
    pub source: Source,
    pub download_url: Option<String>,
    pub local_path: Option<PathBuf>,
    pub license: Option<String>,
    pub score: i32,
}

impl Track {
    pub fn badge(&self) -> String {
        format!("[{} • {}]", self.format.to_uppercase(), self.source.name())
    }

    pub fn quality_bonus(&self) -> i32 {
        match self.format.as_str() {
            "flac" | "wav" | "aiff" | "alac" => 30,
            "ogg" | "opus" => 15,
            "mp3" | "m4a" | "aac" => 10,
            _ => 0,
        }
    }

    pub fn duration_label(&self) -> String {
        match self.duration_secs {
            Some(s) => format!("{}:{:02}", s / 60, s % 60),
            None => "--:--".to_string(),
        }
    }

    pub fn dedupe_key(&self) -> String {
        format!("{}|{}", normalize(&self.title), normalize(&self.artist))
    }
}

/// Lowercase, keep only alphanumeric + single spaces.
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

/// Simple relevance score of a query against title/artist.
pub fn match_score(query: &str, title: &str, artist: &str) -> i32 {
    let q = normalize(query);
    let t = normalize(title);
    let a = normalize(artist);
    let hay = format!("{t} {a}");
    let mut score = 0;
    if t == q {
        score += 80;
    } else if t.contains(&q) {
        score += 50;
    }
    if a.contains(&q) {
        score += 30;
    }
    for token in q.split_whitespace() {
        if token.len() < 2 {
            continue;
        }
        if t.split_whitespace().any(|w| w == token) {
            score += 12;
        } else if hay.contains(token) {
            score += 6;
        }
    }
    score
}

/// Rank merged results: relevance + quality + source priority, deduped.
pub fn rank_and_dedupe(mut tracks: Vec<Track>, limit: usize) -> Vec<Track> {
    for t in &mut tracks {
        t.score += t.quality_bonus() + t.source.priority_bonus();
    }
    tracks.sort_by(|a, b| b.score.cmp(&a.score));
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for t in tracks {
        if seen.insert(t.dedupe_key()) {
            out.push(t);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

pub fn sanitize_filename(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').trim();
    if trimmed.is_empty() {
        "untitled".to_string()
    } else {
        trimmed.chars().take(120).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_strips_punctuation() {
        assert_eq!(normalize("  Phonk!!  DA--Favelada "), "phonk da favelada");
    }

    #[test]
    fn exact_title_scores_highest() {
        let exact = match_score("lofi beats", "Lofi Beats", "Someone");
        let partial = match_score("lofi beats", "Beats", "Someone");
        assert!(exact > partial);
    }

    #[test]
    fn flac_ranks_above_mp3_for_same_song() {
        let mk = |format: &str| Track {
            title: "Song".into(),
            artist: "Artist".into(),
            album: None,
            duration_secs: Some(180),
            format: format.into(),
            source: Source::Archive,
            download_url: Some("https://example.com/x".into()),
            local_path: None,
            license: None,
            score: 50,
        };
        let ranked = rank_and_dedupe(vec![mk("mp3"), mk("flac")], 10);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].format, "flac");
    }
}
