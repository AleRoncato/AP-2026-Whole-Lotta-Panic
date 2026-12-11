use geometry::DefaultMap;
use logging::{Dir, LogContext, Loggable, Source};
use messages::harness_prelude::AdmiraltyToShip::{GameOver, RoundOpen, RoundResult, Welcome};
use messages::harness_prelude::{AdmiraltyToShip, ShipToAdmiralty};
use shared::{Round, ShipId};
use std::fmt::{Debug, Formatter};

#[derive(Debug)]
pub(crate) struct LogMessageWrapper<'a, T: Debug> {
    pub(crate) message: &'a T,
}

impl Loggable for LogMessageWrapper<'_, AdmiraltyToShip<DefaultMap>> {
    fn kind(&self) -> &'static str {
        match self.message {
            Welcome { .. } => "Welcome",
            RoundOpen { .. } => "RoundOpen",
            RoundResult { .. } => "RoundResult",
            GameOver { .. } => "GameOver",
        }
    }
}

impl Loggable for LogMessageWrapper<'_, ShipToAdmiralty> {
    fn kind(&self) -> &'static str {
        match self.message {
            ShipToAdmiralty::Submit { .. } => "Submit",
        }
    }
}

pub(crate) fn ship_context(id: ShipId, round: Option<Round>, dir: Option<Dir>) -> LogContext {
    LogContext {
        ship: Some(id),
        round,
        dir,
        ..LogContext::new(Source::Ship(id))
    }
}
