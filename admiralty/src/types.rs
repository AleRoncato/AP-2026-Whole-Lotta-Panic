#[derive(PartialEq, Copy, Clone)]
pub(crate) enum ShipStatus {
    Online,
    Offline,
    Awaiting,
    Holding,
}

#[derive(PartialEq)]
pub(crate) enum AdmiraltyState {
    Going,
    Step,
    Pause,
    Finish,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RoundPhase {
    BetweenRounds,
    InRound,
}
