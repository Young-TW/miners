//! GUI-independent connection and synchronization logic, plus the native Miners application.

pub mod app;
pub mod board;
pub mod net;
pub mod state;

pub use app::MinersApp;
