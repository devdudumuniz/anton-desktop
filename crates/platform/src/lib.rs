//! Everything the shell asks of Windows, one module per feature.
//!
//! Slow or blocking calls run on worker threads and report back through a `Post` closure.
//! Nothing here knows about the interface.
pub mod agents;
pub mod agent_control;
pub mod apps;
pub mod audio;
pub mod bulletin;
pub mod clipboard;
pub mod council;
pub mod files;
pub mod image;
pub mod keys;
pub mod local_text;
pub mod media;
pub mod net;
pub mod notify;
pub mod power;
pub mod privacy;
pub mod sessions;
pub mod speech;
pub mod specialists;
pub mod sqlite;
pub mod stats;
pub mod taskbar;
pub mod team;
pub mod team_sources;
pub mod tray;
pub mod util;
pub mod wallpaper;
pub mod web;
pub mod wins;
pub mod voice;
pub mod zuza;
pub mod zuza_delivery;
pub mod zuza_tasks;
mod voice_capture;

use std::sync::Arc;

/// How a worker thread reports back.
pub type Post<T> = Arc<dyn Fn(T) + Send + Sync>;

pub use windows::core::{Error, Result};
