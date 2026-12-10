//! Persistent ship state and reconciliation of submitted actions
//! with observed results.
//!
//! The ShipAgent owns this memory, which tracks:
//! - Own hull history.
//! - Submitted action history.
//! - Strategic target.
//! - Pending action expectations.
//! - Alliance state and known proposals.
#![expect(dead_code)]
// TODO: Complete integration once the remaining modules are available.
//
// Common Code:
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
use clue::Clue;
use geometry::Cell;
use messages::messages::info_types::Action;
use shared::{IslandId, Round, ShipId};
use std::collections::{BTreeMap, BTreeSet};
use views::Rejection;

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
    AskClue { island_id: IslandId },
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

// Alliance state
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct AllianceState {
    ally: Option<ShipId>,
    outgoing_proposal: Option<ShipId>,
    incoming_proposals: BTreeSet<ShipId>,
}

impl AllianceState {
    // the boat initially doesn't have Alliances
    pub(crate) fn new() -> Self {
        Self {
            ally: None,
            outgoing_proposal: None,
            incoming_proposals: BTreeSet::new(),
        }
    }
    pub(crate) fn receive_proposal(&mut self, sender: ShipId) {
        self.incoming_proposals.insert(sender);
    }
    fn set_outgoing_proposal(&mut self, target: ShipId) {
        self.outgoing_proposal = Some(target);
    }
    pub(crate) fn has_ally(&self) -> bool {
        self.ally.is_some()
    }
    pub(crate) fn get_ally(&self) -> Option<ShipId> {
        self.ally
    }
    pub(crate) fn form_alliance(&mut self, ally: ShipId) {
        self.ally = Some(ally);
        self.outgoing_proposal = None;
        self.incoming_proposals.remove(&ally);
    }
    fn break_alliance(&mut self) {
        self.ally = None;
    }

    fn remove_proposal(&mut self, sender: ShipId) {
        self.incoming_proposals.remove(&sender);
    }

    pub(crate) fn has_incoming_proposal(&self, sender: ShipId) -> bool {
        self.incoming_proposals.contains(&sender)
    }

    pub(crate) fn outgoing_proposal(&self) -> Option<ShipId> {
        self.outgoing_proposal
    }

    pub(crate) fn incoming_proposals(&self) -> &BTreeSet<ShipId> {
        &self.incoming_proposals
    }

    fn remove_sunk_ship(&mut self, ship: ShipId) {
        self.incoming_proposals.remove(&ship);

        if self.outgoing_proposal == Some(ship) {
            self.outgoing_proposal = None;
        }

        if self.ally == Some(ship) {
            self.ally = None;
        }
    }
}

fn sunk_ship_from_observation(observation: &Observation) -> Option<ShipId> {
    match &observation.observation_event {
        ObservationEvent::Combat(CombatEvent::BombardmentObserved {
            victim,
            outcome: ObservedResult::Killed,
            ..
        }) => Some(*victim),

        ObservationEvent::Combat(CombatEvent::Sunk { ship, .. }) => Some(*ship),

        ObservationEvent::Combat(CombatEvent::ShotResult {
            target,
            outcome: ShotOutcome::Kill,
        }) => Some(*target),

        ObservationEvent::Navigation(NavigationEvent::RockStruck { ship, sunk: Some(true) }) => Some(*ship),

        _ => None,
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct IslandStats {
    last_clue: Option<Observed<Clue>>,
    exhausted: bool,
    last_clue_refused: Option<Round>,
    last_waiting: Option<Observed<u32>>,
    last_moor_rejected: Option<Round>,
    repair_history: Vec<Observed<u32>>,
}

impl IslandStats {
    pub(crate) fn last_clue(&self) -> Option<&Observed<Clue>> {
        self.last_clue.as_ref()
    }

    pub(crate) fn exhausted(&self) -> bool {
        self.exhausted
    }

    pub(crate) fn last_clue_refused(&self) -> Option<Round> {
        self.last_clue_refused
    }

    pub(crate) fn last_waiting(&self) -> Option<&Observed<u32>> {
        self.last_waiting.as_ref()
    }

    pub(crate) fn last_moor_rejected(&self) -> Option<Round> {
        self.last_moor_rejected
    }

    pub(crate) fn repair_history(&self) -> &[Observed<u32>] {
        &self.repair_history
    }

    pub(crate) fn offers_repair(&self) -> Option<bool> {
        if self.repair_history.is_empty() {
            None
        } else {
            Some(true)
        }
    }
}

/// State retained between rounds: strategic target, own hull history and pending action.
/// At most one expectation is kept; hull observations are ordered by strictly increasing round.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ShipMemory {
    target: Option<ShipId>,
    hull_history: Vec<Observed<u32>>,
    pending_expectation: Option<Expectation>,
    action_history: Vec<Observed<Action>>,
    alliance_state: AllianceState,
    island_stats: BTreeMap<IslandId, IslandStats>,
    rejection_history: Vec<Observed<views::Rejection>>,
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

    pub(crate) fn alliance_state(&self) -> &AllianceState {
        &self.alliance_state
    }

    pub(crate) fn island_stats(&self, id: IslandId) -> Option<&IslandStats> {
        self.island_stats.get(&id)
    }

    pub(crate) fn rejection_history(&self) -> &[Observed<views::Rejection>] {
        self.rejection_history.as_slice()
    }

    /// Updates per-island knowledge from observed events.
    /// Older observations cannot overwrite more recent information.
    /// Must be called before expectation reconciliation.
    fn update_island_stats(&mut self, observations: &[Observation]) {
        for elem in observations {
            let round = elem.round;

            match &elem.observation_event {
                ObservationEvent::Island(IslandEvent::ClueReceived { island, clue }) => {
                    let stats = self.island_stats.entry(*island).or_default();

                    if stats.last_clue.as_ref().is_none_or(|old| round > old.round()) {
                        stats.last_clue = Some(Observed::new(*clue, round));
                    }
                }

                ObservationEvent::Island(IslandEvent::IslandOffersNothingMore { island }) => {
                    let stats = self.island_stats.entry(*island).or_default();

                    stats.exhausted = true;
                }

                ObservationEvent::Island(IslandEvent::ClueRefused { island }) => {
                    let stats = self.island_stats.entry(*island).or_default();

                    if stats.last_clue_refused.is_none_or(|old| round > old) {
                        stats.last_clue_refused = Some(round);
                    }
                }

                ObservationEvent::Island(IslandEvent::WaitingForClue { island, rounds }) => {
                    let stats = self.island_stats.entry(*island).or_default();

                    if stats.last_waiting.as_ref().is_none_or(|old| round > old.round()) {
                        stats.last_waiting = Some(Observed::new(*rounds, round));
                    }
                }

                ObservationEvent::System(SystemEvent::ActionRejected {
                    reason: Rejection::NoBerth | Rejection::IslandRefused,
                }) => {
                    if let Some(expectation) = self.pending_expectation {
                        if expectation.round() == round {
                            if let ExpectationKind::Moor { island_id } = expectation.kind() {
                                let stats = self.island_stats.entry(island_id).or_default();

                                if stats.last_moor_rejected.is_none_or(|old| round > old) {
                                    stats.last_moor_rejected = Some(round);
                                }
                            }
                        }
                    }
                }
                ObservationEvent::Island(IslandEvent::RepairService { island, hull }) => {
                    let stats = self.island_stats.entry(*island).or_default();

                    if stats.repair_history.last().is_none_or(|last| elem.round > last.round()) {
                        stats.repair_history.push(Observed::new(*hull, elem.round));
                    }
                }
                _ => {}
            }
        }
    }

    fn update_rejection_history(&mut self, observations: &[Observation]) {
        for elem in observations {
            if let ObservationEvent::System(SystemEvent::ActionRejected { reason }) = elem.observation_event {
                let observed = Observed::new(reason, elem.round);

                if !self.rejection_history.contains(&observed) {
                    self.rejection_history.push(observed);
                }
            }
        }
    }

    fn update_alliance_state(&mut self, snapshot: &GameSnapshot, observations: &[Observation], my_id: ShipId) {
        let state = &mut self.alliance_state;

        for observation in observations {
            if let Some(ship) = sunk_ship_from_observation(observation) {
                state.remove_sunk_ship(ship);
            }
            match &observation.observation_event {
                ObservationEvent::Diplomacy(DiplomacyEvent::AllianceProposed { from, to }) => {
                    if *from == my_id {
                        state.set_outgoing_proposal(*to);
                    } else if *to == my_id {
                        state.receive_proposal(*from);
                    } else {
                        state.remove_proposal(*from);
                    }
                }

                ObservationEvent::Diplomacy(DiplomacyEvent::AllianceFormed { first, second }) => {
                    if *first == my_id {
                        state.form_alliance(*second);
                    } else if *second == my_id {
                        state.form_alliance(*first);
                    } else {
                        state.remove_proposal(*first);
                        state.remove_proposal(*second);
                    }
                }

                ObservationEvent::Diplomacy(DiplomacyEvent::AllianceBroken { first, second }) => {
                    if *first == my_id || *second == my_id {
                        state.break_alliance();
                    }
                }

                _ => {}
            }
        }

        // Synchronize alliance state with the current snapshot.
        if state.get_ally() != snapshot.me().ally() {
            match snapshot.me().ally() {
                Some(ally) => state.form_alliance(ally),
                None => state.break_alliance(),
            }
        }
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
                if matches!(
                    elem.observation_event,
                    ObservationEvent::System(SystemEvent::ActionRejected { .. })
                ) && elem.round == expectation.round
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
        if let Some(target) = self.target {
            if observations
                .iter()
                .any(|obs| sunk_ship_from_observation(obs) == Some(target))
            {
                self.target = None;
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

    pub(crate) fn record_action(&mut self, round: Round, action: Action) {
        let obs = Observed::new(action, round);

        self.action_history.push(obs);
    }
    pub(crate) fn action_history(&self) -> &[Observed<Action>] {
        self.action_history.as_slice()
    }
    pub(crate) fn last_action(&self) -> Option<&Observed<Action>> {
        self.action_history.last()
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
    memory.update_alliance_state(snapshot, observations, my_id);
    memory.update_island_stats(observations);
    memory.update_rejection_history(observations);
    memory.reconcile_expectation(snapshot, observations, my_id);
    memory.expire_expectation(snapshot.round());
    memory.cleanup_target(observations);

    memory
}

#[cfg(test)]
mod test_support;
