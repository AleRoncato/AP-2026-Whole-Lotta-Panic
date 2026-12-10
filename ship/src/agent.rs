//! Coordinates the ship's round lifecycle and communication with the Admiralty.
//!
//! The agent owns its persistent subsystems and processes messages sequentially.
//! A valid RoundOpen updates the subsystems before a submission is prepared.
//! RoundResult buffers observations for the next round; Rejected does not
//! trigger a second submission. Brain activation and official message types
//! are still pending.

use crate::brain::{Brain, DecisionContext};
use crate::clues::ClueInfos;
use crate::clues::DeclareDecision;
use crate::diplomacy::Diplomacy;
use crate::memory::{Expectation, ExpectationKind, ShipMemory, update_memory};
use crate::mock_messages_crate::{AdmiraltyToShip, Letter, ShipToAdmiralty};
use crate::opponents::OpponentMemory;
use crate::routing::legal_moves;
use crate::world::{
    CombatEvent, CommunicationEvent, GameSnapshot, IslandEvent, Observation, ObservationEvent, StaticWorld,
    SystemEvent, TreasureEvent, adapt_round_open, adapt_round_result, adapt_welcome,
};
use crossbeam_channel::{Receiver, SendTimeoutError, Sender};
use geometry::{Cell, Map, Terrain};
use logging::Dir::Recv;
use logging::Source::Ship;
use logging::{Dir, Fields, LogContext, Loggable, ShipRound, Source, error, info, trace, warn};
use shared::{IslandId, Round, ShipId};
use std::fmt::{Debug, Formatter};
use std::time::{Duration, Instant};
use views::Rejection;

/// Temporary action type; replace with the official protocol type.
#[derive(Copy, Clone, PartialEq, Eq, Debug)] // proposed
pub enum Action {
    Move { to: Cell },
    Moor { island: IslandId },
    AskClue,
    Bombard { target: ShipId },
    ProposeAlliance { to: ShipId },
    AcceptAlliance { proposer: ShipId },
    BreakAlliance,
    Declare,
    Hold,
}

/// Local lifecycle state, independent of the Admiralty scheduling mode.
#[derive(Debug, PartialEq, Eq)]
enum AgentState {
    AwaitingWelcome,
    Ready,
    AwaitingResult,
    Terminated,
}

#[derive(Debug)]
pub struct RoundPlan {
    action: Action,
    outbox: Vec<Letter>,
}

/// Coordinates the Ship subsystems.
pub struct ShipAgent {
    world: Option<StaticWorld>,
    memory: ShipMemory,
    brain: Brain,
    opponents: OpponentMemory,
    clues: Option<ClueInfos>,
    state: AgentState,
    known_mooring: Option<IslandId>,
    last_submitted_round: Option<Round>,
    latest_observations: Option<(Round, Vec<Observation>)>,
    pending_rejection: Option<Observation>,
    receiver: Receiver<AdmiraltyToShip>,
    sender: Sender<ShipToAdmiralty>,
    last_opened_round: Option<Round>,
    ship_round: Option<ShipRound>,
}

const MAX_LETTERS: usize = 3;
const MAX_CLUES_PER_LETTER: usize = 4;
const MAX_LETTER_CHARS: usize = 256;

impl ShipAgent {
    /// Creates an uninitialized agent owning its channel endpoints.
    /// World-dependent subsystems are initialized only after Welcome.
    #[must_use]
    pub(crate) fn new(receiver: Receiver<AdmiraltyToShip>, sender: Sender<ShipToAdmiralty>) -> Self {
        Self {
            world: None,
            memory: ShipMemory::new(),
            brain: Brain::default(),
            opponents: OpponentMemory::new(),
            clues: None,
            state: AgentState::AwaitingWelcome,
            known_mooring: None,
            last_submitted_round: None,
            latest_observations: None,
            pending_rejection: None,
            sender,
            receiver,
            last_opened_round: None,
            ship_round: None,
        }
    }

    /// If everything goes wrong, this function tries to cover your ass
    fn fallback_plan() -> RoundPlan {
        RoundPlan {
            action: Action::Hold,
            outbox: Vec::new(),
        }
    }

    /// Performs conservative action validation against the current snapshot.
    /// The Chart remains authoritative during action execution.
    fn is_action_valid(action: Action, world: &StaticWorld, snapshot: &GameSnapshot) -> bool {
        let me = snapshot.me();

        match action {
            Action::Move { to } => legal_moves(world, snapshot).contains(&to),

            Action::Moor { island } => me
                .position()
                .neighbours()
                .iter()
                .any(|cell| world.map().terrain(*cell) == Some(Terrain::Island(island))),

            Action::AskClue => me.is_moored(),

            Action::Bombard { target } => {
                target != world.id()
                    && snapshot
                        .visible_ship(target)
                        .is_some_and(|ship| me.position().distance(ship.position()) <= world.params().bombard_range)
            }

            Action::ProposeAlliance { to } => to != world.id() && world.contains_ship(to) && me.ally().is_none(),

            Action::AcceptAlliance { proposer } => {
                proposer != world.id() && world.contains_ship(proposer) && me.ally().is_none()
            }

            Action::BreakAlliance => me.ally().is_some(),

            Action::Declare | Action::Hold => true,
        }
    }

    /// Replaces locally invalid actions with Hold.
    fn validate_action(action: Action, world: &StaticWorld, snapshot: &GameSnapshot) -> Action {
        if Self::is_action_valid(action, world, snapshot) {
            action
        } else {
            Action::Hold
        }
    }

    /// Accepts the first Welcome and initializes map- and roster-dependent state.
    /// Returns false if the agent is no longer awaiting initialization.
    pub(crate) fn initialize_world(&mut self, world: StaticWorld) -> bool {
        if self.state == AgentState::AwaitingWelcome {
            self.opponents.initialize_roster(&world);
            self.clues = Some(ClueInfos::new(world.map().clone()));
            self.world = Some(world);
            self.state = AgentState::Ready;
            true
        } else {
            false
        }
    }

    fn sanitize_outbox(mut outbox: Vec<Letter>, world: &StaticWorld) -> Vec<Letter> {
        outbox.retain(|c| c.to != world.id() && world.roster().contains(&c.to));

        outbox.truncate(MAX_LETTERS);

        for elem in outbox.iter_mut() {
            elem.clues.truncate(MAX_CLUES_PER_LETTER);

            if let Some((index, _)) = elem.text.char_indices().nth(MAX_LETTER_CHARS) {
                elem.text.truncate(index);
            }
        }
        outbox
    }

    /// Dispatches observations to the clue subsystem without consuming them.
    /// Inherited clues are provisionally treated as unverified. A Declared
    /// event is treated as unsuccessful because this runs at the next RoundOpen.
    fn update_clues(clue_infos: &mut ClueInfos, observations: &[Observation]) {
        for elem in observations {
            match &elem.observation_event {
                ObservationEvent::Island(IslandEvent::ClueReceived { island, clue }) => {
                    clue_infos.add_clue(*clue, *island);
                }

                ObservationEvent::Communication(CommunicationEvent::MessageReceived { sender, clues, .. }) => {
                    for clue in clues {
                        clue_infos.add_clue_unverified(*clue, *sender);
                    }
                }

                ObservationEvent::Combat(CombatEvent::CluesInheritedThroughKill { from, clues }) => {
                    for clue in clues {
                        clue_infos.add_clue_unverified(*clue, *from);
                    }
                }

                ObservationEvent::Treasure(TreasureEvent::Declared { declared_cell, .. }) => {
                    clue_infos.rival_declared(*declared_cell);
                }
                _ => {}
            }
        }
    }

    /// Checks local lifecycle and round monotonicity, not action legality.
    fn can_submit_round(&self, round: Round) -> bool {
        if self.state != AgentState::Ready || self.world.is_none() || round == 0 {
            return false;
        }

        match self.last_opened_round {
            Some(last) => round > last,
            None => true,
        }
    }

    /// Updates persistent knowledge and prepares the current decision context.
    /// Returns None for an invalid local round or missing initialization.
    /// The deadline is a cooperative planning cutoff; Hold is temporary.
    pub(crate) fn plan_round(&mut self, snapshot: &GameSnapshot, deadline: Instant) -> Option<RoundPlan> {
        if !self.can_submit_round(snapshot.round()) {
            return None;
        }

        let world = self.world.as_ref()?;

        let obs = match self.latest_observations.take() {
            Some((round, observations)) if round == snapshot.round() - 1 => observations,
            _ => Vec::new(),
        };

        let mem = std::mem::replace(&mut self.memory, ShipMemory::new());

        self.memory = update_memory(snapshot, obs.as_slice(), mem, world.id());

        // Update opponent memory.
        for observation in &obs {
            self.opponents.process_observation(observation);
        }

        self.opponents.update_visibility(snapshot);

        // Update treasure knowledge.
        let clues = self.clues.as_mut()?;

        Self::update_clues(clues, &obs);

        if Instant::now() >= deadline {
            return Some(Self::fallback_plan());
        }

        let trusted_treasure = match clues.declare() {
            DeclareDecision::Certain(cell) => Some(cell),
            _ => None,
        };

        if Instant::now() >= deadline {
            return Some(Self::fallback_plan());
        }

        // Evaluate diplomacy.
        let report = Diplomacy::assess();

        if Instant::now() >= deadline {
            return Some(Self::fallback_plan());
        }

        // Build the decision context.
        let _context = DecisionContext {
            world,
            snapshot,
            report: &report,
            observations: &obs,
            memory: &self.memory,
            opponents: &self.opponents,
            clues,
            trusted_treasure,
            deadline,
        };
        // TODO: Enable Brain once decision modules are complete.
        // let action = self.brain.decide(&context);

        let action = Action::Hold;

        // TODO: Obtain outgoing letters from Diplomacy.
        let outbox = Vec::new();

        Some(RoundPlan {
            action: Self::validate_action(action, world, snapshot),
            outbox: Self::sanitize_outbox(outbox, world),
        })
    }

    /// Records a submission after successful channel delivery, not acceptance.
    /// Enters AwaitingResult and registers any applicable expectation.
    fn record_submission(&mut self, action: Action, game_snapshot: &GameSnapshot) -> bool {
        if !self.can_submit_round(game_snapshot.round()) {
            false
        } else {
            self.state = AgentState::AwaitingResult;
            self.last_submitted_round = Some(game_snapshot.round());
            self.last_opened_round = Some(game_snapshot.round());
            self.memory.record_action(game_snapshot.round(), action);
            if let Some(expectation) = Self::build_expectation(action, game_snapshot) {
                self.memory.record_expectation(expectation);
            }
            true
        }
    }

    /// Accepts only the result matching the locally opened round, once.
    fn can_accept_result(&self, round: Round) -> bool {
        self.state == AgentState::AwaitingResult
            && self.last_opened_round == Some(round)
            && self.latest_observations.is_none()
    }

    /// Waits for the round result after a local submission timeout.
    /// Does not record an action or create an expectation.
    fn record_missed_submission(&mut self, round: Round) -> bool {
        if !self.can_submit_round(round) {
            return false;
        }

        self.last_opened_round = Some(round);
        self.state = AgentState::AwaitingResult;

        true
    }

    /// Buffers one round result and merges any pending rejection.
    /// Knowledge is updated at the following RoundOpen.
    fn handle_round_result(&mut self, round: Round, mut observations: Vec<Observation>) -> bool {
        if !self.can_accept_result(round) {
            return false;
        }

        for observation in &observations {
            if let ObservationEvent::Island(IslandEvent::Moored { ship, island }) = &observation.observation_event {
                if self.world.as_ref().is_some_and(|world| world.id() == *ship) {
                    self.known_mooring = Some(*island);
                }
            }
        }

        if let Some(obs) = self.pending_rejection.take() {
            observations.push(obs);
        }

        self.latest_observations = Some((round, observations));
        self.state = AgentState::Ready;
        true
    }

    /// Captures the context needed to reconcile a submitted action later.
    /// Hold and actions lacking required context produce no expectation.
    fn build_expectation(action: Action, snapshot: &GameSnapshot) -> Option<Expectation> {
        let kind = match action {
            Action::Move { to } => ExpectationKind::Move {
                destination: to,
                starting_point: snapshot.me().position(),
            },

            Action::Moor { island } => ExpectationKind::Moor { island_id: island },

            Action::AskClue => ExpectationKind::AskClue {
                island_id: snapshot.me().moored_at()?,
            },

            Action::Bombard { target } => ExpectationKind::Bombard { ship_id: target },

            Action::ProposeAlliance { to } => ExpectationKind::ProposeAlliance { ship_id: to },

            Action::AcceptAlliance { proposer } => ExpectationKind::AcceptAlliance { ship_id: proposer },

            Action::BreakAlliance => ExpectationKind::BreakAlliance {
                ship_id: snapshot.me().ally()?,
            },

            Action::Declare => ExpectationKind::Declare {
                cell: snapshot.me().position(),
            },

            Action::Hold => return None,
        };

        Some(Expectation::new(snapshot.round(), kind))
    }

    /// Buffers a rejection for the current submitted round at most once.
    /// Does not allow resubmission; the agent still awaits RoundResult.
    fn handle_rejected(&mut self, round: Round, reason: views::Rejection) -> bool {
        if self.state != AgentState::AwaitingResult
            || self.last_submitted_round != Some(round)
            || self.pending_rejection.is_some()
            || self.last_opened_round != Some(round)
        {
            return false;
        }

        let obs = Observation {
            round,
            observation_event: ObservationEvent::System(SystemEvent::ActionRejected { reason }),
        };

        self.pending_rejection = Some(obs);
        true
    }

    /// Marks the lifecycle as terminated and discards buffered observations.
    fn terminate(&mut self) {
        self.state = AgentState::Terminated;
        self.known_mooring = None;
        self.latest_observations = None;
        self.pending_rejection = None;
    }

    /// Consumes the agent and runs its blocking message loop.
    /// Stops on GameOver or channel disconnection. The send timeout uses
    /// the remaining round budget, including time spent preparing the action.
    pub fn run(mut self) {
        while self.state != AgentState::Terminated {
            let message = match self.receiver.recv() {
                Ok(msg) => msg,
                Err(err) => {
                    let context = self.log_context(self.last_opened_round, Some(Recv));
                    error(context, Fields::default(), err);

                    self.terminate();
                    break;
                }
            };

            self.update_round_scope(&message);

            self.log_adm_to_ship(&message);

            match message {
                AdmiraltyToShip::Welcome(welcome) => {
                    let context = self.log_context(None, Some(Recv));

                    let world = adapt_welcome(welcome);
                    self.initialize_world(world);
                }

                AdmiraltyToShip::RoundOpen {
                    round,
                    deadline_ms,
                    view,
                    token,
                } => {
                    self.ship_round = Some(ShipRound::enter(self.world.as_ref().unwrap().id(), round));
                    let started_at = Instant::now();

                    let budget = Duration::from_millis(u64::from(deadline_ms));

                    // Provisional 5 ms margin for submission, not a protocol guarantee.
                    let deadline = started_at + budget.saturating_sub(Duration::from_millis(5));

                    if !self.can_submit_round(round) {
                        continue;
                    }

                    let Some(world) = self.world.as_ref() else {
                        continue;
                    };

                    let Some(snapshot) = adapt_round_open(round, deadline_ms, view, world, self.known_mooring) else {
                        // A sunk ship must not submit further actions.
                        // Wait for the terminal protocol message.
                        continue;
                    };

                    if !snapshot.me().is_moored() {
                        self.known_mooring = None;
                    }

                    let Some(RoundPlan { action, outbox }) = self.plan_round(&snapshot, deadline) else {
                        continue;
                    };

                    let submission = ShipToAdmiralty::Submit {
                        round,
                        token,
                        action,
                        outbox,
                    };

                    let remaining = budget.saturating_sub(started_at.elapsed());

                    if remaining.is_zero() {
                        warn(
                            self.log_context(Some(round), None),
                            Fields::default(),
                            "Violated round deadline",
                        );
                        self.record_missed_submission(round);
                        continue;
                    }

                    match self.sender.send_timeout(submission, remaining) {
                        Ok(()) => {
                            self.record_submission(action, &snapshot);
                        }

                        Err(SendTimeoutError::Disconnected(_)) => {
                            self.terminate();
                        }

                        Err(SendTimeoutError::Timeout(_)) => {
                            self.record_missed_submission(round);
                        }
                    }
                }

                AdmiraltyToShip::RoundResult {
                    round,
                    view: _,
                    events,
                    inbox,
                } => {
                    let Some(world) = self.world.as_ref() else {
                        continue;
                    };

                    let observations = adapt_round_result(round, events, inbox, world.id());

                    self.handle_round_result(round, observations);
                }

                AdmiraltyToShip::Rejected { round, reason } => {
                    self.handle_rejected(round, reason);
                }

                AdmiraltyToShip::GameOver { .. } => {
                    self.terminate();
                }
            }
        }
    }

    fn log_context(&self, round: Option<Round>, dir: Option<Dir>) -> LogContext {
        let id = self.world.as_ref().unwrap().id();
        LogContext {
            ship: Some(id),
            dir,
            round,
            ..LogContext::new(Ship(id))
        }
    }

    fn log_adm_to_ship(&self, message: &AdmiraltyToShip) {
        let round = match message {
            AdmiraltyToShip::Welcome(_) => None,

            AdmiraltyToShip::RoundOpen { round, .. }
            | AdmiraltyToShip::RoundResult { round, .. }
            | AdmiraltyToShip::Rejected { round, .. }
            | AdmiraltyToShip::GameOver { round, .. } => Some(*round),
        };

        let context = self.log_context(round, Some(Recv));

        info(context, Fields::default(), "AdmiraltyToShip Received");
        message.log(context);

        if let AdmiraltyToShip::GameOver { reason, outcome, .. } = message {
            info(
                context,
                Fields::default(),
                format_args!("Game over: {reason:?}; Outcome: {outcome:?}"),
            );
        }

        if let AdmiraltyToShip::Rejected { reason, .. } = message {
            info(context, Fields::default(), format_args!("Rejection: {reason:?}"));
        }
    }

    fn update_round_scope(&mut self, message: &AdmiraltyToShip) {
        if let AdmiraltyToShip::RoundOpen { round, .. } = message {
            if let Some(world) = self.world.as_ref() {
                self.ship_round = None;
                self.ship_round = Some(ShipRound::enter(world.id(), *round));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::DiplomacyEvent;
    use crate::world::test_support::SnapshotBuilder;
    use clue::Clue;
    use crossbeam_channel::bounded;
    use geometry::{DefaultMap, Map, Terrain};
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
        // These tests call the FSM directly; no channel I/O is required.
        let (_, receiver) = bounded::<AdmiraltyToShip>(4);
        let (sender, _) = bounded::<ShipToAdmiralty>(4);
        ShipAgent::new(receiver, sender)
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
        assert!(!agent.handle_rejected(1, Rejection::NotANeighbour));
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
        assert!(agent.record_submission(Action::Move { to: NEXT }, &first));
        assert_eq!(
            agent.memory.pending_expectation().map(Expectation::kind),
            Some(ExpectationKind::Move {
                starting_point: ORIGIN,
                destination: NEXT
            })
        );
        assert!(!agent.handle_rejected(2, Rejection::RoundError));
        assert!(agent.handle_rejected(1, Rejection::NotANeighbour));
        assert!(!agent.handle_rejected(1, Rejection::AgainstTheWind));
        assert_eq!(agent.state, AgentState::AwaitingResult);
        assert!(agent.handle_round_result(1, Vec::new()));
        assert!(agent.pending_rejection.is_none());
        let (_, observations) = agent.latest_observations.as_ref().expect("buffered result");
        assert_eq!(observations.len(), 1);
        assert_eq!(
            observations[0].observation_event,
            ObservationEvent::System(SystemEvent::ActionRejected {
                reason: Rejection::NotANeighbour,
            })
        );
        let second = SnapshotBuilder::new().round(2).build();
        assert_hold_plan(agent.plan_round(&second, decision_deadline()));
        assert!(agent.memory.pending_expectation().is_none());
        assert_eq!(agent.memory.action_history().len(), 1);

        let history = agent.memory.rejection_history();

        assert_eq!(history.len(), 1);
        assert_eq!(history[0].round(), 1);

        assert_eq!(*history[0].value(), views::Rejection::NotANeighbour);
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
        assert!(!agent.handle_rejected(1, Rejection::RoundError));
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
        assert!(agent.record_submission(Action::Hold, &SnapshotBuilder::new().build()));
        assert!(agent.handle_rejected(1, Rejection::RoundError));
        agent.terminate();
        assert_eq!(agent.state, AgentState::Terminated);
        assert!(agent.pending_rejection.is_none());
        assert!(agent.latest_observations.is_none());
        assert!(!agent.can_submit_round(2));
        assert!(!agent.initialize_world(test_world()));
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
}
