use std::collections::VecDeque;

use rand::rngs::StdRng;
use rand::{seq::SliceRandom, SeedableRng};

use crate::types::{Action, CellState, CellView, GameConfig, PlayerId, RuleError};

#[derive(Debug, Clone)]
pub(crate) struct BoardOutcome {
    pub cells: Vec<CellView>,
    pub score_delta: i32,
    pub safe_revealed: u32,
    pub mines_hit: u32,
}

#[derive(Debug, Clone)]
struct Cell {
    mine: bool,
    adjacent: u8,
    state: CellState,
    player: Option<PlayerId>,
}

impl Cell {
    fn hidden() -> Self {
        Self {
            mine: false,
            adjacent: 0,
            state: CellState::Hidden,
            player: None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Board {
    config: GameConfig,
    cells: Vec<Cell>,
    generated: bool,
    finished: bool,
    remaining_safe: u32,
}

impl Board {
    pub fn new(config: GameConfig) -> Result<Self, RuleError> {
        config.validate()?;
        let area = config.area().expect("validated area");
        let remaining_safe = area as u32 - config.mines;
        Ok(Self {
            config,
            cells: vec![Cell::hidden(); area],
            generated: false,
            finished: false,
            remaining_safe,
        })
    }

    pub fn snapshot(&self) -> Vec<CellView> {
        (0..self.cells.len())
            .map(|index| self.view(index as u32))
            .collect()
    }

    pub fn remaining_safe(&self) -> u32 {
        self.remaining_safe
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn public_config(&self) -> GameConfig {
        let mut config = self.config;
        // The generation seed is equivalent to the mine layout after the first click. Never put
        // it in snapshots; otherwise a modified client could recreate the private board.
        config.seed = 0;
        config
    }

    pub fn apply(&mut self, action: Action, player: PlayerId) -> Result<BoardOutcome, RuleError> {
        if self.finished {
            return Err(RuleError::NotPlaying);
        }
        match action {
            Action::Flag { index } => self.flag(index, player),
            Action::Reveal { index } => self.reveal(index, player),
        }
    }

    fn flag(&mut self, index: u32, player: PlayerId) -> Result<BoardOutcome, RuleError> {
        let index_usize = self.checked(index)?;
        let cell = &mut self.cells[index_usize];
        match cell.state {
            CellState::Hidden => {
                cell.state = CellState::Flagged;
                cell.player = Some(player);
            }
            CellState::Flagged => {
                cell.state = CellState::Hidden;
                cell.player = None;
            }
            CellState::Revealed => return Ok(Self::empty_outcome()),
        }
        let mut changed = vec![self.view(index)];
        if self.generated && self.all_mines_marked() {
            self.finished = true;
            // The phase change makes every correct flag's mine visible. Include all of them in
            // this delta so incremental clients match a later full snapshot exactly.
            changed = self
                .cells
                .iter()
                .enumerate()
                .filter(|(_, cell)| cell.mine && cell.state == CellState::Flagged)
                .map(|(index, _)| self.view(index as u32))
                .collect();
        }
        Ok(BoardOutcome {
            cells: changed,
            ..Self::empty_outcome()
        })
    }

    fn reveal(&mut self, index: u32, player: PlayerId) -> Result<BoardOutcome, RuleError> {
        self.checked(index)?;
        if self.cells[index as usize].state == CellState::Flagged {
            return Err(RuleError::CellFlagged);
        }
        self.ensure_generated(index);

        let starts = if self.cells[index as usize].state == CellState::Revealed {
            self.chord_starts(index)
        } else {
            vec![index]
        };
        if starts.is_empty() {
            return Ok(Self::empty_outcome());
        }

        let mut queue = VecDeque::from(starts);
        let mut changed = Vec::new();
        let mut score_delta = 0;
        let mut safe_revealed = 0;
        let mut mines_hit = 0;

        while let Some(current) = queue.pop_front() {
            let current_usize = current as usize;
            if self.cells[current_usize].state != CellState::Hidden {
                continue;
            }

            let is_mine = self.cells[current_usize].mine;
            let cell = &mut self.cells[current_usize];
            cell.state = CellState::Revealed;
            cell.player = Some(player);
            if is_mine {
                score_delta -= 5;
                mines_hit += 1;
            } else {
                score_delta += 1;
                safe_revealed += 1;
                self.remaining_safe -= 1;
            }
            changed.push(self.view(current));

            if !is_mine && self.cells[current_usize].adjacent == 0 {
                for neighbor in self.neighbors(current) {
                    if self.cells[neighbor as usize].state == CellState::Hidden {
                        queue.push_back(neighbor);
                    }
                }
            }
        }

        if self.remaining_safe == 0 || self.all_mines_marked() {
            self.finished = true;
            for index in 0..self.cells.len() {
                if !self.cells[index].mine {
                    continue;
                }
                let was_hidden = self.cells[index].state == CellState::Hidden;
                let was_flagged = self.cells[index].state == CellState::Flagged;
                if was_hidden {
                    self.cells[index].state = CellState::Revealed;
                    self.cells[index].player = None;
                }
                if was_hidden || was_flagged {
                    // Correct flags stay flagged for bonus scoring. Their mine bit becomes
                    // public now, and is therefore part of this authoritative delta.
                    changed.push(self.view(index as u32));
                }
            }
        }

        Ok(BoardOutcome {
            cells: changed,
            score_delta,
            safe_revealed,
            mines_hit,
        })
    }

    fn chord_starts(&self, index: u32) -> Vec<u32> {
        let cell = &self.cells[index as usize];
        if cell.mine {
            return Vec::new();
        }
        let neighbors = self.neighbors(index);
        let flags = neighbors
            .iter()
            .filter(|&&neighbor| self.cells[neighbor as usize].state == CellState::Flagged)
            .count() as u8;
        if flags != cell.adjacent {
            return Vec::new();
        }
        neighbors
            .into_iter()
            .filter(|&neighbor| self.cells[neighbor as usize].state == CellState::Hidden)
            .collect()
    }

    pub fn remaining_flags(&self) -> Vec<(u32, bool, Option<PlayerId>)> {
        self.cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.state == CellState::Flagged)
            .map(|(index, cell)| (index as u32, cell.mine, cell.player))
            .collect()
    }

    #[cfg(test)]
    pub fn is_mine(&self, index: u32) -> Option<bool> {
        self.cells.get(index as usize).map(|cell| cell.mine)
    }

    fn ensure_generated(&mut self, first: u32) {
        if self.generated {
            return;
        }
        self.generated = true;
        let area = self.cells.len();
        let safe_zone: Vec<u32> = std::iter::once(first)
            .chain(self.neighbors(first))
            .collect();
        let mut candidates: Vec<u32> = (0..area as u32)
            .filter(|index| !safe_zone.contains(index))
            .collect();
        if candidates.len() < self.config.mines as usize {
            candidates = (0..area as u32).filter(|&index| index != first).collect();
        }
        let mut rng = StdRng::seed_from_u64(self.config.seed);
        candidates.shuffle(&mut rng);
        for &index in candidates.iter().take(self.config.mines as usize) {
            self.cells[index as usize].mine = true;
        }
        for index in 0..area as u32 {
            self.cells[index as usize].adjacent = self
                .neighbors(index)
                .into_iter()
                .filter(|&neighbor| self.cells[neighbor as usize].mine)
                .count() as u8;
        }
    }

    fn all_mines_marked(&self) -> bool {
        self.cells
            .iter()
            .filter(|cell| cell.mine)
            .all(|cell| cell.state != CellState::Hidden)
    }

    fn checked(&self, index: u32) -> Result<usize, RuleError> {
        if index as usize >= self.cells.len() {
            Err(RuleError::OutOfBounds(index))
        } else {
            Ok(index as usize)
        }
    }

    fn neighbors(&self, index: u32) -> Vec<u32> {
        let width = i32::from(self.config.width);
        let height = i32::from(self.config.height);
        let x = index as i32 % width;
        let y = index as i32 / width;
        let mut result = Vec::with_capacity(8);
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let nx = x + dx;
                let ny = y + dy;
                if nx >= 0 && nx < width && ny >= 0 && ny < height {
                    result.push((ny * width + nx) as u32);
                }
            }
        }
        result
    }

    fn view(&self, index: u32) -> CellView {
        let cell = &self.cells[index as usize];
        let visible_mine = match cell.state {
            CellState::Revealed => cell.mine,
            CellState::Flagged if self.finished => cell.mine,
            CellState::Hidden | CellState::Flagged => false,
        };
        CellView {
            index,
            state: cell.state,
            adjacent: if cell.state == CellState::Revealed && !cell.mine {
                cell.adjacent
            } else {
                0
            },
            mine: visible_mine,
            player: match cell.state {
                CellState::Hidden => None,
                CellState::Revealed | CellState::Flagged => cell.player,
            },
        }
    }

    fn empty_outcome() -> BoardOutcome {
        BoardOutcome {
            cells: Vec::new(),
            score_delta: 0,
            safe_revealed: 0,
            mines_hit: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(width: u16, height: u16, mines: u32, seed: u64) -> GameConfig {
        GameConfig {
            width,
            height,
            mines,
            seed,
        }
    }

    #[test]
    fn first_reveal_and_its_neighbors_are_safe_when_possible() {
        for seed in 0..30 {
            let first = 22;
            let mut board = Board::new(config(10, 10, 25, seed)).unwrap();
            let outcome = board.reveal(first, 1).unwrap();
            assert!(!board.is_mine(first).unwrap());
            for neighbor in board.neighbors(first) {
                assert!(!board.is_mine(neighbor).unwrap(), "seed {seed}");
            }
            assert!(outcome.safe_revealed >= 9);
            assert_eq!(board.remaining_safe, 75 - outcome.safe_revealed);
        }
    }

    #[test]
    fn rejected_flag_reveal_does_not_generate_the_board_early() {
        let mut board = Board::new(config(5, 5, 3, 19)).unwrap();
        board.flag(0, 1).unwrap();
        assert_eq!(board.reveal(0, 1).unwrap_err(), RuleError::CellFlagged);
        assert!(!board.generated);
        board.flag(0, 1).unwrap();
        board.reveal(12, 1).unwrap();
        assert!(board.generated);
        assert!(!board.is_mine(12).unwrap());
    }

    #[test]
    fn dense_first_reveal_only_guarantees_clicked_cell() {
        let mut board = Board::new(config(2, 2, 3, 5)).unwrap();
        let outcome = board.reveal(0, 1).unwrap();
        assert_eq!(outcome.safe_revealed, 1);
        assert_eq!(outcome.mines_hit, 0);
        assert!(board.finished);
        assert_eq!(outcome.cells.len(), 4);
    }

    #[test]
    fn generated_board_is_seed_deterministic() {
        let mut left = Board::new(config(12, 9, 15, 12345)).unwrap();
        let mut right = Board::new(config(12, 9, 15, 12345)).unwrap();
        left.reveal(12, 1).unwrap();
        right.reveal(12, 1).unwrap();
        assert_eq!(left.snapshot(), right.snapshot());
    }

    #[test]
    fn flood_fill_changes_each_cell_only_once() {
        let mut board = Board::new(config(10, 10, 1, 42)).unwrap();
        let outcome = board.reveal(55, 1).unwrap();
        assert!(outcome.safe_revealed >= 90);
        let mut indices: Vec<_> = outcome.cells.iter().map(|cell| cell.index).collect();
        let changed = indices.len();
        indices.sort_unstable();
        indices.dedup();
        assert_eq!(indices.len(), changed);
        let revealed_safe = board
            .snapshot()
            .into_iter()
            .filter(|cell| cell.state == CellState::Revealed && !cell.mine)
            .count() as u32;
        assert_eq!(revealed_safe, outcome.safe_revealed);
    }

    #[test]
    fn chord_only_runs_with_matching_flag_count() {
        let mut board = Board::new(config(5, 5, 3, 1)).unwrap();
        board.reveal(12, 1).unwrap();
        let target = board
            .cells
            .iter()
            .position(|cell| cell.state == CellState::Revealed && !cell.mine && cell.adjacent > 0)
            .unwrap() as u32;
        let hidden_before = board
            .snapshot()
            .iter()
            .filter(|cell| cell.state == CellState::Hidden)
            .count();
        let noop = board.reveal(target, 1).unwrap();
        assert!(noop.cells.is_empty());
        assert_eq!(
            board
                .snapshot()
                .iter()
                .filter(|cell| cell.state == CellState::Hidden)
                .count(),
            hidden_before
        );
    }

    #[test]
    fn hidden_mines_are_never_exposed_in_snapshot() {
        let mut board = Board::new(config(5, 5, 8, 9)).unwrap();
        board.reveal(0, 1).unwrap();
        for view in board.snapshot() {
            if view.state != CellState::Revealed && !board.finished {
                assert!(!view.mine);
                assert_eq!(view.adjacent, 0);
            }
        }
    }
}
