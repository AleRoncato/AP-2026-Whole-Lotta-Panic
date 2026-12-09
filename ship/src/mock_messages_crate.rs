//! Temporary protocol definitions for local development.
//!
//! Replace with official contractor types once available.

use crate::agent::Action;
use crate::world::{ObservationEvent, OwnState, SeenShip};

use clue::Clue;
use geometry::{Cell, DefaultMap, Direction};
use shared::{IslandId, Params, Round, Seed, ShipId};

use shared::TurnToken;

#[derive(Debug)]
pub struct Welcome {
    pub ship: ShipId,
    pub roster: Vec<ShipId>,
    pub params: Params,
    pub map: DefaultMap,
    pub weather_seed: Seed,
}

#[derive(Debug)]
pub(crate) struct ShipView {
    pub me: OwnState,
    pub visible_ships: Vec<SeenShip>,
    pub visible_islands: Vec<IslandId>,
    pub wind: Direction,
}

pub(crate) type Event = ObservationEvent;

#[derive(Debug)]
pub struct Letter {
    pub to: ShipId,
    pub clues: Vec<Clue>,
    pub text: String,
}

#[derive(Debug)]
pub struct Delivered {
    pub round: Round,
    pub clues: Vec<Clue>,
    pub text: String,
    pub from: ShipId,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum EndReason {
    Sunk,
    Declared,
    RoundCap,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct ShipStanding {
    pub ship: ShipId,
    pub full_clues: u8,
    pub sunk_round: Option<Round>,
}

#[non_exhaustive]
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    Declared { winner: ShipId, treasure: Cell },

    RoundCap { ranking: [ShipStanding; 6] },

    AllSunk { ranking: [ShipStanding; 6] },
}

#[non_exhaustive]
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Rejection {
    WrongRound { open: Round },
    StaleToken,
    NotANeighbour,
    OutsideArchipelago,
    CellIsLand,
    CellOccupied { by: ShipId },
    AgainstTheWind,
    NotAdjacentToIsland,
    NoBerth,
    IslandRefused,
    NotMoored,
    OutOfRange,
    NotVisible,
    NoSuchShip,
    AlreadyAllied,
    NoSuchProposal,
    NotAllied,
    TargetHasSunk,
    TooMuchMail,
}

#[non_exhaustive]
#[derive(Debug)]
pub(crate) enum AdmiraltyToShip {
    Welcome(Welcome),

    RoundOpen {
        round: Round,
        deadline_ms: u32,
        view: ShipView,
        token: TurnToken,
    },

    RoundResult {
        round: Round,
        view: ShipView,
        events: Vec<Event>,
        inbox: Vec<Delivered>,
    },

    Rejected {
        round: Round,
        reason: Rejection,
    },

    GameOver {
        round: Round,
        reason: EndReason,
        outcome: Option<Outcome>,
    },
}

#[non_exhaustive]
#[derive(Debug)]
pub(crate) enum ShipToAdmiralty {
    Submit {
        round: Round,
        token: TurnToken,
        action: Action,
        outbox: Vec<Letter>,
    },
}
