#![allow(dead_code)]
use clue::Clue;
use geometry::Cell;
use std::collections::{BTreeMap, BTreeSet};

/// Tracks and scores treasure candidate cells based on clues
/// received from a single ship.
///
/// Each candidate is assigned a score based on:
/// - The reliability of the sender.
/// - The selectivity of the clues satisfied by the cell.
///
/// These scores represent heuristic confidence rather than
/// actual probabilities.
#[derive(Clone, Debug)]
pub(crate) struct ShipCandidates {
    /// Candidate cells and their accumulated clue weights.
    weighted_candidates: BTreeMap<Cell, u32>,

    /// Non-refuted clues and their associated weights.
    clues: BTreeMap<Clue, u32>,

    /// Counter of clues refuted by verified information.
    refuted: u32,
}

impl ShipCandidates {
    /// Creates a new candidate tracker for a ship.
    ///
    /// Initializes all verified candidate cells with a weight
    /// of zero and processes the first received clue.
    pub(crate) fn new(clue: Clue, candidates: &BTreeSet<Cell>) -> Self {
        let mut s = Self {
            refuted: 0,
            weighted_candidates: candidates.iter().map(|&c| (c, 0)).collect(),
            clues: BTreeMap::new(),
        };
        s.add_clue(clue, candidates);
        s
    }

    /// Computes the reliability of the sender.
    ///
    /// Reliability starts at 100 and decreases according to
    /// the number of refuted clues, using the formula
    /// `100 / (refuted + 1)`.
    pub(crate) fn reliability(&self) -> u32 {
        100 / (self.refuted.saturating_add(1))
    }

    /// Returns the reliability-adjusted score of a candidate cell.
    ///
    /// The accumulated weight of the cell is multiplied by the
    /// sender's reliability.
    ///
    /// Returns zero if the cell is not a candidate.
    pub(crate) fn score(&self, cell: Cell) -> u32 {
        self.weighted_candidates
            .get(&cell)
            .copied()
            .unwrap_or(0)
            .saturating_mul(self.reliability())
    }

    /// Computes the weight of a clue based on its selectivity.
    ///
    /// More selective clues receive higher weights because they
    /// exclude a larger portion of the verified candidate cells.
    ///
    /// The weight is computed as `floor(log2(N / n)) + 1`,
    /// where `N` is the total number of candidate cells and
    /// `n` is the number of cells satisfying the clue.
    ///
    /// Returns `None` if no candidate cell satisfies the clue,
    /// meaning that the clue contradicts verified information.
    fn clue_weight(clue: &Clue, candidates: &BTreeSet<Cell>) -> Option<u32> {
        let count = candidates.iter().filter(|c| clue.holds(**c)).count();

        if count == 0 {
            return None;
        }

        Some((candidates.len() / count).ilog2() + 1)
    }

    /// Updates the candidate cells according to newly verified
    /// information.
    ///
    /// Removes cells that are no longer valid candidates and
    /// discards clues that are not satisfied by any remaining cell.
    ///
    /// Newly refuted clues are used to update the refutation
    /// counter, which affects the sender's reliability.
    pub(crate) fn update_candidates(&mut self, new_candidates: &BTreeSet<Cell>) {
        self.weighted_candidates.retain(|c, _| new_candidates.contains(c));

        let before = self.clues.len();
        let cells = &self.weighted_candidates;

        self.clues.retain(|clue, _| cells.keys().any(|&c| clue.holds(c)));

        let newly_refuted = u32::try_from(before - self.clues.len()).unwrap_or(u32::MAX);
        self.refuted = self.refuted.saturating_add(newly_refuted);
    }

    /// Processes a clue received from the sender.
    ///
    /// Computes the clue's weight and adds it to the accumulated
    /// weight of each candidate cell satisfying the clue.
    ///
    /// Previously stored clues are not counted twice.
    ///
    /// # Returns
    ///
    /// - `true` if the clue is compatible with the verified
    ///   candidates or has already been stored.
    /// - `false` if the clue contradicts all verified candidates,
    ///   in which case the refutation counter is incremented.
    pub(crate) fn add_clue(&mut self, clue: Clue, candidates: &BTreeSet<Cell>) -> bool {
        if self.clues.contains_key(&clue) {
            return true;
        }

        let Some(weight) = Self::clue_weight(&clue, candidates) else {
            self.refuted = self.refuted.saturating_add(1);
            return false;
        };

        self.clues.insert(clue, weight);

        for (cell, w) in &mut self.weighted_candidates {
            if clue.holds(*cell) {
                *w = w.saturating_add(weight);
            }
        }
        true
    }

    /// Returns whether any clue from the sender has been refuted.
    pub(crate) fn lied(&self) -> bool {
        self.refuted > 0
    }

    /// Returns all remaining candidate cells and their
    /// reliability-adjusted scores.
    ///
    /// Each accumulated weight is adjusted using the current
    /// reliability of the sender.
    pub(crate) fn scored_cells(&self) -> BTreeMap<Cell, u32> {
        self.weighted_candidates.keys().map(|&c| (c, self.score(c))).collect()
    }

    /// Returns whether the sender's clues support the given cell.
    ///
    /// A cell is considered supported if its accumulated weight
    /// is strictly greater than zero, regardless of the sender's
    /// reliability.
    pub(crate) fn supports(&self, cell: Cell) -> bool {
        self.weighted_candidates.get(&cell).unwrap_or(&0) != &0
    }
}

//
//
// TESTS
//
//

#[cfg(test)]
mod tests {
    use super::*;

    const A: Cell = Cell { q: 0, r: 0 };
    const B: Cell = Cell { q: 1, r: 0 };
    const C: Cell = Cell { q: 2, r: 0 };
    const D: Cell = Cell { q: 3, r: 0 };

    fn candidates() -> BTreeSet<Cell> {
        BTreeSet::from([A, B, C, D])
    }

    fn exact_clue(cell: Cell) -> Clue {
        Clue::Within {
            centre: cell,
            radius: 0,
        }
    }

    #[test]
    fn initial_reliability_is_full() {
        let ship = ShipCandidates::new(exact_clue(A), &candidates());

        assert_eq!(ship.reliability(), 100);
        assert!(!ship.lied());
    }

    #[test]
    fn selective_clues_receive_higher_weights() {
        let cells = candidates();

        let broad = Clue::Within { centre: A, radius: 3 };

        let narrow = exact_clue(A);

        assert_eq!(ShipCandidates::clue_weight(&broad, &cells), Some(1));
        assert_eq!(ShipCandidates::clue_weight(&narrow, &cells), Some(3));
    }

    #[test]
    fn false_clue_has_no_weight() {
        let clue = exact_clue(Cell { q: 10, r: 10 });

        assert_eq!(ShipCandidates::clue_weight(&clue, &candidates()), None);
    }

    #[test]
    fn empty_candidate_set_has_no_weight() {
        assert_eq!(ShipCandidates::clue_weight(&exact_clue(A), &BTreeSet::new()), None);
    }

    #[test]
    fn only_supported_cells_receive_weight() {
        let ship = ShipCandidates::new(exact_clue(A), &candidates());

        assert_eq!(ship.score(A), 300);
        assert_eq!(ship.score(B), 0);
        assert!(ship.supports(A));
        assert!(!ship.supports(B));
    }

    #[test]
    fn unknown_cell_has_zero_score() {
        let ship = ShipCandidates::new(exact_clue(A), &candidates());
        let unknown = Cell { q: 10, r: 10 };

        assert_eq!(ship.score(unknown), 0);
        assert!(!ship.supports(unknown));
    }

    #[test]
    fn compatible_clue_increases_score() {
        let cells = candidates();
        let mut ship = ShipCandidates::new(exact_clue(A), &cells);
        let previous = ship.score(A);

        let clue = Clue::Within { centre: A, radius: 1 };

        assert!(ship.add_clue(clue, &cells));
        assert!(ship.score(A) > previous);
    }

    #[test]
    fn duplicate_clue_does_not_increase_score() {
        let cells = candidates();
        let clue = exact_clue(A);
        let mut ship = ShipCandidates::new(clue, &cells);

        let previous = ship.score(A);

        assert!(ship.add_clue(clue, &cells));
        assert_eq!(ship.score(A), previous);
        assert_eq!(ship.clues.len(), 1);
    }

    #[test]
    fn false_clue_reduces_reliability() {
        let cells = candidates();
        let mut ship = ShipCandidates::new(exact_clue(A), &cells);

        let false_clue = exact_clue(Cell { q: 10, r: 10 });

        assert!(!ship.add_clue(false_clue, &cells));
        assert!(ship.lied());
        assert_eq!(ship.reliability(), 50);
        assert_eq!(ship.score(A), 150);
    }

    #[test]
    fn candidate_update_removes_excluded_cells() {
        let mut ship = ShipCandidates::new(exact_clue(A), &candidates());

        ship.update_candidates(&BTreeSet::from([A, B]));

        assert_eq!(ship.weighted_candidates.len(), 2);
        assert!(!ship.weighted_candidates.contains_key(&C));
        assert!(!ship.weighted_candidates.contains_key(&D));
    }

    #[test]
    fn candidate_update_refutes_incompatible_clue() {
        let mut ship = ShipCandidates::new(exact_clue(A), &candidates());

        ship.update_candidates(&BTreeSet::from([B, C]));

        assert!(ship.lied());
        assert!(ship.clues.is_empty());
        assert_eq!(ship.refuted, 1);
        assert_eq!(ship.reliability(), 50);
    }

    #[test]
    fn repeated_update_does_not_increase_refutations() {
        let mut ship = ShipCandidates::new(exact_clue(A), &candidates());
        let remaining = BTreeSet::from([B, C]);

        ship.update_candidates(&remaining);

        let previous = ship.refuted;

        ship.update_candidates(&remaining);

        assert_eq!(ship.refuted, previous);
    }

    #[test]
    fn conflicting_unverified_clues_are_not_proven_false() {
        let cells = candidates();
        let mut ship = ShipCandidates::new(exact_clue(A), &cells);

        assert!(ship.add_clue(exact_clue(B), &cells));

        assert!(!ship.lied());
        assert_eq!(ship.reliability(), 100);
    }

    #[test]
    fn scored_cells_include_all_remaining_candidates() {
        let ship = ShipCandidates::new(exact_clue(A), &candidates());

        let scores = ship.scored_cells();

        assert_eq!(scores.len(), 4);
        assert_eq!(scores.get(&A), Some(&300));
        assert_eq!(scores.get(&B), Some(&0));
    }
}
