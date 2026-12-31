use crate::Admiralty;
use crate::types::RoundPhase::InRound;
use crate::types::ShipStatus::{Awaiting, Holding, Offline, Online};
use crate::utils::Action::Hold;
use crate::utils::generate_turn_token;
use conformance::Chart;
use geometry::DefaultMap;
use messages::harness_prelude::{
    Action, AdmiraltyMessageManager, AdmiraltyToShip, CommsOutcome, Delivered, Outcome, ShipOrCartographer,
    ShipToAdmiralty,
};
use shared::{ShipId, TurnToken};
use std::collections::BTreeMap;
use views::Rejection;
use views::Rejection::MailRefused;

impl<C: Chart> Admiralty<C> {
    pub(super) fn play_simultaneous(&mut self) -> Option<Outcome> {
        let round = self.chart.round();

        //OPEN ROUND
        for id in &self.turn_order {
            if let Some(Online) = self.ship_status.get(id)
                && !self.chart.is_sunken(*id)
            {
                //TODO manda messaggio se non successful holda.
                let message = self.create_round_open(generate_turn_token(round, *id), *id, round);

                match self.message_manager.send_to_ship(*id, message) {
                    CommsOutcome::Success(_) => {
                        self.ship_status.insert(*id, Awaiting);
                    }
                    CommsOutcome::NonExistent => {
                        self.ship_status.insert(*id, Offline);
                    }
                    _ => {
                        self.ship_status.insert(*id, Holding);
                    }
                }
            }
        }

        //WAIT SUBMISSION
        let mut submissions: BTreeMap<ShipId, ShipToAdmiralty> = BTreeMap::new();
        for id in &self
            .turn_order
            .clone()
            .iter()
            .filter(|id| !self.chart.is_sunken(**id))
            .collect::<Vec<&ShipId>>()
        {
            if let Some(submission) = self.wait_for_submission(**id) {
                submissions.insert(**id, submission);
            }
        }

        let mut rejections = BTreeMap::new();
        for id in &self.turn_order.clone() {
            if let Some(rej) = self.check_submission(&submissions, *id) {
                rejections.insert(*id, rej);
                submissions.remove(id);
            }
        }

        //APPLY submissions
        for id in &self.turn_order.clone() {
            if self.chart.is_sunken(*id) {
                continue;
            }
            if let Some(rej) = self.apply_submission(&submissions, *id) {
                rejections.insert(*id, rej);
            }
            if let Some(outcome) = self.chart.outcome() {
                //TODO: potrebbero esserci altre azioni
                return Some(outcome);
            }
        }

        None
    }

    //TODO al momento di invio non mandare se la barca destinataria è offline o sunked.
    fn build_inbox(
        &self,
        submissions: &BTreeMap<ShipId, ShipToAdmiralty>,
        rejections: &BTreeMap<ShipId, Option<Rejection>>,
    ) -> BTreeMap<ShipId, Vec<Delivered>> {
        let mut ret = BTreeMap::<ShipId, Vec<Delivered>>::new();

        for (id, sub) in submissions {
            if matches!(
                rejections.get(id),
                Some(Some(Rejection::RoundError | Rejection::MailRefused))
            ) {
                continue;
            }

            match sub {
                ShipToAdmiralty::Submit { round, outbox, .. } => {
                    for l in outbox {
                        ret.entry(l.to).or_default().push(Delivered {
                            round: *round,
                            from: *id,
                            clues: l.clues.clone(),
                            text: l.text.clone(),
                        });
                    }
                }
            }
        }

        ret
    }
    fn wait_for_submission(&mut self, id: ShipId) -> Option<ShipToAdmiralty> {
        while self.ship_status.get(&id) == Some(&Awaiting) {
            match self.message_manager.receive_from_ship_or_cartographer(id) {
                CommsOutcome::Success(Some(ShipOrCartographer::Cartographer(c))) => {
                    self.handle_cartographer_command(c, InRound);
                }

                CommsOutcome::Success(Some(ShipOrCartographer::Ship(s))) => {
                    self.ship_status.insert(id, Online);
                    return Some(s);
                }

                CommsOutcome::TimeOut => {
                    self.ship_status.insert(id, Holding);
                }

                CommsOutcome::NonExistent => {
                    self.ship_status.insert(id, Offline);
                }

                _ => {
                    // Risultato inatteso: da loggare.
                    self.ship_status.insert(id, Holding);
                }
            }
        }

        None
    }

    //checks the format validity of the submission, holds if it is not correct
    fn check_submission(&self, submissions: &BTreeMap<ShipId, ShipToAdmiralty>, id: ShipId) -> Option<Rejection> {
        if let Some(sub) = submissions.get(&id) {
            match sub {
                ShipToAdmiralty::Submit {
                    round,
                    token,
                    action,
                    outbox,
                } => {
                    //invalid turn token
                    if token.clone() != TurnToken::new(generate_turn_token(self.chart.round(), id)) {
                        return Some(Rejection::RoundError);
                    }
                    //max 3 letters
                    if outbox.len() > 3 {
                        return Some(Rejection::MailRefused); //TODO intanto lascio cosi ma manca la motivazione
                    }
                    if outbox.iter().any(|l| l.clues.len() > 4 || l.text.chars().count() > 256) {
                        return Some(Rejection::MailRefused); //TODO intanto lascio cosi ma manca la motivazione
                    }
                    //controllo se il destinatario esiste
                    if outbox.iter().any(|l| self.ship_status.get(&l.to).is_none()) {
                        return Some(Rejection::MailRefused); //TODO come sopra
                    }
                }
            }
        }
        None
    }

    fn apply_submission(&mut self, submissions: &BTreeMap<ShipId, ShipToAdmiralty>, id: ShipId) -> Option<Rejection> {
        if let Some(ShipToAdmiralty::Submit {
            round,
            token,
            action,
            outbox,
        }) = submissions.get(&id)
        {
            match self.chart.validate(id, action) {
                Ok(res) => {
                    self.chart.apply(res);
                }
                Err(rej) => return Some(rej),
            }
        }
        //se non ce una sub allora holda, copre sia i casi in cui state = HOlding che gli altri
        else if !self.chart.is_sunken(id) {
            if let Ok(hold) = self.chart.validate(id, &Action::Hold) {
                self.chart.apply(hold);
            }
        }
        None
    }
    pub(super) fn play_sequential(&mut self) -> Option<Outcome> {
        todo!()
    }
}
