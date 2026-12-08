//! Decisions about gathering Clues and winning: the `Explore`, `GatherClue`
//! and `ReachTreasure` states.

use crate::agent::Action;
use crate::brain::state::State;
use crate::brain::{DecisionContext, DecisionModule, StateEvaluation};
use crate::routing::{NavGoal, RouteStatus, RouteStep, SearchParams, min_steps_to_island, plan_route};
use crate::world::SeenShip;
use geometry::Cell;
use shared::IslandId;
use std::collections::HashMap;

/// Benefit of exploring any island, on the 0-10 scale.
// TODO: replace with per-island stats from ShipMemory (visited, refused, full Clue).
const EXPLORE_BENEFIT: i32 = 6;

// Weights of benefit, cost and risk. They are placeholders until
// we agree on them.
const W_BENEFIT: i32 = 2;
const W_COST: i32 = 1;
const W_RISK: i32 = 2;
const RISK_PER_ENEMY: i32 = 5;
const MAX_FACTOR: i32 = 10;

/// Decision module for the `Explore`, `GatherClue` and `ReachTreasure` states.
#[cfg_attr(not(test), expect(dead_code, reason = "The Agent does not run the Brain yet"))]
pub(crate) struct ExplorationModule;

impl DecisionModule for ExplorationModule {
    /// Proposes the exploration states worth pursuing this round.
    ///
    /// For now, only `Explore`, one candidate per island
    /// (see [`evaluate_explore`]).
    fn evaluate(ctx: &DecisionContext<'_>, _current: State, candidates: &mut Vec<StateEvaluation>) {
        evaluate_explore(ctx, ctx.world.islands(), candidates);
    }

    /// Returns this round's action for an exploration state.
    ///
    /// Holds for the states not written yet (`GatherClue`,
    /// `ReachTreasure`) and for `Explore` without an island.
    fn select_action(ctx: &DecisionContext<'_>, state: State) -> Action {
        match state {
            State::Explore { island: Some(id) } => select_action_explore(ctx, ctx.world.islands(), id),
            // `GatherClue` and `ReachTreasure` are not written yet, and
            // `Explore` without an island has no target.
            _ => Action::Hold,
        }
    }
}

/// Proposes one `Explore` candidate for each island worth visiting.
///
/// Islands are visited in ascending id order, so equal utilities are
/// always broken the same way. An island is skipped if we are moored
/// there, if it has no cells, or if reaching it and mooring do not fit
/// in the rounds left before the round cap.
///
/// The utility is `W_BENEFIT·B − W_COST·C − W_RISK·R`, with factors from
/// 0 to 10: `B` is a fixed benefit, `C` grows with the steps to the island
/// compared with the rounds left, `R` grows with the enemies visible
/// within bombard range of the island. The utility may be negative.
#[cfg_attr(not(test), expect(dead_code, reason = "The Agent does not run the Brain yet"))]
fn evaluate_explore(
    ctx: &DecisionContext<'_>,
    islands: &HashMap<IslandId, Vec<Cell>>,
    candidates: &mut Vec<StateEvaluation>,
) {
    let me = ctx.snapshot.me();
    // The current round counts.
    let rounds_left = ctx
        .world
        .params()
        .round_cap
        .saturating_sub(ctx.snapshot.round())
        .saturating_add(1);
    let bombard_range = ctx.world.params().bombard_range;
    let my_id = ctx.world.id();
    let ally = me.ally();

    // Sorting by ids to keep a deterministic order, as the HashMap
    // does not keep a fixed order.
    let mut island_ids: Vec<IslandId> = islands.keys().copied().collect();
    island_ids.sort_unstable();

    for id in island_ids {
        let cells = &islands[&id];

        if me.moored_at() == Some(id) {
            continue;
        }

        let Some(steps) = min_steps_to_island(cells, me.position()) else {
            continue;
        };

        // One round more for the Moor.
        if steps + 1 > rounds_left {
            continue;
        }

        let steps = i32::try_from(steps).unwrap_or(i32::MAX);
        let rounds_left = i32::try_from(rounds_left).unwrap_or(i32::MAX);
        let cost = steps.saturating_mul(MAX_FACTOR) / rounds_left;

        // Enemies seen this round within bombard range of the island.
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

        let enemies_near = i32::try_from(enemies_near).unwrap_or(i32::MAX);

        let risk = enemies_near.saturating_mul(RISK_PER_ENEMY).min(MAX_FACTOR);

        let utility = W_BENEFIT * EXPLORE_BENEFIT - W_COST * cost - W_RISK * risk;

        candidates.push(StateEvaluation {
            state: State::Explore { island: Some(id) },
            utility,
        });
    }
}

// TODO: after a refused Moor, Explore proposes the same island again
// and the ship retries forever. Needs the refusals from ShipMemory.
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

#[cfg(test)]
mod tests;
