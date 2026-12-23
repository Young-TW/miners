use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::board::{Board, BoardOutcome};
use crate::types::{
    Action, CellView, GameConfig, GameMode, GamePhase, Player, PlayerId, RaceStatus, RaceTeam,
    RoomSnapshot, RuleError, Team, TeamId, TeamScore, TeamStats,
};

const RACE_FIRST_REVEAL_BONUS: i32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchUpdate {
    pub revision: u64,
    pub cells: Vec<CellView>,
    pub remaining_safe: u32,
    pub teams: Vec<TeamScore>,
    pub phase: GamePhase,
    pub winners: Vec<TeamId>,
    /// Identifies the private race board in `cells`; `None` means the shared board.
    pub board_team: Option<TeamId>,
    /// Public race progress, identical for every recipient of this revision.
    pub race_teams: Vec<RaceTeam>,
    pub ranking: Vec<TeamId>,
}

#[derive(Debug, Clone)]
struct RaceBoard {
    board: Board,
    status: RaceStatus,
}

#[derive(Debug, Clone)]
pub struct Match {
    config: GameConfig,
    board: Board,
    race_boards: BTreeMap<TeamId, RaceBoard>,
    race_claimed_safe: BTreeSet<u32>,
    race_three_bv: u32,
    race_started_at: Option<Instant>,
    completed: Vec<TeamId>,
    exploded: Vec<TeamId>,
    phase: GamePhase,
    players: BTreeMap<PlayerId, Player>,
    teams: BTreeMap<TeamId, Team>,
    revision: u64,
    winners: Vec<TeamId>,
    ranking: Vec<TeamId>,
}

impl Match {
    pub fn new(config: GameConfig) -> Result<Self, RuleError> {
        Ok(Self {
            config,
            board: Board::new(config)?,
            race_boards: BTreeMap::new(),
            race_claimed_safe: BTreeSet::new(),
            race_three_bv: 0,
            race_started_at: None,
            completed: Vec::new(),
            exploded: Vec::new(),
            phase: GamePhase::Lobby,
            players: BTreeMap::new(),
            teams: BTreeMap::new(),
            revision: 0,
            winners: Vec::new(),
            ranking: Vec::new(),
        })
    }

    pub fn add_team(&mut self, id: TeamId, name: impl Into<String>) -> Result<(), RuleError> {
        if self.phase != GamePhase::Lobby {
            return Err(RuleError::NotInLobby);
        }
        let name = clean_name(name.into(), true)?;
        if self.teams.contains_key(&id) {
            return Err(RuleError::DuplicateId);
        }
        self.teams.insert(
            id,
            Team {
                id,
                name,
                score: 0,
                stats: TeamStats::default(),
            },
        );
        self.bump_revision();
        Ok(())
    }

    pub fn add_player(
        &mut self,
        id: PlayerId,
        name: impl Into<String>,
        team: TeamId,
    ) -> Result<(), RuleError> {
        if self.phase != GamePhase::Lobby {
            return Err(RuleError::NotInLobby);
        }
        if self.players.contains_key(&id) {
            return Err(RuleError::DuplicateId);
        }
        if !self.teams.contains_key(&team) {
            return Err(RuleError::UnknownTeam(team));
        }
        let name = clean_name(name.into(), false)?;
        self.players.insert(
            id,
            Player {
                id,
                name,
                team,
                connected: true,
            },
        );
        self.bump_revision();
        Ok(())
    }

    pub fn set_player_connected(
        &mut self,
        id: PlayerId,
        connected: bool,
    ) -> Result<bool, RuleError> {
        self.set_players_connected(&[id], connected)
    }

    /// Applies a presence batch as one atomic roster revision.
    pub fn set_players_connected(
        &mut self,
        ids: &[PlayerId],
        connected: bool,
    ) -> Result<bool, RuleError> {
        for &id in ids {
            if !self.players.contains_key(&id) {
                return Err(RuleError::UnknownPlayer(id));
            }
        }
        let mut changed = false;
        for &id in ids {
            let player = self.players.get_mut(&id).expect("validated player");
            if player.connected != connected {
                player.connected = connected;
                changed = true;
            }
        }
        if changed {
            self.bump_revision();
        }
        Ok(changed)
    }

    pub fn set_team(&mut self, player: PlayerId, team: TeamId) -> Result<(), RuleError> {
        if self.phase != GamePhase::Lobby {
            return Err(RuleError::NotInLobby);
        }
        if !self.teams.contains_key(&team) {
            return Err(RuleError::UnknownTeam(team));
        }
        let current = self
            .players
            .get_mut(&player)
            .ok_or(RuleError::UnknownPlayer(player))?;
        if current.team != team {
            current.team = team;
            self.bump_revision();
        }
        Ok(())
    }

    /// Replaces the current teams and gives every player one team named after them.
    ///
    /// This is a convenience for FFA. Unequal arrangements such as 2v2v3 are represented
    /// directly by assigning arbitrary existing teams with [`Match::set_team`].
    pub fn make_ffa(&mut self) -> Result<(), RuleError> {
        if self.phase != GamePhase::Lobby {
            return Err(RuleError::NotInLobby);
        }
        if self.players.len() > TeamId::MAX as usize {
            return Err(RuleError::InvalidConfig(
                "FFA supports at most 65535 players".into(),
            ));
        }
        let assignments: Vec<_> = self
            .players
            .values()
            .enumerate()
            .map(|(offset, player)| (player.id, player.name.clone(), offset as TeamId + 1))
            .collect();
        self.teams.clear();
        for (player_id, player_name, team_id) in assignments {
            self.teams.insert(
                team_id,
                Team {
                    id: team_id,
                    name: player_name,
                    score: 0,
                    stats: TeamStats::default(),
                },
            );
            self.players
                .get_mut(&player_id)
                .expect("existing player")
                .team = team_id;
        }
        self.bump_revision();
        Ok(())
    }

    pub fn start(&mut self) -> Result<(), RuleError> {
        if self.phase != GamePhase::Lobby {
            return Err(RuleError::NotInLobby);
        }
        self.start_round()
    }

    /// Starts a fresh board while preserving all players and team assignments.
    pub fn restart(&mut self, config: GameConfig) -> Result<(), RuleError> {
        if self.phase != GamePhase::Finished {
            return Err(RuleError::NotFinished);
        }
        let board = Board::new(config)?;
        let old_config = self.config;
        self.config = config;
        self.board = board;
        if let Err(error) = self.prepare_round() {
            self.config = old_config;
            self.board = Board::new(old_config)?;
            return Err(error);
        }
        Ok(())
    }

    fn prepare_round(&mut self) -> Result<(), RuleError> {
        if self.players.is_empty() {
            return Err(RuleError::NoPlayers);
        }
        // Generation can be expensive or explicitly fail in no-guess mode. Complete it before
        // touching the old round so Start/Restart errors are atomic.
        let race_template = if self.config.mode == GameMode::Race {
            // Empty teams cannot finish a race and therefore do not receive a board. Every
            // occupied team gets exactly the same generated, center-opened template.
            let active: BTreeSet<TeamId> =
                self.players.values().map(|player| player.team).collect();
            let mut template = Board::new(self.config)?;
            template.open_center()?;
            let three_bv = template.three_bv();
            Some((active, template, three_bv))
        } else {
            None
        };

        self.race_boards.clear();
        self.race_claimed_safe.clear();
        self.race_three_bv = 0;
        self.race_started_at = None;
        self.completed.clear();
        self.exploded.clear();
        self.ranking.clear();
        for team in self.teams.values_mut() {
            team.score = 0;
            team.stats = TeamStats::default();
        }
        self.winners.clear();

        if let Some((active, template, three_bv)) = race_template {
            self.race_three_bv = three_bv;
            for id in active {
                let board = template.clone();
                let status = if board.is_finished() {
                    self.completed.push(id);
                    RaceStatus::Completed
                } else {
                    RaceStatus::Racing
                };
                self.race_boards.insert(id, RaceBoard { board, status });
            }
            self.race_started_at = Some(Instant::now());
        }

        self.phase = GamePhase::Playing;
        if self.config.mode == GameMode::Race {
            self.ranking = self.race_ranking();
            self.finish_race_if_ready();
        }
        self.bump_revision();
        Ok(())
    }

    fn start_round(&mut self) -> Result<(), RuleError> {
        self.prepare_round()
    }

    pub fn apply(&mut self, player: PlayerId, action: Action) -> Result<MatchUpdate, RuleError> {
        self.apply_at(player, action, Instant::now())
    }

    /// Applies an action at a supplied monotonic timestamp so race timing is deterministic in
    /// tests and all scoring still comes from the server-side core.
    fn apply_at(
        &mut self,
        player: PlayerId,
        action: Action,
        now: Instant,
    ) -> Result<MatchUpdate, RuleError> {
        if self.phase != GamePhase::Playing {
            return Err(RuleError::NotPlaying);
        }
        let actor = self
            .players
            .get(&player)
            .ok_or(RuleError::UnknownPlayer(player))?;
        if !actor.connected {
            return Err(RuleError::UnknownPlayer(player));
        }
        let team = actor.team;
        if self.config.mode == GameMode::Race {
            self.apply_race(player, team, action, now)
        } else {
            self.apply_shared(player, team, action)
        }
    }

    fn apply_shared(
        &mut self,
        player: PlayerId,
        team: TeamId,
        action: Action,
    ) -> Result<MatchUpdate, RuleError> {
        let outcome = self.board.apply(action, player)?;
        let finished = self.board.is_finished();
        let flags = if finished {
            self.board.remaining_flags()
        } else {
            Vec::new()
        };
        let remaining_safe = self.board.remaining_safe();
        let (cells, teams) = self.integrate_outcome(team, outcome, &flags);
        if finished {
            self.phase = GamePhase::Finished;
            self.compute_shared_winners();
        }
        Ok(MatchUpdate {
            revision: self.revision,
            cells,
            remaining_safe,
            teams,
            phase: self.phase,
            winners: self.winners.clone(),
            board_team: None,
            race_teams: Vec::new(),
            ranking: Vec::new(),
        })
    }

    fn apply_race(
        &mut self,
        player: PlayerId,
        team: TeamId,
        action: Action,
        now: Instant,
    ) -> Result<MatchUpdate, RuleError> {
        let race = self
            .race_boards
            .get_mut(&team)
            .expect("every occupied team has a race board");
        if race.status != RaceStatus::Racing {
            return Err(RuleError::TeamFinished);
        }
        let mut outcome = race.board.apply(action, player)?;
        let solved = race.board.is_finished();
        let exploded = outcome.mines_hit != 0;
        if exploded && !solved {
            outcome.cells.extend(race.board.detonate());
        }
        let ended = solved || exploded;
        let flags = if ended {
            race.board.remaining_flags()
        } else {
            Vec::new()
        };
        let remaining_safe = race.board.remaining_safe();
        if ended {
            race.status = if exploded {
                RaceStatus::Exploded
            } else {
                RaceStatus::Completed
            };
        }

        for &index in &outcome.safe_indices {
            if self.race_claimed_safe.insert(index) {
                outcome.score_delta = outcome.score_delta.saturating_add(RACE_FIRST_REVEAL_BONUS);
            }
        }
        if solved && !exploded {
            let elapsed = self
                .race_started_at
                .map(|started| now.saturating_duration_since(started))
                .unwrap_or_default();
            outcome.score_delta = outcome
                .score_delta
                .saturating_add(race_speed_bonus(self.race_three_bv, elapsed));
        }

        let (cells, teams) = self.integrate_outcome(team, outcome, &flags);
        if ended {
            if exploded {
                self.exploded.push(team);
            } else {
                self.completed.push(team);
            }
        }
        self.finish_race_if_ready();
        self.ranking = self.race_ranking();
        Ok(MatchUpdate {
            revision: self.revision,
            cells,
            remaining_safe,
            teams,
            phase: self.phase,
            winners: self.winners.clone(),
            board_team: Some(team),
            race_teams: self.race_snapshot(),
            ranking: self.ranking.clone(),
        })
    }

    fn finish_race_if_ready(&mut self) {
        if self.config.mode != GameMode::Race
            || self.race_boards.is_empty()
            || self
                .race_boards
                .values()
                .any(|race| race.status == RaceStatus::Racing)
        {
            return;
        }
        self.phase = GamePhase::Finished;
        self.ranking = self.race_ranking();
        self.winners = self.completed.first().copied().into_iter().collect();
    }

    fn integrate_outcome(
        &mut self,
        actor_team: TeamId,
        outcome: BoardOutcome,
        remaining_flags: &[(u32, bool, Option<PlayerId>)],
    ) -> (Vec<CellView>, Vec<TeamScore>) {
        let mut touched_teams = vec![actor_team];
        {
            let team = self.teams.get_mut(&actor_team).expect("assigned team");
            team.score = team.score.saturating_add(outcome.score_delta);
            team.stats.safe_revealed += outcome.safe_revealed;
            team.stats.mines_hit += outcome.mines_hit;
        }
        // Flags remain flagged when finishing (the board only reveals unflagged mines).
        for (_, correct, flagger) in remaining_flags {
            let Some(team_id) = flagger.and_then(|id| self.players.get(&id)).map(|p| p.team) else {
                continue;
            };
            if !touched_teams.contains(&team_id) {
                touched_teams.push(team_id);
            }
            let team = self.teams.get_mut(&team_id).expect("assigned team");
            if *correct {
                team.score = team.score.saturating_add(10);
                team.stats.correct_flags += 1;
            } else {
                team.score = team.score.saturating_sub(2);
                team.stats.wrong_flags += 1;
            }
        }
        let state_changed = !outcome.cells.is_empty() || outcome.score_delta != 0;
        if state_changed || !remaining_flags.is_empty() {
            self.bump_revision();
        }
        let teams = touched_teams
            .into_iter()
            .filter_map(|id| {
                self.teams.get(&id).map(|team| TeamScore {
                    id,
                    stats: team.stats.clone(),
                    score: team.score,
                })
            })
            .collect();
        (outcome.cells, teams)
    }

    fn compute_shared_winners(&mut self) {
        let Some(best) = self.teams.values().map(|team| team.score).max() else {
            return;
        };
        self.winners = self
            .teams
            .values()
            .filter(|team| team.score == best)
            .map(|team| team.id)
            .collect();
    }

    fn race_snapshot(&self) -> Vec<RaceTeam> {
        self.race_boards
            .iter()
            .map(|(&id, race)| RaceTeam {
                id,
                status: race.status,
                remaining_safe: race.board.remaining_safe(),
            })
            .collect()
    }

    fn race_ranking(&self) -> Vec<TeamId> {
        let mut ranking = self.completed.clone();
        let mut active: Vec<_> = self
            .race_boards
            .iter()
            .filter(|(_, race)| race.status == RaceStatus::Racing)
            .map(|(&id, race)| (race.board.remaining_safe(), id))
            .collect();
        active.sort_unstable();
        ranking.extend(active.into_iter().map(|(_, id)| id));
        ranking.extend(self.exploded.iter().rev().copied());
        ranking
    }

    pub fn snapshot(&self, room: impl Into<String>) -> RoomSnapshot {
        let board = self
            .race_boards
            .values()
            .next()
            .map(|race| &race.board)
            .unwrap_or(&self.board);
        self.snapshot_with_board(room.into(), board)
    }

    /// Builds a player-specific snapshot. A race participant can only receive their own board.
    pub fn snapshot_for(&self, room: impl Into<String>, player: PlayerId) -> RoomSnapshot {
        let board = self
            .players
            .get(&player)
            .and_then(|player| self.race_boards.get(&player.team))
            .map(|race| &race.board)
            .unwrap_or(&self.board);
        self.snapshot_with_board(room.into(), board)
    }

    fn snapshot_with_board(&self, room: String, board: &Board) -> RoomSnapshot {
        let mut config = self.config;
        // The generation seed is equivalent to the mine layout after the first click. Never put
        // it in snapshots; otherwise a modified client could recreate the private board.
        config.seed = 0;
        RoomSnapshot {
            room,
            revision: self.revision,
            phase: self.phase,
            config,
            players: self.players.values().cloned().collect(),
            teams: self.teams.values().cloned().collect(),
            cells: board.snapshot(),
            remaining_safe: board.remaining_safe(),
            winners: self.winners.clone(),
            race_teams: self.race_snapshot(),
            ranking: self.ranking.clone(),
        }
    }

    /// Routes one authoritative race revision without exposing another team's cell delta.
    pub fn update_for(&self, update: &MatchUpdate, viewer: PlayerId) -> MatchUpdate {
        let Some(actor_team) = update.board_team else {
            return update.clone();
        };
        let Some(viewer_team) = self.players.get(&viewer).map(|player| player.team) else {
            return update.clone();
        };
        let mut routed = update.clone();
        if viewer_team != actor_team {
            routed.cells.clear();
            if let Some(race) = self.race_boards.get(&viewer_team) {
                routed.remaining_safe = race.board.remaining_safe();
            }
        }
        routed
    }

    pub fn roster(&self) -> (Vec<Player>, Vec<Team>) {
        (
            self.players.values().cloned().collect(),
            self.teams.values().cloned().collect(),
        )
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn phase(&self) -> GamePhase {
        self.phase
    }

    fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
}

fn race_speed_bonus(three_bv: u32, elapsed: Duration) -> i32 {
    if three_bv == 0 || elapsed.is_zero() {
        return 0;
    }
    let three_bv = f64::from(three_bv);
    let three_bv_per_second = three_bv / elapsed.as_secs_f64();
    (three_bv * three_bv_per_second)
        .round()
        .clamp(0.0, f64::from(i32::MAX)) as i32
}

fn clean_name(name: String, team: bool) -> Result<String, RuleError> {
    let name = name.trim();
    let valid =
        !name.is_empty() && name.chars().count() <= 24 && name.chars().all(|c| !c.is_control());
    if !valid {
        return Err(if team {
            RuleError::InvalidTeamName
        } else {
            RuleError::InvalidPlayerName
        });
    }
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::CellState;

    fn config() -> GameConfig {
        GameConfig {
            width: 8,
            height: 8,
            mines: 8,
            seed: 11,
            ..GameConfig::default()
        }
    }

    fn game() -> Match {
        let mut game = Match::new(config()).unwrap();
        game.add_team(1, "Red").unwrap();
        game.add_team(2, "Blue").unwrap();
        game
    }

    fn race_game(teams: u16) -> Match {
        let mut game = Match::new(GameConfig {
            width: 8,
            height: 8,
            mines: 8,
            seed: 71,
            mode: GameMode::Race,
            no_guess: false,
        })
        .unwrap();
        for team in 1..=teams {
            game.add_team(team, format!("Team {team}")).unwrap();
            game.add_player(u64::from(team), format!("P{team}"), team)
                .unwrap();
        }
        game.start().unwrap();
        game
    }

    fn hidden_mine(game: &Match, team: TeamId) -> u32 {
        let board = &game.race_boards[&team].board;
        (0..64)
            .find(|&index| {
                board.mine_layout()[index as usize]
                    && board.snapshot()[index as usize].state == CellState::Hidden
            })
            .unwrap()
    }

    fn solve_team(game: &mut Match, team: TeamId) {
        let safe: Vec<u32> = {
            let board = &game.race_boards[&team].board;
            let mines = board.mine_layout();
            board
                .snapshot()
                .into_iter()
                .filter(|cell| cell.state == CellState::Hidden && !mines[cell.index as usize])
                .map(|cell| cell.index)
                .collect()
        };
        for index in safe {
            if game.race_boards[&team].status != RaceStatus::Racing {
                break;
            }
            if game.race_boards[&team].board.snapshot()[index as usize].state == CellState::Hidden {
                game.apply(u64::from(team), Action::Reveal { index })
                    .unwrap();
            }
        }
    }

    #[test]
    fn supports_unequal_2v2v3_and_ffa_without_balancing_rules() {
        let mut game = Match::new(GameConfig::default()).unwrap();
        for team in 1..=3 {
            game.add_team(team, format!("Team {team}")).unwrap();
        }
        let teams = [1, 1, 2, 2, 3, 3, 3];
        for (offset, team) in teams.into_iter().enumerate() {
            game.add_player(offset as u64 + 1, format!("P{offset}"), team)
                .unwrap();
        }
        game.start().unwrap();
        for player in 1..=7 {
            assert!(game.players.contains_key(&player));
        }

        let mut ffa = Match::new(GameConfig::default()).unwrap();
        ffa.add_team(99, "Lobby").unwrap();
        for player in 1..=5 {
            ffa.add_player(player, format!("P{player}"), 99).unwrap();
        }
        ffa.make_ffa().unwrap();
        assert_eq!(ffa.teams.len(), 5);
        assert!(ffa
            .players
            .values()
            .all(|player| ffa.teams.contains_key(&player.team)));
        let unique: std::collections::BTreeSet<_> =
            ffa.players.values().map(|player| player.team).collect();
        assert_eq!(unique.len(), 5);
    }

    #[test]
    fn team_scores_accumulate_shared_player_rewards() {
        let mut game = game();
        game.add_player(1, "Alice", 1).unwrap();
        game.add_player(2, "Bob", 1).unwrap();
        game.add_player(3, "Carol", 2).unwrap();
        game.start().unwrap();

        let update = game.apply(1, Action::Reveal { index: 27 }).unwrap();
        let red = update.teams.iter().find(|team| team.id == 1).unwrap();
        assert_eq!(red.score, red.stats.safe_revealed as i32);
        assert!(red.stats.safe_revealed > 0);

        let before = game.teams[&1].score;
        let noop = game.apply(2, Action::Reveal { index: 27 }).unwrap();
        assert!(noop.cells.is_empty());
        assert_eq!(game.teams[&1].score, before);
    }

    #[test]
    fn flag_changes_are_broadcast_with_flagger() {
        let mut game = game();
        game.add_player(1, "Alice", 1).unwrap();
        game.start().unwrap();
        let game_update = game.apply(1, Action::Flag { index: 0 }).unwrap();
        assert_eq!(game_update.cells[0].state, CellState::Flagged);
        assert_eq!(game_update.cells[0].player, Some(1));
        let game_update = game.apply(1, Action::Flag { index: 0 }).unwrap();
        assert_eq!(game_update.cells[0].state, CellState::Hidden);
        assert_eq!(game_update.cells[0].player, None);
    }

    #[test]
    fn mine_hits_cost_five_points_and_do_not_end_match_early() {
        let mut game = Match::new(GameConfig {
            mines: 8,
            seed: 44,
            ..config()
        })
        .unwrap();
        game.add_team(1, "Red").unwrap();
        game.add_player(1, "Alice", 1).unwrap();
        game.start().unwrap();
        game.apply(1, Action::Reveal { index: 27 }).unwrap();
        let mine = (0..64)
            .find(|&index| {
                game.board.is_mine(index).unwrap()
                    && game.board.snapshot()[index as usize].state == CellState::Hidden
            })
            .unwrap();
        let before = game.teams[&1].score;
        let update = game.apply(1, Action::Reveal { index: mine }).unwrap();
        assert_eq!(before - update.teams[0].score, 5);
        assert_eq!(update.teams[0].stats.mines_hit, 1);
        assert_eq!(game.phase, GamePhase::Playing);
    }

    #[test]
    fn marking_every_mine_does_not_finish_shared_board_with_hidden_safe_cells() {
        let mut game = Match::new(GameConfig {
            width: 2,
            height: 2,
            mines: 1,
            seed: 9,
            ..GameConfig::default()
        })
        .unwrap();
        game.add_team(1, "Red").unwrap();
        game.add_player(1, "Alice", 1).unwrap();
        game.start().unwrap();
        game.apply(1, Action::Reveal { index: 0 }).unwrap();
        let mine = (0..4)
            .find(|&index| game.board.is_mine(index).unwrap())
            .unwrap();

        let update = game.apply(1, Action::Flag { index: mine }).unwrap();
        assert_eq!(update.phase, GamePhase::Playing);
        assert_eq!(update.remaining_safe, 2);
        assert_eq!(update.teams[0].stats.correct_flags, 0);
        assert!(!update.cells[0].mine, "a correct flag stays private");

        let hidden_safe: Vec<u32> = (0..4)
            .filter(|&index| {
                !game.board.is_mine(index).unwrap()
                    && game.board.snapshot()[index as usize].state == CellState::Hidden
            })
            .collect();
        assert_eq!(hidden_safe.len(), 2);
        let update = game
            .apply(
                1,
                Action::Reveal {
                    index: hidden_safe[0],
                },
            )
            .unwrap();
        assert_eq!(update.phase, GamePhase::Playing);
        assert_eq!(update.remaining_safe, 1);
        assert_eq!(update.teams[0].stats.correct_flags, 0);

        let update = game
            .apply(
                1,
                Action::Reveal {
                    index: hidden_safe[1],
                },
            )
            .unwrap();
        assert_eq!(update.phase, GamePhase::Finished);
        assert_eq!(update.remaining_safe, 0);
        assert_eq!(update.teams[0].stats.safe_revealed, 3);
        assert_eq!(update.teams[0].stats.correct_flags, 1);
        assert_eq!(update.teams[0].stats.wrong_flags, 0);
        // Three safe reveals (+3), and the correct flag bonus is settled once (+10).
        assert_eq!(update.teams[0].score, 13);
        assert!(update
            .cells
            .iter()
            .any(|cell| cell.index == mine && cell.state == CellState::Flagged && cell.mine));
        assert_eq!(update.winners, vec![1]);
        assert_eq!(
            game.apply(1, Action::Flag { index: mine }),
            Err(RuleError::NotPlaying)
        );
        assert_eq!(game.teams[&1].score, 13);
    }

    #[test]
    fn race_can_reveal_last_safe_cells_after_marking_every_mine() {
        let mut game = Match::new(GameConfig {
            width: 2,
            height: 2,
            mines: 1,
            seed: 9,
            mode: GameMode::Race,
            no_guess: false,
        })
        .unwrap();
        game.add_team(1, "Red").unwrap();
        game.add_player(1, "Alice", 1).unwrap();
        game.start().unwrap();
        let mine = (0..4)
            .find(|&index| game.race_boards[&1].board.is_mine(index).unwrap())
            .unwrap();

        let update = game.apply(1, Action::Flag { index: mine }).unwrap();
        assert_eq!(update.phase, GamePhase::Playing);
        assert_eq!(update.race_teams[0].status, RaceStatus::Racing);
        assert_eq!(update.remaining_safe, 2);
        assert_eq!(update.teams[0].score, 0);

        let hidden_safe: Vec<u32> = (0..4)
            .filter(|&index| {
                let board = &game.race_boards[&1].board;
                !board.is_mine(index).unwrap()
                    && board.snapshot()[index as usize].state == CellState::Hidden
            })
            .collect();
        assert_eq!(hidden_safe.len(), 2);
        let update = game
            .apply(
                1,
                Action::Reveal {
                    index: hidden_safe[0],
                },
            )
            .unwrap();
        assert_eq!(update.phase, GamePhase::Playing);
        assert_eq!(update.race_teams[0].status, RaceStatus::Racing);

        let completed_at = game.race_started_at.unwrap() + Duration::from_secs(3);
        let update = game
            .apply_at(
                1,
                Action::Reveal {
                    index: hidden_safe[1],
                },
                completed_at,
            )
            .unwrap();
        assert_eq!(update.phase, GamePhase::Finished);
        assert_eq!(update.race_teams[0].status, RaceStatus::Completed);
        assert_eq!(update.teams[0].stats.safe_revealed, 2);
        assert_eq!(update.teams[0].stats.correct_flags, 1);
        assert_eq!(game.race_three_bv, 3);
        // Two base reveals (+2), two first-open bonuses (+2), one flag (+10), and
        // round(3BV * 3BV/s) = round(3 * 3/3) = +3 after exactly three seconds.
        assert_eq!(update.teams[0].score, 17);
        assert_eq!(update.ranking, vec![1]);
        assert_eq!(update.winners, vec![1]);
        assert_eq!(
            game.apply(
                1,
                Action::Reveal {
                    index: hidden_safe[1],
                },
            ),
            Err(RuleError::NotPlaying)
        );
        assert_eq!(game.teams[&1].score, 17);
    }

    #[test]
    fn race_auto_revealed_mine_awards_completion_bonus_without_flag() {
        let mut game = Match::new(GameConfig {
            width: 2,
            height: 2,
            mines: 1,
            seed: 9,
            mode: GameMode::Race,
            no_guess: false,
        })
        .unwrap();
        game.add_team(1, "Red").unwrap();
        game.add_player(1, "Alice", 1).unwrap();
        game.start().unwrap();
        let mine = (0..4)
            .find(|&index| game.race_boards[&1].board.is_mine(index).unwrap())
            .unwrap();
        let hidden_safe: Vec<u32> = (0..4)
            .filter(|&index| {
                let board = &game.race_boards[&1].board;
                !board.is_mine(index).unwrap()
                    && board.snapshot()[index as usize].state == CellState::Hidden
            })
            .collect();
        game.apply(
            1,
            Action::Reveal {
                index: hidden_safe[0],
            },
        )
        .unwrap();

        let completed_at = game.race_started_at.unwrap() + Duration::from_secs(3);
        let update = game
            .apply_at(
                1,
                Action::Reveal {
                    index: hidden_safe[1],
                },
                completed_at,
            )
            .unwrap();
        assert_eq!(update.teams[0].stats.correct_flags, 0);
        // Base reveals (+2), first-open bonuses (+2), speed (+3), and the unflagged mine (+10).
        assert_eq!(update.teams[0].score, 17);
        let automatic = update.cells.iter().find(|cell| cell.index == mine).unwrap();
        assert_eq!(automatic.state, CellState::Revealed);
        assert!(automatic.mine);
    }

    #[test]
    fn race_speed_bonus_is_linear_in_three_bv_per_second() {
        assert_eq!(race_speed_bonus(100, Duration::from_secs(50)), 200);
        assert_eq!(race_speed_bonus(100, Duration::from_secs(20)), 500);
        assert_eq!(race_speed_bonus(100, Duration::from_secs(3)), 3333);
        assert_eq!(race_speed_bonus(0, Duration::from_secs(1)), 0);
        assert_eq!(race_speed_bonus(100, Duration::ZERO), 0);
    }

    #[test]
    fn race_explosion_still_scores_correct_and_wrong_flags() {
        let mut game = Match::new(GameConfig {
            width: 2,
            height: 2,
            mines: 2,
            seed: 9,
            mode: GameMode::Race,
            no_guess: false,
        })
        .unwrap();
        game.add_team(1, "Red").unwrap();
        game.add_player(1, "Alice", 1).unwrap();
        game.start().unwrap();
        let board = &game.race_boards[&1].board;
        let wrong = (0..4)
            .find(|&index| {
                !board.is_mine(index).unwrap()
                    && board.snapshot()[index as usize].state == CellState::Hidden
            })
            .unwrap();
        let mines: Vec<u32> = (0..4)
            .filter(|&index| board.is_mine(index).unwrap())
            .collect();
        assert_eq!(mines.len(), 2);
        game.apply(1, Action::Flag { index: wrong }).unwrap();
        game.apply(1, Action::Flag { index: mines[0] }).unwrap();

        let update = game.apply(1, Action::Reveal { index: mines[1] }).unwrap();
        assert_eq!(update.phase, GamePhase::Finished);
        assert_eq!(update.race_teams[0].status, RaceStatus::Exploded);
        assert_eq!(update.teams[0].stats.mines_hit, 1);
        assert_eq!(update.teams[0].stats.correct_flags, 1);
        assert_eq!(update.teams[0].stats.wrong_flags, 1);
        // Explosion (-5), correct flag (+10), wrong flag (-2).
        assert_eq!(update.teams[0].score, 3);
        assert!(update.winners.is_empty());
    }

    #[test]
    fn revealing_all_safe_cells_awards_flagged_and_unflagged_mine_bonuses() {
        let mut game = Match::new(GameConfig {
            width: 3,
            height: 3,
            mines: 2,
            seed: 33,
            ..GameConfig::default()
        })
        .unwrap();
        game.add_team(1, "Red").unwrap();
        game.add_player(1, "Alice", 1).unwrap();
        game.start().unwrap();
        game.apply(1, Action::Reveal { index: 4 }).unwrap();
        let flagged_mine = (0..9)
            .find(|&index| {
                game.board.is_mine(index).unwrap()
                    && game.board.snapshot()[index as usize].state == CellState::Hidden
            })
            .unwrap();
        let unflagged_mine = (0..9)
            .find(|&index| game.board.is_mine(index).unwrap() && index != flagged_mine)
            .unwrap();
        game.apply(
            1,
            Action::Flag {
                index: flagged_mine,
            },
        )
        .unwrap();
        let safe_to_reveal: Vec<u32> = (0..9)
            .filter(|&index| {
                !game.board.is_mine(index).unwrap()
                    && game.board.snapshot()[index as usize].state == CellState::Hidden
            })
            .collect();
        for index in safe_to_reveal {
            if game.phase() == GamePhase::Playing
                && game.board.snapshot()[index as usize].state == CellState::Hidden
            {
                game.apply(1, Action::Reveal { index }).unwrap();
            }
        }
        assert_eq!(game.phase(), GamePhase::Finished);
        let team = &game.teams[&1];
        assert_eq!(team.stats.safe_revealed, 7);
        assert_eq!(team.stats.mines_hit, 0);
        assert_eq!(team.stats.correct_flags, 1);
        // Seven safe cells (+7), one flagged mine (+10), and one automatically revealed mine
        // (+10). The statistic still counts only flags explicitly placed by the team.
        assert_eq!(team.score, 27);
        let final_snapshot = game.snapshot("DONE");
        let flag = &final_snapshot.cells[flagged_mine as usize];
        assert_eq!(flag.state, CellState::Flagged);
        assert!(flag.mine);
        let automatic = &final_snapshot.cells[unflagged_mine as usize];
        assert_eq!(automatic.state, CellState::Revealed);
        assert!(automatic.mine);
    }

    #[test]
    fn equal_best_scores_produce_shared_winners() {
        let mut game = game();
        game.teams.get_mut(&1).unwrap().score = 7;
        game.teams.get_mut(&2).unwrap().score = 7;
        game.compute_shared_winners();
        assert_eq!(game.winners, vec![1, 2]);
    }

    #[test]
    fn snapshot_serialization_roundtrip_preserves_roster() {
        let mut game = game();
        game.add_player(1, "Alice", 1).unwrap();
        let snapshot = game.snapshot("ABCD");
        assert_eq!(
            snapshot.config.seed, 0,
            "snapshots never reveal the private seed"
        );
        let bytes = postcard::to_allocvec(&snapshot).unwrap();
        let decoded: RoomSnapshot = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(decoded, snapshot);
    }

    #[test]
    fn disconnected_players_cannot_act_and_connection_changes_revise_state() {
        let mut game = game();
        game.add_player(1, "Alice", 1).unwrap();
        game.start().unwrap();
        assert!(game.set_player_connected(1, false).unwrap());
        assert_eq!(
            game.apply(1, Action::Reveal { index: 0 }),
            Err(RuleError::UnknownPlayer(1))
        );
        assert!(!game.set_player_connected(1, false).unwrap());
    }

    #[test]
    fn presence_batch_is_atomic_and_validates_every_player_first() {
        let mut game = game();
        game.add_player(1, "Alice", 1).unwrap();
        game.add_player(2, "Bob", 2).unwrap();
        game.start().unwrap();
        let initial = game.revision();

        assert!(game.set_players_connected(&[1, 2], false).unwrap());
        assert_eq!(game.revision(), initial + 1);
        assert!(!game.set_players_connected(&[1, 2], false).unwrap());
        assert_eq!(game.revision(), initial + 1);
        assert_eq!(
            game.set_players_connected(&[1, 999], true),
            Err(RuleError::UnknownPlayer(999))
        );
        assert_eq!(game.revision(), initial + 1);
        assert!(game.roster().0.iter().all(|player| !player.connected));
    }

    #[test]
    fn restart_preserves_arbitrary_teams_and_resets_scores_and_board() {
        // Use a 2x2 one-mine board to reach a natural Finished state.
        let mut finished = Match::new(GameConfig {
            width: 2,
            height: 2,
            mines: 1,
            seed: 1,
            ..GameConfig::default()
        })
        .unwrap();
        finished.add_team(1, "Red").unwrap();
        finished.add_team(2, "Blue").unwrap();
        finished.add_player(1, "Alice", 1).unwrap();
        finished.add_player(2, "Bob", 2).unwrap();
        finished.start().unwrap();
        finished.apply(1, Action::Reveal { index: 0 }).unwrap();
        let mine = (0..4)
            .find(|&index| finished.board.is_mine(index).unwrap())
            .unwrap();
        finished.apply(1, Action::Flag { index: mine }).unwrap();
        let hidden_safe: Vec<u32> = (0..4)
            .filter(|&index| {
                !finished.board.is_mine(index).unwrap()
                    && finished.board.snapshot()[index as usize].state == CellState::Hidden
            })
            .collect();
        for index in hidden_safe {
            finished.apply(1, Action::Reveal { index }).unwrap();
        }
        assert_eq!(finished.phase(), GamePhase::Finished);

        let new_config = GameConfig {
            width: 4,
            height: 3,
            mines: 2,
            seed: 88,
            ..GameConfig::default()
        };
        finished.restart(new_config).unwrap();
        let snapshot = finished.snapshot("NEXT");
        assert_eq!(snapshot.phase, GamePhase::Playing);
        assert_eq!(snapshot.config.width, new_config.width);
        assert_eq!(snapshot.config.height, new_config.height);
        assert_eq!(snapshot.config.mines, new_config.mines);
        assert_eq!(
            snapshot.config.seed, 0,
            "private generation seed must be redacted"
        );
        assert_eq!(snapshot.players.len(), 2);
        assert_eq!(snapshot.cells.len(), 12);
        assert_eq!(snapshot.remaining_safe, 10);
        assert!(snapshot
            .teams
            .iter()
            .all(|team| { team.score == 0 && team.stats == TeamStats::default() }));
        assert!(snapshot.winners.is_empty());
        assert!(snapshot.cells.iter().all(|cell| !cell.mine));
    }

    #[test]
    fn race_teams_have_identical_mines_but_independent_cells() {
        let mut game = race_game(2);
        let first_layout = game.race_boards[&1].board.mine_layout();
        assert_eq!(first_layout, game.race_boards[&2].board.mine_layout());
        let initial = game.snapshot_for("RACE", 1);
        assert_eq!(initial.cells, game.snapshot_for("RACE", 2).cells);
        assert!(initial
            .cells
            .iter()
            .any(|cell| cell.state == CellState::Revealed));
        assert!(initial.cells.iter().all(|cell| cell.player != Some(0)));
        assert!(initial.teams.iter().all(|team| team.score == 0));

        let hidden = initial
            .cells
            .iter()
            .find(|cell| cell.state == CellState::Hidden && !first_layout[cell.index as usize])
            .unwrap()
            .index;
        let update = game.apply(1, Action::Reveal { index: hidden }).unwrap();
        assert_eq!(update.board_team, Some(1));
        assert_eq!(
            game.snapshot_for("RACE", 1).cells[hidden as usize].state,
            CellState::Revealed
        );
        assert_eq!(
            game.snapshot_for("RACE", 2).cells[hidden as usize].state,
            CellState::Hidden
        );

        let routed = game.update_for(&update, 2);
        assert!(routed.cells.is_empty());
        assert_eq!(routed.revision, update.revision);
        assert_eq!(
            routed.remaining_safe,
            game.snapshot_for("RACE", 2).remaining_safe
        );
        assert_eq!(routed.race_teams, update.race_teams);
    }

    #[test]
    fn race_first_safe_reveal_bonus_is_claimed_once_across_teams() {
        let mut game = race_game(2);
        let mines = game.race_boards[&1].board.mine_layout();
        let index = game
            .snapshot_for("RACE", 1)
            .cells
            .iter()
            .find(|cell| cell.state == CellState::Hidden && !mines[cell.index as usize])
            .unwrap()
            .index;

        let first = game.apply(1, Action::Reveal { index }).unwrap();
        let first_score = first.teams.iter().find(|team| team.id == 1).unwrap();
        let revealed = first_score.stats.safe_revealed;
        assert!(revealed > 0);
        assert_eq!(first_score.score, revealed as i32 * 2);
        assert_eq!(game.race_claimed_safe.len(), revealed as usize);

        let second = game.apply(2, Action::Reveal { index }).unwrap();
        let second_score = second.teams.iter().find(|team| team.id == 2).unwrap();
        assert_eq!(second_score.stats.safe_revealed, revealed);
        assert_eq!(second_score.score, revealed as i32);
        assert_eq!(game.race_claimed_safe.len(), revealed as usize);
    }

    #[test]
    fn race_teammates_share_their_private_board() {
        let mut game = Match::new(GameConfig {
            mode: GameMode::Race,
            ..config()
        })
        .unwrap();
        game.add_team(1, "Red").unwrap();
        game.add_team(2, "Blue").unwrap();
        game.add_player(1, "A", 1).unwrap();
        game.add_player(2, "B", 1).unwrap();
        game.add_player(3, "C", 2).unwrap();
        game.start().unwrap();
        let index = game
            .snapshot_for("RACE", 1)
            .cells
            .iter()
            .find(|cell| cell.state == CellState::Hidden)
            .unwrap()
            .index;
        game.apply(1, Action::Flag { index }).unwrap();
        assert_eq!(
            game.snapshot_for("RACE", 2).cells[index as usize].state,
            CellState::Flagged
        );
        assert_eq!(
            game.snapshot_for("RACE", 3).cells[index as usize].state,
            CellState::Hidden
        );
    }

    #[test]
    fn race_ranks_completions_then_reverse_explosion_order() {
        let mut game = race_game(4);
        let mine_three = hidden_mine(&game, 3);
        game.apply(3, Action::Reveal { index: mine_three }).unwrap();
        assert_eq!(game.race_boards[&3].status, RaceStatus::Exploded);
        assert_eq!(game.phase(), GamePhase::Playing);
        assert_eq!(
            game.apply(3, Action::Flag { index: 0 }),
            Err(RuleError::TeamFinished)
        );

        let mine_two = hidden_mine(&game, 2);
        game.apply(2, Action::Reveal { index: mine_two }).unwrap();
        assert_eq!(game.phase(), GamePhase::Playing);
        solve_team(&mut game, 4);
        assert_eq!(game.race_boards[&4].status, RaceStatus::Completed);
        assert_eq!(game.phase(), GamePhase::Playing);
        solve_team(&mut game, 1);

        assert_eq!(game.phase(), GamePhase::Finished);
        assert_eq!(game.completed, vec![4, 1]);
        assert_eq!(game.exploded, vec![3, 2]);
        assert_eq!(game.ranking, vec![4, 1, 2, 3]);
        assert_eq!(game.winners, vec![4]);
        for player in 1..=4 {
            assert_eq!(game.snapshot_for("RACE", player).ranking, vec![4, 1, 2, 3]);
        }
    }

    #[test]
    fn race_restart_keeps_mode_and_recreates_identical_boards() {
        let mut game = race_game(2);
        solve_team(&mut game, 1);
        assert!(!game.race_claimed_safe.is_empty());
        let mine = hidden_mine(&game, 2);
        game.apply(2, Action::Reveal { index: mine }).unwrap();
        assert_eq!(game.phase(), GamePhase::Finished);
        game.restart(GameConfig {
            mode: GameMode::Race,
            no_guess: true,
            ..game.config
        })
        .unwrap();
        assert_eq!(
            game.race_boards[&1].board.mine_layout(),
            game.race_boards[&2].board.mine_layout()
        );
        assert!(game.completed.is_empty());
        assert!(game.exploded.is_empty());
        assert!(game.race_claimed_safe.is_empty());
        assert!(game.race_three_bv > 0);
        assert!(game.race_started_at.is_some());
        assert_eq!(game.winners, Vec::<TeamId>::new());
        assert!(game.teams.values().all(|team| team.score == 0));
    }

    #[test]
    fn failed_no_guess_restart_preserves_the_finished_race() {
        let mut game = race_game(2);
        solve_team(&mut game, 1);
        let mine = hidden_mine(&game, 2);
        game.apply(2, Action::Reveal { index: mine }).unwrap();
        let before = game.snapshot_for("RACE", 1);
        assert_eq!(before.phase, GamePhase::Finished);

        assert!(game
            .restart(GameConfig {
                width: 2,
                height: 2,
                mines: 2,
                seed: 99,
                mode: GameMode::Race,
                no_guess: true,
            })
            .is_err());
        let after = game.snapshot_for("RACE", 1);
        assert_eq!(after.cells, before.cells);
        assert_eq!(after.ranking, before.ranking);
        assert_eq!(after.winners, before.winners);
        assert_eq!(after.teams, before.teams);
        assert_eq!(after.phase, GamePhase::Finished);
    }

    #[test]
    fn config_rejects_impossible_and_oversized_boards() {
        let mut bad = GameConfig {
            mines: 320,
            ..GameConfig::default()
        };
        assert!(Match::new(bad).is_err());
        bad.width = 101;
        bad.height = 100;
        bad.mines = 10;
        assert!(Match::new(bad).is_err());
    }

    #[test]
    fn config_rejects_each_oversized_dimension_even_when_area_fits() {
        for bad in [
            GameConfig {
                width: 101,
                height: 2,
                mines: 1,
                ..GameConfig::default()
            },
            GameConfig {
                width: 2,
                height: 101,
                mines: 1,
                ..GameConfig::default()
            },
        ] {
            assert!(Match::new(bad).is_err(), "accepted {bad:?}");
        }
    }
}
