use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::board::{Board, BoardOutcome};
use crate::types::{
    Action, CellView, GameConfig, GamePhase, Player, PlayerId, RoomSnapshot, RuleError, Team,
    TeamId, TeamScore, TeamStats,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchUpdate {
    pub revision: u64,
    pub cells: Vec<CellView>,
    pub remaining_safe: u32,
    pub teams: Vec<TeamScore>,
    pub phase: GamePhase,
    pub winners: Vec<TeamId>,
}

#[derive(Debug, Clone)]
pub struct Match {
    board: Board,
    phase: GamePhase,
    players: BTreeMap<PlayerId, Player>,
    teams: BTreeMap<TeamId, Team>,
    revision: u64,
    winners: Vec<TeamId>,
}

impl Match {
    pub fn new(config: GameConfig) -> Result<Self, RuleError> {
        Ok(Self {
            board: Board::new(config)?,
            phase: GamePhase::Lobby,
            players: BTreeMap::new(),
            teams: BTreeMap::new(),
            revision: 0,
            winners: Vec::new(),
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
        self.board = board;
        for team in self.teams.values_mut() {
            team.score = 0;
            team.stats = TeamStats::default();
        }
        self.winners.clear();
        self.start_round()
    }

    fn start_round(&mut self) -> Result<(), RuleError> {
        if self.players.is_empty() {
            return Err(RuleError::NoPlayers);
        }
        self.phase = GamePhase::Playing;
        self.winners.clear();
        self.bump_revision();
        Ok(())
    }

    pub fn apply(&mut self, player: PlayerId, action: Action) -> Result<MatchUpdate, RuleError> {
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
        let outcome = self.board.apply(action, player)?;
        let finished = self.board.is_finished();
        let flags = if finished {
            self.board.remaining_flags()
        } else {
            Vec::new()
        };
        let update = self.integrate_outcome(team, outcome, &flags);
        if finished {
            self.phase = GamePhase::Finished;
            self.compute_winners();
        }
        Ok(MatchUpdate {
            revision: self.revision,
            cells: update.cells,
            remaining_safe: self.board.remaining_safe(),
            teams: update.teams,
            phase: self.phase,
            winners: self.winners.clone(),
        })
    }

    fn integrate_outcome(
        &mut self,
        actor_team: TeamId,
        outcome: BoardOutcome,
        remaining_flags: &[(u32, bool, Option<PlayerId>)],
    ) -> MatchUpdate {
        let mut touched_teams = vec![actor_team];
        {
            let team = self.teams.get_mut(&actor_team).expect("assigned team");
            team.score += outcome.score_delta;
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
                team.score += 10;
                team.stats.correct_flags += 1;
            } else {
                team.score -= 2;
                team.stats.wrong_flags += 1;
            }
        }
        let state_changed = !outcome.cells.is_empty() || outcome.score_delta != 0;
        if state_changed || !remaining_flags.is_empty() {
            self.bump_revision();
        }
        MatchUpdate {
            revision: self.revision,
            cells: outcome.cells,
            remaining_safe: self.board.remaining_safe(),
            teams: touched_teams
                .into_iter()
                .filter_map(|id| {
                    self.teams.get(&id).map(|team| TeamScore {
                        id,
                        score: team.score,
                        stats: team.stats.clone(),
                    })
                })
                .collect(),
            phase: self.phase,
            winners: Vec::new(),
        }
    }

    fn compute_winners(&mut self) {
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

    pub fn snapshot(&self, room: impl Into<String>) -> RoomSnapshot {
        RoomSnapshot {
            room: room.into(),
            revision: self.revision,
            phase: self.phase,
            config: self.board.public_config(),
            players: self.players.values().cloned().collect(),
            teams: self.teams.values().cloned().collect(),
            cells: self.board.snapshot(),
            remaining_safe: self.board.remaining_safe(),
            winners: self.winners.clone(),
        }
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

    fn game() -> Match {
        let mut game = Match::new(GameConfig {
            width: 8,
            height: 8,
            mines: 8,
            seed: 11,
        })
        .unwrap();
        game.add_team(1, "Red").unwrap();
        game.add_team(2, "Blue").unwrap();
        game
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
        let update = game.apply(1, Action::Flag { index: 0 }).unwrap();
        assert_eq!(update.cells[0].state, CellState::Flagged);
        assert_eq!(update.cells[0].player, Some(1));
        let update = game.apply(1, Action::Flag { index: 0 }).unwrap();
        assert_eq!(update.cells[0].state, CellState::Hidden);
        assert_eq!(update.cells[0].player, None);
    }

    #[test]
    fn mine_hits_cost_five_points_and_do_not_end_match_early() {
        let mut game = Match::new(GameConfig {
            width: 8,
            height: 8,
            mines: 8,
            seed: 44,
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
    fn marking_every_mine_finishes_and_scores_correct_and_wrong_flags() {
        let mut game = Match::new(GameConfig {
            width: 2,
            height: 2,
            mines: 1,
            seed: 9,
        })
        .unwrap();
        game.add_team(1, "Red").unwrap();
        game.add_player(1, "Alice", 1).unwrap();
        game.start().unwrap();
        game.apply(1, Action::Reveal { index: 0 }).unwrap();
        let mine = (0..4)
            .find(|&index| game.board.is_mine(index).unwrap())
            .unwrap();
        let wrong = (1..4).find(|index| *index != mine).unwrap();
        game.apply(1, Action::Flag { index: wrong }).unwrap();
        let update = game.apply(1, Action::Flag { index: mine }).unwrap();
        assert_eq!(update.phase, GamePhase::Finished);
        assert_eq!(update.teams[0].stats.correct_flags, 1);
        assert_eq!(update.teams[0].stats.wrong_flags, 1);
        // One safe reveal (+1), correct flag (+10), wrong flag (-2).
        assert_eq!(update.teams[0].score, 9);
        assert_eq!(update.winners, vec![1]);
    }

    #[test]
    fn revealing_all_safe_cells_keeps_correct_flags_and_awards_bonus() {
        let mut game = Match::new(GameConfig {
            width: 3,
            height: 3,
            mines: 2,
            seed: 33,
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
        assert_eq!(team.score, 17);
        let final_snapshot = game.snapshot("DONE");
        let flag = &final_snapshot.cells[flagged_mine as usize];
        assert_eq!(flag.state, CellState::Flagged);
        assert!(flag.mine);
    }

    #[test]
    fn equal_best_scores_produce_shared_winners() {
        let mut game = game();
        game.teams.get_mut(&1).unwrap().score = 7;
        game.teams.get_mut(&2).unwrap().score = 7;
        game.compute_winners();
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
        game.add_player(2, "Bob", 1).unwrap();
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
        assert_eq!(finished.phase(), GamePhase::Finished);

        let new_config = GameConfig {
            width: 4,
            height: 3,
            mines: 2,
            seed: 88,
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
    fn config_rejects_impossible_and_oversized_boards() {
        let mut config = GameConfig {
            mines: 320,
            ..GameConfig::default()
        };
        assert!(Match::new(config).is_err());
        config.width = 101;
        config.height = 100;
        config.mines = 10;
        assert!(Match::new(config).is_err());
    }

    #[test]
    fn config_rejects_each_oversized_dimension_even_when_area_fits() {
        for config in [
            GameConfig {
                width: 101,
                height: 2,
                mines: 1,
                seed: 1,
            },
            GameConfig {
                width: 2,
                height: 101,
                mines: 1,
                seed: 1,
            },
        ] {
            assert!(Match::new(config).is_err(), "accepted {config:?}");
        }
    }
}
