//! Coordinates the ship's round lifecycle and communication with the Admiralty.
//!
//! The agent owns its persistent subsystems and processes messages sequentially.
//! A valid RoundOpen updates the subsystems before a submission is prepared.
//! trigger a second submission. Brain activation and official message types
//! are still pending.

use crate::agent::log_utils::LogMessageWrapper;
use crate::brain::{Brain, DecisionContext};
use crate::clues::ClueInfos;
use crate::clues::DeclareDecision;
use crate::diplomacy::Diplomacy;
use crate::diplomacy::{RequestInformation, build_outbox};
use crate::memory::{Expectation, ExpectationKind, ShipMemory, update_memory};
use crate::opponents::OpponentMemory;
use crate::routing::legal_moves;
use crate::world::{
    CombatEvent, CommunicationEvent, GameSnapshot, IslandEvent, Observation, ObservationEvent, StaticWorld,
    TreasureEvent, adapt_round_open, adapt_round_result,
};
use crossbeam_channel::{Receiver, SendTimeoutError, Sender};
use geometry::{Cell, DefaultMap, Map, Terrain};
use log::Level::{Error, Info, Warn};
use log::{Level, Log, debug};
use logging::Dir::Recv;
use logging::Source::Ship;
use logging::{Dir, Fields, LogContext, Loggable, ShipRound, Source, error, info, trace, warn};
pub use messages::messages::info_types::Action;
use messages::messages::info_types::Letter;
use messages::messages::message_types::AdmiraltyToShip;
use messages::messages::message_types::ShipToAdmiralty;
use shared::{IslandId, Round, ShipId};
use std::fmt::Display;
use std::time::{Duration, Instant};
use views::Rejection;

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
    id: Option<ShipId>,
    world: Option<StaticWorld>,
    memory: ShipMemory,
    brain: Brain,
    opponents: OpponentMemory,
    clues: Option<ClueInfos>,
    state: AgentState,
    known_mooring: Option<IslandId>,
    last_submitted_round: Option<Round>,
    latest_observations: Option<(Round, Vec<Observation>)>,
    receiver: Receiver<AdmiraltyToShip<DefaultMap>>,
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
    pub(crate) fn new(receiver: Receiver<AdmiraltyToShip<DefaultMap>>, sender: Sender<ShipToAdmiralty>) -> Self {
        Self {
            id: None,
            world: None,
            memory: ShipMemory::new(),
            brain: Brain::default(),
            opponents: OpponentMemory::new(),
            clues: None,
            state: AgentState::AwaitingWelcome,
            known_mooring: None,
            last_submitted_round: None,
            latest_observations: None,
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
            _ => false,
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
            self.id = Some(world.id());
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
        let report = Diplomacy::assess_round(world, snapshot, &self.memory, clues, &self.opponents);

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

        let outbox = build_outbox(world, snapshot, &self.memory, &RequestInformation).into_letters();

        if Instant::now() >= deadline {
            return Some(Self::fallback_plan());
        }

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
            _ => return None,
        };

        Some(Expectation::new(snapshot.round(), kind))
    }

    /// Marks the lifecycle as terminated and discards buffered observations.
    fn terminate(&mut self) {
        self.state = AgentState::Terminated;
        self.known_mooring = None;
        self.latest_observations = None;
    }

    /// Consumes the agent and runs its blocking message loop.
    /// Stops on GameOver or channel disconnection. The send timeout uses
    /// the remaining round budget, including time spent preparing the action.
    pub fn run(mut self) {
        while self.state != AgentState::Terminated {
            let message = match self.receiver.recv() {
                Ok(msg) => msg,
                Err(err) => {
                    let context = Self::log_context(self.last_opened_round, Some(Recv), self.id);
                    Self::log_info(context, Error, Fields::default(), err);

                    self.terminate();
                    break;
                }
            };

            self.update_round_scope(&message);

            self.log_adm_to_ship(&message);

            match message {
                AdmiraltyToShip::Welcome {
                    ship,
                    roster,
                    params,
                    map,
                    weather_seed,
                } => {
                    let world = StaticWorld::new(ship, roster, params, map, weather_seed);
                    self.initialize_world(world);
                }

                AdmiraltyToShip::RoundOpen {
                    round,
                    deadline_ms,
                    view,
                    token,
                } => {
                    let started_at = Instant::now();

                    let budget = Duration::from_millis(u64::from(deadline_ms));

                    // Provisional 5 ms margin for submission,
                    // not a protocol guarantee.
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

                    let log_context = Self::log_context(Some(round), Some(Dir::Send), self.id);
                    Self::log_info(log_context, Info, Fields::default(), format_args!("Action: {action:?}"));
                    outbox.iter().for_each(|o| {
                        Self::log_info(log_context, Info, Fields::default(), format_args!("Letter: {o:?}"))
                    });

                    let submission = ShipToAdmiralty::Submit {
                        round,
                        token,
                        action,
                        outbox,
                    };

                    let remaining = budget.saturating_sub(started_at.elapsed());

                    if remaining.is_zero() {
                        Self::log_info(
                            Self::log_context(Some(round), None, self.id),
                            Warn,
                            Fields::default(),
                            "Violated round deadline",
                        );
                        self.record_missed_submission(round);
                        continue;
                    }
                    let wrapper = LogMessageWrapper { message: &submission };

                    if let Some(ctx) = log_context {
                        wrapper.log(ctx);
                    }

                    match self.sender.send_timeout(submission, remaining) {
                        Ok(()) => {
                            Self::log_info(
                                log_context,
                                Info,
                                Fields::default(),
                                format_args!("Submission status: OK"),
                            );
                            self.record_submission(action, &snapshot);
                        }

                        Err(SendTimeoutError::Disconnected(_)) => {
                            Self::log_info(log_context, Error, Fields::default(), "Submission status: Disconnected");
                            self.terminate();
                        }

                        Err(SendTimeoutError::Timeout(_)) => {
                            Self::log_info(log_context, Warn, Fields::default(), "Submission status: Timeout");
                            self.record_missed_submission(round);
                        }
                    }
                }

                AdmiraltyToShip::RoundResult {
                    round,
                    events,
                    inbox,
                    rejected,
                } => {
                    let log_context = Self::log_context(Some(round), Some(Recv), self.id);
                    if let Some(rej) = &rejected {
                        Self::log_info(log_context, Warn, Fields::default(), format_args!("Rejection: {rej:?}"));
                    }

                    inbox.iter().for_each(|l| {
                        Self::log_info(log_context, Info, Fields::default(), format_args!("Delivered: {l:?}"))
                    });

                    events.iter().for_each(|e| {
                        Self::log_info(log_context, Info, Fields::default(), format_args!("Event: {e:?}"))
                    });

                    if !self.can_accept_result(round) {
                        continue;
                    }

                    let Some(world) = self.world.as_ref() else {
                        continue;
                    };

                    let observations = adapt_round_result(round, events, inbox, rejected, world.id());

                    self.handle_round_result(round, observations);
                }

                AdmiraltyToShip::GameOver { .. } => {
                    self.terminate();
                }
            }
        }
    }

    fn log_context(round: Option<Round>, dir: Option<Dir>, id: Option<ShipId>) -> Option<LogContext> {
        let ship = id?;

        Some(LogContext {
            ship: Some(ship),
            dir,
            round,
            ..LogContext::new(Ship(ship))
        })
    }

    fn log_adm_to_ship(&self, message: &AdmiraltyToShip<DefaultMap>) {
        let mut id = self.id;
        let round = match message {
            AdmiraltyToShip::Welcome { ship, .. } => {
                id = Some(*ship);
                None
            }

            AdmiraltyToShip::RoundOpen { round, .. }
            | AdmiraltyToShip::RoundResult { round, .. }
            | AdmiraltyToShip::GameOver { round, .. } => Some(*round),
        };

        if let Some(context) = Self::log_context(round, Some(Recv), id) {
            info(context, Fields::default(), "AdmiraltyToShip Received");
            let wrapper = LogMessageWrapper { message };
            wrapper.log(context);

            if let AdmiraltyToShip::GameOver { reason, outcome, .. } = message {
                info(
                    context,
                    Fields::default(),
                    format_args!("Game over: {reason:?}; Outcome: {outcome:?}"),
                );
            }
        }
    }

    fn update_round_scope(&mut self, message: &AdmiraltyToShip<DefaultMap>) {
        if let AdmiraltyToShip::RoundOpen { round, .. } = message {
            if let Some(world) = self.world.as_ref() {
                self.ship_round = None;
                self.ship_round = Some(ShipRound::enter(world.id(), *round));
            }
        }
    }

    fn log_info(context: Option<LogContext>, level: Level, fields: Fields, what: impl Display) {
        if let Some(ctx) = context {
            match level {
                Level::Error => error(ctx, fields, what),
                Level::Warn => warn(ctx, fields, what),
                Level::Info => info(ctx, fields, what),
                Level::Debug => {}
                Level::Trace => trace(ctx, fields, what),
            }
        }
    }
}

mod log_utils;
pub(crate) use log_utils::ship_context;
#[cfg(test)]
mod tests;
