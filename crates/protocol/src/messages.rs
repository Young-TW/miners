use miners_core::{Action, GameConfig, MatchUpdate, Player, PlayerId, RoomSnapshot, Team, TeamId};
use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u16 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Connect {
    Create {
        player_name: String,
        config: GameConfig,
    },
    Join {
        room: String,
        player_name: String,
        /// Reconnects the same identity when this room is still alive.
        session: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ClientMessage {
    /// Must be the first message on a connection.
    Hello {
        version: u16,
        connect: Connect,
    },
    SetTeam {
        player: PlayerId,
        team: TeamId,
    },
    AddTeam {
        name: String,
    },
    MakeFfa,
    Start,
    /// Starts another round with the existing players and team assignments.
    Restart {
        config: GameConfig,
    },
    Action {
        request_id: u64,
        action: Action,
    },
    /// Requests a sanitized full snapshot without rejoining the room.
    Resync,
    Ping {
        nonce: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ServerMessage {
    Welcome {
        player: PlayerId,
        host: PlayerId,
        session: u64,
        snapshot: RoomSnapshot,
    },
    /// Full state used for round starts and resynchronization.
    State {
        host: PlayerId,
        snapshot: RoomSnapshot,
    },
    /// Roster-only update. Team scores are included to keep this valid in every phase.
    Roster {
        revision: u64,
        host: PlayerId,
        players: Vec<Player>,
        teams: Vec<Team>,
    },
    /// One authoritative atomic board/scoring delta.
    Update(MatchUpdate),
    ActionAck {
        request_id: u64,
        revision: u64,
    },
    Pong {
        nonce: u64,
    },
    Error {
        request_id: Option<u64>,
        message: String,
    },
}
