//! Frontend-independent state, networking, lifecycle and board geometry for Miners clients.
//!
//! A GUI or terminal frontend owns presentation and translates its input into client commands.
//! This crate owns the authoritative local view, TCP transport, reconnect metadata, action
//! de-duplication, ping scheduling and differential synchronization. It deliberately has no
//! dependency on egui, GPUI, ratatui, an async runtime or a window-system library.

pub mod geometry;
pub mod net;
pub mod runtime;
pub mod state;

pub use geometry::{BoardLayout, BoardPoint, BoardViewport};
pub use net::{Connection, NetworkEvent};
pub use runtime::{ClientRuntime, TICK_INTERVAL};
pub use state::{cell_index, ClientState, Effects, PendingAction};
