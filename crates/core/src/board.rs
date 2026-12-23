use std::collections::{BTreeSet, VecDeque};

use rand::rngs::StdRng;
use rand::{seq::SliceRandom, SeedableRng};

use crate::types::{Action, CellState, CellView, GameConfig, PlayerId, RuleError};

const NO_GUESS_ATTEMPTS: u32 = 128;

#[derive(Debug)]
struct Constraint {
    cells: BTreeSet<u32>,
    mines: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct BoardOutcome {
    pub cells: Vec<CellView>,
    pub score_delta: i32,
    pub safe_revealed: u32,
    pub safe_indices: Vec<u32>,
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

    /// Returns the standard minimum-click difficulty of this mine layout (3BV).
    ///
    /// Each connected zero-opening, including its numbered boundary, costs one click. Every
    /// remaining safe cell costs one more. This is independent of the current reveal state.
    pub fn three_bv(&self) -> u32 {
        let mut counted = vec![false; self.cells.len()];
        let mut bv = 0;

        for start in 0..self.cells.len() {
            if self.cells[start].mine || self.cells[start].adjacent != 0 || counted[start] {
                continue;
            }
            bv += 1;
            let mut queue = VecDeque::from([start as u32]);
            counted[start] = true;
            while let Some(current) = queue.pop_front() {
                if self.cells[current as usize].adjacent != 0 {
                    continue;
                }
                for neighbor in self.neighbors(current) {
                    let neighbor_usize = neighbor as usize;
                    if !self.cells[neighbor_usize].mine && !counted[neighbor_usize] {
                        counted[neighbor_usize] = true;
                        queue.push_back(neighbor);
                    }
                }
            }
        }

        bv + self
            .cells
            .iter()
            .zip(counted)
            .filter(|(cell, counted)| !cell.mine && !counted)
            .count() as u32
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    // The generation seed is redacted by `Match::snapshot_with_board`; a board only exposes
    // sanitized cell views and never serializes its layout directly.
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
        let changed = vec![self.view(index)];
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
        self.ensure_generated(index)?;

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
        let mut safe_indices = Vec::new();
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
                safe_indices.push(current);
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

        if self.remaining_safe == 0 {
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
                    // Solving the board proves every remaining hidden mine correct even when
                    // the player did not place a flag. Flagged mines are settled separately by
                    // Match::integrate_outcome, so neither kind can receive this bonus twice.
                    score_delta += 10;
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
            safe_indices,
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

    /// Opens the common race starting cell without assigning its score or ownership.
    pub fn open_center(&mut self) -> Result<(), RuleError> {
        let center = u32::from(self.config.height / 2) * u32::from(self.config.width)
            + u32::from(self.config.width / 2);
        let outcome = self.reveal(center, 0)?;
        for changed in outcome.cells {
            if changed.player == Some(0) {
                self.cells[changed.index as usize].player = None;
            }
        }
        Ok(())
    }

    /// Reveals this team's mines after its first explosion and freezes the private board.
    pub fn detonate(&mut self) -> Vec<CellView> {
        self.finished = true;
        let mut changed = Vec::new();
        for index in 0..self.cells.len() {
            if !self.cells[index].mine {
                continue;
            }
            let state = self.cells[index].state;
            if state == CellState::Hidden {
                self.cells[index].state = CellState::Revealed;
                self.cells[index].player = None;
            }
            if state != CellState::Revealed {
                changed.push(self.view(index as u32));
            }
        }
        changed
    }

    #[cfg(test)]
    pub fn mine_layout(&self) -> Vec<bool> {
        self.cells.iter().map(|cell| cell.mine).collect()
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

    fn ensure_generated(&mut self, first: u32) -> Result<(), RuleError> {
        if self.generated {
            return Ok(());
        }
        let attempts = if self.config.no_guess {
            NO_GUESS_ATTEMPTS
        } else {
            1
        };
        for attempt in 0..attempts {
            let layout = self.layout(first, attempt);
            if self.config.no_guess {
                // Solve a fresh copy: arbitrary flags placed before the first reveal must never be
                // treated as reliable hints by the no-guess proof.
                let mut candidate = Self::new(self.config)?;
                candidate.generated = true;
                candidate.apply_layout(&layout);
                if !candidate.solves_logically(first) {
                    continue;
                }
            }
            self.generated = true;
            self.apply_layout(&layout);
            return Ok(());
        }
        Err(RuleError::NoGuessBoard(attempts))
    }

    fn layout(&self, first: u32, attempt: u32) -> Vec<(bool, u8)> {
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
        let attempt_seed = self
            .config
            .seed
            .wrapping_add(u64::from(attempt).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut rng = StdRng::seed_from_u64(attempt_seed);
        candidates.shuffle(&mut rng);
        let mut mines = vec![false; area];
        for &index in candidates.iter().take(self.config.mines as usize) {
            mines[index as usize] = true;
        }
        (0..area as u32)
            .map(|index| {
                let adjacent = self
                    .neighbors(index)
                    .into_iter()
                    .filter(|&neighbor| mines[neighbor as usize])
                    .count() as u8;
                (mines[index as usize], adjacent)
            })
            .collect()
    }

    fn apply_layout(&mut self, layout: &[(bool, u8)]) {
        for (cell, &(mine, adjacent)) in self.cells.iter_mut().zip(layout) {
            cell.mine = mine;
            cell.adjacent = adjacent;
        }
    }

    /// Proves that this generated layout can reveal every safe cell using only local number
    /// constraints and subset subtraction. Marking every mine alone is not a completion proof.
    fn solves_logically(mut self, first: u32) -> bool {
        if self.reveal(first, 0).is_err() {
            return false;
        }
        loop {
            if self
                .cells
                .iter()
                .any(|cell| cell.state == CellState::Revealed && cell.mine)
            {
                return false;
            }
            if self.finished {
                return true;
            }
            let constraints = self.constraints();
            if self.apply_basic_deduction(&constraints) || self.apply_subset_deduction(&constraints)
            {
                continue;
            }
            return false;
        }
    }

    fn constraints(&self) -> Vec<Constraint> {
        self.cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.state == CellState::Revealed && !cell.mine)
            .filter_map(|(index, cell)| {
                let neighbors = self.neighbors(index as u32);
                let cells: BTreeSet<u32> = neighbors
                    .iter()
                    .copied()
                    .filter(|&neighbor| self.cells[neighbor as usize].state == CellState::Hidden)
                    .collect();
                if cells.is_empty() {
                    return None;
                }
                let flagged = neighbors
                    .into_iter()
                    .filter(|&neighbor| self.cells[neighbor as usize].state == CellState::Flagged)
                    .count();
                Some(Constraint {
                    cells,
                    mines: usize::from(cell.adjacent).saturating_sub(flagged),
                })
            })
            .collect()
    }

    fn apply_basic_deduction(&mut self, constraints: &[Constraint]) -> bool {
        for constraint in constraints {
            if constraint.mines == 0 {
                return self.reveal_known_safe(&constraint.cells);
            }
            if constraint.mines == constraint.cells.len() {
                return self.flag_known_mines(&constraint.cells);
            }
        }
        false
    }

    fn apply_subset_deduction(&mut self, constraints: &[Constraint]) -> bool {
        for smaller in constraints {
            for larger in constraints {
                if smaller.cells.len() >= larger.cells.len()
                    || !smaller.cells.is_subset(&larger.cells)
                    || smaller.mines > larger.mines
                {
                    continue;
                }
                let difference: BTreeSet<u32> =
                    larger.cells.difference(&smaller.cells).copied().collect();
                let remaining = larger.mines - smaller.mines;
                if remaining == 0 {
                    return self.reveal_known_safe(&difference);
                }
                if remaining == difference.len() {
                    return self.flag_known_mines(&difference);
                }
            }
        }
        false
    }

    fn reveal_known_safe(&mut self, cells: &BTreeSet<u32>) -> bool {
        let mut changed = false;
        for &index in cells {
            if self.finished {
                break;
            }
            if self.cells[index as usize].state != CellState::Hidden {
                continue;
            }
            let Ok(outcome) = self.reveal(index, 0) else {
                return false;
            };
            if outcome.mines_hit != 0 {
                // A valid deduction can never reveal a mine. Reject the candidate rather than
                // weakening the no-guess guarantee.
                return false;
            }
            changed |= !outcome.cells.is_empty();
        }
        changed
    }

    fn flag_known_mines(&mut self, cells: &BTreeSet<u32>) -> bool {
        let mut changed = false;
        for &index in cells {
            if self.finished {
                break;
            }
            if self.cells[index as usize].state != CellState::Hidden {
                continue;
            }
            let Ok(outcome) = self.flag(index, 0) else {
                return false;
            };
            changed |= !outcome.cells.is_empty();
        }
        changed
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
            safe_indices: Vec::new(),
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
            ..GameConfig::default()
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
    fn three_bv_counts_zero_openings_and_unconnected_numbered_cells() {
        let mut numbered = Board::new(config(3, 3, 1, 1)).unwrap();
        let layout: Vec<_> = (0..9)
            .map(|index| (index == 4, u8::from(index != 4)))
            .collect();
        numbered.apply_layout(&layout);
        assert_eq!(numbered.three_bv(), 8);

        let mut one_opening = Board::new(config(3, 3, 1, 1)).unwrap();
        one_opening.apply_layout(&[
            (true, 0),
            (false, 1),
            (false, 0),
            (false, 1),
            (false, 1),
            (false, 0),
            (false, 0),
            (false, 0),
            (false, 0),
        ]);
        assert_eq!(one_opening.three_bv(), 1);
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

    #[test]
    fn no_guess_generation_is_deterministic_and_actually_solved_by_logic() {
        for seed in 0..12 {
            let mut left = Board::new(GameConfig {
                no_guess: true,
                ..config(12, 9, 18, seed)
            })
            .unwrap();
            let mut right = Board::new(GameConfig {
                no_guess: true,
                ..config(12, 9, 18, seed)
            })
            .unwrap();
            left.reveal(58, 1).unwrap();
            right.reveal(58, 1).unwrap();
            assert_eq!(left.snapshot(), right.snapshot());
            assert_eq!(left.mine_layout(), right.mine_layout());
            assert!(left.clone().solves_logically(58), "seed {seed}");
        }
    }

    #[test]
    fn impossible_no_guess_board_fails_without_silent_random_fallback() {
        let mut board = Board::new(GameConfig {
            no_guess: true,
            ..config(2, 2, 2, 19)
        })
        .unwrap();
        assert_eq!(
            board.reveal(3, 1).unwrap_err(),
            RuleError::NoGuessBoard(NO_GUESS_ATTEMPTS)
        );
        assert!(!board.generated);
        assert!(board.mine_layout().iter().all(|mine| !mine));
    }

    #[test]
    fn subset_deduction_can_prove_a_cell_safe_when_basic_rules_cannot() {
        let mut board = Board::new(config(5, 5, 1, 3)).unwrap();
        let layout = board.layout(2, 0);
        board.apply_layout(&layout);
        board.generated = true;
        let constraints = vec![
            Constraint {
                cells: BTreeSet::from([0, 1]),
                mines: 1,
            },
            Constraint {
                cells: BTreeSet::from([0, 1, 2]),
                mines: 1,
            },
        ];
        assert!(board.apply_subset_deduction(&constraints));
        assert_eq!(board.cells[2].state, CellState::Revealed);
        assert!(!board.cells[2].mine);
    }
}
