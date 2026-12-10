#![expect(dead_code)]

use crate::clues::ClueInfos;
use crate::memory::AllianceState;
use crate::memory::ShipMemory;
use crate::mock_messages_crate::Letter;
use crate::opponents::OpponentMemory;
use crate::world::GameSnapshot;
use crate::world::StaticWorld;
use clue::Clue;
use geometry::visible;
use shared::{Round, ShipId};

/// Contains the diplomatic assessment for the current round.
#[derive(Debug, Default)]
pub(crate) struct DiplomaticReport {
    /// Whether our current ally has previously fired at us.
    pub(crate) danger: bool,

    /// Recommended alliance action for this round.
    pub(crate) alliance_advice: AllianceAdvice,

    /// Assessment of the current ally, if any.
    pub(crate) ally_risk: Option<AllyRisk>,
}
/// Coordinates diplomatic assessments for the current round.
#[derive(Debug, Default)]
pub(crate) struct Diplomacy;

impl Diplomacy {
    /// Returns an empty diplomatic report for the temporary Agent integration.
    pub(crate) fn assess() -> DiplomaticReport {
        DiplomaticReport::default()
    }
    /// Evaluates alliance opportunities and potential risks
    /// using the current snapshot and persistent knowledge.
    pub(crate) fn assess_round(
        world: &StaticWorld,
        snapshot: &GameSnapshot,
        memory: &ShipMemory,
        clues: &ClueInfos,
        opponents: &OpponentMemory,
    ) -> DiplomaticReport {
        let alliance_advice = evaluate_alliance(memory.alliance_state(), snapshot, clues, opponents);
        let ally_risk = assess_ally_risk(world, snapshot, opponents);
        let danger = if let Some(risk) = &ally_risk {
            risk.last_attack.is_some()
        } else {
            false
        };
        DiplomaticReport {
            danger,
            alliance_advice,
            ally_risk,
        }
    }
}
/// Represents a recommended diplomatic action without executing it.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) enum AllianceAdvice {
    #[default]
    None,
    Propose(ShipId),
    Accept(ShipId),
    Break,
}

fn evaluate_alliance(
    state: &AllianceState,
    snapshot: &GameSnapshot,
    clues: &ClueInfos,
    opponents: &OpponentMemory,
) -> AllianceAdvice {
    if state.has_ally() {
        return AllianceAdvice::None;
    }
    if let Some(proposta) = best_incoming_proposal(state, snapshot, clues, opponents) {
        return AllianceAdvice::Accept(proposta);
    } else if let Some(proposta) = best_outgoing_proposal(state, snapshot, clues, opponents) {
        return AllianceAdvice::Propose(proposta);
    }

    AllianceAdvice::None
}
fn ship_distance(snapshot: &GameSnapshot, ship: ShipId) -> Option<u32> {
    let posizione = snapshot.me().position();
    if let Some(posizione_nemica) = snapshot.visible_ship(ship) {
        return Some(posizione.distance(posizione_nemica.position()));
    }
    None
}

fn best_incoming_proposal(
    state: &AllianceState,
    snapshot: &GameSnapshot,
    clues: &ClueInfos,
    opponents: &OpponentMemory,
) -> Option<ShipId> {
    let mut best_ship = None;
    let mut best_distance = u32::MAX;
    let mut best_reliability = 0;

    for ship in state.incoming_proposals() {
        if !is_suitable_ally(opponents, *ship) {
            continue;
        }
        let reliability = clues.sender_reliability(*ship).unwrap_or(50);

        if let Some(risultato) = ship_distance(snapshot, *ship)
            && (best_ship.is_none()
                || reliability > best_reliability
                || (reliability == best_reliability && risultato < best_distance))
        {
            best_reliability = reliability;
            best_distance = risultato;
            best_ship = Some(*ship);
        }
    }

    best_ship
}
fn best_outgoing_proposal(
    state: &AllianceState,
    snapshot: &GameSnapshot,
    clues: &ClueInfos,
    opponents: &OpponentMemory,
) -> Option<ShipId> {
    let mut best_ship = None;
    let mut best_distance = u32::MAX;
    let mut best_reliability = 0;

    if state.has_ally() {
        return None;
    }
    if state.outgoing_proposal().is_some() {
        return None;
    }
    for i in snapshot.visible_ships() {
        if !is_suitable_ally(opponents, i.id()) {
            continue;
        }
        let reliability = clues.sender_reliability(i.id()).unwrap_or(50);
        if let Some(risultato) = ship_distance(snapshot, i.id())
            && (best_ship.is_none()
                || reliability > best_reliability
                || (reliability == best_reliability && risultato < best_distance))
        {
            best_reliability = reliability;
            best_distance = risultato;
            best_ship = Some(i.id());
        }
    }
    best_ship
}
fn is_suitable_ally(opponents: &OpponentMemory, ship: ShipId) -> bool {
    if let Some(opponent) = opponents.get_opponent(ship)
        && (opponent.is_sunk() || opponent.last_attack().is_some() || opponent.allied_with().is_some())
    {
        return false;
    }

    true
}
const MAX_LETTERS: usize = 3;
const MAX_CLUES: usize = 4;
const MAX_TEXT_LENGTH: usize = 256;

/// Stores validated outgoing letters for a submission.
#[derive(Debug, Default)]
pub(crate) struct Outbox {
    letters: Vec<Letter>,
}

impl Outbox {
    fn new() -> Self {
        Self { letters: Vec::new() }
    }

    fn add_letter(&mut self, lettera: Letter, world: &StaticWorld) -> bool {
        if self.letters.len() < MAX_LETTERS
            && lettera.clues.len() <= MAX_CLUES
            && lettera.text.chars().count() <= MAX_TEXT_LENGTH
            && lettera.to != world.id()
            && world.roster().contains(&lettera.to)
        {
            self.letters.push(lettera);
            return true;
        }

        false
    }

    fn len(&self) -> usize {
        self.letters.len()
    }
    pub(crate) fn into_letters(self) -> Vec<Letter> {
        self.letters
    }
}

/// Defines a strategy for proposing outgoing messages.
pub(crate) trait MessagePolicy {
    /// Returns the letters proposed for the current round.
    fn propose_letters(&self, snapshot: &GameSnapshot, memory: &ShipMemory) -> Vec<Letter>;
}
/// A policy that never sends messages.
#[derive(Debug, Default)]
pub(crate) struct NoMessages;

impl MessagePolicy for NoMessages {
    fn propose_letters(&self, _snapshot: &GameSnapshot, _memory: &ShipMemory) -> Vec<Letter> {
        Vec::new()
    }
}
/// Describes the potential threat posed by our current ally.

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct AllyRisk {
    /// Identifier of our current ally.
    pub(crate) ally: ShipId,

    /// Current distance, if the ally's position is known.
    pub(crate) distance: Option<u32>,

    /// Direct mutual visibility, if the positions are known.
    pub(crate) mutually_visible: Option<bool>,

    /// Last observed round in which the ally fired at us.
    pub(crate) last_attack: Option<Round>,
}
fn assess_ally_risk(world: &StaticWorld, snapshot: &GameSnapshot, opponents: &OpponentMemory) -> Option<AllyRisk> {
    let ally = snapshot.me().ally()?;
    let distance = ship_distance(snapshot, ally);
    let mutually_visible = if let Some(ship) = snapshot.visible_ship(ally) {
        let we_see_ally = visible(
            world.map(),
            snapshot.me().position(),
            ship.position(),
            world.params().vision_range,
        );
        let ally_see_us = visible(
            world.map(),
            ship.position(),
            snapshot.me().position(),
            world.params().vision_range,
        );
        Some(we_see_ally && ally_see_us)
    } else {
        None
    };
    let last_attack = if let Some(opponent) = opponents.get_opponent(ally) {
        opponent.last_attack()
    } else {
        None
    };
    Some(AllyRisk {
        ally,
        distance,
        mutually_visible,
        last_attack,
    })
}
/// A policy that requests clues from the current ally.
#[derive(Debug, Default)]
pub(crate) struct RequestInformation;
impl MessagePolicy for RequestInformation {
    fn propose_letters(&self, _snapshot: &GameSnapshot, memory: &ShipMemory) -> Vec<Letter> {
        if let Some(ally) = memory.alliance_state().get_ally() {
            let lettera = Letter {
                to: ally,
                clues: Vec::new(),
                text: String::from("Do you have any clues to share?"),
            };
            return vec![lettera];
        }
        Vec::new()
    }
}
/// A policy that sends potentially misleading clues to opponents.
#[derive(Debug, Default)]
pub(crate) struct FalseSignals;

impl MessagePolicy for FalseSignals {
    fn propose_letters(&self, snapshot: &GameSnapshot, memory: &ShipMemory) -> Vec<Letter> {
        let ally = memory.alliance_state().get_ally();
        for i in snapshot.visible_ships() {
            if Some(i.id()) == ally {
                continue;
            }
            let clue = Clue::Within {
                centre: snapshot.me().position(),
                radius: 1,
            };
            let lettera = Letter {
                to: i.id(),
                clues: vec![clue],
                text: String::from("I found a promising clue."),
            };

            return vec![lettera];
        }

        Vec::new()
    }
}
pub(crate) fn build_outbox(
    world: &StaticWorld,
    snapshot: &GameSnapshot,
    memory: &ShipMemory,
    policy: &dyn MessagePolicy,
) -> Outbox {
    let lettere = policy.propose_letters(snapshot, memory);
    let mut outbox = Outbox::new();

    for lettera in lettere {
        outbox.add_letter(lettera, world);
    }

    outbox
}

// testing
#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::{ShipMemory, update_memory};
    use crate::world::test_support::SnapshotBuilder;
    use crate::world::{CombatEvent, StaticWorld};
    use crate::world::{DiplomacyEvent, Observation, ObservationEvent};
    use clue::Clue;
    use geometry::{Cell, DefaultMap, Terrain};
    use shared::Params;
    fn make_test_map() -> DefaultMap {
        let center = Cell { q: 0, r: 0 };

        let cells = center.disc(5).map(|cell| (cell, Terrain::Clear));

        DefaultMap::try_new(5, cells).expect("the test map must be valid")
    }
    fn make_test_world() -> StaticWorld {
        StaticWorld::new(
            ShipId(1),
            vec![ShipId(1), ShipId(2), ShipId(3)],
            Params::default(),
            make_test_map(),
            1234,
        )
    }
    struct InvalidPolicy;

    impl MessagePolicy for InvalidPolicy {
        fn propose_letters(&self, _snapshot: &GameSnapshot, _memory: &ShipMemory) -> Vec<Letter> {
            vec![make_letter(ShipId(99)), make_letter(ShipId(2))]
        }
    }

    fn make_letter(to: ShipId) -> Letter {
        Letter {
            to,
            clues: Vec::new(),
            text: String::from("Hello"),
        }
    }

    #[test]
    fn test_evaluate_no_proposals() {
        let opponents = OpponentMemory::new();
        let alleanza = AllianceState::new();
        let snapshot = SnapshotBuilder::new().build();
        let clues = ClueInfos::new(make_test_map());

        let risultato = evaluate_alliance(&alleanza, &snapshot, &clues, &opponents);

        assert_eq!(risultato, AllianceAdvice::None);
    }
    #[test]
    fn test_evaluate_existing_ally() {
        let opponents = OpponentMemory::new();
        let mut alleanza = AllianceState::new();
        let snapshot = SnapshotBuilder::new().build();
        let clues = ClueInfos::new(make_test_map());

        alleanza.form_alliance(ShipId(2));
        alleanza.receive_proposal(ShipId(3));

        let risultato = evaluate_alliance(&alleanza, &snapshot, &clues, &opponents);
        assert_eq!(risultato, AllianceAdvice::None);
    }
    #[test]
    fn test_evaluate_proposals() {
        let opponents = OpponentMemory::new();
        let mut alleanza = AllianceState::new();
        let snapshot = SnapshotBuilder::new()
            .my_position(Cell { q: 0, r: 0 })
            .add_visible_ship(ShipId(5), Cell { q: 1, r: 0 })
            .add_visible_ship(ShipId(2), Cell { q: 3, r: 0 })
            .build();
        let clues = ClueInfos::new(make_test_map());

        alleanza.receive_proposal(ShipId(5));
        alleanza.receive_proposal(ShipId(2));

        let risultato = evaluate_alliance(&alleanza, &snapshot, &clues, &opponents);
        assert_eq!(risultato, AllianceAdvice::Accept(ShipId(5)));
    }
    #[test]
    fn test_evaluate_outgoing_proposal() {
        let opponents = OpponentMemory::new();
        let alleanza = AllianceState::new();
        let snapshot = SnapshotBuilder::new()
            .my_position(Cell { q: 0, r: 0 })
            .add_visible_ship(ShipId(5), Cell { q: 1, r: 0 })
            .add_visible_ship(ShipId(2), Cell { q: 3, r: 0 })
            .build();
        let clues = ClueInfos::new(make_test_map());
        let risultato = evaluate_alliance(&alleanza, &snapshot, &clues, &opponents);
        assert_eq!(risultato, AllianceAdvice::Propose(ShipId(5)));
    }
    #[test]
    fn test_evaluate_far_ship() {
        let opponents = OpponentMemory::new();
        let mut alleanza = AllianceState::new();
        let snapshot = SnapshotBuilder::new()
            .my_position(Cell { q: 0, r: 0 })
            .add_visible_ship(ShipId(5), Cell { q: 1, r: 0 })
            .add_visible_ship(ShipId(2), Cell { q: 3, r: 0 })
            .build();
        let mut clues = ClueInfos::new(make_test_map());

        clues.add_clue_unverified(
            Clue::Within {
                centre: Cell { q: 0, r: 0 },
                radius: 2,
            },
            ShipId(2),
        );
        alleanza.receive_proposal(ShipId(5));
        alleanza.receive_proposal(ShipId(2));

        let risultato = evaluate_alliance(&alleanza, &snapshot, &clues, &opponents);

        assert_eq!(risultato, AllianceAdvice::Accept(ShipId(2)));
    }
    #[test]
    fn test_evaluate_invisible_ship() {
        let opponents = OpponentMemory::new();
        let mut alleanza = AllianceState::new();
        let snapshot = SnapshotBuilder::new()
            .my_position(Cell { q: 0, r: 0 })
            .add_visible_ship(ShipId(5), Cell { q: 1, r: 0 })
            .build();
        let clues = ClueInfos::new(make_test_map());

        alleanza.receive_proposal(ShipId(5));
        alleanza.receive_proposal(ShipId(2));

        let risultato = evaluate_alliance(&alleanza, &snapshot, &clues, &opponents);

        assert_eq!(risultato, AllianceAdvice::Accept(ShipId(5)));
    }

    #[test]
    fn test_evaluate_pending_proposal() {
        let opponents = OpponentMemory::new();
        let snapshot = SnapshotBuilder::new()
            .round(2)
            .my_position(Cell { q: 0, r: 0 })
            .add_visible_ship(ShipId(2), Cell { q: 1, r: 0 })
            .add_visible_ship(ShipId(3), Cell { q: 2, r: 0 })
            .build();

        let clues = ClueInfos::new(make_test_map());

        let observation = Observation {
            round: 1,
            observation_event: ObservationEvent::Diplomacy(DiplomacyEvent::AllianceProposed {
                from: ShipId(1),
                to: ShipId(2),
            }),
        };

        let memory = update_memory(&snapshot, &[observation], ShipMemory::new(), ShipId(1));
        let alleanza = memory.alliance_state();

        assert_eq!(alleanza.outgoing_proposal(), Some(ShipId(2)));

        let risultato = evaluate_alliance(alleanza, &snapshot, &clues, &opponents);

        assert_eq!(risultato, AllianceAdvice::None);
    }
    #[test]
    fn test_evaluate_aggressive_ship() {
        let mut alleanza = AllianceState::new();

        let snapshot = SnapshotBuilder::new()
            .round(2)
            .my_position(Cell { q: 0, r: 0 })
            .add_visible_ship(ShipId(2), Cell { q: 1, r: 0 })
            .add_visible_ship(ShipId(3), Cell { q: 3, r: 0 })
            .build();

        let clues = ClueInfos::new(make_test_map());

        let world = StaticWorld::new(
            ShipId(1),
            vec![ShipId(1), ShipId(2), ShipId(3)],
            Params::default(),
            make_test_map(),
            1234,
        );

        let mut opponents = OpponentMemory::new();
        opponents.initialize_roster(&world);

        let observation = Observation {
            round: 1,
            observation_event: ObservationEvent::Combat(CombatEvent::ShotAtUs { attacker: ShipId(2) }),
        };

        opponents.process_observation(&observation);

        alleanza.receive_proposal(ShipId(2));
        alleanza.receive_proposal(ShipId(3));

        let risultato = evaluate_alliance(&alleanza, &snapshot, &clues, &opponents);
        assert_eq!(risultato, AllianceAdvice::Accept(ShipId(3)));
    }
    #[test]
    fn test_empty_outbox() {
        let boxato = Outbox::new();
        assert_eq!(boxato.len(), 0);
    }
    #[test]
    fn test_valid_letter() {
        let mut boxato = Outbox::new();
        let world = make_test_world();
        let lettera = make_letter(ShipId(2));

        assert!(boxato.add_letter(lettera, &world));
        assert_eq!(boxato.len(), 1);
    }
    #[test]
    fn test_max_letters() {
        let mut boxato = Outbox::new();
        let world = make_test_world();

        for _ in 0..3 {
            let lettera = make_letter(ShipId(2));
            assert!(boxato.add_letter(lettera, &world));
        }

        let lettera = make_letter(ShipId(2));
        assert!(!boxato.add_letter(lettera, &world));

        assert_eq!(boxato.len(), 3);
    }
    #[test]
    fn test_max_clues() {
        let mut boxato = Outbox::new();
        let world = make_test_world();

        let clue = Clue::Within {
            centre: Cell { q: 0, r: 0 },
            radius: 2,
        };

        let mut lettera = make_letter(ShipId(2));
        lettera.clues = vec![clue; 4];

        assert!(boxato.add_letter(lettera, &world));

        let mut lettera = make_letter(ShipId(2));
        lettera.clues = vec![clue; 5];

        assert!(!boxato.add_letter(lettera, &world));

        assert_eq!(boxato.len(), 1);
    }
    #[test]
    fn test_max_text_length() {
        let mut boxato = Outbox::new();
        let world = make_test_world();

        let mut lettera = make_letter(ShipId(2));
        lettera.text = "a".repeat(256);

        assert!(boxato.add_letter(lettera, &world));

        let mut lettera = make_letter(ShipId(2));
        lettera.text = "a".repeat(257);
        assert!(!boxato.add_letter(lettera, &world));

        assert_eq!(boxato.len(), 1);
    }
    #[test]
    fn test_invalid_recipient() {
        let mut boxato = Outbox::new();
        let world = make_test_world();

        let lettera = make_letter(ShipId(99));

        assert!(!boxato.add_letter(lettera, &world));

        assert_eq!(boxato.len(), 0);
    }
    #[test]
    fn test_self_recipient() {
        let mut boxato = Outbox::new();
        let world = make_test_world();

        let lettera = make_letter(ShipId(1));

        assert!(!boxato.add_letter(lettera, &world));

        assert_eq!(boxato.len(), 0);
    }
    #[test]
    fn test_into_letters() {
        let boxato = Outbox::new();
        let mut boxato = boxato;
        let world = make_test_world();
        let lettera = make_letter(ShipId(2));
        assert!(boxato.add_letter(lettera, &world));

        let risultato = boxato.into_letters();

        assert_eq!(risultato.len(), 1);
        assert_eq!(risultato.first().unwrap().to, ShipId(2));
        assert_eq!(risultato.first().unwrap().text, "Hello");
    }
    #[test]
    fn test_no_messages() {
        let snapshot = SnapshotBuilder::new().round(1).build();

        let memory = ShipMemory::new();
        let policy = NoMessages;
        let lettere = policy.propose_letters(&snapshot, &memory);

        assert!(lettere.is_empty());
    }
    #[test]
    fn test_request_information_without_ally() {
        let snapshot = SnapshotBuilder::new().round(1).build();
        let memory = ShipMemory::new();
        let policy = RequestInformation;
        let lettere = policy.propose_letters(&snapshot, &memory);

        assert!(lettere.is_empty());
    }
    #[test]
    fn test_request_information_with_ally() {
        let snapshot = SnapshotBuilder::new().round(1).ally(Some(ShipId(2))).build();

        let memory = ShipMemory::new();

        let memory = update_memory(&snapshot, &[], memory, ShipId(1));
        let policy = RequestInformation;
        let lettere = policy.propose_letters(&snapshot, &memory);
        assert_eq!(lettere.len(), 1);
        assert_eq!(lettere[0].to, ShipId(2));
        assert!(lettere[0].clues.is_empty());
    }
    #[test]
    fn test_false_signals_without_ally() {
        let snapshot = SnapshotBuilder::new()
            .round(1)
            .my_position(Cell { q: 0, r: 0 })
            .add_visible_ship(ShipId(2), Cell { q: 1, r: 0 })
            .build();

        let memory = ShipMemory::new();

        let policy = FalseSignals;
        let lettere = policy.propose_letters(&snapshot, &memory);
        let expected_clue = Clue::Within {
            centre: snapshot.me().position(),
            radius: 1,
        };

        assert_eq!(lettere.len(), 1);

        assert_eq!(lettere[0].to, ShipId(2));
        assert_eq!(lettere.len(), 1);
        assert_eq!(lettere[0].clues.len(), 1);
        assert_eq!(lettere[0].clues[0], expected_clue);
    }
    #[test]
    fn test_false_signals_skips_ally() {
        let snapshot = SnapshotBuilder::new()
            .round(1)
            .my_position(Cell { q: 0, r: 0 })
            .ally(Some(ShipId(2)))
            .add_visible_ship(ShipId(2), Cell { q: 1, r: 0 })
            .add_visible_ship(ShipId(3), Cell { q: 2, r: 0 })
            .build();

        let memory = ShipMemory::new();
        let memory = update_memory(&snapshot, &[], memory, ShipId(1));

        let policy = FalseSignals;
        let lettere = policy.propose_letters(&snapshot, &memory);

        assert_eq!(lettere.len(), 1);

        assert_eq!(lettere[0].to, ShipId(3));
    }
    #[test]
    fn test_false_signals_no_target() {
        let snapshot = SnapshotBuilder::new()
            .round(1)
            .my_position(Cell { q: 0, r: 0 })
            .ally(Some(ShipId(2)))
            .add_visible_ship(ShipId(2), Cell { q: 1, r: 0 })
            .build();

        let memory = ShipMemory::new();
        let memory = update_memory(&snapshot, &[], memory, ShipId(1));

        let policy = FalseSignals;
        let lettere = policy.propose_letters(&snapshot, &memory);

        assert!(lettere.is_empty());
    }
    #[test]
    fn test_build_outbox() {
        let world = make_test_world();
        let snapshot = SnapshotBuilder::new()
            .round(1)
            .my_position(Cell { q: 0, r: 0 })
            .add_visible_ship(ShipId(2), Cell { q: 1, r: 0 })
            .build();

        let memory = ShipMemory::new();
        let policy = FalseSignals;

        let outbox = build_outbox(&world, &snapshot, &memory, &policy);

        assert_eq!(outbox.len(), 1);

        let lettere = outbox.into_letters();
        assert_eq!(lettere[0].to, ShipId(2));
    }

    #[test]
    fn test_build_outbox_invalid_policy() {
        let world = make_test_world();
        let snapshot = SnapshotBuilder::new().round(1).build();
        let memory = ShipMemory::new();
        let policy = InvalidPolicy;

        let outbox = build_outbox(&world, &snapshot, &memory, &policy);
        assert_eq!(outbox.len(), 1);

        let lettere = outbox.into_letters();

        assert_eq!(lettere[0].to, ShipId(2));
    }
    #[test]
    fn test_ally_risk_no_ally() {
        let world = make_test_world();
        let snapshot = SnapshotBuilder::new().round(1).build();
        let opponents = OpponentMemory::new();
        assert!(assess_ally_risk(&world, &snapshot, &opponents).is_none());
    }
    #[test]
    fn test_ally_risk_visible_ally() {
        let world = make_test_world();

        let snapshot = SnapshotBuilder::new()
            .round(1)
            .my_position(Cell { q: 0, r: 0 })
            .ally(Some(ShipId(2)))
            .add_visible_ship(ShipId(2), Cell { q: 1, r: 0 })
            .build();

        let opponents = OpponentMemory::new();

        assert!(assess_ally_risk(&world, &snapshot, &opponents).is_some());
        let risk = assess_ally_risk(&world, &snapshot, &opponents).unwrap();

        assert_eq!(risk.ally, ShipId(2));
        assert_eq!(risk.distance, Some(1));
        assert_eq!(risk.last_attack, None);
        assert_eq!(risk.mutually_visible, Some(true));
    }
    #[test]
    fn test_ally_risk_invisible_ally() {
        let world = make_test_world();

        let snapshot = SnapshotBuilder::new()
            .round(1)
            .my_position(Cell { q: 0, r: 0 })
            .ally(Some(ShipId(2)))
            .build();

        let opponents = OpponentMemory::new();

        assert!(assess_ally_risk(&world, &snapshot, &opponents).is_some());
        let risk = assess_ally_risk(&world, &snapshot, &opponents).unwrap();

        assert_eq!(risk.ally, ShipId(2));
        assert_eq!(risk.distance, None);
        assert_eq!(risk.last_attack, None);
        assert_eq!(risk.mutually_visible, None);
    }
    #[test]
    fn test_ally_risk_previous_attack() {
        let world = make_test_world();

        let snapshot = SnapshotBuilder::new()
            .round(2)
            .my_position(Cell { q: 0, r: 0 })
            .ally(Some(ShipId(2)))
            .build();

        let mut opponents = OpponentMemory::new();
        opponents.initialize_roster(&world);

        opponents.process_observation(&Observation {
            round: 1,
            observation_event: ObservationEvent::Combat(CombatEvent::ShotAtUs { attacker: ShipId(2) }),
        });

        let risk = assess_ally_risk(&world, &snapshot, &opponents).unwrap();

        assert_eq!(risk.last_attack, Some(1));
    }
    #[test]
    fn test_diplomatic_report_no_ally() {
        let world = make_test_world();
        let snapshot = SnapshotBuilder::new().round(1).build();
        let memory = ShipMemory::new();
        let clues = ClueInfos::new(make_test_map());
        let opponents = OpponentMemory::new();

        let report = Diplomacy::assess_round(&world, &snapshot, &memory, &clues, &opponents);

        assert!(!report.danger);
        assert_eq!(report.alliance_advice, AllianceAdvice::None);
        assert_eq!(report.ally_risk, None);
    }
    #[test]
    fn test_diplomatic_report_alliance_advice() {
        let world = make_test_world();

        let snapshot = SnapshotBuilder::new()
            .round(1)
            .my_position(Cell { q: 0, r: 0 })
            .add_visible_ship(ShipId(2), Cell { q: 1, r: 0 })
            .build();

        let memory = ShipMemory::new();
        let clues = ClueInfos::new(make_test_map());
        let opponents = OpponentMemory::new();

        let report = Diplomacy::assess_round(&world, &snapshot, &memory, &clues, &opponents);

        assert!(!report.danger);
        assert_eq!(report.alliance_advice, AllianceAdvice::Propose(ShipId(2)));
        assert_eq!(report.ally_risk, None);
    }
    #[test]
    fn test_diplomatic_report_danger() {
        let world = make_test_world();

        let snapshot = SnapshotBuilder::new()
            .round(2)
            .my_position(Cell { q: 0, r: 0 })
            .ally(Some(ShipId(2)))
            .add_visible_ship(ShipId(2), Cell { q: 1, r: 0 })
            .build();

        let memory = ShipMemory::new();
        let memory = update_memory(&snapshot, &[], memory, ShipId(1));

        let clues = ClueInfos::new(make_test_map());

        let mut opponents = OpponentMemory::new();
        opponents.initialize_roster(&world);

        opponents.process_observation(&Observation {
            round: 1,
            observation_event: ObservationEvent::Combat(CombatEvent::ShotAtUs { attacker: ShipId(2) }),
        });

        let report = Diplomacy::assess_round(&world, &snapshot, &memory, &clues, &opponents);

        assert!(report.danger);
        assert_eq!(report.alliance_advice, AllianceAdvice::None);
        let risk = report.ally_risk.unwrap();
        assert_eq!(risk.last_attack, Some(1));
    }
}
