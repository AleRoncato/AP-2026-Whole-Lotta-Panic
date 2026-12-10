#![expect(dead_code)]

use crate::clues::ClueInfos;
use crate::memory::AllianceState;
use crate::memory::ShipMemory;
use crate::opponents::OpponentMemory;
use crate::world::GameSnapshot;
use crate::world::StaticWorld;
use clue::Clue;
use geometry::visible;
use messages::messages::info_types::Letter;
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

#[cfg(test)]
mod tests;
