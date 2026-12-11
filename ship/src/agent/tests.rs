use super::*;
use crate::world::test_support::SnapshotBuilder;
use crate::world::{DiplomacyEvent, SystemEvent};
use clue::Clue;
use geometry::{Cell, DefaultMap, Map, Terrain};
use messages::harness_prelude::{ChannelGenerationInterface, ChannelGenerator};
use shared::Params;
use views::Rejection;
const ME: ShipId = ShipId(1);
const OTHER: ShipId = ShipId(2);
const ISLAND: IslandId = IslandId(1);
const ORIGIN: Cell = Cell { q: 0, r: 0 };
const NEXT: Cell = Cell { q: 1, r: 0 };

fn test_world() -> StaticWorld {
    let map = DefaultMap::try_new(5, ORIGIN.disc(5).map(|cell| (cell, Terrain::Clear))).expect("valid test map");
    StaticWorld::new(ME, vec![ME, OTHER], Params::default(), map, 1234)
}

fn new_agent() -> ShipAgent {
    let mut generator = ChannelGenerator::<DefaultMap>::generate_channels(std::iter::once(ME), 4);

    let channels = ShipChannelManager::new(&mut generator, ME);

    ShipAgent::new(channels)
}

fn assert_hold_plan(plan: Option<RoundPlan>) {
    let plan = plan.expect("Expected a valid round plan");

    assert_eq!(plan.action, Action::Hold);
    assert!(plan.outbox.is_empty());
}

fn ready_agent() -> ShipAgent {
    let mut agent = new_agent();
    assert!(agent.initialize_world(test_world()));
    agent
}

fn decision_deadline() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

#[test]
fn new_agent_waits_for_welcome() {
    let mut agent = new_agent();
    assert_eq!(agent.state, AgentState::AwaitingWelcome);
    assert!(agent.world.is_none());
    assert!(agent.clues.is_none());
    assert!(agent.memory.action_history().is_empty());
    assert!(
        agent
            .plan_round(&SnapshotBuilder::new().build(), decision_deadline())
            .is_none()
    );
    assert!(!agent.handle_round_result(1, Vec::new()));
    let observations = adapt_round_result(1, Vec::new(), Vec::new(), Some(Rejection::NotANeighbour), ME);

    assert!(!agent.handle_round_result(1, observations));
}

#[test]
fn welcome_initializes_world_once() {
    let mut agent = ready_agent();
    assert_eq!(agent.state, AgentState::Ready);
    assert_eq!(agent.world.as_ref().map(StaticWorld::id), Some(ME));
    assert!(agent.clues.is_some());
    assert!(agent.can_submit_round(1));
    assert!(!agent.initialize_world(test_world()));
    assert_eq!(agent.state, AgentState::Ready);
}

#[test]
fn planning_updates_hull_without_recording_submission() {
    let mut agent = ready_agent();
    let snapshot = SnapshotBuilder::new().round(1).hull(4).build();
    assert_hold_plan(agent.plan_round(&snapshot, decision_deadline()));
    assert_eq!(agent.state, AgentState::Ready);
    let hull = agent.memory.hull_history();
    assert_eq!(hull.len(), 1);
    assert_eq!((*hull[0].value(), hull[0].round()), (4, 1));
    assert!(agent.memory.action_history().is_empty());
}

#[test]
fn submission_records_history_and_blocks_duplicate_round() {
    let mut agent = ready_agent();
    let snapshot = SnapshotBuilder::new().build();
    assert!(agent.record_submission(Action::Hold, &snapshot));
    assert_eq!(agent.state, AgentState::AwaitingResult);
    assert_eq!(agent.last_opened_round, Some(1));
    assert_eq!(agent.last_submitted_round, Some(1));
    assert!(agent.memory.pending_expectation().is_none());
    let last = agent.memory.last_action().expect("recorded submission");
    assert_eq!((*last.value(), last.round()), (Action::Hold, 1));
    assert!(!agent.record_submission(Action::Hold, &snapshot));
    assert_eq!(agent.memory.action_history().len(), 1);
    assert!(
        agent
            .plan_round(&SnapshotBuilder::new().build(), decision_deadline())
            .is_none()
    );
}

#[test]
fn round_result_requires_matching_open_round() {
    let mut agent = ready_agent();
    assert!(!agent.handle_round_result(1, Vec::new()));
    assert!(agent.record_submission(Action::Hold, &SnapshotBuilder::new().build()));
    assert!(!agent.handle_round_result(2, Vec::new()));
    assert_eq!(agent.state, AgentState::AwaitingResult);
    assert!(agent.handle_round_result(1, Vec::new()));
    assert_eq!(agent.state, AgentState::Ready);
    assert!(!agent.handle_round_result(1, Vec::new()));
    assert!(!agent.can_submit_round(0));
    assert!(!agent.can_submit_round(1));
    assert!(agent.can_submit_round(2));
}

#[test]
fn next_round_consumes_previous_observations() {
    let mut agent = ready_agent();
    let first = SnapshotBuilder::new().build();
    assert_hold_plan(agent.plan_round(&first, decision_deadline()));
    assert!(agent.record_submission(Action::Hold, &first));
    let proposal = Observation {
        round: 1,
        observation_event: ObservationEvent::Diplomacy(DiplomacyEvent::AllianceProposed { from: OTHER, to: ME }),
    };
    assert!(agent.handle_round_result(1, vec![proposal]));
    let second = SnapshotBuilder::new().round(2).hull(5).build();
    assert_hold_plan(agent.plan_round(&second, decision_deadline()));
    assert!(agent.latest_observations.is_none());
    assert!(agent.memory.alliance_state().has_incoming_proposal(OTHER));
    assert_eq!(agent.memory.hull_history().len(), 2);
    assert_eq!(agent.memory.action_history().len(), 1);
}

#[test]
fn rejection_is_buffered_once_and_reconciled_next_round() {
    let mut agent = ready_agent();
    let first = SnapshotBuilder::new().build();

    assert!(agent.record_submission(Action::Move { to: NEXT }, &first,));

    assert_eq!(
        agent.memory.pending_expectation().map(Expectation::kind),
        Some(ExpectationKind::Move {
            starting_point: ORIGIN,
            destination: NEXT,
        })
    );

    // A result belonging to another round must be ignored.
    let invalid = adapt_round_result(2, Vec::new(), Vec::new(), Some(Rejection::RoundError), ME);

    assert!(!agent.handle_round_result(2, invalid));
    assert_eq!(agent.state, AgentState::AwaitingResult);
    assert!(agent.latest_observations.is_none());

    // Accept the legitimate result containing the rejection.
    let observations = adapt_round_result(1, Vec::new(), Vec::new(), Some(Rejection::NotANeighbour), ME);

    assert!(agent.handle_round_result(1, observations));
    assert_eq!(agent.state, AgentState::Ready);

    // A duplicate result must not overwrite the buffered result.
    let duplicate = adapt_round_result(1, Vec::new(), Vec::new(), Some(Rejection::AgainstTheWind), ME);

    assert!(!agent.handle_round_result(1, duplicate));

    let (_, observations) = agent.latest_observations.as_ref().expect("buffered result");

    assert_eq!(observations.len(), 1);
    assert_eq!(observations[0].round, 1);

    assert_eq!(
        observations[0].observation_event,
        ObservationEvent::System(SystemEvent::ActionRejected {
            reason: Rejection::NotANeighbour,
        })
    );

    // Memory is updated only when planning the following round.
    assert!(agent.memory.rejection_history().is_empty());

    let second = SnapshotBuilder::new().round(2).build();

    assert_hold_plan(agent.plan_round(&second, decision_deadline()));

    assert!(agent.memory.pending_expectation().is_none());
    assert!(agent.latest_observations.is_none());
    assert_eq!(agent.memory.action_history().len(), 1);

    let history = agent.memory.rejection_history();

    assert_eq!(history.len(), 1);
    assert_eq!(history[0].round(), 1);
    assert_eq!(*history[0].value(), Rejection::NotANeighbour);
}

#[test]
fn missed_submission_does_not_record_an_action() {
    let mut agent = ready_agent();
    assert!(agent.record_missed_submission(1));
    assert_eq!(agent.state, AgentState::AwaitingResult);
    assert_eq!(agent.last_opened_round, Some(1));
    assert!(agent.last_submitted_round.is_none());
    assert!(agent.memory.action_history().is_empty());
    assert!(agent.memory.pending_expectation().is_none());

    assert!(agent.handle_round_result(1, Vec::new()));
    assert!(agent.can_submit_round(2));
}

#[test]
fn expectation_uses_snapshot_context() {
    let snapshot = SnapshotBuilder::new()
        .round(7)
        .my_position(ORIGIN)
        .moored_at(Some(ISLAND))
        .ally(Some(OTHER))
        .build();
    let cases = [
        (
            Action::Move { to: NEXT },
            ExpectationKind::Move {
                starting_point: ORIGIN,
                destination: NEXT,
            },
        ),
        (
            Action::Moor { island: ISLAND },
            ExpectationKind::Moor { island_id: ISLAND },
        ),
        (Action::AskClue, ExpectationKind::AskClue { island_id: ISLAND }),
        (
            Action::Bombard { target: OTHER },
            ExpectationKind::Bombard { ship_id: OTHER },
        ),
        (
            Action::ProposeAlliance { to: OTHER },
            ExpectationKind::ProposeAlliance { ship_id: OTHER },
        ),
        (
            Action::AcceptAlliance { proposer: OTHER },
            ExpectationKind::AcceptAlliance { ship_id: OTHER },
        ),
        (Action::BreakAlliance, ExpectationKind::BreakAlliance { ship_id: OTHER }),
        (Action::Declare, ExpectationKind::Declare { cell: ORIGIN }),
    ];
    for (action, kind) in cases {
        assert_eq!(
            ShipAgent::build_expectation(action, &snapshot),
            Some(Expectation::new(7, kind))
        );
    }
    assert_eq!(ShipAgent::build_expectation(Action::Hold, &snapshot), None);
}

#[test]
fn expectation_requires_mooring_or_ally_when_needed() {
    let snapshot = SnapshotBuilder::new().build();
    assert_eq!(ShipAgent::build_expectation(Action::AskClue, &snapshot), None);
    assert_eq!(ShipAgent::build_expectation(Action::BreakAlliance, &snapshot), None);
}

#[test]
fn island_clue_restricts_verified_candidates() {
    let mut agent = ready_agent();
    let info = agent.clues.as_mut().expect("initialized clues");
    assert!(info.candidates_cells.contains(&ORIGIN));
    let clue = Clue::Within {
        centre: ORIGIN,
        radius: 0,
    };
    let observations = [Observation {
        round: 1,
        observation_event: ObservationEvent::Island(IslandEvent::ClueReceived { island: ISLAND, clue }),
    }];
    ShipAgent::update_clues(info, &observations);
    assert_eq!(info.verified_clues.get(&ISLAND), Some(&clue));
    assert_eq!(info.candidates_cells.len(), 1);
    assert!(matches!(info.declare(), DeclareDecision::Certain(cell) if cell == ORIGIN));
}

#[test]
fn received_and_inherited_clues_remain_unverified() {
    let mut agent = ready_agent();
    let info = agent.clues.as_mut().expect("initialized clues");
    let candidates_before = info.candidates_cells.clone();
    let first = Clue::Within {
        centre: ORIGIN,
        radius: 0,
    };
    let second = Clue::Within {
        centre: NEXT,
        radius: 0,
    };
    let observations = [
        Observation {
            round: 1,
            observation_event: ObservationEvent::Communication(CommunicationEvent::MessageReceived {
                sender: OTHER,
                receiver: ME,
                content: String::new(),
                clues: vec![first],
                round: 1,
            }),
        },
        Observation {
            round: 1,
            observation_event: ObservationEvent::Combat(CombatEvent::CluesInheritedThroughKill {
                from: ShipId(3),
                clues: vec![second],
            }),
        },
    ];
    ShipAgent::update_clues(info, &observations);
    assert!(info.verified_clues.is_empty());
    assert_eq!(info.candidates_cells, candidates_before);
    assert!(
        info.unverified_clues
            .get(&OTHER)
            .is_some_and(|clues| clues.contains(&first))
    );
    assert!(
        info.unverified_clues
            .get(&ShipId(3))
            .is_some_and(|clues| clues.contains(&second))
    );
}

#[test]
fn unsuccessful_declaration_excludes_only_declared_cell() {
    let mut agent = ready_agent();
    let info = agent.clues.as_mut().expect("initialized clues");
    let mut expected = info.candidates_cells.clone();
    assert!(expected.remove(&ORIGIN));
    let observations = [Observation {
        round: 1,
        observation_event: ObservationEvent::Treasure(TreasureEvent::Declared {
            declaring_ship: OTHER,
            declared_cell: ORIGIN,
        }),
    }];
    ShipAgent::update_clues(info, &observations);
    assert_eq!(info.candidates_cells, expected);
}

#[test]
fn terminate_clears_buffers_and_prevents_further_rounds() {
    let mut agent = ready_agent();

    assert!(agent.record_submission(Action::Hold, &SnapshotBuilder::new().build(),));

    let observations = adapt_round_result(1, Vec::new(), Vec::new(), Some(Rejection::RoundError), ME);

    assert!(agent.handle_round_result(1, observations));
    assert!(agent.latest_observations.is_some());

    agent.terminate();

    assert_eq!(agent.state, AgentState::Terminated);
    assert!(agent.latest_observations.is_none());
    assert!(agent.known_mooring.is_none());

    assert!(!agent.can_submit_round(2));
    assert!(!agent.initialize_world(test_world()));
    assert!(!agent.handle_round_result(2, Vec::new()));
}

#[test]
fn validation_allows_hold_and_declare() {
    let world = test_world();
    let snapshot = SnapshotBuilder::new().build();

    for action in [Action::Hold, Action::Declare] {
        assert!(ShipAgent::is_action_valid(action, &world, &snapshot));
    }
}

#[test]
fn validation_rejects_non_adjacent_move() {
    let world = test_world();
    let snapshot = SnapshotBuilder::new().build();

    assert!(!ShipAgent::is_action_valid(
        Action::Move {
            to: Cell { q: 4, r: 0 },
        },
        &world,
        &snapshot,
    ));
}

#[test]
fn validation_checks_mooring_for_clue_requests() {
    let world = test_world();

    let afloat = SnapshotBuilder::new().build();

    let moored = SnapshotBuilder::new().moored_at(Some(ISLAND)).build();

    assert!(!ShipAgent::is_action_valid(Action::AskClue, &world, &afloat));

    assert!(ShipAgent::is_action_valid(Action::AskClue, &world, &moored));
}

#[test]
fn validation_rejects_invisible_bombardment() {
    let world = test_world();
    let snapshot = SnapshotBuilder::new().build();

    assert!(!ShipAgent::is_action_valid(
        Action::Bombard { target: OTHER },
        &world,
        &snapshot,
    ));
}

#[test]
fn validation_rejects_self_alliance() {
    let world = test_world();
    let snapshot = SnapshotBuilder::new().build();

    assert!(!ShipAgent::is_action_valid(
        Action::ProposeAlliance { to: ME },
        &world,
        &snapshot,
    ));
}

#[test]
fn validation_falls_back_to_hold() {
    let world = test_world();
    let snapshot = SnapshotBuilder::new().build();

    assert_eq!(
        ShipAgent::validate_action(Action::AskClue, &world, &snapshot,),
        Action::Hold,
    );
}

fn make_letter(to: ShipId, text: &str) -> Letter {
    Letter {
        to,
        clues: Vec::new(),
        text: text.to_owned(),
    }
}

#[test]
fn outbox_filters_invalid_recipients() {
    let world = test_world();

    let outbox = vec![
        make_letter(ME, "self"),
        make_letter(ShipId(99), "unknown"),
        make_letter(OTHER, "valid"),
    ];

    let result = ShipAgent::sanitize_outbox(outbox, &world);

    assert_eq!(result.len(), 1);
    assert_eq!(result[0].to, OTHER);
    assert_eq!(result[0].text, "valid");
}

#[test]
fn outbox_truncates_clues() {
    let world = test_world();

    let clues: Vec<Clue> = (0..6).map(|radius| Clue::Within { centre: ORIGIN, radius }).collect();

    let expected = clues[..MAX_CLUES_PER_LETTER].to_vec();

    let outbox = vec![Letter {
        to: OTHER,
        clues,
        text: String::new(),
    }];

    let result = ShipAgent::sanitize_outbox(outbox, &world);

    assert_eq!(result[0].clues, expected);
}

#[test]
fn outbox_truncates_text_safely() {
    let world = test_world();

    for character in ["a", "è", "🏴"] {
        let text = character.repeat(300);
        let outbox = vec![make_letter(OTHER, &text)];

        let result = ShipAgent::sanitize_outbox(outbox, &world);

        assert_eq!(result[0].text.chars().count(), MAX_LETTER_CHARS);

        assert_eq!(result[0].text, character.repeat(MAX_LETTER_CHARS));
    }
}

#[test]
fn outbox_preserves_valid_payload() {
    let world = test_world();

    for length in [0, 100, MAX_LETTER_CHARS] {
        let text = "a".repeat(length);
        let outbox = vec![make_letter(OTHER, &text)];

        let result = ShipAgent::sanitize_outbox(outbox, &world);

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].to, OTHER);
        assert_eq!(result[0].text, text);
    }
}

#[test]
fn outbox_handles_empty_input() {
    let world = test_world();

    assert!(ShipAgent::sanitize_outbox(Vec::new(), &world).is_empty());
}

#[test]
fn deadline_fallback_plan_is_safe() {
    let plan = ShipAgent::fallback_plan();

    assert_eq!(plan.action, Action::Hold);
    assert!(plan.outbox.is_empty());
}

#[test]
fn deadline_expired_returns_fallback() {
    let mut agent = ready_agent();
    let snapshot = SnapshotBuilder::new().build();

    let plan = agent
        .plan_round(&snapshot, Instant::now())
        .expect("Expected fallback plan");

    assert_eq!(plan.action, Action::Hold);
    assert!(plan.outbox.is_empty());

    assert_eq!(agent.state, AgentState::Ready);
    assert!(agent.memory.action_history().is_empty());
    assert!(agent.last_submitted_round.is_none());
}

#[test]
fn deadline_expired_still_updates_memory() {
    let mut agent = ready_agent();

    let snapshot = SnapshotBuilder::new().round(1).hull(4).build();

    assert_hold_plan(agent.plan_round(&snapshot, Instant::now()));

    let history = agent.memory.hull_history();

    assert_eq!(history.len(), 1);
    assert_eq!(*history[0].value(), 4);
    assert_eq!(history[0].round(), 1);
}

#[test]
fn deadline_expired_preserves_observations() {
    use crate::world::CauseOfSinking;

    let mut agent = ready_agent();

    // Round 1
    let first = SnapshotBuilder::new().round(1).build();

    assert_hold_plan(agent.plan_round(&first, decision_deadline()));

    assert!(agent.record_submission(Action::Hold, &first));

    let clue = Clue::Within {
        centre: ORIGIN,
        radius: 1,
    };

    let observations = vec![
        Observation {
            round: 1,
            observation_event: ObservationEvent::Island(IslandEvent::ClueReceived { island: ISLAND, clue }),
        },
        Observation {
            round: 1,
            observation_event: ObservationEvent::Combat(CombatEvent::Sunk {
                ship: OTHER,
                cause: CauseOfSinking::RockStruck,
            }),
        },
    ];

    assert!(agent.handle_round_result(1, observations));

    // Round 2 with expired deadline
    let second = SnapshotBuilder::new().round(2).hull(5).build();

    assert_hold_plan(agent.plan_round(&second, Instant::now()));

    // Observations must have been consumed.
    assert!(agent.latest_observations.is_none());

    // Memory must have registered the clue.
    let stats = agent.memory.island_stats(ISLAND).expect("Expected island statistics");

    let observed_clue = stats.last_clue().expect("Expected recorded clue");

    assert_eq!(*observed_clue.value(), clue);
    assert_eq!(observed_clue.round(), 1);

    // Opponent memory must have registered the sinking.
    let opponent = agent
        .opponents
        .get_opponent(OTHER)
        .expect("Expected registered opponent");

    assert!(opponent.is_sunk());

    // Clue knowledge must have been updated.
    let clues = agent.clues.as_ref().expect("Expected initialized clues");

    assert_eq!(clues.verified_clues.get(&ISLAND), Some(&clue));

    // Multiple candidates must remain.
    assert!(clues.candidates_cells.len() > 1);

    // Expensive ranking must have been skipped.
    assert!(clues.ranking.is_none());

    // No additional submission has been recorded.
    assert_eq!(agent.memory.hull_history().len(), 2);
    assert_eq!(agent.memory.action_history().len(), 1);
}

#[test]
fn deadline_expired_does_not_override_invalid_round() {
    let snapshot = SnapshotBuilder::new().build();

    // Agent not initialized.
    let mut agent = new_agent();

    assert!(agent.plan_round(&snapshot, Instant::now()).is_none());

    // Invalid round number.
    let mut agent = ready_agent();

    let invalid = SnapshotBuilder::new().round(0).build();

    assert!(agent.plan_round(&invalid, Instant::now()).is_none());

    // Already submitted round.
    assert!(agent.record_submission(Action::Hold, &snapshot));

    assert!(agent.plan_round(&snapshot, Instant::now()).is_none());
}

#[test]
fn planning_without_ally_produces_empty_outbox() {
    let mut agent = ready_agent();

    let snapshot = SnapshotBuilder::new().round(1).add_visible_ship(OTHER, NEXT).build();

    assert_hold_plan(agent.plan_round(&snapshot, decision_deadline()));

    assert!(!agent.memory.alliance_state().has_ally());
}

#[test]
fn planning_with_ally_requests_information() {
    let mut agent = ready_agent();

    let snapshot = SnapshotBuilder::new()
        .round(1)
        .ally(Some(OTHER))
        .add_visible_ship(OTHER, NEXT)
        .build();

    let plan = agent
        .plan_round(&snapshot, decision_deadline())
        .expect("Expected valid plan");

    assert_eq!(agent.memory.alliance_state().get_ally(), Some(OTHER));

    assert_eq!(plan.action, Action::Hold);
    assert_eq!(plan.outbox.len(), 1);

    let letter = &plan.outbox[0];

    assert_eq!(letter.to, OTHER);
    assert!(letter.clues.is_empty());
    assert!(!letter.text.is_empty());

    assert!(plan.outbox.len() <= MAX_LETTERS);
    assert!(letter.clues.len() <= MAX_CLUES_PER_LETTER);
    assert!(letter.text.chars().count() <= MAX_LETTER_CHARS);
}

#[test]
fn planning_stops_messaging_after_alliance_break() {
    let mut agent = ready_agent();

    // Round 1: active alliance.
    let first = SnapshotBuilder::new().round(1).ally(Some(OTHER)).build();

    let plan = agent
        .plan_round(&first, decision_deadline())
        .expect("Expected first round plan");

    assert_eq!(plan.outbox.len(), 1);
    assert_eq!(plan.outbox[0].to, OTHER);

    assert!(agent.record_submission(plan.action, &first));

    // The alliance is broken during round 1.
    let observation = Observation {
        round: 1,
        observation_event: ObservationEvent::Diplomacy(DiplomacyEvent::AllianceBroken {
            first: ME,
            second: OTHER,
        }),
    };

    assert!(agent.handle_round_result(1, vec![observation]));

    // Round 2: no active alliance.
    let second = SnapshotBuilder::new().round(2).ally(None).build();

    let plan = agent
        .plan_round(&second, decision_deadline())
        .expect("Expected second round plan");

    assert!(plan.outbox.is_empty());
    assert!(!agent.memory.alliance_state().has_ally());

    let opponent = agent
        .opponents
        .get_opponent(OTHER)
        .expect("Expected registered opponent");

    assert_eq!(opponent.allied_with(), None);
}

#[test]
fn expired_deadline_prevents_diplomatic_messages() {
    let mut agent = ready_agent();

    let snapshot = SnapshotBuilder::new().round(1).ally(Some(OTHER)).build();

    let plan = agent
        .plan_round(&snapshot, Instant::now())
        .expect("Expected fallback plan");

    assert_eq!(plan.action, Action::Hold);
    assert!(plan.outbox.is_empty());

    // Persistent knowledge must still be updated.
    assert_eq!(agent.memory.alliance_state().get_ally(), Some(OTHER));

    assert!(agent.memory.action_history().is_empty());
}
#[test]
fn planning_updates_opponents_from_previous_round() {
    let mut agent = ready_agent();

    let first = SnapshotBuilder::new().round(1).build();

    assert_hold_plan(agent.plan_round(&first, decision_deadline()));

    assert!(agent.record_submission(Action::Hold, &first));

    assert_eq!(
        agent
            .opponents
            .get_opponent(OTHER)
            .expect("Registered opponent")
            .last_attack(),
        None
    );

    let observation = Observation {
        round: 1,
        observation_event: ObservationEvent::Combat(CombatEvent::ShotAtUs { attacker: OTHER }),
    };

    assert!(agent.handle_round_result(1, vec![observation]));

    let second = SnapshotBuilder::new().round(2).add_visible_ship(OTHER, NEXT).build();

    assert_hold_plan(agent.plan_round(&second, decision_deadline()));

    let opponent = agent.opponents.get_opponent(OTHER).expect("Registered opponent");

    assert_eq!(opponent.last_attack(), Some(1));
    assert!(agent.latest_observations.is_none());
}
