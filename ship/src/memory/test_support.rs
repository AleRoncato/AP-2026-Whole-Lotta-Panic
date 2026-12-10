use super::*;
use crate::world::CauseOfSinking;
use crate::world::test_support::SnapshotBuilder;
use views::Rejection;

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
    let rejected = ObservationEvent::System(SystemEvent::ActionRejected {
        reason: Rejection::OutOfRange,
    });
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
            sunk: Some(true),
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
            sunk: Some(false),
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

#[test]
fn action_history_initially_empty() {
    let memory = ShipMemory::new();

    assert!(memory.action_history().is_empty());
    assert!(memory.last_action().is_none());
}

#[test]
fn record_action_stores_action() {
    let mut memory = ShipMemory::new();

    memory.record_action(1, Action::Hold);

    assert_eq!(memory.action_history().len(), 1);
    assert_eq!(*memory.action_history()[0].value(), Action::Hold);
    assert_eq!(memory.action_history()[0].round(), 1);
}

#[test]
fn action_history_preserves_order() {
    let mut memory = ShipMemory::new();

    memory.record_action(1, Action::Hold);
    memory.record_action(2, Action::Moor { island: IslandId(1) });
    memory.record_action(3, Action::AskClue);
    memory.record_action(4, Action::Bombard { target: ShipId(2) });

    let history = memory.action_history();

    assert_eq!(history.len(), 4);

    assert_eq!(
        history,
        &[
            Observed::new(Action::Hold, 1),
            Observed::new(Action::Moor { island: IslandId(1) }, 2),
            Observed::new(Action::AskClue, 3),
            Observed::new(Action::Bombard { target: ShipId(2) }, 4),
        ]
    );
}

#[test]
fn last_action_returns_latest() {
    let mut memory = ShipMemory::new();

    memory.record_action(1, Action::Hold);
    memory.record_action(2, Action::AskClue);
    memory.record_action(3, Action::Declare);

    assert_eq!(memory.last_action(), Some(&Observed::new(Action::Declare, 3)));
}

#[test]
fn action_history_handles_missing_rounds() {
    let mut memory = ShipMemory::new();

    memory.record_action(1, Action::Hold);
    memory.record_action(4, Action::Declare);

    assert_eq!(memory.action_history().len(), 2);
    assert_eq!(memory.action_history()[1].round(), 4);
}

#[test]
fn record_action_preserves_other_memory_fields() {
    let mut memory = ShipMemory::new();

    memory.set_target(ShipId(2));

    let expectation = Expectation::new(1, ExpectationKind::Bombard { ship_id: ShipId(2) });

    memory.record_expectation(expectation);
    memory.record_action(1, Action::Hold);

    assert_eq!(memory.target(), Some(ShipId(2)));
    assert_eq!(memory.pending_expectation(), Some(&expectation));
}

#[test]
fn test_new_alliance_state() {
    let alleanza = AllianceState::new();
    assert_eq!(alleanza.ally, None);
    assert!(alleanza.incoming_proposals.is_empty());
    assert_eq!(alleanza.outgoing_proposal, None);
    // ally test
    assert!(!alleanza.has_ally());
    //get ally test
    assert_eq!(alleanza.get_ally(), None);
}

#[test]
fn test_receive_proposal() {
    let mut alleanza = AllianceState::new();
    alleanza.receive_proposal(ShipId(2));
    alleanza.receive_proposal(ShipId(3));

    assert_eq!(alleanza.incoming_proposals.len(), 2);

    assert!(alleanza.has_incoming_proposal(ShipId(2)));
    assert!(alleanza.has_incoming_proposal(ShipId(3)));
    assert!(!alleanza.has_ally());
}
#[test]
fn test_duplicate_proposal() {
    let mut alleanza = AllianceState::new();
    alleanza.receive_proposal(ShipId(2));
    alleanza.receive_proposal(ShipId(2));

    assert_eq!(alleanza.incoming_proposals.len(), 1);
    assert!(alleanza.has_incoming_proposal(ShipId(2)));

    assert!(!alleanza.has_ally());
}
#[test]
fn test_outgoing_proposal() {
    let mut alleanza = AllianceState::new();
    alleanza.set_outgoing_proposal(ShipId(2));

    assert_eq!(alleanza.outgoing_proposal, Some(ShipId(2)));

    alleanza.set_outgoing_proposal(ShipId(3));

    assert_eq!(alleanza.outgoing_proposal, Some(ShipId(3)));
}
#[test]
fn test_form_alliance() {
    let mut alleanza = AllianceState::new();

    alleanza.receive_proposal(ShipId(2));
    alleanza.receive_proposal(ShipId(3));
    alleanza.set_outgoing_proposal(ShipId(2));

    alleanza.form_alliance(ShipId(2));

    // assert di testing
    assert!(alleanza.has_ally());
    assert_eq!(alleanza.get_ally(), Some(ShipId(2)));
    assert_eq!(alleanza.outgoing_proposal, None);

    assert!(!alleanza.has_incoming_proposal(ShipId(2)));
    assert!(alleanza.has_incoming_proposal(ShipId(3)));

    assert_eq!(alleanza.incoming_proposals.len(), 1);
}

// che dolore
#[test]
fn test_break_alliance() {
    let mut alleanza = AllianceState::new();

    alleanza.receive_proposal(ShipId(2));

    alleanza.form_alliance(ShipId(2));

    assert!(alleanza.has_ally());
    assert_eq!(alleanza.get_ally(), Some(ShipId(2)));

    alleanza.break_alliance();

    assert!(!alleanza.has_ally());
    assert_eq!(alleanza.get_ally(), None);
}
#[test]
fn test_remove_proposal() {
    let mut alleanza = AllianceState::new();

    alleanza.receive_proposal(ShipId(2));
    alleanza.receive_proposal(ShipId(3));

    alleanza.remove_proposal(ShipId(2));

    assert!(!alleanza.has_incoming_proposal(ShipId(2)));
    assert!(alleanza.has_incoming_proposal(ShipId(3)));

    assert_eq!(alleanza.incoming_proposals.len(), 1);
}

#[test]
fn remove_sunk_ship_clears_related_proposals() {
    let mut state = AllianceState::new();

    state.receive_proposal(ShipId(2));
    state.receive_proposal(ShipId(3));
    state.set_outgoing_proposal(ShipId(2));

    state.remove_sunk_ship(ShipId(2));

    assert!(!state.has_incoming_proposal(ShipId(2)));
    assert!(state.has_incoming_proposal(ShipId(3)));
    assert_eq!(state.outgoing_proposal(), None);
}

#[test]
fn remove_sunk_ship_preserves_unrelated_state() {
    let mut state = AllianceState::new();

    state.receive_proposal(ShipId(2));
    state.set_outgoing_proposal(ShipId(3));

    let previous = state.clone();

    state.remove_sunk_ship(ShipId(4));

    assert_eq!(state, previous);
}

#[test]
fn remove_sunk_ship_clears_ally() {
    let mut state = AllianceState::new();

    state.form_alliance(ShipId(2));
    state.receive_proposal(ShipId(3));

    state.remove_sunk_ship(ShipId(2));

    assert_eq!(state.get_ally(), None);
    assert!(state.has_incoming_proposal(ShipId(3)));
}

#[test]
fn update_alliance_state_records_proposals() {
    let mut memory = ShipMemory::new();
    let snapshot = make_snapshot(2, 6);

    let observations = [
        observation(
            1,
            ObservationEvent::Diplomacy(DiplomacyEvent::AllianceProposed {
                from: ShipId(2),
                to: ShipId(1),
            }),
        ),
        observation(
            1,
            ObservationEvent::Diplomacy(DiplomacyEvent::AllianceProposed {
                from: ShipId(1),
                to: ShipId(3),
            }),
        ),
    ];

    memory.update_alliance_state(&snapshot, &observations, ShipId(1));

    let state = memory.alliance_state();

    assert!(state.has_incoming_proposal(ShipId(2)));
    assert_eq!(state.outgoing_proposal(), Some(ShipId(3)));
    assert_eq!(state.get_ally(), None);
}

#[test]
fn update_alliance_state_forms_alliance() {
    let mut memory = ShipMemory::new();

    memory.alliance_state.receive_proposal(ShipId(2));
    memory.alliance_state.set_outgoing_proposal(ShipId(3));

    let snapshot = SnapshotBuilder::new().round(2).ally(Some(ShipId(2))).build();

    let observations = [observation(
        1,
        ObservationEvent::Diplomacy(DiplomacyEvent::AllianceFormed {
            first: ShipId(1),
            second: ShipId(2),
        }),
    )];

    memory.update_alliance_state(&snapshot, &observations, ShipId(1));

    let state = memory.alliance_state();

    assert_eq!(state.get_ally(), Some(ShipId(2)));
    assert_eq!(state.outgoing_proposal(), None);
    assert!(!state.has_incoming_proposal(ShipId(2)));
}

#[test]
fn update_alliance_state_breaks_alliance() {
    let mut memory = ShipMemory::new();

    memory.alliance_state.form_alliance(ShipId(2));

    let snapshot = make_snapshot(2, 6);

    let observations = [observation(
        1,
        ObservationEvent::Diplomacy(DiplomacyEvent::AllianceBroken {
            first: ShipId(2),
            second: ShipId(1),
        }),
    )];

    memory.update_alliance_state(&snapshot, &observations, ShipId(1));

    assert!(!memory.alliance_state().has_ally());
}

#[test]
fn update_alliance_state_removes_sunk_ship() {
    let mut memory = ShipMemory::new();

    memory.alliance_state.receive_proposal(ShipId(2));
    memory.alliance_state.receive_proposal(ShipId(3));
    memory.alliance_state.set_outgoing_proposal(ShipId(2));

    let snapshot = make_snapshot(2, 6);

    let observations = [observation(
        1,
        ObservationEvent::Combat(CombatEvent::Sunk {
            ship: ShipId(2),
            cause: CauseOfSinking::Unknown,
        }),
    )];

    // Verify integration with the complete memory update.
    let memory = update_memory(&snapshot, &observations, memory, ShipId(1));

    let state = memory.alliance_state();

    assert!(!state.has_incoming_proposal(ShipId(2)));
    assert!(state.has_incoming_proposal(ShipId(3)));
    assert_eq!(state.outgoing_proposal(), None);
}

#[test]
fn update_alliance_state_snapshot_takes_precedence() {
    let mut memory = ShipMemory::new();

    memory.alliance_state.form_alliance(ShipId(2));

    let snapshot = SnapshotBuilder::new().round(2).ally(Some(ShipId(3))).build();

    memory.update_alliance_state(&snapshot, &[], ShipId(1));

    assert_eq!(memory.alliance_state().get_ally(), Some(ShipId(3)));
}

#[test]
fn update_alliance_state_removes_allied_proposers() {
    let mut memory = ShipMemory::new();

    memory.alliance_state.receive_proposal(ShipId(2));
    memory.alliance_state.receive_proposal(ShipId(3));
    memory.alliance_state.receive_proposal(ShipId(4));

    let snapshot = make_snapshot(2, 6);

    let observations = [observation(
        1,
        ObservationEvent::Diplomacy(DiplomacyEvent::AllianceFormed {
            first: ShipId(2),
            second: ShipId(3),
        }),
    )];

    memory.update_alliance_state(&snapshot, &observations, ShipId(1));

    let state = memory.alliance_state();

    assert!(!state.has_incoming_proposal(ShipId(2)));
    assert!(!state.has_incoming_proposal(ShipId(3)));
    assert!(state.has_incoming_proposal(ShipId(4)));
}
#[test]
fn island_stats_initially_empty() {
    let memory = ShipMemory::new();

    assert!(memory.island_stats.is_empty());
    assert!(memory.island_stats(IslandId(1)).is_none());

    let stats = IslandStats::default();

    assert!(stats.last_clue().is_none());
    assert!(!stats.exhausted());
    assert!(stats.last_clue_refused().is_none());
    assert!(stats.last_waiting().is_none());
    assert!(stats.last_moor_rejected().is_none());
}
#[test]
fn island_stats_records_received_clue() {
    let mut memory = ShipMemory::new();
    let island = IslandId(1);

    let clue = Clue::Within {
        centre: Cell { q: 0, r: 0 },
        radius: 2,
    };

    let observations = [observation(
        5,
        ObservationEvent::Island(IslandEvent::ClueReceived { island, clue }),
    )];

    memory.update_island_stats(&observations);

    let stats = memory.island_stats(island).unwrap();

    assert_eq!(stats.last_clue(), Some(&Observed::new(clue, 5)));

    assert!(!stats.exhausted());
    assert!(stats.last_clue_refused().is_none());
}
#[test]
fn island_stats_records_island_responses() {
    let mut memory = ShipMemory::new();
    let island = IslandId(1);

    let observations = [
        observation(3, ObservationEvent::Island(IslandEvent::ClueRefused { island })),
        observation(
            4,
            ObservationEvent::Island(IslandEvent::WaitingForClue { island, rounds: 5 }),
        ),
        observation(
            6,
            ObservationEvent::Island(IslandEvent::IslandOffersNothingMore { island }),
        ),
    ];

    memory.update_island_stats(&observations);

    let stats = memory.island_stats(island).unwrap();

    assert_eq!(stats.last_clue_refused(), Some(3));
    assert_eq!(stats.last_waiting(), Some(&Observed::new(5, 4)));
    assert!(stats.exhausted());
    assert!(stats.last_clue().is_none());
}
#[test]
fn island_stats_keeps_islands_independent() {
    let mut memory = ShipMemory::new();

    let observations = [
        observation(
            3,
            ObservationEvent::Island(IslandEvent::IslandOffersNothingMore { island: IslandId(1) }),
        ),
        observation(
            4,
            ObservationEvent::Island(IslandEvent::WaitingForClue {
                island: IslandId(2),
                rounds: 3,
            }),
        ),
    ];

    memory.update_island_stats(&observations);

    let first = memory.island_stats(IslandId(1)).unwrap();
    let second = memory.island_stats(IslandId(2)).unwrap();

    assert!(first.exhausted());
    assert!(first.last_waiting().is_none());

    assert!(!second.exhausted());
    assert_eq!(second.last_waiting(), Some(&Observed::new(3, 4)));

    assert!(memory.island_stats(IslandId(3)).is_none());
}
#[test]
fn island_stats_ignores_old_and_duplicate_observations() {
    let mut memory = ShipMemory::new();
    let island = IslandId(1);

    let recent_clue = Clue::Within {
        centre: Cell { q: 0, r: 0 },
        radius: 1,
    };

    let old_clue = Clue::Within {
        centre: Cell { q: 0, r: 0 },
        radius: 4,
    };

    let recent = [
        observation(
            10,
            ObservationEvent::Island(IslandEvent::ClueReceived {
                island,
                clue: recent_clue,
            }),
        ),
        observation(
            10,
            ObservationEvent::Island(IslandEvent::WaitingForClue { island, rounds: 2 }),
        ),
        observation(10, ObservationEvent::Island(IslandEvent::ClueRefused { island })),
    ];

    memory.update_island_stats(&recent);

    let previous = memory.island_stats(island).unwrap().clone();

    for round in [5, 10] {
        let obsolete = [
            observation(
                round,
                ObservationEvent::Island(IslandEvent::ClueReceived { island, clue: old_clue }),
            ),
            observation(
                round,
                ObservationEvent::Island(IslandEvent::WaitingForClue { island, rounds: 9 }),
            ),
            observation(round, ObservationEvent::Island(IslandEvent::ClueRefused { island })),
        ];

        memory.update_island_stats(&obsolete);
    }

    assert_eq!(memory.island_stats(island), Some(&previous));
}
#[test]
fn island_stats_records_rejected_moor_before_reconciliation() {
    let mut memory = ShipMemory::new();
    let island = IslandId(1);

    memory.record_expectation(Expectation::new(10, ExpectationKind::Moor { island_id: island }));

    let observations = [observation(
        10,
        ObservationEvent::System(SystemEvent::ActionRejected {
            reason: Rejection::NoBerth,
        }),
    )];

    let memory = update_memory(&make_snapshot(11, 6), &observations, memory, ShipId(1));

    let stats = memory.island_stats(island).unwrap();

    assert_eq!(stats.last_moor_rejected(), Some(10));

    // Reconciliation must still clear the expectation.
    assert!(memory.pending_expectation().is_none());
}
#[test]
fn island_stats_ignores_unrelated_rejections() {
    let island = IslandId(1);

    let rejection = [observation(
        10,
        ObservationEvent::System(SystemEvent::ActionRejected {
            reason: Rejection::NoBerth,
        }),
    )];

    let expectations = [
        None,
        Some(Expectation::new(9, ExpectationKind::Moor { island_id: island })),
        Some(Expectation::new(10, ExpectationKind::AskClue { island_id: island })),
    ];

    for expectation in expectations {
        let mut memory = ShipMemory::new();

        if let Some(expectation) = expectation {
            memory.record_expectation(expectation);
        }

        memory.update_island_stats(&rejection);

        assert!(memory.island_stats.is_empty());
    }
}

#[test]
fn rejection_history_initially_empty() {
    let memory = ShipMemory::new();

    assert!(memory.rejection_history().is_empty());
}

#[test]
fn rejection_history_records_only_rejections() {
    let observations = [
        observation(
            1,
            ObservationEvent::System(SystemEvent::ActionRejected {
                reason: views::Rejection::NotANeighbour,
            }),
        ),
        observation(1, ObservationEvent::Unknown),
    ];

    let memory = update_memory(&make_snapshot(2, 6), &observations, ShipMemory::new(), ShipId(1));

    assert_eq!(
        memory.rejection_history(),
        &[Observed::new(views::Rejection::NotANeighbour, 1)]
    );
}

#[test]
fn rejection_history_preserves_previous_rounds() {
    let first = [observation(
        1,
        ObservationEvent::System(SystemEvent::ActionRejected {
            reason: views::Rejection::AgainstTheWind,
        }),
    )];

    let memory = update_memory(&make_snapshot(2, 6), &first, ShipMemory::new(), ShipId(1));

    let second = [observation(
        2,
        ObservationEvent::System(SystemEvent::ActionRejected {
            reason: views::Rejection::NoBerth,
        }),
    )];

    let memory = update_memory(&make_snapshot(3, 6), &second, memory, ShipId(1));

    let memory = update_memory(&make_snapshot(4, 6), &[], memory, ShipId(1));

    assert_eq!(
        memory.rejection_history(),
        &[
            Observed::new(views::Rejection::AgainstTheWind, 1),
            Observed::new(views::Rejection::NoBerth, 2),
        ]
    );
}
#[test]
fn island_repair_initially_unknown() {
    let stats = IslandStats::default();

    assert!(stats.repair_history().is_empty());
    assert_eq!(stats.offers_repair(), None);
}
#[test]
fn island_repair_history_is_preserved() {
    let island = IslandId(1);

    let first = [observation(
        5,
        ObservationEvent::Island(IslandEvent::RepairService { island, hull: 4 }),
    )];

    let memory = update_memory(&make_snapshot(6, 4), &first, ShipMemory::new(), ShipId(1));

    let second = [observation(
        8,
        ObservationEvent::Island(IslandEvent::RepairService { island, hull: 6 }),
    )];

    let memory = update_memory(&make_snapshot(9, 6), &second, memory, ShipId(1));

    let stats = memory.island_stats(island).unwrap();

    assert_eq!(stats.offers_repair(), Some(true));
    assert_eq!(stats.repair_history(), &[Observed::new(4, 5), Observed::new(6, 8)]);
}
#[test]
fn island_repair_ignores_old_and_duplicate_events() {
    let mut memory = ShipMemory::new();
    let island = IslandId(1);

    for (round, hull) in [(10, 4), (10, 4), (8, 2), (12, 6)] {
        memory.update_island_stats(&[observation(
            round,
            ObservationEvent::Island(IslandEvent::RepairService { island, hull }),
        )]);
    }

    let stats = memory.island_stats(island).unwrap();

    assert_eq!(stats.repair_history(), &[Observed::new(4, 10), Observed::new(6, 12)]);

    assert_eq!(stats.offers_repair(), Some(true));

    // Repair events must not directly modify own hull history.
    assert!(memory.hull_history().is_empty());
}
#[test]
fn island_repair_keeps_islands_independent() {
    let mut memory = ShipMemory::new();

    let first = IslandId(1);
    let second = IslandId(2);

    let observations = [
        observation(
            5,
            ObservationEvent::Island(IslandEvent::RepairService { island: first, hull: 4 }),
        ),
        observation(5, ObservationEvent::Island(IslandEvent::ClueRefused { island: second })),
    ];

    memory.update_island_stats(&observations);

    let first_stats = memory.island_stats(first).unwrap();
    let second_stats = memory.island_stats(second).unwrap();

    assert_eq!(first_stats.offers_repair(), Some(true));
    assert_eq!(second_stats.offers_repair(), None);

    assert_eq!(first_stats.repair_history(), &[Observed::new(4, 5)]);

    assert!(second_stats.repair_history().is_empty());
}

#[test]
fn rejection_history_is_idempotent() {
    let snapshot = make_snapshot(11, 6);

    let observations = [observation(
        10,
        ObservationEvent::System(SystemEvent::ActionRejected {
            reason: Rejection::NoBerth,
        }),
    )];

    let memory = update_memory(&snapshot, &observations, ShipMemory::new(), ShipId(1));

    let updated = update_memory(&snapshot, &observations, memory.clone(), ShipId(1));

    assert_eq!(memory, updated);

    assert_eq!(updated.rejection_history(), &[Observed::new(Rejection::NoBerth, 10)]);
}

#[test]
fn rejection_history_preserves_same_reason_in_different_rounds() {
    let mut memory = ShipMemory::new();

    for round in [10, 11] {
        let observations = [observation(
            round,
            ObservationEvent::System(SystemEvent::ActionRejected {
                reason: Rejection::NoBerth,
            }),
        )];

        memory.update_rejection_history(&observations);
    }

    assert_eq!(
        memory.rejection_history(),
        &[
            Observed::new(Rejection::NoBerth, 10),
            Observed::new(Rejection::NoBerth, 11),
        ]
    );
}

#[test]
fn island_stats_classifies_moor_rejections() {
    let island = IslandId(1);

    let cases = [
        (Rejection::NoBerth, true),
        (Rejection::IslandRefused, true),
        (Rejection::MailRefused, false),
        (Rejection::RoundError, false),
    ];

    for (reason, should_record) in cases {
        let mut memory = ShipMemory::new();

        memory.record_expectation(Expectation::new(10, ExpectationKind::Moor { island_id: island }));

        let observations = [observation(
            10,
            ObservationEvent::System(SystemEvent::ActionRejected { reason }),
        )];

        let memory = update_memory(&make_snapshot(11, 6), &observations, memory, ShipId(1));

        let recorded = memory.island_stats(island).and_then(|stats| stats.last_moor_rejected());

        assert_eq!(
            recorded,
            should_record.then_some(10),
            "Unexpected classification for {reason:?}"
        );

        assert!(memory.pending_expectation().is_none());

        assert_eq!(memory.rejection_history(), &[Observed::new(reason, 10)]);
    }
}
