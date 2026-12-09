//! Internal world data used by the Ship.
//!
//! Protocol messages will be converted into these types once their APIs are available.

// TODO: Remove this attribute once the world model is integrated
// with memory, brain and protocol adapters.
#![expect(dead_code)]

use crate::{
    mock_messages_crate::{Delivered, Welcome},
    routing::island_footprints,
};
use clue::Clue;
use geometry::{Cell, DefaultMap, Direction, Map, Terrain, visible};
use islandtrait::island::{HistoryResponse, IslandResponse, RepairHullResponse};
use shared::{IslandId, Params, Round, Seed, ShipId};
use std::collections::HashMap;
use std::collections::{BTreeMap, BTreeSet};
use views::Event;
use views::ShipStatus;
use wind::wind_at;

/// What the Ship learns from `Welcome` at the start of a game: its own
/// id, the ships in the game, the parameters, the map and the weather
/// seed. None of it changes between rounds.
#[derive(Debug)]
pub(crate) struct StaticWorld {
    id: ShipId,
    roster: Vec<ShipId>,
    params: Params,
    map: DefaultMap,
    weather_seed: Seed,
    islands: HashMap<IslandId, Vec<Cell>>,
}

impl StaticWorld {
    /// Builds the world from the data of `Welcome`.
    ///
    /// Also groups the cells of every island, visiting each cell of `map`
    /// once: build the world once per game, when the map arrives.
    pub(crate) fn new(id: ShipId, roster: Vec<ShipId>, params: Params, map: DefaultMap, weather_seed: Seed) -> Self {
        let islands = island_footprints(&map);
        Self {
            id,
            roster,
            params,
            map,
            weather_seed,
            islands,
        }
    }

    /// Returns the id of our own Ship.
    pub(crate) fn id(&self) -> ShipId {
        self.id
    }

    /// Returns the ships taking part in the game, as listed by `Welcome`.
    ///
    /// The list does not change when a ship sinks.
    pub(crate) fn roster(&self) -> &[ShipId] {
        &self.roster
    }

    /// Returns the parameters of the game, such as the round cap, the
    /// vision range and the bombard range.
    pub(crate) fn params(&self) -> &Params {
        &self.params
    }

    /// Returns the map of the archipelago.
    ///
    /// The map is public: it shows the terrain of every cell, including
    /// the parts out of sight. Only ships are hidden by the field of view.
    pub(crate) fn map(&self) -> &DefaultMap {
        &self.map
    }

    /// Returns the seed of the weather: the wind of any round is
    /// `wind_at(seed, round)`, so it is known in advance.
    pub(crate) fn weather_seed(&self) -> Seed {
        self.weather_seed
    }

    /// Returns the cells of every island, grouped by island.
    ///
    /// Computed once from the map when the world is built.
    pub(crate) fn islands(&self) -> &HashMap<IslandId, Vec<Cell>> {
        &self.islands
    }

    /// Checks the public roster, not the current visibility of a ship.
    pub(crate) fn contains_ship(&self, id: ShipId) -> bool {
        self.roster.contains(&id)
    }

    // TODO: Add from_welcome(Welcome) when the official message is available.
}

/// Builds the [`StaticWorld`] from a `Welcome` message.
///
/// Temporary: `Welcome` is the mock type of `mock_messages_crate`, to
/// be replaced by the official message.
pub(crate) fn adapt_welcome(welcome: Welcome) -> StaticWorld {
    StaticWorld::new(
        welcome.ship,
        welcome.roster,
        welcome.params,
        welcome.map,
        welcome.weather_seed,
    )
}

/// Converts official round events and delivered messages into
/// internal observations consumed by the Ship subsystems.
///
/// Events that cannot be translated into meaningful observations
/// are skipped. Delivered messages retain their original round.
pub(crate) fn adapt_round_result(
    round: Round,
    events: Vec<Event>,
    inbox: Vec<Delivered>,
    my_id: ShipId,
) -> Vec<Observation> {
    let mut observations: Vec<Observation> = events
        .into_iter()
        .filter_map(|event| adapt_event(event, round, my_id))
        .collect();

    observations.extend(inbox.into_iter().map(|message| Observation {
        round: message.round,
        observation_event: ObservationEvent::Communication(CommunicationEvent::MessageReceived {
            sender: message.from,
            receiver: my_id,
            content: message.text,
            clues: message.clues,
            round: message.round,
        }),
    }));

    observations
}

/// Collects islands visible from the ship or its ally.
fn collect_visible_islands(world: &StaticWorld, position: Cell, ally_position: Option<Cell>) -> Vec<IslandId> {
    let mut islands = BTreeSet::new();
    let range = world.params().vision_range;

    for origin in std::iter::once(position).chain(ally_position) {
        for cell in origin.disc(range) {
            if let Some(Terrain::Island(id)) = world.map().terrain(cell) {
                if visible(world.map(), origin, cell, range) {
                    islands.insert(id);
                }
            }
        }
    }

    islands.into_iter().collect()
}

/// Converts an official ship view into the internal world model.
/// Returns None if the ship has sunk.
/// Mooring identity and island visibility must be resolved separately.
/// Converts an official ship view into the internal round snapshot.
/// Returns None if the ship has sunk.
pub(crate) fn adapt_round_open(
    round: Round,
    deadline_ms: u32,
    view: views::ShipView,
    world: &StaticWorld,
    known_mooring: Option<IslandId>,
) -> Option<GameSnapshot> {
    let ShipStatus::Afloat {
        position,
        hull,
        moored,
        ally,
        owned_clues,
    } = view.ship_status
    else {
        return None;
    };

    let ally_position = ally.and_then(|id| *view.ship_position.get(id));

    let visible_islands = collect_visible_islands(world, position, ally_position);

    let visible_ships = view
        .ship_position
        .iter()
        .filter_map(|(id, cell)| {
            if id == world.id() {
                return None;
            }

            (*cell).map(|position| SeenShip { id, position })
        })
        .collect();

    let me = OwnState {
        position,
        hull,
        ally,
        moored,
        moored_at: if moored { known_mooring } else { None },
        owned_clues,
    };

    Some(GameSnapshot::new(
        round,
        deadline_ms,
        me,
        visible_ships,
        visible_islands,
        wind_at(world.weather_seed(), round),
    ))
}

/// Converts an official protocol event into an internal observation.
///
/// Assumes that the Admiralty has already filtered events according
/// to the receiving ship's visibility and information permissions.
fn adapt_event(event: views::Event, round: Round, my_id: ShipId) -> Option<Observation> {
    let observation_event = match event {
        // Diplomacy
        views::Event::AllianceFormed { proposer, accepter } => {
            ObservationEvent::Diplomacy(DiplomacyEvent::AllianceFormed {
                first: proposer,
                second: accepter,
            })
        }

        views::Event::AllianceBroken { by, with } => ObservationEvent::Diplomacy(DiplomacyEvent::AllianceBroken {
            first: by,
            second: with,
        }),

        // Treasure
        views::Event::Declared { ship, cell } => ObservationEvent::Treasure(TreasureEvent::Declared {
            declaring_ship: ship,
            declared_cell: cell,
        }),

        // Combat
        views::Event::Sunk { ship, by } => {
            let cause = match by {
                Some(attacker) => CauseOfSinking::Bombardment { attacker },
                None => CauseOfSinking::RockStruck,
            };

            ObservationEvent::Combat(CombatEvent::Sunk { ship, cause })
        }

        views::Event::Fired { by, target } => {
            if target == my_id {
                ObservationEvent::Combat(CombatEvent::ShotAtUs { attacker: by })
            } else if by != my_id {
                ObservationEvent::Combat(CombatEvent::BombardmentObserved {
                    attacker: by,
                    victim: target,
                    outcome: ObservedResult::Unknown,
                })
            } else {
                // Our own shot is handled by Hit or Missed.
                return None;
            }
        }

        views::Event::Hit { target, hull_left } => {
            let outcome = if hull_left == 0 {
                ShotOutcome::Kill
            } else {
                ShotOutcome::Hit {
                    enemy_hull_hp: hull_left,
                }
            };

            ObservationEvent::Combat(CombatEvent::ShotResult { target, outcome })
        }

        views::Event::Missed { target } => ObservationEvent::Combat(CombatEvent::ShotResult {
            target,
            outcome: ShotOutcome::Miss,
        }),

        views::Event::Inherited { from, clues } => ObservationEvent::Combat(CombatEvent::CluesInheritedThroughKill {
            from,
            clues: clues.into_iter().collect(),
        }),

        // Navigation
        views::Event::StruckRock { ship } => {
            ObservationEvent::Navigation(NavigationEvent::RockStruck { ship, sunk: None })
        }

        // Island services
        views::Event::Moored { island } => ObservationEvent::Island(IslandEvent::Moored { ship: my_id, island }),

        views::Event::Repaired { island, hull } => {
            ObservationEvent::Island(IslandEvent::RepairService { island, hull })
        }

        views::Event::Visitors { island, visits } => {
            ObservationEvent::Island(IslandEvent::HistoryService { island, visits })
        }

        views::Event::Answered { island, answer } => {
            let island_event = match answer {
                IslandResponse::Respond(clue) => IslandEvent::ClueReceived { island, clue },

                IslandResponse::Refused => IslandEvent::ClueRefused { island },

                IslandResponse::Wait(rounds) => IslandEvent::WaitingForClue { island, rounds },

                IslandResponse::NothingMore => IslandEvent::IslandOffersNothingMore { island },

                _ => return None,
            };

            ObservationEvent::Island(island_event)
        }
    };

    Some(Observation {
        round,
        observation_event,
    })
}

/// Information currently visible to our Ship in a single round.
/// Past observations belong in `ShipMemory`, not here.
#[derive(Debug)]
pub(crate) struct GameSnapshot {
    round: Round,
    deadline_ms: u32,
    me: OwnState,
    visible_ships: Vec<SeenShip>,
    visible_islands: Vec<IslandId>,
    wind: Direction,
}

impl GameSnapshot {
    /// Constructs a snapshot from already extracted round data.
    pub(crate) fn new(
        round: Round,
        deadline_ms: u32,
        me: OwnState,
        visible_ships: Vec<SeenShip>,
        visible_islands: Vec<IslandId>,
        wind: Direction,
    ) -> Self {
        Self {
            round,
            deadline_ms,
            me,
            visible_ships,
            visible_islands,
            wind,
        }
    }

    /// Returns the round being played.
    pub(crate) fn round(&self) -> Round {
        self.round
    }

    /// Returns the time left to submit an action, in milliseconds from
    /// when `RoundOpen` was received.
    pub(crate) fn deadline_ms(&self) -> u32 {
        self.deadline_ms
    }

    /// Returns the state of our own Ship.
    pub(crate) fn me(&self) -> &OwnState {
        &self.me
    }

    /// Returns the ships in sight this round, with their cells.
    pub(crate) fn visible_ships(&self) -> &[SeenShip] {
        &self.visible_ships
    }

    /// Returns the islands in sight this round.
    pub(crate) fn visible_islands(&self) -> &[IslandId] {
        &self.visible_islands
    }

    /// Returns the direction the wind blows towards in this round.
    pub(crate) fn wind(&self) -> Direction {
        self.wind
    }

    /// Returns only ships visible in this snapshot (not last-seen ships).
    pub(crate) fn visible_ship(&self, id: ShipId) -> Option<&SeenShip> {
        self.visible_ships.iter().find(|ship| ship.id == id)
    }

    /// Whether ship `id` is in sight this round.
    pub(crate) fn is_ship_visible(&self, id: ShipId) -> bool {
        self.visible_ship(id).is_some()
    }

    /// Whether island `id` is in sight this round.
    pub(crate) fn is_island_visible(&self, id: IslandId) -> bool {
        self.visible_islands.contains(&id)
    }
}

/// Current known state of our own Ship.
#[derive(Debug)]
pub(crate) struct OwnState {
    position: Cell,
    hull: u32,
    ally: Option<ShipId>,
    moored: bool,
    moored_at: Option<IslandId>,
    owned_clues: BTreeSet<Clue>,
}

impl OwnState {
    /// Returns the cell our Ship is in.
    pub(crate) fn position(&self) -> Cell {
        self.position
    }

    /// Returns the hull points left; the Ship sinks at zero.
    pub(crate) fn hull(&self) -> u32 {
        self.hull
    }

    /// Returns our current ally, if any.
    pub(crate) fn ally(&self) -> Option<ShipId> {
        self.ally
    }

    /// Returns the island our Ship is moored at, if any.
    pub(crate) fn moored_at(&self) -> Option<IslandId> {
        self.moored_at
    }

    /// Returns the clues currently held by our ship.
    pub(crate) fn owned_clues(&self) -> &BTreeSet<Clue> {
        &self.owned_clues
    }

    pub(crate) fn is_moored(&self) -> bool {
        self.moored
    }
}

/// An opponent visible in the current round.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SeenShip {
    id: ShipId,
    position: Cell,
}

impl SeenShip {
    /// Returns the id of the ship.
    pub(crate) fn id(&self) -> ShipId {
        self.id
    }

    /// Returns the cell the ship was seen in this round.
    pub(crate) fn position(&self) -> Cell {
        self.position
    }
}

/// Something the Ship learned, with the round it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Observation {
    pub(crate) round: Round,
    pub(crate) observation_event: ObservationEvent,
}

/// What an observation is about, grouped by subject.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ObservationEvent {
    Diplomacy(DiplomacyEvent),
    Combat(CombatEvent),
    Navigation(NavigationEvent),
    Island(IslandEvent),
    Treasure(TreasureEvent),
    System(SystemEvent),
    Communication(CommunicationEvent),
    /// An event the adapter could not classify.
    Unknown,
}

/// Events about the game itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SystemEvent {
    /// Our last action was rejected; the reason is not carried.
    ActionRejected { reason: views::Rejection },
    /// The game is over for our Ship.
    GameOver,
}

/// Messages from other ships.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CommunicationEvent {
    /// A letter relayed to us. Its text and Clues may be lies.
    MessageReceived {
        sender: ShipId,
        receiver: ShipId,
        content: String,
        clues: Vec<Clue>,
        round: Round,
    },
}

/// Events at the islands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IslandEvent {
    /// `ship` moored at `island`.
    Moored { ship: ShipId, island: IslandId },
    /// `ship` left the berth at `island`.
    Unmoored { ship: ShipId, island: IslandId },
    /// The island answered `AskClue` with a Clue.
    ClueReceived { island: IslandId, clue: Clue },
    /// The island refused to answer this time.
    ClueRefused { island: IslandId },
    /// The island asks us to wait `rounds` more rounds.
    WaitingForClue { rounds: u32, island: IslandId },
    /// The island has nothing more to give us: we hold its full Clue.
    IslandOffersNothingMore { island: IslandId },
    /// The island's repair service answered.
    RepairService { island: IslandId, hull: u32 },
    /// The island's history service answered.
    HistoryService {
        island: IslandId,
        visits: BTreeMap<ShipId, Vec<Round>>,
    },
}

/// Events about the Treasure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TreasureEvent {
    /// A ship declared the Treasure in `declared_cell`.
    Declared {
        declaring_ship: ShipId,
        declared_cell: Cell,
    },
    /// The game was won by a correct declaration.
    TreasureFound { winner: ShipId, treasure_at: Cell },
}

/// Movements and rocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NavigationEvent {
    /// `ship` moved.
    Moved {
        ship: ShipId,
        from: Option<Cell>,
        to: Option<Cell>,
    },
    /// `ship` struck a rock; `sunk` if it sank there.
    RockStruck { ship: ShipId, sunk: Option<bool> },
}

/// Alliances between ships.
#[expect(clippy::enum_variant_names)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DiplomacyEvent {
    AllianceProposed { from: ShipId, to: ShipId },
    AllianceFormed { first: ShipId, second: ShipId },
    AllianceBroken { first: ShipId, second: ShipId },
}

/// Bombardments, sinkings and inherited Clues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CombatEvent {
    /// `attacker` bombarded us.
    ShotAtUs { attacker: ShipId },
    /// The result of our bombardment of `target`.
    ShotResult { target: ShipId, outcome: ShotOutcome },
    /// A bombardment between other ships, seen by us.
    BombardmentObserved {
        attacker: ShipId,
        victim: ShipId,
        outcome: ObservedResult,
    },
    /// `ship` sank.
    Sunk { ship: ShipId, cause: CauseOfSinking },
    /// Clues we inherited by sinking `from`.
    CluesInheritedThroughKill { from: ShipId, clues: Vec<Clue> },
}

/// What we could tell of a bombardment we watched.
#[derive(Debug, Clone, PartialEq, Eq, Copy)]
pub(crate) enum ObservedResult {
    Killed,
    Alive,
    Unknown,
}

/// What our bombardment did.
#[derive(Debug, Clone, PartialEq, Eq, Copy)]
pub(crate) enum ShotOutcome {
    Miss,
    /// Hit; `enemy_hull_hp` is the target's hull left.
    Hit {
        enemy_hull_hp: u32,
    },
    Kill,
}

/// Why a ship sank.
#[derive(Debug, Clone, PartialEq, Eq, Copy)]
pub(crate) enum CauseOfSinking {
    Bombardment { attacker: ShipId },
    RockStruck,
    Unknown,
}

// TODO: Add the adapters when RoundOpen, ShipView and Event are available.

/// Test-only helpers, also usable by unit tests in other Ship modules.
#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// Creates `GameSnapshot` values without requiring protocol messages.
    pub(crate) struct SnapshotBuilder {
        round: Round,
        deadline_ms: u32,
        me: OwnState,
        visible_ships: Vec<SeenShip>,
        visible_islands: Vec<IslandId>,
        wind: Direction,
    }

    impl Default for SnapshotBuilder {
        fn default() -> Self {
            // Test values only: do not use these as game-rule defaults.
            Self {
                round: 1,
                deadline_ms: 500,
                me: OwnState {
                    position: Cell { q: 0, r: 0 },
                    hull: 6,
                    ally: None,
                    moored: false,
                    moored_at: None,
                    owned_clues: Default::default(),
                },
                visible_ships: Vec::new(),
                visible_islands: Vec::new(),
                wind: Direction::West,
            }
        }
    }

    impl SnapshotBuilder {
        pub(crate) fn new() -> Self {
            Self::default()
        }

        pub(crate) fn round(mut self, round: Round) -> Self {
            self.round = round;
            self
        }

        pub(crate) fn deadline_ms(mut self, deadline_ms: u32) -> Self {
            self.deadline_ms = deadline_ms;
            self
        }

        pub(crate) fn hull(mut self, hull: u32) -> Self {
            self.me.hull = hull;
            self
        }

        pub(crate) fn my_position(mut self, position: Cell) -> Self {
            self.me.position = position;
            self
        }

        pub(crate) fn ally(mut self, ally: Option<ShipId>) -> Self {
            self.me.ally = ally;
            self
        }

        pub(crate) fn moored_at(mut self, island: Option<IslandId>) -> Self {
            self.me.moored = island.is_some();
            self.me.moored_at = island;
            self
        }

        pub(crate) fn wind(mut self, wind: Direction) -> Self {
            self.wind = wind;
            self
        }

        pub(crate) fn add_visible_ship(mut self, id: ShipId, position: Cell) -> Self {
            self.visible_ships.push(SeenShip { id, position });
            self
        }

        pub(crate) fn add_visible_island(mut self, id: IslandId) -> Self {
            self.visible_islands.push(id);
            self
        }

        pub(crate) fn build(self) -> GameSnapshot {
            GameSnapshot::new(
                self.round,
                self.deadline_ms,
                self.me,
                self.visible_ships,
                self.visible_islands,
                self.wind,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::SnapshotBuilder;
    use super::*;
    use geometry::{Map, Terrain};

    /// Small map with clear water, used by `StaticWorld` tests.
    fn test_map() -> DefaultMap {
        let origin = Cell { q: 0, r: 0 };
        DefaultMap::try_new(1, origin.disc(1).map(|cell| (cell, Terrain::Clear))).expect("the test map must be valid")
    }

    fn test_world() -> StaticWorld {
        StaticWorld::new(
            ShipId(2),
            vec![ShipId(1), ShipId(2), ShipId(3)],
            Params::default(),
            test_map(),
            1234,
        )
    }

    /// Explicit constructor fixture, independent from `SnapshotBuilder`.
    fn fixture(round: Round, visible_ships: Vec<SeenShip>, visible_islands: Vec<IslandId>) -> GameSnapshot {
        GameSnapshot::new(
            round,
            1500,
            OwnState {
                position: Cell { q: 0, r: 0 },
                hull: 100,
                ally: None,
                moored: false,
                moored_at: None,
                owned_clues: Default::default(),
            },
            visible_ships,
            visible_islands,
            Direction::East,
        )
    }

    #[test]
    fn static_world_initialization() {
        let world = test_world();

        assert_eq!(world.id(), ShipId(2));
        assert_eq!(world.roster(), &[ShipId(1), ShipId(2), ShipId(3)]);
        assert_eq!(world.weather_seed(), 1234);
        assert_eq!(world.map().radius(), 1);
        assert_eq!(world.map().terrain(Cell { q: 0, r: 0 }), Some(Terrain::Clear));
        // Params is accessed through a shared reference, without copying it.
        let _: &Params = world.params();
    }

    #[test]
    fn contains_ship_works() {
        let world = test_world();

        assert!(world.contains_ship(ShipId(1)));
        assert!(world.contains_ship(ShipId(2)));
        assert!(!world.contains_ship(ShipId(99)));
    }

    #[test]
    fn test_snapshot_creation() {
        let ships = vec![SeenShip {
            id: ShipId(2),
            position: Cell { q: 3, r: -1 },
        }];
        let islands = vec![IslandId(1), IslandId(4)];
        let snapshot = fixture(10, ships, islands);

        assert_eq!(snapshot.round(), 10);
        assert_eq!(snapshot.deadline_ms(), 1500);
        assert_eq!(snapshot.wind(), Direction::East);
        assert_eq!(snapshot.me().position(), Cell { q: 0, r: 0 });
        assert_eq!(snapshot.me().hull(), 100);
        assert_eq!(snapshot.me().ally(), None);
        assert_eq!(snapshot.me().moored_at(), None);
        assert_eq!(snapshot.visible_ships().len(), 1);
        assert_eq!(snapshot.visible_islands(), &[IslandId(1), IslandId(4)]);
    }

    #[test]
    fn test_ship_visibility() {
        let ships = vec![
            SeenShip {
                id: ShipId(2),
                position: Cell { q: 1, r: 0 },
            },
            SeenShip {
                id: ShipId(3),
                position: Cell { q: -2, r: 1 },
            },
        ];
        let snapshot = fixture(10, ships, vec![]);

        assert!(snapshot.is_ship_visible(ShipId(2)));
        assert_eq!(
            snapshot.visible_ship(ShipId(3)).map(SeenShip::position),
            Some(Cell { q: -2, r: 1 })
        );
        assert!(!snapshot.is_ship_visible(ShipId(5)));
        assert!(snapshot.visible_ship(ShipId(5)).is_none());
    }

    #[test]
    fn test_empty_visibility() {
        let snapshot = fixture(10, vec![], vec![]);

        assert!(snapshot.visible_ships().is_empty());
        assert!(snapshot.visible_islands().is_empty());
        assert!(snapshot.visible_ship(ShipId(2)).is_none());
        assert!(!snapshot.is_ship_visible(ShipId(2)));
        assert!(!snapshot.is_island_visible(IslandId(1)));
    }

    #[test]
    fn test_island_visibility() {
        let snapshot = fixture(10, vec![], vec![IslandId(1), IslandId(3)]);

        assert!(snapshot.is_island_visible(IslandId(1)));
        assert!(snapshot.is_island_visible(IslandId(3)));
        assert!(!snapshot.is_island_visible(IslandId(4)));
    }

    #[test]
    fn test_snapshot_independence() {
        let round_10 = fixture(
            10,
            vec![SeenShip {
                id: ShipId(3),
                position: Cell { q: 2, r: -1 },
            }],
            vec![],
        );
        let round_11 = fixture(11, vec![], vec![]);

        assert!(round_10.is_ship_visible(ShipId(3)));
        assert!(!round_11.is_ship_visible(ShipId(3)));
        assert_eq!(round_10.round(), 10);
        assert_eq!(round_11.round(), 11);
    }

    #[test]
    fn test_snapshot_builder() {
        let snapshot = SnapshotBuilder::new()
            .round(10)
            .hull(3)
            .my_position(Cell { q: 2, r: -1 })
            .add_visible_ship(ShipId(2), Cell { q: 3, r: -1 })
            .add_visible_island(IslandId(1))
            .build();

        assert_eq!(snapshot.round(), 10);
        assert_eq!(snapshot.me().hull(), 3);
        assert_eq!(snapshot.me().position(), Cell { q: 2, r: -1 });
        assert!(snapshot.is_ship_visible(ShipId(2)));
        assert!(snapshot.is_island_visible(IslandId(1)));
    }

    #[test]
    fn test_builder_full_configuration() {
        let snapshot = SnapshotBuilder::new()
            .round(15)
            .deadline_ms(1200)
            .hull(4)
            .my_position(Cell { q: 2, r: -1 })
            .ally(Some(ShipId(3)))
            .moored_at(Some(IslandId(2)))
            .wind(Direction::East)
            .add_visible_ship(ShipId(4), Cell { q: 3, r: -1 })
            .add_visible_island(IslandId(2))
            .build();

        assert_eq!(snapshot.round(), 15);
        assert_eq!(snapshot.deadline_ms(), 1200);
        assert_eq!(snapshot.wind(), Direction::East);
        assert_eq!(snapshot.me().hull(), 4);
        assert_eq!(snapshot.me().position(), Cell { q: 2, r: -1 });
        assert_eq!(snapshot.me().ally(), Some(ShipId(3)));
        assert_eq!(snapshot.me().moored_at(), Some(IslandId(2)));

        let enemy = snapshot
            .visible_ship(ShipId(4))
            .expect("Ship 4 should be visible in this test");
        assert_eq!(enemy.id(), ShipId(4));
        assert_eq!(enemy.position(), Cell { q: 3, r: -1 });
        assert!(snapshot.is_island_visible(IslandId(2)));
    }

    #[test]
    fn test_builder_defaults() {
        let snapshot = SnapshotBuilder::default().build();

        assert_eq!(snapshot.round(), 1);
        assert_eq!(snapshot.deadline_ms(), 500);
        assert_eq!(snapshot.wind(), Direction::West);
        assert_eq!(snapshot.me().position(), Cell { q: 0, r: 0 });
        assert_eq!(snapshot.me().hull(), 6);
        assert_eq!(snapshot.me().ally(), None);
        assert_eq!(snapshot.me().moored_at(), None);
        assert!(snapshot.visible_ships().is_empty());
        assert!(snapshot.visible_islands().is_empty());
    }

    #[test]
    fn test_builder_multiple_visible_entities() {
        let snapshot = SnapshotBuilder::new()
            .add_visible_ship(ShipId(2), Cell { q: 1, r: 0 })
            .add_visible_ship(ShipId(3), Cell { q: 0, r: 1 })
            .add_visible_island(IslandId(1))
            .add_visible_island(IslandId(2))
            .build();

        assert_eq!(snapshot.visible_ships().len(), 2);
        assert_eq!(snapshot.visible_islands(), &[IslandId(1), IslandId(2)]);
        assert_eq!(
            snapshot.visible_ship(ShipId(2)).map(SeenShip::position),
            Some(Cell { q: 1, r: 0 })
        );
        assert_eq!(
            snapshot.visible_ship(ShipId(3)).map(SeenShip::position),
            Some(Cell { q: 0, r: 1 })
        );
    }

    #[test]
    fn observation_contains_correct_event() {
        let obs = Observation {
            round: 10,
            observation_event: ObservationEvent::System(SystemEvent::ActionRejected {
                reason: views::Rejection::NotANeighbour,
            }),
        };

        assert_eq!(obs.round, 10);

        assert!(matches!(
            obs.observation_event,
            ObservationEvent::System(SystemEvent::ActionRejected {
                reason: views::Rejection::NotANeighbour,
            })
        ));
    }

    #[test]
    fn observation_clone_preserves_data() {
        let obs = Observation {
            round: 15,
            observation_event: ObservationEvent::System(SystemEvent::GameOver),
        };

        let cloned = obs.clone();

        assert_eq!(obs, cloned);
    }

    #[test]
    fn same_event_at_different_rounds() {
        let obs1 = Observation {
            round: 10,
            observation_event: ObservationEvent::Unknown,
        };

        let obs2 = Observation {
            round: 11,
            observation_event: ObservationEvent::Unknown,
        };

        assert_ne!(obs1, obs2);
    }

    #[test]
    fn adapter_combat_events() {
        let me = ShipId(1);
        let enemy = ShipId(2);
        let other = ShipId(3);

        let cases = [
            (
                Event::Fired { by: enemy, target: me },
                CombatEvent::ShotAtUs { attacker: enemy },
            ),
            (
                Event::Fired {
                    by: enemy,
                    target: other,
                },
                CombatEvent::BombardmentObserved {
                    attacker: enemy,
                    victim: other,
                    outcome: ObservedResult::Unknown,
                },
            ),
            (
                Event::Hit {
                    target: enemy,
                    hull_left: 3,
                },
                CombatEvent::ShotResult {
                    target: enemy,
                    outcome: ShotOutcome::Hit { enemy_hull_hp: 3 },
                },
            ),
            (
                Event::Hit {
                    target: enemy,
                    hull_left: 0,
                },
                CombatEvent::ShotResult {
                    target: enemy,
                    outcome: ShotOutcome::Kill,
                },
            ),
            (
                Event::Missed { target: enemy },
                CombatEvent::ShotResult {
                    target: enemy,
                    outcome: ShotOutcome::Miss,
                },
            ),
            (
                Event::Sunk { ship: enemy, by: None },
                CombatEvent::Sunk {
                    ship: enemy,
                    cause: CauseOfSinking::RockStruck,
                },
            ),
            (
                Event::Sunk {
                    ship: enemy,
                    by: Some(me),
                },
                CombatEvent::Sunk {
                    ship: enemy,
                    cause: CauseOfSinking::Bombardment { attacker: me },
                },
            ),
        ];

        for (event, expected) in cases {
            let obs = adapt_event(event, 10, me).unwrap();

            assert_eq!(obs.round, 10);
            assert_eq!(obs.observation_event, ObservationEvent::Combat(expected));
        }

        // Our own Fired event must not duplicate Hit/Missed.
        assert!(adapt_event(Event::Fired { by: me, target: enemy }, 10, me,).is_none());
    }
    #[test]
    fn adapter_island_responses() {
        let me = ShipId(1);
        let island = IslandId(1);

        let clue = Clue::Within {
            centre: Cell { q: 0, r: 0 },
            radius: 2,
        };

        let cases = [
            (
                IslandResponse::Respond(clue),
                IslandEvent::ClueReceived { island, clue },
            ),
            (IslandResponse::Refused, IslandEvent::ClueRefused { island }),
            (
                IslandResponse::Wait(3),
                IslandEvent::WaitingForClue { rounds: 3, island },
            ),
            (
                IslandResponse::NothingMore,
                IslandEvent::IslandOffersNothingMore { island },
            ),
        ];

        for (answer, expected) in cases {
            let obs = adapt_event(Event::Answered { island, answer }, 10, me).unwrap();

            assert_eq!(obs.round, 10);
            assert_eq!(obs.observation_event, ObservationEvent::Island(expected));
        }
    }
    #[test]
    fn adapter_rock_collision_does_not_assume_sinking() {
        let ship = ShipId(2);

        let obs = adapt_event(Event::StruckRock { ship }, 10, ShipId(1)).unwrap();

        assert_eq!(
            obs.observation_event,
            ObservationEvent::Navigation(NavigationEvent::RockStruck { ship, sunk: None },)
        );
    }

    #[test]
    fn adapter_preserves_delivered_message_round() {
        let me = ShipId(1);
        let sender = ShipId(2);

        let inbox = vec![Delivered {
            round: 3,
            from: sender,
            clues: Vec::new(),
            text: String::from("Alliance?"),
        }];

        let observations = adapt_round_result(5, vec![Event::Moored { island: IslandId(1) }], inbox, me);

        assert_eq!(observations.len(), 2);

        assert_eq!(observations[0].round, 5);
        assert_eq!(
            observations[0].observation_event,
            ObservationEvent::Island(IslandEvent::Moored {
                ship: me,
                island: IslandId(1),
            })
        );

        assert_eq!(observations[1].round, 3);

        assert_eq!(
            observations[1].observation_event,
            ObservationEvent::Communication(CommunicationEvent::MessageReceived {
                sender,
                receiver: me,
                content: String::from("Alliance?"),
                clues: Vec::new(),
                round: 3,
            },)
        );
    }
}
#[cfg(test)]
#[path = "agent_channel_tests.rs"]
mod agent_channel_tests;
