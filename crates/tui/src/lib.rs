//! Terminal frontend for Miners.
//!
//! Presentation and keyboard/mouse translation live here. Connection lifecycle, synchronization,
//! reconnect credentials, action de-duplication and RTT accounting remain in `miners-client-core`;
//! the server remains the only authority for mines, scoring and round completion.

pub mod app;
pub mod board_view;
pub mod form;
pub mod input;
pub mod terminal;
pub mod theme;
pub mod ui;

pub use app::App;
pub use terminal::{run, TerminalSession};
