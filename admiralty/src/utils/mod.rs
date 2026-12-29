#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum TurnMode {
    Sequential,
    Simultaneous,
}

use geometry::Cell;
use shared::{IslandId, Round, ShipId};
#[non_exhaustive]
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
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
pub(crate) fn generate_turn_token(round: Round, id: ShipId) -> u64 {
    6 * (u64::from(round) - 1) + u64::from(id.0)
}
