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
mod tests {
    use super::*;
    use crate::world::test_support::SnapshotBuilder;
    use geometry::{DefaultMap, Terrain};
    use shared::Params;

    /// Builds a radius-two map with one island and eighteen clear water cells.
    ///
    /// # Panics
    ///
    /// Panics if the fixed test fixture is rejected by the map constructor.
    fn make_test_map() -> DefaultMap {
        let center = Cell { q: 0, r: 0 };

        let cells = center.disc(2).map(|cell| {
            let terrain = if cell == (Cell { q: 1, r: 0 }) {
                Terrain::Island(IslandId(1))
            } else {
                Terrain::Clear
            };

            (cell, terrain)
        });

        DefaultMap::try_new(2, cells).expect("the test map must be valid")
    }

    #[test]
    fn test_new_opponent() {
        let opponent = OpponentInfo::new(ShipId(2));

        assert_eq!(opponent.id, ShipId(2));
        assert_eq!(opponent.status, Status::Unknown);
        assert_eq!(opponent.presence, Presence::NeverSeen);
        assert_eq!(opponent.allied_with, None);
        assert_eq!(opponent.hits_by_us, 0);
        assert_eq!(opponent.shot_us, None);
        assert!(opponent.declared.is_empty());
        assert!(opponent.islands_seen_at.is_empty());
        assert_eq!(opponent.hull, None);
        assert_eq!(opponent.moored_at, None);
    }

    #[test]
    fn test_register_opponent() {
        let mut memory = OpponentMemory::new();
        memory.register_opponent(ShipId(2));

        assert_eq!(memory.opponents.len(), 1);
        assert!(memory.get_opponent(ShipId(2)).is_some());
    }

    fn make_test_world() -> StaticWorld {
        StaticWorld::new(
            ShipId(1),
            vec![ShipId(1), ShipId(2), ShipId(3), ShipId(4)],
            Params::default(),
            make_test_map(),
            1234,
        )
    }

    #[test]
    fn test_duplicate_opponent() {
        let mut memory = OpponentMemory::new();
        memory.register_opponent(ShipId(2));

        let enemy = memory.get_opponent_mut(ShipId(2)).unwrap();
        enemy.register_hit();

        memory.register_opponent(ShipId(2));

        assert_eq!(memory.opponents.len(), 1);

        let enemy = memory.get_opponent(ShipId(2)).unwrap();
        assert_eq!(enemy.hits_by_us, 1);
    }

    #[test]
    fn test_unknown_opponent() {
        let mut memory = OpponentMemory::new();

        memory.register_opponent(ShipId(2));

        assert!(memory.get_opponent(ShipId(3)).is_none());
    }

    #[test]
    fn test_observe_opponent() {
        let mut opponent = OpponentInfo::new(ShipId(2));
        let position = Cell { q: 1, r: 2 };

        opponent.observe(position, 5);

        assert_eq!(opponent.status, Status::Afloat);

        assert_eq!(opponent.presence, Presence::Visible { position, round: 5 });

        assert!(!opponent.is_sunk());
    }

    #[test]
    fn test_lose_sight() {
        let mut opponent = OpponentInfo::new(ShipId(2));
        let position = Cell { q: 1, r: 2 };

        opponent.observe(position, 5);
        opponent.lose_sight();

        assert_eq!(opponent.presence, Presence::LastSeen(Observed::new(position, 5)));

        assert_eq!(opponent.status, Status::Afloat);
    }

    #[test]
    fn test_mark_sunk() {
        let mut opponent = OpponentInfo::new(ShipId(2));
        let position = Cell { q: 1, r: 2 };

        opponent.observe(position, 5);
        opponent.set_ally(ShipId(3));
        opponent.update_mooring(IslandId(1), 5);

        opponent.mark_sunk(8);

        assert_eq!(opponent.status, Status::Sunk(8));
        assert_eq!(opponent.presence, Presence::LastSeen(Observed::new(position, 5)));

        assert!(opponent.allied_with.is_none());
        assert!(opponent.moored_at.is_none());
        assert!(opponent.is_sunk());
    }

    #[test]
    fn test_sunk_opponent_cannot_revive() {
        let mut opponent = OpponentInfo::new(ShipId(2));

        opponent.mark_sunk(5);
        opponent.observe(Cell { q: 1, r: 2 }, 8);
        opponent.mark_sunk(10);

        assert_eq!(opponent.status, Status::Sunk(5));
        assert_eq!(opponent.presence, Presence::NeverSeen);
    }

    #[test]
    fn test_combat_events() {
        let mut memory = OpponentMemory::new();
        memory.register_opponent(ShipId(2));

        let observation = Observation {
            round: 5,
            observation_event: ObservationEvent::Combat(CombatEvent::ShotAtUs { attacker: ShipId(2) }),
        };

        memory.process_observation(&observation);

        let opponent = memory.get_opponent(ShipId(2)).unwrap();

        assert_eq!(opponent.shot_us, Some(5));

        let observation2 = Observation {
            round: 6,
            observation_event: ObservationEvent::Combat(CombatEvent::ShotResult {
                target: ShipId(2),
                outcome: ShotOutcome::Hit { enemy_hull_hp: 3 },
            }),
        };

        memory.process_observation(&observation2);
        let opponent = memory.get_opponent(ShipId(2)).unwrap();

        assert_eq!(opponent.hits_by_us, 1);

        assert_eq!(opponent.hull, Some(Observed::new(3, 6)));

        assert_eq!(opponent.shot_us, Some(5));
    }

    #[test]
    fn test_combat_sinking() {
        let mut memory = OpponentMemory::new();
        memory.register_opponent(ShipId(2));

        let observation = Observation {
            round: 7,
            observation_event: ObservationEvent::Combat(CombatEvent::ShotResult {
                target: ShipId(2),
                outcome: ShotOutcome::Kill,
            }),
        };

        memory.process_observation(&observation);

        let opponent = memory.get_opponent(ShipId(2)).unwrap();

        assert_eq!(opponent.status, Status::Sunk(7));
        assert_eq!(opponent.hits_by_us, 1);

        assert!(opponent.is_sunk());

        assert_eq!(opponent.presence, Presence::NeverSeen);
    }

    #[test]
    fn test_island_events() {
        let mut memory = OpponentMemory::new();
        memory.register_opponent(ShipId(2));

        let observation = Observation {
            round: 5,
            observation_event: ObservationEvent::Island(IslandEvent::Moored {
                ship: ShipId(2),
                island: IslandId(1),
            }),
        };
        memory.process_observation(&observation);

        let opponent = memory.get_opponent(ShipId(2)).unwrap();

        assert_eq!(opponent.islands_seen_at.len(), 1);
        assert!(opponent.islands_seen_at.contains(&IslandId(1)));
        assert_eq!(opponent.moored_at, Some(Observed::new(IslandId(1), 5)));

        let observation2 = Observation {
            round: 8,
            observation_event: ObservationEvent::Island(IslandEvent::Unmoored {
                ship: ShipId(2),
                island: IslandId(1),
            }),
        };
        memory.process_observation(&observation2);
        let opponent = memory.get_opponent(ShipId(2)).unwrap();

        assert_eq!(opponent.moored_at, None);
        assert!(opponent.islands_seen_at.contains(&IslandId(1)));
    }

    #[test]
    fn test_alliance_events() {
        let mut memory = OpponentMemory::new();

        memory.register_opponent(ShipId(2));
        memory.register_opponent(ShipId(3));

        let observation = Observation {
            round: 5,
            observation_event: ObservationEvent::Diplomacy(DiplomacyEvent::AllianceFormed {
                first: ShipId(2),
                second: ShipId(3),
            }),
        };

        memory.process_observation(&observation);

        let opponent = memory.get_opponent(ShipId(2)).unwrap();
        let opponent2 = memory.get_opponent(ShipId(3)).unwrap();

        assert_eq!(opponent.allied_with, Some(ShipId(3)));
        assert_eq!(opponent2.allied_with, Some(ShipId(2)));

        let observation2 = Observation {
            round: 8,
            observation_event: ObservationEvent::Diplomacy(DiplomacyEvent::AllianceBroken {
                first: ShipId(2),
                second: ShipId(3),
            }),
        };

        memory.process_observation(&observation2);
        let opponent = memory.get_opponent(ShipId(2)).unwrap();
        let opponent2 = memory.get_opponent(ShipId(3)).unwrap();

        assert_eq!(opponent.allied_with, None);
        assert_eq!(opponent2.allied_with, None);
    }

    #[test]
    fn test_reachable_area_sunk() {
        let map = make_test_map();
        let mut opponent = OpponentInfo::new(ShipId(2));

        opponent.mark_sunk(5);

        assert!(reachable_area(&opponent, 8, &map).is_empty());
    }

    #[test]
    fn test_reachable_area_visible() {
        let map = make_test_map();
        let mut opponent = OpponentInfo::new(ShipId(2));
        let position = Cell { q: 0, r: 0 };

        opponent.observe(position, 5);

        assert_eq!(reachable_area(&opponent, 5, &map), vec![position]);
    }

    #[test]
    fn test_reachable_area_never_seen() {
        let map = make_test_map();
        let opponent = OpponentInfo::new(ShipId(2));

        let area = reachable_area(&opponent, 5, &map);

        assert_eq!(area.len(), 18);

        assert!(!area.contains(&Cell { q: 1, r: 0 }));

        let expected: Vec<Cell> = map.water_cells().collect();

        assert_eq!(area, expected);
    }

    #[test]
    fn test_reachable_area_last_seen() {
        let map = make_test_map();
        let mut opponent = OpponentInfo::new(ShipId(2));
        let position = Cell { q: 0, r: 0 };

        opponent.observe(position, 5);
        opponent.lose_sight();

        let area = reachable_area(&opponent, 5, &map);

        assert_eq!(area.len(), 6);

        assert!(area.contains(&Cell { q: 0, r: 0 }));
        assert!(!area.contains(&Cell { q: 1, r: 0 }));
        assert!(!area.contains(&Cell { q: 2, r: 0 }));

        let area_round_six = reachable_area(&opponent, 6, &map);
        assert_eq!(area_round_six.len(), 18);

        assert!(area_round_six.contains(&Cell { q: 0, r: 0 }));
        assert!(!area_round_six.contains(&Cell { q: 1, r: 0 }));
        assert!(area_round_six.contains(&Cell { q: 2, r: 0 }));
        assert!(!area_round_six.contains(&Cell { q: 3, r: 0 }));
    }

    #[test]
    fn test_target_value() {
        let mut opponent = OpponentInfo::new(ShipId(2));

        // No islands visited
        assert_eq!(target_value(&opponent), 0);

        // First island visit
        opponent.register_island_visit(IslandId(1));
        assert_eq!(target_value(&opponent), 3);

        // Second island visit
        opponent.register_island_visit(IslandId(2));
        assert_eq!(target_value(&opponent), 6);

        // Repeated visit to the second island
        opponent.register_island_visit(IslandId(2));
        assert_eq!(target_value(&opponent), 6);

        // Mooring in round 5
        opponent.update_mooring(IslandId(2), 5);
        assert_eq!(target_value(&opponent), 7);

        // Departure from the island
        opponent.clear_mooring();
        assert_eq!(target_value(&opponent), 6);

        // Sinking in round 8
        opponent.mark_sunk(8);
        assert_eq!(target_value(&opponent), 0);
    }

    #[test]
    fn test_target_candidates_exclusions() {
        let world = make_test_world();
        let mut memory = OpponentMemory::new();

        memory.initialize_roster(&world);

        memory.get_opponent_mut(ShipId(2)).unwrap().set_ally(ShipId(1));
        memory.get_opponent_mut(ShipId(3)).unwrap().mark_sunk(5);

        assert_eq!(target_candidates(&memory, &world), vec![ShipId(4)]);
    }

    #[test]
    fn test_target_candidates_order() {
        let world = make_test_world();
        let mut memory = OpponentMemory::new();

        memory.initialize_roster(&world);

        let ship2 = memory.get_opponent_mut(ShipId(2)).unwrap();
        ship2.register_island_visit(IslandId(1));

        let ship3 = memory.get_opponent_mut(ShipId(3)).unwrap();
        ship3.register_island_visit(IslandId(1));
        ship3.register_island_visit(IslandId(2));

        let candidates = target_candidates(&memory, &world);

        assert_eq!(candidates, vec![ShipId(3), ShipId(2), ShipId(4)]);
        let ship4 = memory.get_opponent_mut(ShipId(4)).unwrap();

        ship4.register_island_visit(IslandId(1));

        let candidates2 = target_candidates(&memory, &world);
        assert_eq!(candidates2, vec![ShipId(3), ShipId(2), ShipId(4)]);
    }

    #[test]
    fn test_update_opponents() {
        let world = make_test_world();
        let position = Cell { q: 0, r: 1 };

        let snapshot = SnapshotBuilder::new()
            .round(5)
            .add_visible_ship(ShipId(2), position)
            .build();

        let observations = vec![Observation {
            round: 4,
            observation_event: ObservationEvent::Combat(CombatEvent::ShotAtUs { attacker: ShipId(3) }),
        }];

        let memory = update_opponents(&world, &snapshot, &observations, OpponentMemory::new());

        assert_eq!(memory.opponents.len(), 3);
        assert!(memory.get_opponent(ShipId(1)).is_none());
        let ship2 = memory.get_opponent(ShipId(2)).unwrap();
        let ship3 = memory.get_opponent(ShipId(3)).unwrap();
        let ship4 = memory.get_opponent(ShipId(4)).unwrap();

        assert_eq!(ship2.presence, Presence::Visible { position, round: 5 });
        assert_eq!(ship2.status, Status::Afloat);

        assert_eq!(ship3.shot_us, Some(4));

        assert_eq!(ship4.presence, Presence::NeverSeen);
        let snapshot2 = SnapshotBuilder::new().round(6).build();

        let memory = update_opponents(&world, &snapshot2, &[], memory);

        let ship2 = memory.get_opponent(ShipId(2)).unwrap();
        let ship3 = memory.get_opponent(ShipId(3)).unwrap();

        assert_eq!(memory.opponents.len(), 3);

        assert_eq!(ship2.presence, Presence::LastSeen(Observed::new(position, 5)));

        assert_eq!(ship2.status, Status::Afloat);
        assert_eq!(ship3.shot_us, Some(4));
    }

    #[test]
    fn test_miss_preserves_observed_hull() {
        let mut memory = OpponentMemory::new();
        memory.register_opponent(ShipId(2));
        for (round, outcome) in [(5, ShotOutcome::Hit { enemy_hull_hp: 3 }), (6, ShotOutcome::Miss)] {
            memory.process_observation(&Observation {
                round,
                observation_event: ObservationEvent::Combat(CombatEvent::ShotResult {
                    target: ShipId(2),
                    outcome,
                }),
            });
        }
        let opponent = memory.get_opponent(ShipId(2)).unwrap();
        assert_eq!(opponent.hits_by_us, 1);
        assert_eq!(opponent.hull, Some(Observed::new(3, 5)));
        assert!(!opponent.is_sunk());
    }

    #[test]
    fn test_confirmed_sinking_events() {
        use crate::world::CauseOfSinking;

        let ship = ShipId(2);
        let events = [
            ObservationEvent::Combat(CombatEvent::Sunk {
                ship,
                cause: CauseOfSinking::Unknown,
            }),
            ObservationEvent::Combat(CombatEvent::BombardmentObserved {
                attacker: ShipId(3),
                victim: ship,
                outcome: ObservedResult::Killed,
            }),
            ObservationEvent::Navigation(NavigationEvent::RockStruck { ship, sunk: Some(true) }),
        ];
        for event in events {
            let mut memory = OpponentMemory::new();
            memory.register_opponent(ship);
            memory.register_opponent(ShipId(3));
            memory.process_diplomacy(&DiplomacyEvent::AllianceFormed {
                first: ship,
                second: ShipId(3),
            });
            memory.process_observation(&Observation {
                round: 7,
                observation_event: event,
            });
            let opponent = memory.get_opponent(ship).unwrap();
            assert_eq!(opponent.status, Status::Sunk(7));
            assert_eq!(opponent.hits_by_us, 0);
            assert!(opponent.allied_with.is_none());
            assert!(memory.get_opponent(ShipId(3)).unwrap().allied_with.is_none());
        }
    }

    #[test]
    fn test_unconfirmed_sinking_events() {
        let ship = ShipId(2);
        let mut memory = OpponentMemory::new();
        memory.register_opponent(ship);
        let events = [
            ObservationEvent::Combat(CombatEvent::BombardmentObserved {
                attacker: ShipId(3),
                victim: ship,
                outcome: ObservedResult::Alive,
            }),
            ObservationEvent::Combat(CombatEvent::BombardmentObserved {
                attacker: ShipId(3),
                victim: ship,
                outcome: ObservedResult::Unknown,
            }),
            ObservationEvent::Navigation(NavigationEvent::RockStruck {
                ship,
                sunk: Some(false),
            }),
        ];
        for event in events {
            memory.process_observation(&Observation {
                round: 5,
                observation_event: event,
            });
            assert!(!memory.get_opponent(ship).unwrap().is_sunk());
        }
    }

    #[test]
    fn test_treasure_declaration() {
        let mut memory = OpponentMemory::new();
        let ship = ShipId(2);
        let cell = Cell { q: 0, r: 1 };
        memory.register_opponent(ship);
        memory.process_observation(&Observation {
            round: 5,
            observation_event: ObservationEvent::Treasure(TreasureEvent::Declared {
                declaring_ship: ship,
                declared_cell: cell,
            }),
        });
        let opponent = memory.get_opponent(ship).unwrap();
        assert_eq!(opponent.declared, vec![(5, cell)]);
        assert_eq!(opponent.presence, Presence::NeverSeen);
    }

    #[test]
    fn test_alliance_replacement_and_stale_break() {
        let mut memory = OpponentMemory::new();
        for ship in [ShipId(2), ShipId(3), ShipId(4)] {
            memory.register_opponent(ship);
        }
        for event in [
            DiplomacyEvent::AllianceFormed {
                first: ShipId(2),
                second: ShipId(3),
            },
            DiplomacyEvent::AllianceFormed {
                first: ShipId(2),
                second: ShipId(4),
            },
            DiplomacyEvent::AllianceBroken {
                first: ShipId(2),
                second: ShipId(3),
            },
        ] {
            memory.process_diplomacy(&event);
        }
        assert_eq!(memory.get_opponent(ShipId(2)).unwrap().allied_with, Some(ShipId(4)));
        assert!(memory.get_opponent(ShipId(3)).unwrap().allied_with.is_none());
        assert_eq!(memory.get_opponent(ShipId(4)).unwrap().allied_with, Some(ShipId(2)));
    }

    #[test]
    fn test_snapshot_alliance_reconciliation() {
        let world = make_test_world();
        let snapshot = SnapshotBuilder::new().round(5).ally(Some(ShipId(2))).build();
        let observations = [Observation {
            round: 4,
            observation_event: ObservationEvent::Diplomacy(DiplomacyEvent::AllianceFormed {
                first: ShipId(1),
                second: ShipId(3),
            }),
        }];
        let mut memory = OpponentMemory::new();
        memory.initialize_roster(&world);
        for observation in &observations {
            memory.process_observation(observation);
        }
        memory.update_visibility(&snapshot);
        assert_eq!(memory.get_opponent(ShipId(2)).unwrap().allied_with, Some(ShipId(1)));
        assert!(memory.get_opponent(ShipId(3)).unwrap().allied_with.is_none());
        assert_eq!(target_candidates(&memory, &world), vec![ShipId(3), ShipId(4)]);

        let snapshot = SnapshotBuilder::new().round(6).build();
        memory.update_visibility(&snapshot);
        assert!(memory.get_opponent(ShipId(2)).unwrap().allied_with.is_none());
        assert_eq!(
            target_candidates(&memory, &world),
            vec![ShipId(2), ShipId(3), ShipId(4)]
        );
    }
}
