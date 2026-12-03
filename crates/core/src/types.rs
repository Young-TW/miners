use serde::{Deserialize, Serialize};
use thiserror::Error;

pub type PlayerId = u64;
pub type TeamId = u16;

pub const DEFAULT_WIDTH: u16 = 20;
pub const DEFAULT_HEIGHT: u16 = 16;
pub const DEFAULT_MINES: u32 = 50;
pub const MAX_BOARD_SIDE: u16 = 100;
pub const MAX_CELLS: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameMode {
    /// Every player works on one shared board; the highest score wins.
    Shared,
    /// Every occupied team has an independent board with the same mine layout.
    Race,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameConfig {
    pub width: u16,
    pub height: u16,
    pub mines: u32,
    pub seed: u64,
    pub mode: GameMode,
    pub no_guess: bool,
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            mines: DEFAULT_MINES,
            seed: 0x4d49_4e45_5253,
            mode: GameMode::Shared,
            no_guess: false,
        }
    }
}

impl GameConfig {
    pub fn area(self) -> Option<usize> {
        usize::from(self.width).checked_mul(usize::from(self.height))
    }

    pub fn validate(self) -> Result<(), RuleError> {
        if self.width < 2 || self.height < 2 {
            return Err(RuleError::InvalidConfig(
                "width and height must both be at least 2".into(),
            ));
        }
        if self.width > MAX_BOARD_SIDE || self.height > MAX_BOARD_SIDE {
            return Err(RuleError::InvalidConfig(format!(
                "width and height cannot exceed {MAX_BOARD_SIDE}"
            )));
        }
        let area = self.area().ok_or_else(|| {
            RuleError::InvalidConfig("board dimensions overflow the address space".into())
        })?;
        if area > MAX_CELLS {
            return Err(RuleError::InvalidConfig(format!(
                "board cannot exceed {MAX_CELLS} cells"
            )));
        }
        if self.mines == 0 || self.mines as usize >= area {
            return Err(RuleError::InvalidConfig(
                "mine count must be between 1 and cell_count - 1".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GamePhase {
    Lobby,
    Playing,
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CellState {
    Hidden,
    Revealed,
    Flagged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellView {
    pub index: u32,
    pub state: CellState,
    /// Adjacent mine count. Meaningful only for a revealed safe cell.
    pub adjacent: u8,
    /// `true` only when this mine is revealed or the match has finished.
    pub mine: bool,
    /// Revealer for revealed cells, flagger for flagged cells.
    pub player: Option<PlayerId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player {
    pub id: PlayerId,
    pub name: String,
    pub team: TeamId,
    pub connected: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamStats {
    pub safe_revealed: u32,
    pub mines_hit: u32,
    pub correct_flags: u32,
    pub wrong_flags: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Team {
    pub id: TeamId,
    pub name: String,
    pub score: i32,
    pub stats: TeamStats,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamScore {
    pub id: TeamId,
    pub score: i32,
    pub stats: TeamStats,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RaceStatus {
    Racing,
    Completed,
    Exploded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaceTeam {
    pub id: TeamId,
    pub status: RaceStatus,
    pub remaining_safe: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomSnapshot {
    pub room: String,
    pub revision: u64,
    pub phase: GamePhase,
    pub config: GameConfig,
    pub players: Vec<Player>,
    pub teams: Vec<Team>,
    /// Public cells for this player's team only. Other race boards are never serialized.
    pub cells: Vec<CellView>,
    pub remaining_safe: u32,
    pub winners: Vec<TeamId>,
    /// Public race progress. Empty in shared-board mode.
    pub race_teams: Vec<RaceTeam>,
    /// Race order, including completed teams and provisional ordering of active teams.
    /// Empty in shared-board mode; the final order is completed teams first, then latest
    /// explosion first.
    pub ranking: Vec<TeamId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Reveal { index: u32 },
    Flag { index: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RuleError {
    #[error("invalid game configuration: {0}")]
    InvalidConfig(String),
    #[error("player name must contain 1 to 24 characters")]
    InvalidPlayerName,
    #[error("team name must contain 1 to 24 characters")]
    InvalidTeamName,
    #[error("unknown player {0}")]
    UnknownPlayer(PlayerId),
    #[error("unknown team {0}")]
    UnknownTeam(TeamId),
    #[error("a player or team with this id already exists")]
    DuplicateId,
    #[error("this operation is only allowed in the lobby")]
    NotInLobby,
    #[error("the current round must be finished before restarting")]
    NotFinished,
    #[error("the match is not currently running")]
    NotPlaying,
    #[error("at least one player is required")]
    NoPlayers,
    #[error("cell index {0} is outside the board")]
    OutOfBounds(u32),
    #[error("a flagged cell must be unflagged before it can be revealed")]
    CellFlagged,
    #[error("this team's race board is already completed or exploded")]
    TeamFinished,
    #[error("no-guess generation failed after {0} deterministic attempts; change the seed or lower the mine density")]
    NoGuessBoard(u32),
}
