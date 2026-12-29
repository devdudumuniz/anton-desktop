//! Everything the shell decides without asking Windows. All of it is unit-tested.
pub mod activity;
pub mod agents;
pub mod assistant;
pub mod health;
pub mod bubble;
pub mod calc;
pub mod codes;
pub mod config;
pub mod council;
pub mod date;
pub mod document;
pub mod edit;
pub mod feeds;
pub mod i18n;
pub mod ics;
pub mod layout;
pub mod looks;
pub mod quickadd;
pub mod release;
pub mod reminders;
pub mod removal;
pub mod routines;
pub mod mission;
pub mod search;
pub mod sessions;
pub mod specialists;
pub mod stash;
pub mod store;
pub mod tasks;
pub mod team;
pub mod toast;
pub mod tray_menu;
pub mod usage;
pub mod utterance;
pub mod vesta;
pub mod preferences;

pub use smooth_shapes::{color, geom, rect, Rect};

/// The one place the product name lives.
pub const APP: &str = "Anton";
