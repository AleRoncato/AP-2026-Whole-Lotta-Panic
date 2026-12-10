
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
