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

/// Test-only helpers, also usable by unit tests in other Ship modules.
#[cfg(test)]
pub(crate) mod test_support;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod agent_channel_tests;
