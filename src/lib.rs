//! RP Capital: a native GTA5RP income overlay.
//!
//! Core modules (`model`, `ledger`, `journal`, `shots`, `mode`, `config`, `format`, `view`)
//! are pure Rust and OS-independent; `app` binds them to the Slint UI through the
//! [`app::Shell`] trait; `platform` implements that trait for the real desktop.

slint::include_modules!();

pub mod app;
pub mod config;
pub mod format;
pub mod journal;
pub mod ledger;
pub mod mode;
pub mod model;
pub mod platform;
pub mod shots;
#[doc(hidden)]
pub mod test_util;
pub mod view;
