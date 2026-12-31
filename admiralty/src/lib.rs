//! Turn scheduling and communication between game components.

use crate::types::AdmiraltyState::{Finish, Going, Pause, Step};
use crate::types::RoundPhase::BetweenRounds;
use crate::types::ShipStatus::{Holding, Offline, Online};
use crate::types::{AdmiraltyState, RoundPhase, ShipStatus};
use crate::utils::generate_turn_token;
use conformance::Chart;
use geometry::{DefaultMap, Map};
use messages::harness_prelude::AdmiraltyToShip::RoundOpen;
use messages::harness_prelude::{
    AdmiraltyChannelManager, AdmiraltyMessageManager, AdmiraltyToShip, CartographerToAdmiralty, ChannelGenerator,
    CommsOutcome, ShipToAdmiralty,
};
use shared::{Round, ShipId, TurnMode, TurnToken};
use std::collections::BTreeMap;
use std::time::Instant;
mod cartographer;
mod logging;
mod order;
mod replay;
mod round_mode;
mod types;
pub mod utils;

mod message;

pub struct Admiralty<C: Chart> {
    chart: C,

    //Communication
    message_manager: AdmiraltyChannelManager<DefaultMap>,

    turn_order: [ShipId; 6],
    turn_mode: TurnMode,
    pending_turn_mode: Option<TurnMode>,

    ship_status: BTreeMap<ShipId, ShipStatus>,
    deadline_ms: u32,
    pending_deadline: Option<u32>,

    state: AdmiraltyState,
}

impl<C: Chart> Admiralty<C> {
    pub fn new(chart: C, message_manager: AdmiraltyChannelManager<DefaultMap>) -> Self {
        Admiralty {
            deadline_ms: chart.params().round_deadline_ms,
            chart,
            message_manager,
            turn_order: [ShipId(0), ShipId(1), ShipId(2), ShipId(3), ShipId(4), ShipId(5)],
            turn_mode: TurnMode::Sequential,
            state: Going,
            ship_status: BTreeMap::new(),
            pending_deadline: None,
            pending_turn_mode: None,
        }
    }

    pub fn run(&mut self) {
        //TODO crea ordine random.

        //WELCOME
        for id in &self.turn_order {
            match self.message_manager.send_to_ship(*id, self.create_welcome(*id)) {
                CommsOutcome::Success(_) => {
                    self.ship_status.insert(*id, Online);
                }
                CommsOutcome::NonExistent => {}
                _ => {
                    self.ship_status.insert(*id, Offline);
                }
            }
        }

        //ROUND LOOP
        let mut outcome = None;
        while self.state != Finish {
            if let Some(nextmode) = self.pending_turn_mode.take() {
                self.turn_mode = nextmode;
            }
            if let Some(nextdead) = self.pending_deadline.take() {
                self.deadline_ms = nextdead;
            }

            if self.state == Pause {
                self.wait_resume(BetweenRounds);
            }

            //ROUND OPEN
            //resetto quelli holding
            self.ship_status.values_mut().for_each(|v| {
                if *v == Holding {
                    *v = Online;
                }
            });

            self.poll_cartographer(BetweenRounds);

            match self.turn_mode {
                TurnMode::Simultaneous => {
                    outcome = self.play_simultaneous();
                }
                TurnMode::Sequential => {
                    outcome = self.play_sequential();
                }
            }

            if outcome.is_some() {
                self.state = Finish;
            }
        }
    }
}
