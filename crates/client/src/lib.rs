//! Native egui/eframe frontend for Miners.
//!
//! Shared networking, synchronization, lifecycle and board geometry live in
//! `miners-client-core`, so retained-mode GUIs and terminal frontends can reuse them without
//! depending on this crate or a window system.

pub mod app;
pub mod board;
pub mod theme;

pub use app::MinersApp;
