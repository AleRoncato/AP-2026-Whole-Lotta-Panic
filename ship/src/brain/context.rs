use std::time::Instant;

use crate::clues::ClueInfos;
use crate::diplomacy::DiplomaticReport;
use crate::memory::ShipMemory;
use crate::opponents::OpponentMemory;
use crate::world::{GameSnapshot, Observation, StaticWorld};
use geometry::Cell;

/// Information available during the decision cycle.
pub(crate) struct DecisionContext<'a> {
    /// What the Ship learned at the start of the game.
    pub(crate) world: &'a StaticWorld,
    /// What the Ship sees in this round.
    pub(crate) snapshot: &'a GameSnapshot,
    /// The diplomatic assessment of this round.
    pub(crate) report: &'a DiplomaticReport,

    /// What happened in the previous round.
    pub(crate) observations: &'a [Observation],

    /// What the Ship remembers from past rounds, already updated with
    /// the observations of this round.
    pub(crate) memory: &'a ShipMemory,

    pub(crate) opponents: &'a OpponentMemory,

    pub(crate) clues: &'a ClueInfos,

    /// The Treasure's cell, if the Clues we hold make it certain.
    ///
    /// Comes from the Clue tracker (`DeclareDecision::Certain`); `None` when
    /// the Clues still leave more than one cell.
    pub(crate) trusted_treasure: Option<Cell>,

    /// When the Brain must stop working, to submit in time.
    pub(crate) deadline: Instant,

    /// Ship's clue manager.
    pub(crate) clues: &'a ClueInfos,
}

impl DecisionContext<'_> {
    pub(crate) fn has_time(&self) -> bool {
        Instant::now() < self.deadline
    }
}
