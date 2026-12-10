//! Observation-based opponent tracking and deterministic target selection.
//!
//! This module distinguishes current visibility, historical observations and unknown
//! information. Its estimates are advisory; it neither chooses nor executes actions.

// TODO: Remove this allowance when the remaining consumers are integrated.
#![allow(dead_code)]

use crate::memory::Observed;
use crate::world::{
    CombatEvent, DiplomacyEvent, GameSnapshot, IslandEvent, NavigationEvent, Observation, ObservationEvent,
    ObservedResult, ShotOutcome, StaticWorld, TreasureEvent,
};
use geometry::{Cell, Map};
use shared::{IslandId, Round, ShipId};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

/// Last confirmed status of an opponent, independent of current visibility.
#[derive(Debug, PartialEq, Eq, Default)]
pub(crate) enum Status {
    /// The opponent has been observed afloat and is not known to have sunk.
    Afloat,
    /// Sinking was explicitly confirmed in the recorded round.
    Sunk(Round),
    /// No sighting or confirmed sinking has established the tracked status yet.
    #[default]
    Unknown,
}

/// Distinguishes a current sighting from a historical or unknown position.
#[derive(Debug, PartialEq, Eq, Default)]
pub(crate) enum Presence {
    /// Position reported by the most recent snapshot.
    Visible {
        /// Observed cell, not a prediction.
        position: Cell,
        /// Round of the observation.
        round: Round,
    },
    /// Last observed cell and round after the opponent leaves sight.
    LastSeen(Observed<Cell>),
    /// No position has been observed.
    #[default]
    NeverSeen,
}

/// Information about one opponent derived solely from snapshots and observations.
///
/// Hull and mooring records are dated and can be stale. Missing information is
/// represented explicitly rather than inferred from the opponent's identifier.
#[derive(Debug)]
pub(crate) struct OpponentInfo {
    id: ShipId,
    presence: Presence,
    status: Status,
    allied_with: Option<ShipId>,
    hits_by_us: u32,
    shot_us: Option<Round>,
    declared: Vec<(Round, Cell)>,
    islands_seen_at: BTreeSet<IslandId>,
    hull: Option<Observed<u32>>,
    moored_at: Option<Observed<IslandId>>,
}

impl OpponentInfo {
    fn new(id: ShipId) -> Self {
        Self {
            id,
            presence: Presence::default(),
            status: Status::default(),
            allied_with: None,
            hits_by_us: 0,
            shot_us: None,
            declared: Vec::new(),
            islands_seen_at: BTreeSet::new(),
            hull: None,
            moored_at: None,
        }
    }

    fn observe(&mut self, position: Cell, round: Round) {
        if self.is_sunk() {
            return;
        }
        self.presence = Presence::Visible { position, round };
        self.status = Status::Afloat;
    }

    fn mark_sunk(&mut self, round: Round) {
        if self.is_sunk() {
            return;
        }

        self.status = Status::Sunk(round);
        self.lose_sight();
        self.allied_with = None;
        self.clear_mooring();
    }

    /// Returns true only after an explicit sinking has been recorded.
    pub(crate) fn is_sunk(&self) -> bool {
        matches!(self.status, Status::Sunk(_))
    }

    fn lose_sight(&mut self) {
        if let Presence::Visible { position, round } = self.presence {
            self.presence = Presence::LastSeen(Observed::new(position, round));
        }
    }

    fn register_attack(&mut self, round: Round) {
        self.shot_us = Some(round);
    }

    fn register_hit(&mut self) {
        self.hits_by_us = self.hits_by_us.saturating_add(1);
    }

    fn set_ally(&mut self, ally: ShipId) {
        self.allied_with = Some(ally);
    }

    fn remove_ally(&mut self) {
        self.allied_with = None;
    }

    fn register_island_visit(&mut self, island: IslandId) {
        self.islands_seen_at.insert(island);
    }

    fn register_declaration(&mut self, round: Round, cell: Cell) {
        self.declared.push((round, cell));
    }

    fn update_hull(&mut self, hull: u32, round: Round) {
        self.hull = Some(Observed::new(hull, round));
    }

    fn update_mooring(&mut self, island: IslandId, round: Round) {
        self.moored_at = Some(Observed::new(island, round));
    }

    fn clear_mooring(&mut self) {
        self.moored_at = None;
    }
    /// Returns the last observed round in which this ship fired at us.
    pub(crate) fn last_attack(&self) -> Option<Round> {
        self.shot_us
    }

    /// Returns the known ally of this ship, if any.
    pub(crate) fn allied_with(&self) -> Option<ShipId> {
        self.allied_with
    }
}

/// Persistent opponent records indexed by ship ID in deterministic order.
#[derive(Debug)]
pub(crate) struct OpponentMemory {
    own_id: Option<ShipId>,
    opponents: BTreeMap<ShipId, OpponentInfo>,
}

impl OpponentMemory {
    /// Creates an empty memory; roster entries are populated during an update.
    pub(crate) fn new() -> Self {
        Self {
            own_id: None,
            opponents: BTreeMap::new(),
        }
    }

    fn register_opponent(&mut self, id: ShipId) {
        self.opponents.entry(id).or_insert_with(|| OpponentInfo::new(id));
    }

    /// Returns a read-only record for a registered opponent, or `None` if absent.
    pub(crate) fn get_opponent(&self, id: ShipId) -> Option<&OpponentInfo> {
        self.opponents.get(&id)
    }

    fn get_opponent_mut(&mut self, id: ShipId) -> Option<&mut OpponentInfo> {
        self.opponents.get_mut(&id)
    }

    /// Registers rivals without resetting existing records, and remembers our ship ID.
    /// Use the same world throughout the lifetime of this memory.
    pub(crate) fn initialize_roster(&mut self, world: &StaticWorld) {
        self.own_id = Some(world.id());
        for &id in world.roster() {
            if id != world.id() {
                self.register_opponent(id);
            }
        }
    }

    /// Refreshes visible positions and retains the last sighting of absent ships.
    /// Reconciles our alliance with the snapshot if the roster has been initialized.
    pub(crate) fn update_visibility(&mut self, snapshot: &GameSnapshot) {
        for opponent in self.opponents.values_mut() {
            if let Some(ship) = snapshot.visible_ship(opponent.id) {
                opponent.observe(ship.position(), snapshot.round());
            } else {
                opponent.lose_sight();
            }
        }
        if let Some(own_id) = self.own_id {
            self.sync_own_alliance(own_id, snapshot);
        }
    }

    /// Records a confirmed observation for registered opponents.
    /// Supply new observations in chronological order, without replaying them.
    pub(crate) fn process_observation(&mut self, observation: &Observation) {
        match &observation.observation_event {
            ObservationEvent::Combat(event) => self.process_combat(event, observation.round),
            ObservationEvent::Diplomacy(event) => self.process_diplomacy(event),
            ObservationEvent::Island(event) => self.process_island(event, observation.round),
            ObservationEvent::Treasure(event) => self.process_treasure(event, observation.round),
            ObservationEvent::Navigation(event) => self.process_navigation(event, observation.round),
            _ => {}
        }
    }

    fn process_combat(&mut self, event: &CombatEvent, round: Round) {
        match event {
            CombatEvent::ShotAtUs { attacker } => {
                if let Some(opponent) = self.get_opponent_mut(*attacker) {
                    opponent.register_attack(round);
                }
            }
            CombatEvent::Sunk { ship, .. } => self.record_sinking(*ship, round),
            CombatEvent::ShotResult { target, outcome } => match outcome {
                ShotOutcome::Miss => {}
                ShotOutcome::Hit { enemy_hull_hp } => {
                    if let Some(opponent) = self.get_opponent_mut(*target) {
                        opponent.register_hit();
                        opponent.update_hull(*enemy_hull_hp, round);
                    }
                }
                ShotOutcome::Kill => {
                    if let Some(opponent) = self.get_opponent_mut(*target) {
                        opponent.register_hit();
                    }
                    self.record_sinking(*target, round);
                }
            },
            CombatEvent::BombardmentObserved { victim, outcome, .. } if *outcome == ObservedResult::Killed => {
                self.record_sinking(*victim, round);
            }
            _ => {}
        }
    }

    /// Removes both the named ship's alliance and any recorded references to it.
    fn clear_alliance(&mut self, ship: ShipId) {
        for opponent in self.opponents.values_mut() {
            if opponent.id == ship || opponent.allied_with == Some(ship) {
                opponent.remove_ally();
            }
        }
    }

    fn record_sinking(&mut self, ship: ShipId, round: Round) {
        if let Some(opponent) = self.get_opponent_mut(ship) {
            opponent.mark_sunk(round);
        }
        self.clear_alliance(ship);
    }

    fn process_diplomacy(&mut self, event: &DiplomacyEvent) {
        match event {
            DiplomacyEvent::AllianceFormed { first, second } => {
                if first == second
                    || self.get_opponent(*first).is_some_and(OpponentInfo::is_sunk)
                    || self.get_opponent(*second).is_some_and(OpponentInfo::is_sunk)
                {
                    return;
                }
                self.clear_alliance(*first);
                self.clear_alliance(*second);
                if let Some(opponent) = self.get_opponent_mut(*first) {
                    opponent.set_ally(*second);
                }
                if let Some(opponent) = self.get_opponent_mut(*second) {
                    opponent.set_ally(*first);
                }
            }
            DiplomacyEvent::AllianceBroken { first, second } => {
                // A break must not erase a different, more recent alliance.
                for (ship, ally) in [(*first, *second), (*second, *first)] {
                    if let Some(opponent) = self.get_opponent_mut(ship)
                        && opponent.allied_with == Some(ally)
                    {
                        opponent.remove_ally();
                    }
                }
            }
            DiplomacyEvent::AllianceProposed { .. } => {}
        }
    }

    // The own-state snapshot is authoritative for our current alliance.
    fn sync_own_alliance(&mut self, own_id: ShipId, snapshot: &GameSnapshot) {
        let ally = snapshot
            .me()
            .ally()
            .filter(|id| self.get_opponent(*id).is_some_and(|opponent| !opponent.is_sunk()));
        self.clear_alliance(own_id);
        if let Some(ally) = ally {
            self.process_diplomacy(&DiplomacyEvent::AllianceFormed {
                first: own_id,
                second: ally,
            });
        }
    }

    fn process_island(&mut self, event: &IslandEvent, round: Round) {
        match event {
            IslandEvent::Moored { ship, island } => {
                if let Some(opponent) = self.get_opponent_mut(*ship) {
                    opponent.register_island_visit(*island);
                    opponent.update_mooring(*island, round);
                }
            }

            IslandEvent::Unmoored { ship, island } => {
                if let Some(opponent) = self.get_opponent_mut(*ship)
                    && opponent
                        .moored_at
                        .as_ref()
                        .is_some_and(|observed| observed.value() == island)
                {
                    opponent.clear_mooring();
                }
            }

            _ => {}
        }
    }

    fn process_treasure(&mut self, event: &TreasureEvent, round: Round) {
        if let TreasureEvent::Declared {
            declaring_ship,
            declared_cell,
        } = event
            && let Some(opponent) = self.get_opponent_mut(*declaring_ship)
        {
            opponent.register_declaration(round, *declared_cell);
        }
    }

    fn process_navigation(&mut self, event: &NavigationEvent, round: Round) {
        if let NavigationEvent::RockStruck { ship, sunk: Some(true) } = event {
            self.record_sinking(*ship, round);
        }
    }
}

/// Returns a conservative set of possible positions using only observed data.
///
/// A sunk opponent has no positions; a visible one has its observed position.
/// For a last sighting, the radius is the elapsed rounds plus one, accounting
/// for uncertain within-round scheduling. For an unseen opponent, every water
/// cell is possible. This is a geometric over-approximation, not a legal route.
///
/// # Panics
///
/// May panic if the supplied `Map` panics while enumerating water cells or,
/// for a last sighting, if the shared geometry's `Cell::distance` overflows.
/// The caller must supply a valid map and observed coordinates for which
/// the shared geometry can compute distances.
pub(crate) fn reachable_area(opponent: &OpponentInfo, now: Round, map: &impl Map) -> Vec<Cell> {
    if opponent.is_sunk() {
        return Vec::new();
    }

    match &opponent.presence {
        Presence::Visible { position, .. } => vec![*position],

        Presence::LastSeen(observed) => {
            let position = observed.value();
            let radius = observed.age(now).saturating_add(1);
            map.water_cells()
                .filter(|cell| cell.distance(*position) <= radius)
                .collect()
        }

        Presence::NeverSeen => map.water_cells().collect(),
    }
}

/// Returns a coarse strategic score based only on observed island activity.
///
/// Each distinct island contributes three points; a recorded mooring adds one.
/// Sunk opponents always score zero. This heuristic does not establish actual
/// clue ownership or current mooring, and saturates on arithmetic overflow.
pub(crate) fn target_value(opponent: &OpponentInfo) -> usize {
    if opponent.is_sunk() {
        return 0;
    }

    let visited_islands = opponent.islands_seen_at.len();
    visited_islands
        .saturating_mul(3)
        .saturating_add(usize::from(opponent.moored_at.is_some()))
}

/// Returns candidate IDs ordered by descending score, then ascending ship ID.
///
/// Excludes known sunk ships and recorded allies of our ship. The list is a
/// strategic shortlist, not a guarantee of current visibility or attack legality.
pub(crate) fn target_candidates(memory: &OpponentMemory, world: &StaticWorld) -> Vec<ShipId> {
    let mut candidates: Vec<(ShipId, usize)> = Vec::new();

    for opponent in memory.opponents.values() {
        if opponent.is_sunk() {
            continue;
        }
        if opponent.allied_with == Some(world.id()) {
            continue;
        }
        candidates.push((opponent.id, target_value(opponent)));
    }
    candidates.sort_by_key(|&(id, score)| (Reverse(score), id));

    candidates.into_iter().map(|(id, _)| id).collect()
}

/// Updates persistent opponent information using a new round's observations.
///
/// Registers roster opponents, applies the supplied events in order, refreshes
/// visibility and reconciles our alliance with the snapshot. Previous sightings
/// survive loss of visibility. Pass only newly received events in chronological
/// order: replaying a hit or declaration would count it again. The returned
/// memory should be carried to the next round of the same game.
pub(crate) fn update_opponents(
    world: &StaticWorld,
    snapshot: &GameSnapshot,
    observations: &[Observation],
    mut memory: OpponentMemory,
) -> OpponentMemory {
    memory.initialize_roster(world);

    for observation in observations {
        memory.process_observation(observation);
    }

    memory.update_visibility(snapshot);

    memory
}

#[cfg(test)]
mod tests;
