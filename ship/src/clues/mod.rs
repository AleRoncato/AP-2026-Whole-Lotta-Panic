//! Treasure clue management and candidate evaluation.
//!
//! This module manages verified and unverified clues, maintains
//! the set of possible treasure locations, evaluates information
//! received from other ships, and ranks candidate cells.
//!
//! Based on the available information, it determines whether
//! a treasure declaration is justified with certainty or
//! heuristic confidence.
#![allow(dead_code)]

mod ship_candidate;

use crate::clues::DeclareDecision::{Certain, Probable, Unknown};
use crate::clues::ship_candidate::ShipCandidates;
use clue::Clue;
use geometry::{Cell, DefaultMap, Map};
use shared::{IslandId, ShipId};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

/// Represents the outcome of the treasure declaration evaluation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeclareDecision {
    /// The treasure location is uniquely determined by verified
    /// information.
    Certain(Cell),

    /// A candidate cell is considered sufficiently promising
    /// based on heuristic scoring and support from other ships.
    Probable(Cell),

    /// The available information is insufficient to justify
    /// a treasure declaration.
    Unknown,
}

/// Manages the information collected about the treasure location.
///
/// Verified clues restrict the set of possible treasure locations,
/// while unverified clues contribute to a heuristic ranking of
/// the remaining candidates.
///
/// Information received from other ships is tracked separately
/// to account for sender reliability and potentially false clues.
#[derive(Debug)]
pub(crate) struct ClueInfos {
    /// Strongest verified clue collected from each island.
    pub verified_clues: BTreeMap<IslandId, Clue>,

    /// Set of candidate cells compatible with verified information
    /// and the initial geographical constraints.
    pub candidates_cells: BTreeSet<Cell>,

    /// Candidate weights and reliability information associated
    /// with each ship that has provided clues.
    pub ship_candidates: BTreeMap<ShipId, ShipCandidates>,

    /// Unverified clues received from each ship, including
    /// potentially false or refuted clues.
    pub unverified_clues: BTreeMap<ShipId, BTreeSet<Clue>>,

    /// Cached ranking of candidate cells and their heuristic scores.
    ///
    /// `None` indicates that the ranking must be recomputed.
    pub ranking: Option<Vec<(Cell, u32)>>,

    /// Map used to determine the initial treasure candidate cells.
    pub map: DefaultMap,
}

impl ClueInfos {
    /// Initializes the clue management system from the game map.
    ///
    /// The initial candidate set contains clear cells that:
    ///
    /// - Are not adjacent to land.
    /// - Are not map corners.
    /// - Are not adjacent to map corners.
    ///
    /// No clues or sender information are available initially,
    /// and the candidate ranking is not yet computed.
    pub(crate) fn new(default_map: DefaultMap) -> Self {
        let mut candidates_cells: BTreeSet<Cell> = BTreeSet::new();

        for c in default_map.clear_cells() {
            if !c.neighbours().iter().any(|&n| default_map.is_land(n)) {
                candidates_cells.insert(c);
            }
        }

        for corner in default_map.corners() {
            candidates_cells.retain(|x| *x != corner && !corner.neighbours().contains(x));
        }

        ClueInfos {
            verified_clues: BTreeMap::new(),
            candidates_cells,
            ship_candidates: BTreeMap::new(),
            unverified_clues: BTreeMap::default(),
            map: default_map,
            ranking: None,
        }
    }

    /// Processes a verified clue obtained from an island.
    ///
    /// Removes candidate cells that do not satisfy the clue
    /// and updates the candidate trackers of all known senders.
    ///
    /// This update may refute previously received unverified
    /// clues, reducing the reliability of their senders.
    ///
    /// Only the strongest comparable verified clue from each
    /// island is retained in `verified_clues`.
    ///
    /// Invalidates the cached candidate ranking.
    pub(crate) fn add_clue(&mut self, clue: Clue, island: IslandId) {
        self.candidates_cells.retain(|&c| clue.holds(c));

        self.ship_candidates
            .iter_mut()
            .for_each(|(_, d)| d.update_candidates(&self.candidates_cells));

        match self.verified_clues.entry(island) {
            Entry::Vacant(slot) => {
                slot.insert(clue);
            }
            Entry::Occupied(mut slot) => {
                if slot.get().is_weaker_than(clue).unwrap_or(false) {
                    slot.insert(clue);
                }
            }
        }

        self.ranking = None;
    }

    /// Excludes a cell following an unsuccessful treasure
    /// declaration by a rival ship.
    ///
    /// If the cell is still a valid candidate, it is removed
    /// and all sender-specific candidate trackers are updated.
    ///
    /// Invalidates the cached ranking if the candidate set changes.
    /// Does nothing if the cell has already been excluded.
    pub(crate) fn rival_declared(&mut self, c: Cell) {
        if !self.candidates_cells.remove(&c) {
            return;
        }

        self.ship_candidates
            .iter_mut()
            .for_each(|(_, d)| d.update_candidates(&self.candidates_cells));

        self.ranking = None;
    }

    /// Registers an unverified clue received from another ship.
    ///
    /// Updates the sender-specific candidate tracker or creates
    /// a new tracker if the sender is not yet known.
    ///
    /// Unverified clues affect candidate scores and sender
    /// reliability without directly restricting the verified
    /// candidate set.
    ///
    /// The clue is also stored in the sender's collection of
    /// unverified clues for future retrieval.
    ///
    /// Invalidates the cached candidate ranking.
    pub(crate) fn add_clue_unverified(&mut self, clue: Clue, ship_id: ShipId) {
        match self.ship_candidates.entry(ship_id) {
            Entry::Occupied(mut slot) => {
                slot.get_mut().add_clue(clue, &self.candidates_cells);
            }
            Entry::Vacant(slot) => {
                slot.insert(ShipCandidates::new(clue, &self.candidates_cells));
            }
        }

        self.unverified_clues.entry(ship_id).or_default().insert(clue);

        self.ranking = None;
    }

    /// Returns whether at least one clue received from the
    /// specified ship has been refuted.
    ///
    /// Returns `false` if the ship is unknown or has not
    /// provided any refuted clues.
    ///
    /// A negative result indicates the absence of known false
    /// clues, rather than proof of the sender's reliability.
    pub(crate) fn is_liar(&self, ship_id: ShipId) -> bool {
        match self.ship_candidates.get(&ship_id) {
            Some(s) => s.lied(),
            None => false,
        }
    }

    /// Returns all currently stored verified and unverified clues.
    ///
    /// Includes the retained verified clue from each island
    /// and every stored unverified clue associated with a sender.
    ///
    /// Refuted unverified clues are included. Identical clues
    /// associated with different sources may appear multiple times.
    ///
    /// This collection can be used when transferring clue
    /// information after a ship is sunk.
    pub(crate) fn all_clues(&self) -> Vec<Clue> {
        self.verified_clues
            .values()
            .chain(self.unverified_clues.values().flatten())
            .copied()
            .collect()
    }

    /// Computes the global heuristic ranking of candidate cells.
    ///
    /// Each candidate receives the sum of its reliability-adjusted
    /// scores from all known senders, divided by the total number
    /// of ships that have provided at least one clue.
    ///
    /// Scores are averaged using integer division.
    ///
    /// The resulting candidates are sorted by:
    ///
    /// - Descending heuristic score.
    /// - Ascending cell order when scores are equal.
    ///
    /// The secondary ordering ensures deterministic results.
    ///
    /// Returns an empty vector if no ship has provided clues.
    fn compute_ranking(&self) -> Vec<(Cell, u32)> {
        if self.ship_candidates.is_empty() {
            return Vec::new();
        }

        let div = u32::try_from(self.ship_candidates.len()).unwrap_or(u32::MAX);

        let mut map: BTreeMap<Cell, u32> = BTreeMap::new();
        for candidate in self.ship_candidates.values() {
            for (c, w) in candidate.scored_cells() {
                let total = map.entry(c).or_insert(0);
                *total = total.saturating_add(w);
            }
        }

        let mut sorted: Vec<(Cell, u32)> = map.iter().map(|(k, v)| (*k, *v / div)).collect();

        sorted.sort_by(|(cell_a, score_a), (cell_b, score_b)| score_b.cmp(score_a).then_with(|| cell_a.cmp(cell_b)));

        sorted
    }

    /// Returns the current ranking of candidate cells.
    ///
    /// Recomputes and caches the ranking if it is missing or
    /// has been invalidated by new information.
    ///
    /// Returns an owned copy of the cached ranking, ordered
    /// by descending heuristic score.
    pub(crate) fn ranked_cells(&mut self) -> Vec<(Cell, u32)> {
        if self.ranking.is_none() {
            self.ranking = Some(self.compute_ranking());
        }

        match &self.ranking {
            Some(v) => v.clone(),
            None => Vec::new(),
        }
    }

    /// Counts the number of distinct ships whose clues support
    /// the specified candidate cell.
    ///
    /// A ship contributes if the cell has a positive accumulated
    /// clue weight in its candidate tracker, regardless of
    /// the sender's reliability.
    ///
    /// This metric is used to reduce dependence on information
    /// provided by a single potentially unreliable sender.
    fn contributors(&self, cell: Cell) -> u32 {
        let mut count = 0;
        for x in self.ship_candidates.values() {
            if x.supports(cell) {
                count += 1;
            }
        }
        count
    }

    /// Evaluates whether the available information justifies
    /// a treasure declaration.
    ///
    /// The heuristic uses three thresholds:
    ///
    /// - `QUOTA_PCT`: minimum intended ratio, expressed as a
    ///   percentage, between the highest score and the sum
    ///   of all remaining scores.
    /// - `MAX_CANDIDATES`: maximum number of ranked candidates
    ///   allowed for a declaration.
    /// - `MIN_CONTRIBUTORS`: minimum number of distinct ships
    ///   supporting the highest-ranked candidate.
    ///
    /// Candidates with a score of zero are not considered
    /// sufficiently supported.
    ///
    /// # Returns
    ///
    /// - [`DeclareDecision::Certain`] when a unique verified
    ///   candidate is identified and the corresponding branch
    ///   of the evaluation is reached.
    /// - [`DeclareDecision::Probable`] when the highest-ranked
    ///   candidate satisfies the heuristic declaration criteria.
    /// - [`DeclareDecision::Unknown`] when the available evidence
    ///   does not satisfy the required thresholds.
    pub(crate) fn declare(&mut self) -> DeclareDecision {
        const QUOTA_PCT: u32 = 40;
        const MAX_CANDIDATES: usize = 40;
        const MIN_CONTRIBUTORS: u32 = 2;

        if self.candidates_cells.len() == 1
            && let Some(c) = self.candidates_cells.iter().next()
        {
            return Certain(*c);
        }

        let rank = self.ranked_cells();
        if rank.is_empty() || rank.len() > MAX_CANDIDATES || self.contributors(rank[0].0) < MIN_CONTRIBUTORS {
            return Unknown;
        }

        if rank[0].1 == 0 {
            return Unknown;
        }

        if rank.len() == 1 && self.contributors(rank[0].0) >= 2 {
            return Probable(rank[0].0);
        }

        let quota: u32 = rank.as_slice()[1..].iter().map(|(_, w)| w).sum();

        if u64::from(rank[0].1) * 100 < u64::from(quota) * u64::from(QUOTA_PCT) {
            return Unknown;
        }

        Probable(rank[0].0)
    }

    ///Returns the reliability of the Ship `sender`.
    ///
    /// # Returns
    ///
    /// - [`None`] if `sender` id is not valid.
    ///
    /// - [`Some(r)`] with `r` being the reliability of `sender`.
    pub(crate) fn sender_reliability(&self, sender: ShipId) -> Option<u32> {
        Some(self.ship_candidates.get(&sender)?.reliability())
    }

    pub(crate) fn unverified_sent_by_ship(&self, ship_id: ShipId) -> usize {
        if let Some(m) = self.unverified_clues.get(&ship_id) {
            return m.len();
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Cell = Cell { q: 0, r: 0 };
    const B: Cell = Cell { q: 1, r: 0 };
    const C: Cell = Cell { q: 2, r: 0 };
    const D: Cell = Cell { q: 3, r: 0 };

    const SHIP_A: ShipId = ShipId(1);
    const SHIP_B: ShipId = ShipId(2);

    const ISLAND_A: IslandId = IslandId(1);
    const ISLAND_B: IslandId = IslandId(2);

    fn test_map() -> DefaultMap {
        use geometry::Terrain;

        const RADIUS: i32 = 5;

        let mut cells = Vec::new();

        for q in -RADIUS..=RADIUS {
            for r in -RADIUS..=RADIUS {
                if (q + r).abs() <= RADIUS {
                    cells.push((Cell { q, r }, Terrain::Clear));
                }
            }
        }

        DefaultMap::try_new(RADIUS.unsigned_abs(), cells).expect("Test map should be valid")
    }

    fn fixture() -> ClueInfos {
        let mut info = ClueInfos::new(test_map());
        info.candidates_cells = BTreeSet::from([A, B, C, D]);
        info
    }

    fn exact_clue(cell: Cell) -> Clue {
        Clue::Within {
            centre: cell,
            radius: 0,
        }
    }

    #[test]
    fn initial_clue_storage_is_empty() {
        let info = ClueInfos::new(test_map());

        assert!(info.verified_clues.is_empty());
        assert!(info.unverified_clues.is_empty());
        assert!(info.ship_candidates.is_empty());
        assert!(info.ranking.is_none());
    }

    #[test]
    fn initial_candidates_respect_geographical_constraints() {
        let info = ClueInfos::new(test_map());

        assert!(!info.candidates_cells.is_empty());

        for &cell in &info.candidates_cells {
            assert!(info.map.clear_cells().any(|c| c == cell));

            assert!(!cell.neighbours().iter().any(|&n| info.map.is_land(n)));

            for corner in info.map.corners() {
                assert_ne!(cell, corner);
                assert!(!corner.neighbours().contains(&cell));
            }
        }
    }

    #[test]
    fn verified_clue_restricts_candidates() {
        let mut info = fixture();

        info.add_clue(exact_clue(A), ISLAND_A);

        assert_eq!(info.candidates_cells, BTreeSet::from([A]));
        assert_eq!(info.verified_clues.len(), 1);
    }

    #[test]
    fn stronger_verified_clue_replaces_weaker_clue() {
        let mut info = fixture();

        let weak = Clue::Within { centre: A, radius: 3 };

        let strong = exact_clue(A);

        info.add_clue(weak, ISLAND_A);
        info.add_clue(strong, ISLAND_A);

        assert_eq!(info.verified_clues.get(&ISLAND_A), Some(&strong));
        assert_eq!(info.verified_clues.len(), 1);
    }

    #[test]
    fn weaker_verified_clue_does_not_replace_stronger_clue() {
        let mut info = fixture();

        let strong = exact_clue(A);

        let weak = Clue::Within { centre: A, radius: 3 };

        info.add_clue(strong, ISLAND_A);
        info.add_clue(weak, ISLAND_A);

        assert_eq!(info.verified_clues.get(&ISLAND_A), Some(&strong));
        assert_eq!(info.candidates_cells, BTreeSet::from([A]));
    }

    #[test]
    fn unverified_clue_does_not_restrict_verified_candidates() {
        let mut info = fixture();
        let previous = info.candidates_cells.clone();

        info.add_clue_unverified(exact_clue(A), SHIP_A);

        assert_eq!(info.candidates_cells, previous);
        assert!(info.verified_clues.is_empty());
        assert_eq!(info.ship_candidates.len(), 1);
    }

    #[test]
    fn unverified_clues_are_stored_by_sender() {
        let mut info = fixture();

        info.add_clue_unverified(exact_clue(A), SHIP_A);
        info.add_clue_unverified(exact_clue(B), SHIP_B);

        assert_eq!(
            info.unverified_clues.get(&SHIP_A),
            Some(&BTreeSet::from([exact_clue(A)]))
        );

        assert_eq!(
            info.unverified_clues.get(&SHIP_B),
            Some(&BTreeSet::from([exact_clue(B)]))
        );
    }

    #[test]
    fn unknown_ship_is_not_considered_a_liar() {
        let info = fixture();

        assert!(!info.is_liar(SHIP_A));
    }

    #[test]
    fn verified_clue_can_expose_a_liar() {
        let mut info = fixture();

        info.add_clue_unverified(exact_clue(B), SHIP_A);

        assert!(!info.is_liar(SHIP_A));

        info.add_clue(exact_clue(A), ISLAND_A);

        assert!(info.is_liar(SHIP_A));
    }

    #[test]
    fn conflicting_senders_are_not_automatically_liars() {
        let mut info = fixture();

        info.add_clue_unverified(exact_clue(A), SHIP_A);
        info.add_clue_unverified(exact_clue(B), SHIP_B);

        assert!(!info.is_liar(SHIP_A));
        assert!(!info.is_liar(SHIP_B));
    }

    #[test]
    fn rival_declaration_excludes_cell() {
        let mut info = fixture();

        info.rival_declared(A);

        assert!(!info.candidates_cells.contains(&A));
        assert_eq!(info.candidates_cells.len(), 3);
    }

    #[test]
    fn repeated_rival_declaration_is_idempotent() {
        let mut info = fixture();

        info.rival_declared(A);
        let previous = info.candidates_cells.clone();

        info.rival_declared(A);

        assert_eq!(info.candidates_cells, previous);
    }

    #[test]
    fn all_clues_contains_verified_and_unverified_clues() {
        let mut info = fixture();

        info.add_clue(exact_clue(A), ISLAND_A);
        info.add_clue_unverified(exact_clue(B), SHIP_A);

        let clues = info.all_clues();

        assert_eq!(clues.len(), 2);
        assert!(clues.contains(&exact_clue(A)));
        assert!(clues.contains(&exact_clue(B)));
    }

    #[test]
    fn ranking_is_empty_without_external_information() {
        let mut info = fixture();

        assert!(info.ranked_cells().is_empty());
    }

    #[test]
    fn ranking_places_supported_cells_first() {
        let mut info = fixture();

        info.add_clue_unverified(exact_clue(B), SHIP_A);

        let rank = info.ranked_cells();

        assert_eq!(rank.first().map(|(c, _)| *c), Some(B));
    }

    #[test]
    fn ranking_breaks_ties_using_cell_order() {
        let mut info = fixture();

        info.add_clue_unverified(exact_clue(B), SHIP_A);
        info.add_clue_unverified(exact_clue(A), SHIP_B);

        let rank = info.ranked_cells();

        assert_eq!(rank[0].1, rank[1].1);
        assert_eq!(rank[0].0, A);
        assert_eq!(rank[1].0, B);
    }

    #[test]
    fn ranking_is_cached_and_deterministic() {
        let mut info = fixture();

        info.add_clue_unverified(exact_clue(A), SHIP_A);

        let first = info.ranked_cells();
        let second = info.ranked_cells();

        assert!(info.ranking.is_some());
        assert_eq!(first, second);
    }

    #[test]
    fn verified_clue_invalidates_ranking() {
        let mut info = fixture();

        info.add_clue_unverified(exact_clue(A), SHIP_A);
        info.ranked_cells();

        info.add_clue(exact_clue(A), ISLAND_A);

        assert!(info.ranking.is_none());
    }

    #[test]
    fn unverified_clue_invalidates_ranking() {
        let mut info = fixture();

        info.ranked_cells();
        info.add_clue_unverified(exact_clue(A), SHIP_A);

        assert!(info.ranking.is_none());
    }

    #[test]
    fn rival_declaration_invalidates_ranking() {
        let mut info = fixture();

        info.ranked_cells();
        info.rival_declared(B);

        assert!(info.ranking.is_none());
    }

    #[test]
    fn contributors_counts_distinct_senders() {
        let mut info = fixture();

        info.add_clue_unverified(exact_clue(A), SHIP_A);
        info.add_clue_unverified(exact_clue(A), SHIP_A);

        assert_eq!(info.contributors(A), 1);

        info.add_clue_unverified(exact_clue(A), SHIP_B);

        assert_eq!(info.contributors(A), 2);
    }

    #[test]
    fn declaration_is_unknown_without_information() {
        let mut info = fixture();

        assert!(matches!(info.declare(), Unknown));
    }

    #[test]
    fn declaration_is_unknown_with_only_one_contributor() {
        let mut info = fixture();

        info.add_clue_unverified(exact_clue(A), SHIP_A);

        assert!(matches!(info.declare(), Unknown));
    }

    #[test]
    fn declaration_is_certain_with_unique_verified_candidate() {
        let mut info = fixture();

        info.add_clue(exact_clue(A), ISLAND_A);

        assert!(matches!(info.declare(), Certain(cell) if cell == A));
    }

    #[test]
    fn declaration_is_probable_with_two_supporting_senders() {
        let mut info = fixture();

        info.add_clue_unverified(exact_clue(A), SHIP_A);
        info.add_clue_unverified(exact_clue(A), SHIP_B);

        assert!(matches!(info.declare(), Probable(cell) if cell == A));
    }

    #[test]
    fn declaration_is_unknown_when_all_scores_are_zero() {
        let mut info = fixture();

        let impossible = exact_clue(Cell { q: 10, r: 10 });

        info.add_clue_unverified(impossible, SHIP_A);
        info.add_clue_unverified(impossible, SHIP_B);

        assert!(matches!(info.declare(), Unknown));
    }

    #[test]
    fn declaration_accepts_score_above_percentage_threshold() {
        let mut info = fixture();

        info.add_clue_unverified(exact_clue(A), SHIP_A);
        info.add_clue_unverified(exact_clue(A), SHIP_B);

        info.ranking = Some(vec![(A, 50), (B, 30), (C, 30), (D, 40)]);

        assert!(matches!(info.declare(), Probable(cell) if cell == A));
    }

    #[test]
    fn declaration_rejects_score_below_percentage_threshold() {
        let mut info = fixture();

        info.add_clue_unverified(exact_clue(A), SHIP_A);
        info.add_clue_unverified(exact_clue(A), SHIP_B);

        info.ranking = Some(vec![(A, 30), (B, 30), (C, 30), (D, 30)]);

        assert!(matches!(info.declare(), Unknown));
    }

    #[test]
    fn verified_candidates_survive_false_external_clues() {
        let mut info = fixture();

        info.add_clue(Clue::Within { centre: A, radius: 1 }, ISLAND_A);

        let previous = info.candidates_cells.clone();

        for q in 10..210 {
            let false_clue = exact_clue(Cell { q, r: 0 });

            info.add_clue_unverified(false_clue, SHIP_A);
        }

        assert_eq!(info.candidates_cells, previous);
        assert!(info.candidates_cells.contains(&A));
        assert!(info.is_liar(SHIP_A));
        assert!(matches!(info.declare(), Unknown));
    }

    #[test]
    fn multiple_verified_clues_preserve_the_treasure() {
        let mut info = fixture();

        info.add_clue(Clue::Within { centre: A, radius: 1 }, ISLAND_A);

        info.add_clue(exact_clue(A), ISLAND_B);

        assert!(info.candidates_cells.contains(&A));
        assert_eq!(info.candidates_cells.len(), 1);
    }

    use proptest::prelude::*;

    proptest! {
        #[test]
        fn true_clues_never_exclude_treasure(
            treasure_index in 0_usize..4,
            radius in 0_u32..10,
        ) {
            let mut info = fixture();
            let treasure = [A, B, C, D][treasure_index];

            let clue = Clue::Within {
                centre: treasure,
                radius,
            };

            info.add_clue(clue, ISLAND_A);

            prop_assert!(info.candidates_cells.contains(&treasure));
        }

        #[test]
        fn verified_candidate_set_never_grows(
            q in -5_i32..=5,
            r in -5_i32..=5,
            radius in 0_u32..10,
        ) {
            let mut info = fixture();
            let previous = info.candidates_cells.clone();

            let clue = Clue::Within {
                centre: Cell { q, r },
                radius,
            };

            info.add_clue(clue, ISLAND_A);

            prop_assert!(info.candidates_cells.is_subset(&previous));
        }

        #[test]
        fn unverified_clues_never_modify_verified_candidates(
            q in -5_i32..=5,
            r in -5_i32..=5,
            radius in 0_u32..10,
        ) {
            let mut info = fixture();
            let previous = info.candidates_cells.clone();

            let clue = Clue::Within {
                centre: Cell { q, r },
                radius,
            };

            info.add_clue_unverified(clue, SHIP_A);

            prop_assert_eq!(info.candidates_cells, previous);
        }
    }
}
