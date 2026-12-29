use crate::Admiralty;
use conformance::Chart;
use geometry::DefaultMap;
use messages::harness_prelude::AdmiraltyToShip;
use messages::harness_prelude::AdmiraltyToShip::RoundOpen;
use shared::{Round, ShipId, TurnToken};

impl<C: Chart> Admiralty<C> {
    pub(super) fn create_welcome(&self, ship_id: ShipId) -> AdmiraltyToShip<DefaultMap> {
        AdmiraltyToShip::Welcome {
            ship: ship_id,
            roster: vec![ShipId(0), ShipId(1), ShipId(2), ShipId(3), ShipId(4), ShipId(5)],
            params: self.chart.params(),
            map: self.chart.default_map().clone(),
            weather_seed: self.chart.weather_seed(),
        }
    }

    pub(super) fn create_round_open(&self, token: u64, ship_id: ShipId, round: Round) -> AdmiraltyToShip<DefaultMap> {
        RoundOpen {
            round,
            deadline_ms: self.deadline_ms,
            view: self.chart.view_for(ship_id).unwrap(), //TODO panic if none
            token: TurnToken::new(token),
        }
    }
}
