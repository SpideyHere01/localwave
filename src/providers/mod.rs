pub mod archive;
pub mod audius;
pub mod jamendo;

use crate::model::Track;
use anyhow::Result;
use reqwest::Client;
use std::future::Future;
use std::pin::Pin;

pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One music source. Adding a new site = one new impl of this trait.
pub trait MusicProvider: Send + Sync {
    fn name(&self) -> &'static str;
    fn search<'a>(&'a self, client: &'a Client, query: &'a str) -> BoxFut<'a, Result<Vec<Track>>>;
}

pub const USER_AGENT: &str = "LocalWave/0.1 (personal music player)";
