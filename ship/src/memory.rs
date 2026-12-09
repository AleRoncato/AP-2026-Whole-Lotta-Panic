//! Persistent Ship state and reconciliation of submitted actions with observed results.
//!
//! The brain owns this memory; diplomacy maintains its own alliance state.
#![expect(dead_code)]
// TODO: Complete integration once the remaining modules are available.
//
// Common Code:
// - Add last_action: Option<(Round, Action)> to ShipMemory.
// - Implement record_action() and automatic Expectation construction.
// - Verify that all Action variants are covered.
//
// Protocol adapter:
// - Verify event availability and round numbering.
// - Validate expectation expiration rules.
// - Distinguish confirmed, rejected and unconfirmed action outcomes.
//
// Brain / OpponentModel / Navigation:
// - Prevent selection of previously sunk ships as targets.
// - Clear targets that are no longer reachable.
// - Integrate debug_dump() into per-round logging.
//
// Testing:
// - Add ClueReceived reconciliation test once the Clue API is available.
// - Add integration tests with actual protocol messages.
// - Run final cargo test, cargo fmt and cargo clippy.

use crate::world::{
    CombatEvent, DiplomacyEvent, GameSnapshot, IslandEvent, NavigationEvent, Observation, ObservationEvent,
    ObservedResult, ShotOutcome, SystemEvent, TreasureEvent,
};
use geometry::Cell;
use shared::{IslandId, Round, ShipId};

/// A value together with the round in which it was observed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Observed<T> {
    value: T,
    round: Round,
}

impl<T> Observed<T> {
    /// Creates a timestamped observation.
    pub(crate) fn new(value: T, round: Round) -> Self {
        Self { value, round }
    }

    /// Borrows the observed value.
    pub(crate) fn value(&self) -> &T {
        &self.value
    }

    /// Returns the round in which the value was observed.
    pub(crate) fn round(&self) -> Round {
        self.round
    }

    /// Returns the elapsed rounds, or zero if `now` precedes the observation.
    pub(crate) fn age(&self, now: Round) -> u32 {
        now.saturating_sub(self.round)
    }
}

/// An action submitted in a given round whose outcome is not yet resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Expectation {
    round: Round,
    kind: ExpectationKind,
}

/// Action-specific context needed to match a later snapshot or event.
/// A response can resolve an expectation even if the desired outcome was not achieved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExpectationKind {
    Move { starting_point: Cell, destination: Cell },
    Moor { island_id: IslandId },
    AskClue { island_id: IslandId },1
    Bombard { ship_id: ShipId },
    ProposeAlliance { ship_id: ShipId },
    AcceptAlliance { ship_id: ShipId },
    BreakAlliance { ship_id: ShipId },
    Declare { cell: Cell },
}

impl Expectation {
    /// Records the action round and the context needed for reconciliation.
    pub(crate) fn new(round: Round, kind: ExpectationKind) -> Self {
        Self { round, kind }
    }

    /// Returns the round in which the action was submitted.
    pub(crate) fn round(&self) -> Round {
        self.round
    }

    /// Returns the kind of expectation and its associated context.
    pub(crate) fn kind(&self) -> ExpectationKind {
        self.kind
    }
}

/// State retained between rounds: strategic target, own hull history and pending action.
/// At most one expectation is kept; hull observations are ordered by strictly increasing round.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ShipMemory {
    // TODO: Add last_action when Action message becomes available.
    // last_action: Option<(Round, Action)>,
    target: Option<ShipId>,
    hull_history: Vec<Observed<u32>>,
    pending_expectation: Option<Expectation>,
}

impl ShipMemory {
    /// Creates an empty memory for a new game.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Returns the current strategic target, if any.
    pub(crate) fn target(&self) -> Option<ShipId> {
        self.target
    }

    /// Returns the recorded hull observations in chronological order.
    pub(crate) fn hull_history(&self) -> &[Observed<u32>] {
        self.hull_history.as_slice()
    }

    /// Borrows the unresolved expectation, if any.
    pub(crate) fn pending_expectation(&self) -> Option<&Expectation> {
        self.pending_expectation.as_ref()
    }

    /// Sets or replaces the target selected by the brain.
    pub(crate) fn set_target(&mut self, target: ShipId) {
        self.target = Some(target);
    }

    /// Removes the current target.
    pub(crate) fn clear_target(&mut self) {
        self.target = None;
    }

    /// Records an expectation only if none is pending or its round is newer.
    /// Call after processing the previous action's results; cleared rounds are not tracked here.
    pub(crate) fn record_expectation(&mut self, expectation: Expectation) {
        if let Some(prev_expect) = self.pending_expectation {
            if expectation.round > prev_expect.round {
                self.pending_expectation = Some(expectation);
            }
        } else {
            self.pending_expectation = Some(expectation);
        }
    }

    /// Removes the pending expectation without recording its outcome.
    pub(crate) fn clear_expectation(&mut self) {
        self.pending_expectation = None;
    }

    /// Appends one observed hull value per newer round, ignoring duplicate and older snapshots.
    fn update_hull_history(&mut self, snapshot: &GameSnapshot) {
        let current_round = snapshot.round();
        let current_hp = snapshot.me().hull();

        // Short-circuit evaluation ensures last() is nonempty before unwrap().
        if self.hull_history.is_empty() || current_round > self.hull_history.last().unwrap().round() {
            self.hull_history.push(Observed::new(current_hp, current_round));
        }
    }

    /// Clears an expectation on a matching rejection, response or observed resulting state.
    /// Events use the action round; state-based checks use the next snapshot round.
    fn reconcile_expectation(&mut self, snapshot: &GameSnapshot, observations: &[Observation], my_id: ShipId) {
        if let Some(expectation) = self.pending_expectation {
            // A matching rejection takes precedence over state-based confirmation.
            for elem in observations {
                if elem.observation_event == ObservationEvent::System(SystemEvent::ActionRejected)
                    && elem.round == expectation.round
                {
                    self.clear_expectation();
                    return;
                }
            }
            match expectation.kind {
                ExpectationKind::Move { destination, .. } => {
                    if expectation.round().checked_add(1) == Some(snapshot.round())
                        && destination == snapshot.me().position()
                    {
                        self.clear_expectation();
                        return;
                    }
                }
                ExpectationKind::Moor { island_id } => {
                    if expectation.round().checked_add(1) == Some(snapshot.round())
                        && snapshot.me().moored_at() == Some(island_id)
                    {
                        self.clear_expectation();
                        return;
                    }
                }
                // Miss, hit and kill all confirm that the shot was processed.
                ExpectationKind::Bombard { ship_id } => {
                    for elem in observations {
                        if let ObservationEvent::Combat(combat_event) = &elem.observation_event {
                            if let CombatEvent::ShotResult { target, .. } = combat_event {
                                if *target == ship_id && elem.round == expectation.round {
                                    self.clear_expectation();
                                    return;
                                }
                            }
                        }
                    }
                }
                // Any matching island response resolves this request, including waiting.
                ExpectationKind::AskClue { island_id } => {
                    for elem in observations {
                        if let ObservationEvent::Island(island_event) = &elem.observation_event {
                            if let IslandEvent::ClueReceived { island, .. }
                            | IslandEvent::ClueRefused { island }
                            | IslandEvent::WaitingForClue { island, .. }
                            | IslandEvent::IslandOffersNothingMore { island } = island_event
                            {
                                if *island == island_id && elem.round == expectation.round {
                                    self.clear_expectation();
                                    return;
                                }
                            }
                        }
                    }
                }
                ExpectationKind::AcceptAlliance { ship_id } => {
                    if expectation.round().checked_add(1) == Some(snapshot.round()) {
                        if snapshot.me().ally() == Some(ship_id) {
                            self.clear_expectation();
                            return;
                        }
                    }
                }
                ExpectationKind::BreakAlliance { ship_id } => {
                    if expectation.round().checked_add(1) == Some(snapshot.round()) {
                        if snapshot.me().ally() != Some(ship_id) {
                            self.clear_expectation();
                            return;
                        }
                    }
                }
                ExpectationKind::ProposeAlliance { ship_id } => {
                    for elem in observations {
                        if elem.round == expectation.round() {
                            if let ObservationEvent::Diplomacy(DiplomacyEvent::AllianceProposed { from, to }) =
                                &elem.observation_event
                            {
                                if *from == my_id && *to == ship_id {
                                    self.clear_expectation();
                                    return;
                                }
                            }
                        }
                    }
                }
                ExpectationKind::Declare { cell } => {
                    for elem in observations {
                        if elem.round == expectation.round() {
                            if let ObservationEvent::Treasure(TreasureEvent::Declared {
                                declaring_ship,
                                declared_cell,
                            }) = &elem.observation_event
                            {
                                if *declaring_ship == my_id && *declared_cell == cell {
                                    self.clear_expectation();
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Discards an unresolved expectation after the immediately following round.
    /// Expiration means the outcome is unknown, not necessarily that the action failed.
    fn expire_expectation(&mut self, current_round: Round) {
        if let Some(expectation) = self.pending_expectation() {
            if current_round.saturating_sub(expectation.round()) > 1 {
                self.clear_expectation();
            }
        }
    }

    /// Clears the target only on observed evidence of its sinking.
    /// Loss of visibility alone does not invalidate a target.
    fn cleanup_target(&mut self, observations: &[Observation]) {
        if let Some(target_ship) = self.target {
            for elem in observations {
                match &elem.observation_event {
                    ObservationEvent::Combat(CombatEvent::Sunk { ship, .. }) => {
                        if *ship == target_ship {
                            self.clear_target();
                            return;
                        }
                    }
                    ObservationEvent::Combat(CombatEvent::ShotResult {
                        target,
                        outcome: ShotOutcome::Kill,
                    }) => {
                        if *target == target_ship {
                            self.clear_target();
                            return;
                        }
                    }
                    ObservationEvent::Combat(CombatEvent::BombardmentObserved {
                        victim,
                        outcome: ObservedResult::Killed,
                        ..
                    }) => {
                        if *victim == target_ship {
                            self.clear_target();
                            return;
                        }
                    }
                    ObservationEvent::Navigation(NavigationEvent::RockStruck { ship, sunk: true }) => {
                        if *ship == target_ship {
                            self.clear_target();
                            return;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Returns a compact log summary without printing or dumping the full hull history.
    pub(crate) fn debug_dump(&self, round: Round) -> String {
        format!(
            "[Memory R{}] target={:?} hull={:?} history_len={} pending={:?}",
            round,
            self.target,
            self.hull_history.last(),
            self.hull_history.len(),
            self.pending_expectation
        )
    }
}

/// Updates memory from the current snapshot and normalized observations of this game.
///
/// Reconciliation runs before expiration so late matching events can still be processed.
/// The caller supplies correctly round-tagged events, including own-action rejections,
/// and invokes this update before recording the next action. No I/O is performed.
/// Repeating an update with identical inputs is idempotent on the resulting memory.
pub(crate) fn update_memory(
    snapshot: &GameSnapshot,
    observations: &[Observation],
    mut memory: ShipMemory,
    my_id: ShipId,
) -> ShipMemory {
    memory.update_hull_history(snapshot);
    memory.reconcile_expectation(snapshot, observations, my_id);
    memory.expire_expectation(snapshot.round());
    memory.cleanup_target(observations);

    memory
}

#[cfg(test)]
mod test_support {
    use super::*;
    use crate::world::CauseOfSinking;
    use crate::world::test_support::SnapshotBuilder;

    #[test]
    fn construction_observed() {
        let instance = Observed::new(5, 10);

        assert_eq!(*instance.value(), 5);
        assert_eq!(instance.round(), 10);
        assert_eq!(instance.age(10), 0);
        assert_eq!(instance.age(15), 5);
        assert_eq!(instance.age(5), 0);

        let instance = Observed::new(String::from("Testing"), 15);

        assert_eq!(instance.value().as_str(), "Testing");
    }

    #[test]
    fn memory_init() {
        let ship_memory = ShipMemory::new();

        assert_eq!(ship_memory.target, None);
        assert!(ship_memory.hull_history.is_empty());
        assert_eq!(ship_memory.pending_expectation, None)
    }

    #[test]
    fn memory_default() {
        let ship_memory_new = ShipMemory::new();
        let ship_memory_def = ShipMemory::default();

        assert_eq!(ship_memory_def, ship_memory_new);
    }

    #[test]
    fn memory_clone() {
        let mut ship_memory = ShipMemory::new();

        let new_expectation = Expectation {
            round: 10,
            kind: ExpectationKind::Move {
                starting_point: Cell { q: 0, r: 0 },
                destination: Cell { q: 1, r: 0 },
            },
        };

        let new_target = ShipId(1);

        ship_memory.set_target(new_target);
        ship_memory.record_expectation(new_expectation);

        ship_memory.update_hull_history(&make_snapshot(10, 5));
        let cloned_mem = ship_memory.clone();

        assert_eq!(ship_memory, cloned_mem);
        ship_memory.clear_target();
        assert_eq!(cloned_mem.target(), Some(new_target));
        assert_eq!(cloned_mem.hull_history(), &[Observed::new(5, 10)]);
    }

    #[test]
    fn record_first_expectation() {
        let mut ship_memory = ShipMemory::new();

        let new_expectation = Expectation {
            round: 10,
            kind: ExpectationKind::Move {
                starting_point: Cell { q: 0, r: 0 },
                destination: Cell { q: 1, r: 0 },
            },
        };

        ship_memory.record_expectation(new_expectation);

        assert_eq!(ship_memory.pending_expectation(), Some(&new_expectation));
    }

    #[test]
    fn replace_with_newer_expectation() {
        let mut ship_memory = ShipMemory::new();

        let old_expectation = Expectation {
            round: 10,
            kind: ExpectationKind::Move {
                starting_point: Cell { q: 0, r: 0 },
                destination: Cell { q: 1, r: 0 },
            },
        };

        ship_memory.record_expectation(old_expectation);

        let newer_expectation = Expectation {
            round: 11,
            kind: ExpectationKind::Move {
                starting_point: Cell { q: 0, r: 0 },
                destination: Cell { q: 2, r: 0 },
            },
        };

        ship_memory.record_expectation(newer_expectation);

        assert_eq!(ship_memory.pending_expectation(), Some(&newer_expectation));
    }

    #[test]
    fn ignore_older_expectation() {
        let mut ship_memory = ShipMemory::new();

        let old_expectation = Expectation {
            round: 10,
            kind: ExpectationKind::Move {
                starting_point: Cell { q: 0, r: 0 },
                destination: Cell { q: 1, r: 0 },
            },
        };

        ship_memory.record_expectation(old_expectation);

        let older_expectation = Expectation {
            round: 9,
            kind: ExpectationKind::Move {
                starting_point: Cell { q: 0, r: 0 },
                destination: Cell { q: 2, r: 0 },
            },
        };

        ship_memory.record_expectation(older_expectation);

        assert_eq!(ship_memory.pending_expectation(), Some(&old_expectation));
    }

    #[test]
    fn ignore_same_round_expectation() {
        let mut ship_memory = ShipMemory::new();

        let old_expectation = Expectation {
            round: 10,
            kind: ExpectationKind::Move {
                starting_point: Cell { q: 0, r: 0 },
                destination: Cell { q: 1, r: 0 },
            },
        };

        ship_memory.record_expectation(old_expectation);

        let newer_expectation = Expectation {
            round: 10,
            kind: ExpectationKind::Move {
                starting_point: Cell { q: 0, r: 0 },
                destination: Cell { q: 2, r: 0 },
            },
        };

        ship_memory.record_expectation(newer_expectation);

        assert_eq!(ship_memory.pending_expectation(), Some(&old_expectation));
    }

    #[test]
    fn clear_expectation() {
        let mut ship_memory = ShipMemory::new();

        let old_expectation = Expectation {
            round: 10,
            kind: ExpectationKind::Move {
                starting_point: Cell { q: 0, r: 0 },
                destination: Cell { q: 1, r: 0 },
            },
        };

        ship_memory.record_expectation(old_expectation);

        ship_memory.clear_expectation();

        assert_eq!(ship_memory.pending_expectation(), None)
    }

    #[test]
    fn set_target() {
        let mut ship_memory = ShipMemory::new();

        ship_memory.set_target(ShipId(1));

        assert_eq!(ship_memory.target(), Some(ShipId(1)))
    }

    #[test]
    fn replace_target() {
        let mut ship_memory = ShipMemory::new();

        ship_memory.set_target(ShipId(1));

        ship_memory.set_target(ShipId(2));

        assert_eq!(ship_memory.target(), Some(ShipId(2)));
    }
    #[test]
    fn clear_target() {
        let mut ship_memory = ShipMemory::new();

        ship_memory.set_target(ShipId(1));

        ship_memory.clear_target();

        assert_eq!(ship_memory.target(), None);
    }
    #[test]
    fn clear_empty_target() {
        let mut ship_memory = ShipMemory::new();

        ship_memory.clear_target();

        assert_eq!(ship_memory.target(), None);
    }
    #[test]
    fn clear_empty_expectation() {
        let mut ship_memory = ShipMemory::new();

        ship_memory.clear_expectation();

        assert_eq!(ship_memory.pending_expectation(), None);
    }

    fn make_snapshot(round: Round, hull: u32) -> GameSnapshot {
        SnapshotBuilder::new().round(round).hull(hull).build()
    }

    #[test]
    fn record_initial_hull() {
        let snapshot = make_snapshot(1, 10);
        let memory = update_memory(&snapshot, &[], ShipMemory::new(), ShipId(1));

        assert_eq!(memory.hull_history(), &[Observed::new(10, 1)]);
    }

    #[test]
    fn record_new_round_hull() {
        let memory = update_memory(&make_snapshot(1, 10), &[], ShipMemory::new(), ShipId(1));
        let memory = update_memory(&make_snapshot(2, 8), &[], memory, ShipId(1));

        assert_eq!(memory.hull_history(), &[Observed::new(10, 1), Observed::new(8, 2)]);
    }

    #[test]
    fn ignore_duplicate_round() {
        let snapshot = make_snapshot(1, 10);

        let memory = update_memory(&snapshot, &[], ShipMemory::new(), ShipId(1));
        let memory = update_memory(&snapshot, &[], memory, ShipId(1));

        assert_eq!(memory.hull_history(), &[Observed::new(10, 1)]);
    }

    #[test]
    fn ignore_old_round() {
        let memory = update_memory(&make_snapshot(5, 8), &[], ShipMemory::new(), ShipId(1));
        let memory = update_memory(&make_snapshot(3, 10), &[], memory, ShipId(1));

        assert_eq!(memory.hull_history(), &[Observed::new(8, 5)]);
    }

    #[test]
    fn record_unchanged_hull() {
        let memory = update_memory(&make_snapshot(1, 10), &[], ShipMemory::new(), ShipId(1));
        let memory = update_memory(&make_snapshot(2, 10), &[], memory, ShipId(1));

        assert_eq!(memory.hull_history(), &[Observed::new(10, 1), Observed::new(10, 2)]);
    }

    #[test]
    fn record_skipped_rounds() {
        let memory = update_memory(&make_snapshot(1, 10), &[], ShipMemory::new(), ShipId(1));
        let memory = update_memory(&make_snapshot(5, 8), &[], memory, ShipId(1));

        assert_eq!(memory.hull_history(), &[Observed::new(10, 1), Observed::new(8, 5)]);
    }

    #[test]
    fn memory_update_idempotence() {
        let snapshot = make_snapshot(1, 10);

        let first = update_memory(&snapshot, &[], ShipMemory::new(), ShipId(1));
        let second = update_memory(&snapshot, &[], first.clone(), ShipId(1));

        assert_eq!(first, second);
    }

    fn pending(kind: ExpectationKind) -> ShipMemory {
        let mut memory = ShipMemory::new();
        memory.record_expectation(Expectation::new(10, kind));
        memory
    }

    fn observation(round: Round, event: ObservationEvent) -> Observation {
        Observation {
            round,
            observation_event: event,
        }
    }

    #[test]
    fn expectation_accessors() {
        let kind = ExpectationKind::Bombard { ship_id: ShipId(2) };
        let expectation = Expectation::new(10, kind);
        assert_eq!(expectation.round(), 10);
        assert_eq!(expectation.kind(), kind);
    }

    #[test]
    fn reconcile_snapshot_actions() {
        let destination = Cell { q: 1, r: 0 };
        let island = IslandId(1);
        let ally = ShipId(2);
        let cases = [
            (
                ExpectationKind::Move {
                    starting_point: Cell { q: 0, r: 0 },
                    destination,
                },
                SnapshotBuilder::new().round(11).my_position(destination).build(),
            ),
            (
                ExpectationKind::Moor { island_id: island },
                SnapshotBuilder::new().round(11).moored_at(Some(island)).build(),
            ),
            (
                ExpectationKind::AcceptAlliance { ship_id: ally },
                SnapshotBuilder::new().round(11).ally(Some(ally)).build(),
            ),
            (
                ExpectationKind::BreakAlliance { ship_id: ally },
                SnapshotBuilder::new().round(11).ally(None).build(),
            ),
            (
                ExpectationKind::BreakAlliance { ship_id: ally },
                SnapshotBuilder::new().round(11).ally(Some(ShipId(3))).build(),
            ),
        ];
        for (kind, snapshot) in cases {
            let memory = update_memory(&snapshot, &[], pending(kind), ShipId(1));
            assert!(memory.pending_expectation().is_none(), "{kind:?}");
        }
    }

    #[test]
    fn retain_unconfirmed_snapshot_actions() {
        let destination = Cell { q: 1, r: 0 };
        let cases = [
            (
                ExpectationKind::Move {
                    starting_point: Cell { q: 0, r: 0 },
                    destination,
                },
                SnapshotBuilder::new()
                    .round(11)
                    .my_position(Cell { q: 0, r: 0 })
                    .build(),
            ),
            (
                ExpectationKind::Move {
                    starting_point: Cell { q: 0, r: 0 },
                    destination,
                },
                SnapshotBuilder::new().round(10).my_position(destination).build(),
            ),
            (
                ExpectationKind::Moor { island_id: IslandId(1) },
                SnapshotBuilder::new().round(11).moored_at(Some(IslandId(2))).build(),
            ),
            (
                ExpectationKind::Moor { island_id: IslandId(1) },
                SnapshotBuilder::new().round(11).moored_at(None).build(),
            ),
            (
                ExpectationKind::AcceptAlliance { ship_id: ShipId(2) },
                SnapshotBuilder::new().round(11).ally(None).build(),
            ),
            (
                ExpectationKind::BreakAlliance { ship_id: ShipId(2) },
                SnapshotBuilder::new().round(11).ally(Some(ShipId(2))).build(),
            ),
        ];
        for (kind, snapshot) in cases {
            let memory = update_memory(&snapshot, &[], pending(kind), ShipId(1));
            assert_eq!(memory.pending_expectation(), Some(&Expectation::new(10, kind)));
        }
    }

    #[test]
    fn rejected_action_does_not_change_target() {
        let kind = ExpectationKind::Bombard { ship_id: ShipId(3) };
        let mut memory = pending(kind);
        memory.set_target(ShipId(2));
        let snapshot = make_snapshot(11, 5);
        let rejected = ObservationEvent::System(SystemEvent::ActionRejected);

        let memory = update_memory(&snapshot, &[observation(9, rejected.clone())], memory, ShipId(1));
        assert_eq!(memory.pending_expectation(), Some(&Expectation::new(10, kind)));

        let memory = update_memory(&snapshot, &[observation(10, rejected)], memory, ShipId(1));
        assert!(memory.pending_expectation().is_none());
        assert_eq!(memory.target(), Some(ShipId(2)));
        assert_eq!(memory.hull_history(), &[Observed::new(5, 11)]);
    }

    #[test]
    fn reconcile_bombard_all_outcomes() {
        let kind = ExpectationKind::Bombard { ship_id: ShipId(2) };
        let snapshot = make_snapshot(11, 5);
        for outcome in [
            ShotOutcome::Miss,
            ShotOutcome::Hit { enemy_hull_hp: 3 },
            ShotOutcome::Kill,
        ] {
            let event = ObservationEvent::Combat(CombatEvent::ShotResult {
                target: ShipId(2),
                outcome,
            });
            let memory = update_memory(&snapshot, &[observation(10, event)], pending(kind), ShipId(1));
            assert!(memory.pending_expectation().is_none(), "{outcome:?}");
        }
    }

    #[test]
    fn ignore_unrelated_bombardment_results() {
        let kind = ExpectationKind::Bombard { ship_id: ShipId(2) };
        let observations = [
            observation(
                9,
                ObservationEvent::Combat(CombatEvent::ShotResult {
                    target: ShipId(2),
                    outcome: ShotOutcome::Miss,
                }),
            ),
            observation(
                10,
                ObservationEvent::Combat(CombatEvent::ShotResult {
                    target: ShipId(3),
                    outcome: ShotOutcome::Miss,
                }),
            ),
        ];
        let memory = update_memory(&make_snapshot(11, 5), &observations, pending(kind), ShipId(1));
        assert_eq!(memory.pending_expectation(), Some(&Expectation::new(10, kind)));
    }

    #[test]
    fn reconcile_ask_clue_responses() {
        let island = IslandId(1);
        let kind = ExpectationKind::AskClue { island_id: island };
        let snapshot = make_snapshot(11, 5);
        // ClueReceived also matches; its payload fixture depends on the Clue API.
        for response in [
            IslandEvent::ClueRefused { island },
            IslandEvent::WaitingForClue { rounds: 2, island },
            IslandEvent::IslandOffersNothingMore { island },
        ] {
            let event = ObservationEvent::Island(response);
            let memory = update_memory(&snapshot, &[observation(9, event.clone())], pending(kind), ShipId(1));
            assert!(memory.pending_expectation().is_some());
            let memory = update_memory(&snapshot, &[observation(10, event)], memory, ShipId(1));
            assert!(memory.pending_expectation().is_none());
        }
        let wrong = observation(
            10,
            ObservationEvent::Island(IslandEvent::ClueRefused { island: IslandId(2) }),
        );
        let memory = update_memory(&snapshot, &[wrong], pending(kind), ShipId(1));
        assert!(memory.pending_expectation().is_some());
    }

    #[test]
    fn reconcile_proposal_matches_both_ships_and_round() {
        let kind = ExpectationKind::ProposeAlliance { ship_id: ShipId(2) };
        let snapshot = make_snapshot(11, 5);
        for (round, from, to, resolved) in [
            (10, ShipId(1), ShipId(2), true),
            (10, ShipId(3), ShipId(2), false),
            (10, ShipId(1), ShipId(3), false),
            (9, ShipId(1), ShipId(2), false),
        ] {
            let event = ObservationEvent::Diplomacy(DiplomacyEvent::AllianceProposed { from, to });
            let memory = update_memory(&snapshot, &[observation(round, event)], pending(kind), ShipId(1));
            assert_eq!(memory.pending_expectation().is_none(), resolved);
        }
    }

    #[test]
    fn reconcile_declaration_matches_ship_cell_and_round() {
        let cell = Cell { q: 1, r: 0 };
        let kind = ExpectationKind::Declare { cell };
        let snapshot = make_snapshot(11, 5);
        for (round, declaring_ship, declared_cell, resolved) in [
            (10, ShipId(1), cell, true),
            (10, ShipId(2), cell, false),
            (10, ShipId(1), Cell { q: 2, r: 0 }, false),
            (9, ShipId(1), cell, false),
        ] {
            let event = ObservationEvent::Treasure(TreasureEvent::Declared {
                declaring_ship,
                declared_cell,
            });
            let memory = update_memory(&snapshot, &[observation(round, event)], pending(kind), ShipId(1));
            assert_eq!(memory.pending_expectation().is_none(), resolved);
        }
    }

    #[test]
    fn expiration_boundaries() {
        let kind = ExpectationKind::Bombard { ship_id: ShipId(2) };
        for (round, expired) in [(9, false), (10, false), (11, false), (12, true), (15, true)] {
            let memory = update_memory(&make_snapshot(round, 5), &[], pending(kind), ShipId(1));
            assert_eq!(memory.pending_expectation().is_none(), expired);
        }
    }

    #[test]
    fn reconcile_late_matching_event() {
        let kind = ExpectationKind::Bombard { ship_id: ShipId(2) };
        let event = observation(
            10,
            ObservationEvent::Combat(CombatEvent::ShotResult {
                target: ShipId(2),
                outcome: ShotOutcome::Miss,
            }),
        );
        let mut memory = pending(kind);
        // Check a late matching event directly, before expiration could clear it anyway.
        memory.reconcile_expectation(&make_snapshot(12, 5), &[event], ShipId(1));
        assert!(memory.pending_expectation().is_none());
    }

    #[test]
    fn round_overflow_does_not_panic() {
        let kind = ExpectationKind::Move {
            starting_point: Cell { q: 0, r: 0 },
            destination: Cell { q: 1, r: 0 },
        };
        let mut memory = ShipMemory::new();
        memory.record_expectation(Expectation::new(Round::MAX, kind));
        let snapshot = SnapshotBuilder::new()
            .round(Round::MAX)
            .my_position(Cell { q: 1, r: 0 })
            .build();
        let memory = update_memory(&snapshot, &[], memory, ShipId(1));
        assert_eq!(memory.pending_expectation(), Some(&Expectation::new(Round::MAX, kind)));
    }

    #[test]
    fn cleanup_sunk_target() {
        let target = ShipId(2);
        let events = [
            ObservationEvent::Combat(CombatEvent::Sunk {
                ship: target,
                cause: CauseOfSinking::Unknown,
            }),
            ObservationEvent::Combat(CombatEvent::ShotResult {
                target,
                outcome: ShotOutcome::Kill,
            }),
            ObservationEvent::Combat(CombatEvent::BombardmentObserved {
                attacker: ShipId(3),
                victim: target,
                outcome: ObservedResult::Killed,
            }),
            ObservationEvent::Navigation(NavigationEvent::RockStruck {
                ship: target,
                sunk: true,
            }),
        ];
        for event in events {
            let mut memory = ShipMemory::new();
            memory.set_target(target);
            let observations = [observation(10, event)];
            let snapshot = make_snapshot(11, 5);
            let memory = update_memory(&snapshot, &observations, memory, ShipId(1));
            assert!(memory.target().is_none());
            let repeated = update_memory(&snapshot, &observations, memory.clone(), ShipId(1));
            assert_eq!(memory, repeated);
        }
    }

    #[test]
    fn retain_target_without_confirmed_sinking() {
        let target = ShipId(2);
        let other = ShipId(3);
        let events = [
            ObservationEvent::Combat(CombatEvent::Sunk {
                ship: other,
                cause: CauseOfSinking::Unknown,
            }),
            ObservationEvent::Combat(CombatEvent::ShotResult {
                target: other,
                outcome: ShotOutcome::Kill,
            }),
            ObservationEvent::Combat(CombatEvent::ShotResult {
                target,
                outcome: ShotOutcome::Miss,
            }),
            ObservationEvent::Combat(CombatEvent::ShotResult {
                target,
                outcome: ShotOutcome::Hit { enemy_hull_hp: 1 },
            }),
            ObservationEvent::Combat(CombatEvent::BombardmentObserved {
                attacker: other,
                victim: target,
                outcome: ObservedResult::Alive,
            }),
            ObservationEvent::Combat(CombatEvent::BombardmentObserved {
                attacker: other,
                victim: target,
                outcome: ObservedResult::Unknown,
            }),
            ObservationEvent::Navigation(NavigationEvent::RockStruck {
                ship: target,
                sunk: false,
            }),
        ];
        let mut memory = ShipMemory::new();
        memory.set_target(target);
        // The target is not visible in this snapshot: this is not evidence of sinking.
        let snapshot = make_snapshot(11, 5);
        let memory = update_memory(&snapshot, &[], memory, ShipId(1));
        assert_eq!(memory.target(), Some(target));
        for event in events {
            let updated = update_memory(&snapshot, &[observation(10, event)], memory.clone(), ShipId(1));
            assert_eq!(updated.target(), Some(target));
        }
    }

    #[test]
    fn memory_determinism_and_idempotence_with_events() {
        let target = ShipId(2);
        let mut memory = pending(ExpectationKind::Bombard { ship_id: target });
        memory.set_target(target);
        let snapshot = make_snapshot(11, 5);
        let events = [observation(
            10,
            ObservationEvent::Combat(CombatEvent::ShotResult {
                target,
                outcome: ShotOutcome::Kill,
            }),
        )];
        let first = update_memory(&snapshot, &events, memory.clone(), ShipId(1));
        let second = update_memory(&snapshot, &events, memory, ShipId(1));
        assert_eq!(first, second);
        assert!(first.pending_expectation().is_none());
        assert!(first.target().is_none());
        let repeated = update_memory(&snapshot, &events, first.clone(), ShipId(1));
        assert_eq!(first, repeated);
    }

    #[test]
    fn debug_dump_contains_memory_summary() {
        let mut memory = pending(ExpectationKind::Bombard { ship_id: ShipId(2) });
        memory.set_target(ShipId(2));
        memory.update_hull_history(&make_snapshot(10, 5));
        let dump = memory.debug_dump(10);
        assert!(dump.contains("[Memory R10]"));
        assert!(dump.contains("target=Some(ShipId(2))"));
        assert!(dump.contains("value: 5, round: 10"));
        assert!(dump.contains("history_len=1"));
        assert!(dump.contains("pending=Some"));
        assert!(dump.contains("Bombard"));
    }
}
