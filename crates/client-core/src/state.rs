use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use miners_core::{Action, GamePhase, MatchUpdate, PlayerId, RaceStatus, RoomSnapshot, TeamScore};
use miners_protocol::{ClientMessage, ServerMessage};

const MAX_PENDING_ACTIONS: usize = 64;
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub struct PendingAction {
    pub index: u32,
    pub started: Instant,
}

#[derive(Debug, Default)]
pub struct Effects {
    pub outbound: Vec<ClientMessage>,
    pub joined: Option<(String, u64)>,
}

#[derive(Debug)]
pub struct ClientState {
    pub snapshot: Option<RoomSnapshot>,
    pub player: PlayerId,
    pub host: PlayerId,
    pub session: u64,
    pub online: bool,
    pub status: String,
    pub pending: BTreeMap<u64, PendingAction>,
    pub ping_rtt: Option<Duration>,
    pub action_rtt: Option<Duration>,
    next_request: u64,
    pings: BTreeMap<u64, Instant>,
    awaiting_snapshot: Option<Instant>,
}

impl Default for ClientState {
    fn default() -> Self {
        Self {
            snapshot: None,
            player: 0,
            host: 0,
            session: 0,
            online: false,
            status: "Not connected".into(),
            pending: BTreeMap::new(),
            ping_rtt: None,
            action_rtt: None,
            next_request: 1,
            pings: BTreeMap::new(),
            awaiting_snapshot: None,
        }
    }
}

impl ClientState {
    pub fn apply(&mut self, message: ServerMessage, now: Instant) -> Effects {
        let mut effects = Effects::default();
        match message {
            ServerMessage::Welcome {
                player,
                host,
                session,
                snapshot,
            } => {
                self.player = player;
                self.host = host;
                self.session = session;
                self.online = true;
                self.status = format!("Connected to {}", snapshot.room);
                effects.joined = Some((snapshot.room.clone(), session));
                self.replace_snapshot(snapshot);
            }
            ServerMessage::State { host, snapshot } => {
                self.host = host;
                self.replace_snapshot(snapshot);
                self.status = "State synchronized".into();
            }
            ServerMessage::Roster {
                revision,
                host,
                players,
                teams,
            } => {
                self.host = host;
                if self.should_apply(revision, now, &mut effects) {
                    if let Some(snapshot) = &mut self.snapshot {
                        snapshot.players = players;
                        snapshot.teams = teams;
                        snapshot.revision = revision;
                    }
                }
            }
            ServerMessage::Update(update) => self.apply_update(update, now, &mut effects),
            ServerMessage::ActionAck {
                request_id,
                revision: _,
            } => {
                if let Some(pending) = self.pending.remove(&request_id) {
                    self.action_rtt = Some(now.saturating_duration_since(pending.started));
                }
            }
            ServerMessage::Pong { nonce } => {
                if let Some(started) = self.pings.remove(&nonce) {
                    self.ping_rtt = Some(now.saturating_duration_since(started));
                }
            }
            ServerMessage::Error {
                request_id,
                message,
            } => {
                if let Some(request_id) = request_id {
                    self.pending.remove(&request_id);
                }
                self.status = message;
            }
        }
        effects
    }

    pub fn begin_action(
        &mut self,
        index: u32,
        action: Action,
        now: Instant,
    ) -> Option<ClientMessage> {
        if !self.online {
            self.status = "Not connected".into();
            return None;
        }
        if self.pending.len() >= MAX_PENDING_ACTIONS {
            self.status = "Too many unacknowledged actions; waiting for the server".into();
            return None;
        }
        if self.pending.values().any(|pending| pending.index == index) {
            return None;
        }
        let request_id = self.allocate_request();
        self.pending.insert(
            request_id,
            PendingAction {
                index,
                started: now,
            },
        );
        Some(ClientMessage::Action { request_id, action })
    }

    pub fn begin_ping(&mut self, now: Instant) -> ClientMessage {
        let nonce = self.allocate_request();
        self.pings.insert(nonce, now);
        ClientMessage::Ping { nonce }
    }

    pub fn poll(&mut self, now: Instant) -> Effects {
        let mut effects = Effects::default();
        if self
            .awaiting_snapshot
            .is_some_and(|started| now.saturating_duration_since(started) >= SNAPSHOT_TIMEOUT)
        {
            self.awaiting_snapshot = None;
            self.status = "Snapshot request timed out; retrying".into();
            self.request_snapshot(now, &mut effects);
        }
        effects
    }

    pub fn cancel(&mut self, message: &ClientMessage) {
        match message {
            ClientMessage::Action { request_id, .. } => {
                self.pending.remove(request_id);
            }
            ClientMessage::Resync => self.awaiting_snapshot = None,
            _ => {}
        }
    }

    pub fn mark_disconnected(&mut self, message: String) {
        self.online = false;
        self.awaiting_snapshot = None;
        self.pending.clear();
        self.pings.clear();
        self.status = message;
    }

    pub fn is_pending(&self, index: u32) -> bool {
        self.pending.values().any(|pending| pending.index == index)
    }

    pub fn is_host(&self) -> bool {
        self.online && self.player != 0 && self.player == self.host
    }

    /// Whether this player may currently submit board actions.
    ///
    /// The server remains authoritative; this shared predicate only keeps different frontends
    /// from offering moves while offline, outside an active round, or after their race team has
    /// completed or exploded.
    pub fn can_interact_with_board(&self, snapshot: &RoomSnapshot) -> bool {
        if !self.online || snapshot.phase != GamePhase::Playing {
            return false;
        }
        let local_team = snapshot
            .players
            .iter()
            .find(|player| player.id == self.player)
            .map(|player| player.team);
        !snapshot
            .race_teams
            .iter()
            .any(|team| Some(team.id) == local_team && team.status != RaceStatus::Racing)
    }

    fn apply_update(&mut self, update: MatchUpdate, now: Instant, effects: &mut Effects) {
        if !self.should_apply(update.revision, now, effects) {
            return;
        }
        let Some(snapshot) = &mut self.snapshot else {
            return;
        };
        if update
            .cells
            .iter()
            .any(|cell| cell.index as usize >= snapshot.cells.len())
        {
            self.status = "Server sent an invalid cell index; requesting a snapshot".into();
            self.request_snapshot(now, effects);
            return;
        }
        for cell in update.cells {
            let index = cell.index as usize;
            snapshot.cells[index] = cell;
        }
        for team in update.teams {
            update_team(&mut snapshot.teams, team);
        }
        snapshot.remaining_safe = update.remaining_safe;
        snapshot.phase = update.phase;
        snapshot.winners = update.winners;
        snapshot.race_teams = update.race_teams;
        snapshot.ranking = update.ranking;
        snapshot.revision = update.revision;
    }

    fn should_apply(&mut self, revision: u64, now: Instant, effects: &mut Effects) -> bool {
        let Some(current) = self.snapshot.as_ref().map(|snapshot| snapshot.revision) else {
            return false;
        };
        if self.awaiting_snapshot.is_some() || revision <= current {
            return false;
        }
        if revision != current + 1 {
            self.status =
                format!("Revision gap ({current} -> {revision}); requesting a full snapshot");
            self.request_snapshot(now, effects);
            return false;
        }
        true
    }

    fn request_snapshot(&mut self, now: Instant, effects: &mut Effects) {
        if self.awaiting_snapshot.is_none() {
            self.awaiting_snapshot = Some(now);
            effects.outbound.push(ClientMessage::Resync);
        }
    }

    fn replace_snapshot(&mut self, snapshot: RoomSnapshot) {
        self.awaiting_snapshot = None;
        self.pending.clear();
        self.snapshot = Some(snapshot);
    }

    fn allocate_request(&mut self) -> u64 {
        let id = self.next_request;
        self.next_request = self.next_request.wrapping_add(1).max(1);
        id
    }
}

fn update_team(teams: &mut [miners_core::Team], update: TeamScore) {
    if let Some(team) = teams.iter_mut().find(|team| team.id == update.id) {
        team.score = update.score;
        team.stats = update.stats;
    }
}

pub fn cell_index(snapshot: &RoomSnapshot, x: u16, y: u16) -> Option<u32> {
    (x < snapshot.config.width && y < snapshot.config.height)
        .then(|| u32::from(y) * u32::from(snapshot.config.width) + u32::from(x))
}

#[cfg(test)]
mod tests {
    use miners_core::{CellState, GameConfig, Match};

    use super::*;

    fn playing_match() -> Match {
        let mut game = Match::new(GameConfig {
            width: 8,
            height: 8,
            mines: 8,
            seed: 17,
            ..GameConfig::default()
        })
        .unwrap();
        game.add_team(1, "Red").unwrap();
        game.add_player(1, "Alice", 1).unwrap();
        game.start().unwrap();
        game
    }

    fn state(game: &Match) -> ClientState {
        let mut state = ClientState::default();
        let snapshot = game.snapshot("ABC234");
        state.apply(
            ServerMessage::Welcome {
                player: 1,
                host: 1,
                session: 99,
                snapshot,
            },
            Instant::now(),
        );
        state
    }

    #[test]
    fn applies_atomic_board_and_score_delta() {
        let mut game = playing_match();
        let update = game.apply(1, Action::Reveal { index: 27 }).unwrap();
        let mut state = state(&game);
        // State must be taken before the update, so replace it with a fresh pre-action match.
        let before = playing_match();
        state.snapshot = Some(before.snapshot("ABC234"));
        let current = state.snapshot.as_ref().unwrap().revision;
        state.apply(ServerMessage::Update(update.clone()), Instant::now());
        let snapshot = state.snapshot.unwrap();
        assert_eq!(snapshot.revision, current + 1);
        assert_eq!(snapshot.cells, game.snapshot("ignored").cells);
        assert_eq!(snapshot.teams[0].score, update.teams[0].score);
        assert_eq!(snapshot.remaining_safe, update.remaining_safe);
    }

    #[test]
    fn revision_gap_requests_resync_without_partial_application() {
        let mut game = playing_match();
        let mut state = state(&game);
        let mut update = game.apply(1, Action::Reveal { index: 0 }).unwrap();
        update.revision += 1;
        let before = state.snapshot.clone();
        let effects = state.apply(ServerMessage::Update(update), Instant::now());
        assert_eq!(effects.outbound, vec![ClientMessage::Resync]);
        assert_eq!(state.snapshot, before);
    }

    #[test]
    fn cancelled_resync_can_be_requested_again_on_the_next_gap() {
        let mut game = playing_match();
        let mut state = state(&game);
        let mut update = game.apply(1, Action::Reveal { index: 0 }).unwrap();
        update.revision += 1;

        let effects = state.apply(ServerMessage::Update(update.clone()), Instant::now());
        assert_eq!(effects.outbound, vec![ClientMessage::Resync]);
        state.cancel(&ClientMessage::Resync);

        let retry = state.apply(ServerMessage::Update(update), Instant::now());
        assert_eq!(retry.outbound, vec![ClientMessage::Resync]);
    }

    #[test]
    fn missing_snapshot_retries_after_a_timeout_while_updates_are_held() {
        let mut game = playing_match();
        let mut state = state(&game);
        let mut update = game.apply(1, Action::Reveal { index: 0 }).unwrap();
        update.revision += 1;
        let now = Instant::now();
        let before = state.snapshot.clone();
        assert_eq!(
            state.apply(ServerMessage::Update(update), now).outbound,
            vec![ClientMessage::Resync]
        );

        assert!(state.poll(now + Duration::from_secs(1)).outbound.is_empty());
        assert_eq!(
            state.poll(now + SNAPSHOT_TIMEOUT).outbound,
            vec![ClientMessage::Resync]
        );
        assert_eq!(state.snapshot, before);
    }

    #[test]
    fn stale_or_duplicate_updates_are_ignored() {
        let mut game = playing_match();
        let mut state = state(&game);
        let update = game.apply(1, Action::Flag { index: 5 }).unwrap();
        state.apply(ServerMessage::Update(update.clone()), Instant::now());
        let rev = state.snapshot.as_ref().unwrap().revision;
        assert!(state.snapshot.as_ref().unwrap().cells[5].state == CellState::Flagged);
        let effects = state.apply(ServerMessage::Update(update), Instant::now());
        assert!(effects.outbound.is_empty());
        assert_eq!(state.snapshot.as_ref().unwrap().revision, rev);
    }

    #[test]
    fn action_requests_are_deduplicated_per_cell_and_ack_measures_rtt() {
        let game = playing_match();
        let mut state = state(&game);
        let now = Instant::now();
        let message = state
            .begin_action(3, Action::Reveal { index: 3 }, now)
            .unwrap();
        assert!(state
            .begin_action(3, Action::Flag { index: 3 }, now)
            .is_none());
        let ClientMessage::Action { request_id, .. } = message else {
            panic!("wrong request")
        };
        assert!(state.is_pending(3));
        state.apply(
            ServerMessage::ActionAck {
                request_id,
                revision: 1,
            },
            now + Duration::from_millis(15),
        );
        assert!(!state.is_pending(3));
        assert_eq!(state.action_rtt, Some(Duration::from_millis(15)));
    }

    #[test]
    fn ping_roundtrip_is_measured() {
        let mut state = ClientState::default();
        let now = Instant::now();
        let ClientMessage::Ping { nonce } = state.begin_ping(now) else {
            unreachable!()
        };
        state.apply(
            ServerMessage::Pong { nonce },
            now + Duration::from_millis(8),
        );
        assert_eq!(state.ping_rtt, Some(Duration::from_millis(8)));
    }

    #[test]
    fn rival_race_revision_updates_public_progress_without_touching_private_cells() {
        let mut game = Match::new(GameConfig {
            mode: miners_core::GameMode::Race,
            ..GameConfig {
                width: 8,
                height: 8,
                mines: 8,
                seed: 17,
                ..GameConfig::default()
            }
        })
        .unwrap();
        game.add_team(1, "Red").unwrap();
        game.add_team(2, "Blue").unwrap();
        game.add_player(1, "Alice", 1).unwrap();
        game.add_player(2, "Bob", 2).unwrap();
        game.start().unwrap();
        let mut state = ClientState::default();
        state.apply(
            ServerMessage::Welcome {
                player: 2,
                host: 1,
                session: 99,
                snapshot: game.snapshot_for("ABC234", 2),
            },
            Instant::now(),
        );
        let before = state.snapshot.clone().unwrap();
        let index = before
            .cells
            .iter()
            .find(|cell| cell.state == CellState::Hidden)
            .unwrap()
            .index;
        let update = game.apply(1, Action::Flag { index }).unwrap();
        assert!(!update.cells.is_empty());
        let routed = game.update_for(&update, 2);
        assert!(routed.cells.is_empty());

        state.apply(ServerMessage::Update(routed), Instant::now());
        let after = state.snapshot.unwrap();
        assert_eq!(after.revision, before.revision + 1);
        assert_eq!(after.cells, before.cells);
        assert_eq!(after.race_teams, game.snapshot_for("ABC234", 2).race_teams);
        assert_eq!(after.ranking, game.snapshot_for("ABC234", 2).ranking);
        assert_eq!(after.remaining_safe, before.remaining_safe);
    }

    #[test]
    fn board_interaction_stops_for_offline_players_and_finished_race_teams() {
        let mut game = Match::new(GameConfig {
            mode: miners_core::GameMode::Race,
            ..GameConfig::default()
        })
        .unwrap();
        game.add_team(1, "Red").unwrap();
        game.add_player(1, "Alice", 1).unwrap();
        game.start().unwrap();
        let mut state = state(&game);
        assert!(state.can_interact_with_board(state.snapshot.as_ref().unwrap()));

        state.snapshot.as_mut().unwrap().race_teams[0].status = RaceStatus::Completed;
        assert!(!state.can_interact_with_board(state.snapshot.as_ref().unwrap()));

        let snapshot = state.snapshot.as_mut().unwrap();
        snapshot.race_teams[0].status = RaceStatus::Racing;
        snapshot.phase = GamePhase::Finished;
        assert!(!state.can_interact_with_board(state.snapshot.as_ref().unwrap()));

        let snapshot = state.snapshot.as_mut().unwrap();
        snapshot.phase = GamePhase::Playing;
        state.online = false;
        assert!(!state.can_interact_with_board(state.snapshot.as_ref().unwrap()));
    }

    #[test]
    fn coordinates_are_bounds_checked() {
        let game = playing_match();
        let snapshot = game.snapshot("ABC234");
        assert_eq!(cell_index(&snapshot, 1, 2), Some(17));
        assert_eq!(cell_index(&snapshot, 8, 0), None);
        assert_eq!(cell_index(&snapshot, 0, 8), None);
    }
}
