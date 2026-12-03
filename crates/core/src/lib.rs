//! Deterministic, server-authoritative Minesweeper rules.
//!
//! The core crate deliberately contains no networking or GUI code. A [`Match`] owns all
//! secret mine positions and exposes sanitized snapshots suitable for untrusted clients.

mod board;
mod game;
mod types;

pub use game::{Match, MatchUpdate};
pub use types::{
    Action, CellState, CellView, GameConfig, GameMode, GamePhase, Player, PlayerId, RaceStatus,
    RaceTeam, RoomSnapshot, RuleError, Team, TeamId, TeamScore, TeamStats, DEFAULT_HEIGHT,
    DEFAULT_MINES, DEFAULT_WIDTH, MAX_BOARD_SIDE,
};
