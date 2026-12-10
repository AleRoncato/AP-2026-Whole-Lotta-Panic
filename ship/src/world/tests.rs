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

    let observations = adapt_round_result(5, vec![Event::Moored { island: IslandId(1) }], inbox, None, me);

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

#[test]
fn adapter_round_result_preserves_rejection() {
    let me = ShipId(1);
    let reason = views::Rejection::NotANeighbour;

    let observations = adapt_round_result(5, Vec::new(), Vec::new(), Some(reason), me);

    assert_eq!(observations.len(), 1);
    assert_eq!(observations[0].round, 5);

    assert_eq!(
        observations[0].observation_event,
        ObservationEvent::System(SystemEvent::ActionRejected { reason })
    );
}
