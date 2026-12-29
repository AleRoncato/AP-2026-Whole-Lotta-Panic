use crate::Admiralty;
use crate::types::AdmiraltyState::{Going, Pause, Step};
use crate::types::ShipStatus::Holding;
use crate::types::{RoundPhase, ShipStatus};
use conformance::Chart;
use messages::harness_prelude::{AdmiraltyMessageManager, CartographerToAdmiralty, CommsOutcome};
use std::time::Instant;

impl<C: Chart> Admiralty<C> {
    pub(super) fn poll_cartographer(&mut self, round_phase: RoundPhase) {
        while let CommsOutcome::Success(Some(mess)) = self.message_manager.try_receive_from_cartographer() {
            self.handle_cartographer_command(mess, round_phase);
        }
    }

    pub(super) fn wait_resume(&mut self, phase: RoundPhase) {
        let paused_at = Instant::now();

        while self.state == Pause {
            match self.message_manager.wait_receive_from_cartographer() {
                CommsOutcome::Success(Some(command)) => {
                    self.handle_cartographer_command(command, phase);
                }

                CommsOutcome::NonExistent => {
                    self.state = Going;
                }

                _ => {
                    self.state = Going;
                }
            }
        }

        if phase == RoundPhase::InRound {
            self.message_manager.extend_deadlines(paused_at.elapsed());
        }
    }

    pub(super) fn handle_cartographer_command(&mut self, command: CartographerToAdmiralty, phase: RoundPhase) {
        match command {
            CartographerToAdmiralty::Pause => {
                if self.state != Pause {
                    self.state = Pause;
                    self.wait_resume(phase)
                }
            }

            CartographerToAdmiralty::Resume => {
                self.state = Going;
            }

            CartographerToAdmiralty::Step => {
                if self.state == Pause {
                    self.state = Step;
                }
            }

            CartographerToAdmiralty::SetMode { mode } => match phase {
                RoundPhase::BetweenRounds => {
                    self.turn_mode = mode;
                }
                RoundPhase::InRound => {
                    self.pending_turn_mode = Some(mode);
                }
            },

            CartographerToAdmiralty::SetDeadline { deadline_ms } => match phase {
                RoundPhase::BetweenRounds => {
                    self.deadline_ms = deadline_ms;
                }
                RoundPhase::InRound => {
                    self.pending_deadline = Some(deadline_ms);
                }
            },

            CartographerToAdmiralty::ExpireTurn { ship } => match self.ship_status.get(&ship) {
                Some(ShipStatus::Awaiting) => {
                    self.ship_status.insert(ship, Holding);
                }
                _ => (),
            },

            CartographerToAdmiralty::Dump => {
                // TODO: invia lo stato corrente.
            }
        }
    }
}
