//! Decisions about gathering Clues and winning: the `Explore`, `GatherClue`
//! and `ReachTreasure` states.

use crate::agent::Action;
use crate::brain::state::State;
use crate::brain::{DecisionContext, DecisionModule, StateEvaluation};
use crate::memory::IslandStats;
use crate::routing::{NavGoal, RouteStatus, RouteStep, SearchParams, min_steps_to_island, plan_route};
use crate::world::SeenShip;
use geometry::Cell;
use shared::{IslandId, Round};
use std::collections::HashMap;

// Benefits of exploring an island, on the 0-1000 scale, by what we know
// of it (see `IslandStatus`). Placeholders until we agree on them.

/// The island never gave us anything: it may hold a whole new Clue.
const BENEFIT_UNVISITED: u32 = 800;
/// The island gave us a Clue: going back may only make it stronger.
const BENEFIT_CLUE_RECEIVED: u32 = 400;
/// The island refused us a Clue recently: it may refuse again.
const BENEFIT_REFUSED: u32 = 200;

// Weights of benefit, cost and risk. They are placeholders until
// we agree on them.
const W_BENEFIT: u32 = 2;
const W_COST: u32 = 1;
const W_RISK: u32 = 2;
const RISK_PER_ENEMY: u32 = 500;
const MAX_FACTOR: u32 = 1_000;

/// Rounds a refusal counts as recent: the island is skipped after a
/// refused `Moor`, and worth less after a refused Clue. A placeholder.
const REFUSAL_COOLDOWN: Round = 10;

/// What we know of an island, as far as exploring it is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IslandStatus {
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

/// Decision module for the `Explore`, `GatherClue` and `ReachTreasure` states.
#[cfg_attr(not(test), expect(dead_code, reason = "The Agent does not run the Brain yet"))]
pub(crate) struct ExplorationModule;

impl DecisionModule for ExplorationModule {
    /// Proposes `Explore` for each island worth visiting (see
    /// [`evaluate_explore`]), `GatherClue` for the island we are moored at
    /// (see [`evaluate_gather`]) and `ReachTreasure` once the treasure cell
    /// is certain (see [`evaluate_treasure`]).
    fn evaluate(ctx: &DecisionContext<'_>, _current: State, candidates: &mut Vec<StateEvaluation>) {
        evaluate_explore(ctx, ctx.world.islands(), candidates);
        evaluate_gather(ctx, ctx.world.islands(), candidates);
        evaluate_treasure(ctx, candidates);
    }

    /// Returns this round's action for an exploration state.
    ///
    /// Holds for `Explore` without an island, which has no target.
    fn select_action(ctx: &DecisionContext<'_>, state: State) -> Action {
        match state {
            State::Explore { island: Some(id) } => select_action_explore(ctx, ctx.world.islands(), id),
            State::GatherClue { island } => select_action_gather(ctx, island),
            State::ReachTreasure { destination } => select_action_treasure(ctx, destination),
            // `Explore` without an island has no target; the other states
            // belong to other modules.
            _ => Action::Hold,
        }
    }
}

/// Proposes one `Explore` candidate for each island worth visiting.
///
/// Islands are visited in ascending id order, so equal utilities are
/// always broken the same way. An island is skipped if we are moored
/// there, if it is exhausted or recently refused our `Moor` (see
/// [`island_status`]), if it has no cells, or if reaching it and mooring
/// do not fit in the rounds left before the round cap.
///
/// The utility is computed by [`utility`], with factors from 0 to 1000:
/// the benefit depends on what we know of the island (see
/// [`island_benefit`]), the cost grows with the steps to the island
/// compared with the rounds left, the risk grows with the enemies
/// visible within bombard range of the island.
#[cfg_attr(not(test), expect(dead_code, reason = "The Agent does not run the Brain yet"))]
fn evaluate_explore(
    ctx: &DecisionContext<'_>,
    islands: &HashMap<IslandId, Vec<Cell>>,
    candidates: &mut Vec<StateEvaluation>,
) {
    let me = ctx.snapshot.me();
    let now = ctx.snapshot.round();

    // Sorting by ids to keep a deterministic order, as the HashMap
    // does not keep a fixed order.
    let mut island_ids: Vec<IslandId> = islands.keys().copied().collect();
    island_ids.sort_unstable();

    for id in island_ids {
        let cells = &islands[&id];

        let Some(benefit) = island_benefit(island_status(ctx.memory.island_stats(id), now)) else {
            continue;
        };

        if me.moored_at() == Some(id) {
            continue;
        }

        let Some(steps) = min_steps_to_island(cells, me.position()) else {
            continue;
        };

        let Some(utility) = score(ctx, benefit, steps, cells) else {
            continue;
        };

        candidates.push(StateEvaluation {
            state: State::Explore { island: Some(id) },
            utility,
        });
    }
}

/// Proposes `GatherClue` for the island we are moored at, if any.
///
/// The island is skipped if it has nothing more to offer (see
/// [`island_status`]) or if the wait it asked for, plus the `AskClue`,
/// does not fit in the rounds left before the round cap.
///
/// The utility has the same form and weights as in [`evaluate_explore`],
/// so that the two compare: `B` is the same benefit, `C` grows with the
/// rounds still to wait instead of the steps to sail, `R` is the risk
/// near the island, where a moored ship cannot dodge.
#[cfg_attr(not(test), expect(dead_code, reason = "The Agent does not run the Brain yet"))]
fn evaluate_gather(
    ctx: &DecisionContext<'_>,
    islands: &HashMap<IslandId, Vec<Cell>>,
    candidates: &mut Vec<StateEvaluation>,
) {
    let Some(island) = ctx.snapshot.me().moored_at() else {
        return;
    };

    let Some(island_cells) = islands.get(&island) else {
        return;
    };

    let stats = ctx.memory.island_stats(island);

    let now = ctx.snapshot.round();
    let Some(benefit) = island_benefit(island_status(stats, now)) else {
        return;
    };

    let wait = remaining_wait(stats, now);

    let Some(utility) = score(ctx, benefit, wait, island_cells) else {
        return;
    };

    candidates.push(StateEvaluation {
        state: State::GatherClue { island },
        utility,
    });
}

/// Proposes `ReachTreasure` for the treasure cell, once the Clues leave
/// only one (`trusted_treasure`).
///
/// It is skipped if we are already on it, as the Brain then declares it,
/// or if sailing there and declaring do not fit in the rounds left.
///
/// The utility has the same form and weights as in [`evaluate_explore`],
/// with the highest benefit: winning is worth more than any Clue. The
/// cost is the distance, a lower bound of the steps, compared with the
/// rounds left; the risk is the one near the treasure cell.
#[cfg_attr(not(test), expect(dead_code, reason = "The Agent does not run the Brain yet"))]
fn evaluate_treasure(ctx: &DecisionContext<'_>, candidates: &mut Vec<StateEvaluation>) {
    let Some(treasure) = ctx.trusted_treasure else {
        return;
    };

    let position = ctx.snapshot.me().position();
    let distance = position.distance(treasure);

    if position == treasure {
        return;
    }

    let Some(utility) = score(ctx, MAX_FACTOR, distance, &[treasure]) else {
        return;
    };

    candidates.push(StateEvaluation {
        state: State::ReachTreasure { destination: treasure },
        utility,
    });
}

/// Returns this round's action to explore `island`.
///
/// Plans one route to the island and returns its first step, also
/// when the search ran out of budget and the route is partial: a move
/// or a hold. Once the ship is next to the island it returns `Moor`.
/// If no route is found, it holds and plans again in the next round.
#[cfg_attr(not(test), expect(dead_code, reason = "The Agent does not run the Brain yet"))]
fn select_action_explore(
    ctx: &DecisionContext<'_>,
    islands: &HashMap<IslandId, Vec<Cell>>,
    island: IslandId,
) -> Action {
    // Visible ships block their cells only now: the routing lets us
    // enter them from the next round, when they may have moved.
    let occupied: Vec<Cell> = ctx.snapshot.visible_ships().iter().map(SeenShip::position).collect();

    // No rock hits: one search for now. Weighing a rock needs a
    // second search with rock hits allowed, to compare the two.
    let params = SearchParams::from_world(ctx.world, ctx.snapshot, false);

    let route = plan_route(
        ctx.world.map(),
        islands,
        ctx.snapshot.me().position(),
        NavGoal::ReachIsland(island),
        &occupied,
        params,
    );

    match route.steps.first() {
        Some(RouteStep::Move(cell)) => Action::Move { to: *cell },
        // Next to the island: `Explore` moors by itself, so the ship can play
        // without `GatherClue`. `GatherClue` will take over once it exists.
        None if route.status == RouteStatus::ReachedGoal => Action::Moor { island },
        // A planned wait for the wind, no route before the round cap, or a
        // partial plan that found no closer cell.
        Some(RouteStep::Hold) | None => Action::Hold,
    }
}

/// Returns this round's action to gather the Clue of `island`.
///
/// Asks for the Clue when we are moored there and the island did not
/// ask us to wait; otherwise holds, which keeps us moored while the
/// wait goes on.
#[cfg_attr(not(test), expect(dead_code, reason = "The Agent does not run the Brain yet"))]
fn select_action_gather(ctx: &DecisionContext<'_>, island: IslandId) -> Action {
    if ctx.snapshot.me().moored_at() == Some(island)
        && remaining_wait(ctx.memory.island_stats(island), ctx.snapshot.round()) == 0
    {
        return Action::AskClue;
    }

    Action::Hold
}

/// Returns this round's action to reach the treasure at `destination`.
///
/// Plans one route to the cell and returns its first step, a move or a
/// hold; the Brain declares the treasure once we are on it.
#[cfg_attr(not(test), expect(dead_code, reason = "The Agent does not run the Brain yet"))]
fn select_action_treasure(ctx: &DecisionContext<'_>, destination: Cell) -> Action {
    // Visible ships block their cells only now: the routing lets us
    // enter them from the next round, when they may have moved.
    let occupied: Vec<Cell> = ctx.snapshot.visible_ships().iter().map(SeenShip::position).collect();

    // No rock hits: one search for now. Weighing a rock needs a
    // second search with rock hits allowed, to compare the two.
    let params = SearchParams::from_world(ctx.world, ctx.snapshot, false);

    let route = plan_route(
        ctx.world.map(),
        ctx.world.islands(),
        ctx.snapshot.me().position(),
        NavGoal::ReachCell(destination),
        &occupied,
        params,
    );

    match route.steps.first() {
        Some(RouteStep::Move(cell)) => Action::Move { to: *cell },
        // On the treasure: the Brain declares it before asking us (P0), so
        // this should not happen.
        None if route.status == RouteStatus::ReachedGoal => Action::Hold,
        // A planned wait for the wind, no route before the round cap, or a
        // partial plan that found no closer cell.
        Some(RouteStep::Hold) | None => Action::Hold,
    }
}

/// Rounds left before the round cap, the current one included.
fn rounds_left(ctx: &DecisionContext<'_>) -> u32 {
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
fn island_risk(ctx: &DecisionContext<'_>, cells: &[Cell]) -> u32 {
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
fn island_status(stats: Option<&IslandStats>, now: Round) -> IslandStatus {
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
fn island_benefit(status: IslandStatus) -> Option<u32> {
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
fn remaining_wait(stats: Option<&IslandStats>, now: Round) -> u32 {
    stats
        .and_then(|stats| stats.last_waiting())
        .map_or(0, |wait| wait.value().saturating_sub(wait.age(now)))
}

/// Cost of spending `rounds` of the `rounds_left`, from 0 to `MAX_FACTOR`.
fn time_cost(rounds: u32, rounds_left: u32) -> u32 {
    (rounds.saturating_mul(MAX_FACTOR) / rounds_left).min(MAX_FACTOR)
}

/// Utility from 0 to `MAX_FACTOR`: the weighted mean of the benefit, how
/// cheap it is (`MAX_FACTOR − cost`) and how safe (`MAX_FACTOR − risk`).
fn utility(benefit: u32, cost: u32, risk: u32) -> u32 {
    (W_BENEFIT * benefit + W_COST * (MAX_FACTOR.saturating_sub(cost)) + W_RISK * (MAX_FACTOR.saturating_sub(risk)))
        / (W_BENEFIT + W_COST + W_RISK)
}

/// Utility of a goal worth `benefit`, near `cells`, that takes `rounds`
/// rounds to reach plus one to act on (`Moor`, `AskClue` or `Declare`).
/// `None` if they do not fit in the rounds left before the round cap.
fn score(ctx: &DecisionContext<'_>, benefit: u32, rounds: u32, cells: &[Cell]) -> Option<u32> {
    let rounds_left = rounds_left(ctx);

    if rounds.saturating_add(1) > rounds_left {
        return None;
    }

    let cost = time_cost(rounds, rounds_left);
    let risk = island_risk(ctx, cells);

    Some(utility(benefit, cost, risk))
}

#[cfg(test)]
mod tests;
