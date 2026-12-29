use crate::Admiralty;
use conformance::Chart;
use geometry::DefaultMap;
use messages::harness_prelude::{AdmiraltyMessageManager, AdmiraltyToShip, CommsOutcome};
use crate::types::ShipStatus::{Awaiting, Holding, Offline, Online};
use crate::utils::generate_turn_token;

impl<C: Chart> Admiralty<C> {
    pub(super) fn play_simultaneous(&mut self) {

        let round = self.chart.round();

        for (id,st) in &self.ship_status {
            if *st == Online {
                //TODO manda messaggio se non successful holda.
                let message = self.create_round_open(generate_turn_token(round, *id), *id, round);

                match self.message_manager.send_to_ship(*id,message) {
                    CommsOutcome::Success(_) => {self.ship_status.insert(*id,Awaiting);}
                    CommsOutcome::NonExistent => {self.ship_status.insert(*id,Offline);}
                    _ => {self.ship_status.insert(*id,Holding);}
                }
            }
        });
    }

    pub(super) fn play_sequential(&mut self) {}
}
