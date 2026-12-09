//! How much the exploration goals are worth: benefits, costs, risks
//! and the utility made of them, on the shared 0-1000 scale.

use crate::brain::DecisionContext;
use crate::memory::IslandStats;
use geometry::Cell;
use shared::Round;

// Benefits of exploring an island, on the 0-1000 scale, by what we know
// of it (see `IslandStatus`). Placeholders until we agree on them.

/// The island never gave us anything: it may hold a whole new Clue.
pub(super) const BENEFIT_UNVISITED: u32 = 800;
/// The island gave us a Clue: going back may only make it stronger.
pub(super) const BENEFIT_CLUE_RECEIVED: u32 = 400;
/// The island refused us a Clue recently: it may refuse again.
pub(super) const BENEFIT_REFUSED: u32 = 200;

// Weights of benefit, cost and risk. They are placeholders until
// we agree on them.
pub(super) const W_BENEFIT: u32 = 2;
pub(super) const W_COST: u32 = 1;
pub(super) const W_RISK: u32 = 2;
pub(super) const RISK_PER_ENEMY: u32 = 500;
pub(super) const MAX_FACTOR: u32 = 1_000;

/// Rounds a refusal counts as recent: the island is skipped after a
/// refused `Moor`, and worth less after a refused Clue. A placeholder.
pub(super) const REFUSAL_COOLDOWN: Round = 10;

/// What we know of an island, as far as exploring it is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IslandStatus {
    /// It never answered us: no stats, or only a wait we did not finish.
    Unvisited,
    /// It has nothing more to offer.
    Exhausted,
    /// It recently refused our `Moor`.
    MoorRejected,
    /// It recently refused us a Clue.
    ClueRefused,
    /// It gave us a Clue. We cannot tell if it is the full one: we know
    /// that only once the island says it has nothing more (`Exhausted`).
    ClueReceived,
}

/// Rounds left before the round cap, the current one included.
pub(super) fn rounds_left(ctx: &DecisionContext<'_>) -> u32 {
    ctx.world
        .params()
        .round_cap
        .saturating_sub(ctx.snapshot.round())
        .saturating_add(1)
}

/// Risk of staying near an island with these cells, from 0 to
/// `MAX_FACTOR`: `RISK_PER_ENEMY` for each ship seen this round within
/// bombard range of a cell, ourselves and our ally excluded. Ships out of
/// sight are unknown, so the risk may be higher than this.
pub(super) fn island_risk(ctx: &DecisionContext<'_>, cells: &[Cell]) -> u32 {
    let my_id = ctx.world.id();
    let bombard_range = ctx.world.params().bombard_range;
    let ally = ctx.snapshot.me().ally();

    let enemies_near = ctx
        .snapshot
        .visible_ships()
        .iter()
        .filter(|ship| ship.id() != my_id && Some(ship.id()) != ally)
        .filter(|ship| {
            cells
                .iter()
                .any(|&cell| cell.distance(ship.position()) <= bombard_range)
        })
        .count();

    let enemies_near = u32::try_from(enemies_near).unwrap_or(u32::MAX);

    enemies_near.saturating_mul(RISK_PER_ENEMY).min(MAX_FACTOR)
}

/// Reads what we know of an island from its stats, at round `now`.
///
/// The checks go from the strongest to the weakest: an exhausted island
/// stays exhausted, a recent refusal hides an older Clue, and an island
/// with no stats, or only an unfinished wait, counts as unvisited.
pub(super) fn island_status(stats: Option<&IslandStats>, now: Round) -> IslandStatus {
    let Some(stats) = stats else {
        return IslandStatus::Unvisited;
    };

    if stats.exhausted() {
        return IslandStatus::Exhausted;
    }

    if stats
        .last_moor_rejected()
        .is_some_and(|round| now.saturating_sub(round) < REFUSAL_COOLDOWN)
    {
        return IslandStatus::MoorRejected;
    }

    if stats
        .last_clue_refused()
        .is_some_and(|round| now.saturating_sub(round) < REFUSAL_COOLDOWN)
    {
        return IslandStatus::ClueRefused;
    }

    if stats.last_clue().is_some() {
        return IslandStatus::ClueReceived;
    }

    IslandStatus::Unvisited
}

/// Returns the benefit of exploring an island with this status, or
/// `None` if the island should not be explored now.
pub(super) fn island_benefit(status: IslandStatus) -> Option<u32> {
    match status {
        IslandStatus::Unvisited => Some(BENEFIT_UNVISITED),
        IslandStatus::ClueReceived => Some(BENEFIT_CLUE_RECEIVED),
        IslandStatus::ClueRefused => Some(BENEFIT_REFUSED),
        IslandStatus::Exhausted | IslandStatus::MoorRejected => None,
    }
}

/// Rounds still to wait at round `now`, from the last `WaitingForClue`:
/// 0 if the island never asked us to wait, or the wait is over.
///
/// The wait may come from an earlier visit: leaving resets it, but the
/// stats do not record when we moored. Then we wait longer than needed,
/// until the island answers again.
pub(super) fn remaining_wait(stats: Option<&IslandStats>, now: Round) -> u32 {
    stats
        .and_then(|stats| stats.last_waiting())
        .map_or(0, |wait| wait.value().saturating_sub(wait.age(now)))
}

/// Cost of spending `rounds` of the `rounds_left`, from 0 to `MAX_FACTOR`.
pub(super) fn time_cost(rounds: u32, rounds_left: u32) -> u32 {
    (rounds.saturating_mul(MAX_FACTOR) / rounds_left).min(MAX_FACTOR)
}

/// Utility from 0 to `MAX_FACTOR`: the weighted mean of the benefit, how
/// cheap it is (`MAX_FACTOR − cost`) and how safe (`MAX_FACTOR − risk`).
pub(super) fn utility(benefit: u32, cost: u32, risk: u32) -> u32 {
    (W_BENEFIT * benefit + W_COST * (MAX_FACTOR.saturating_sub(cost)) + W_RISK * (MAX_FACTOR.saturating_sub(risk)))
        / (W_BENEFIT + W_COST + W_RISK)
}

/// Utility of a goal worth `benefit`, near `cells`, that takes `rounds`
/// rounds to reach plus one to act on (`Moor`, `AskClue` or `Declare`).
/// `None` if they do not fit in the rounds left before the round cap.
pub(super) fn score(ctx: &DecisionContext<'_>, benefit: u32, rounds: u32, cells: &[Cell]) -> Option<u32> {
    let rounds_left = rounds_left(ctx);

    if rounds.saturating_add(1) > rounds_left {
        return None;
    }

    let cost = time_cost(rounds, rounds_left);
    let risk = island_risk(ctx, cells);

    Some(utility(benefit, cost, risk))
}
