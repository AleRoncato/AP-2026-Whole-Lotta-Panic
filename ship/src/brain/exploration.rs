//! Decisions about gathering Clues and winning: the `Explore`, `GatherClue`
//! and `ReachTreasure` states.

use crate::agent::Action;
use crate::brain::state::State;
use crate::brain::{DecisionContext, DecisionModule, StateEvaluation};
use crate::routing::min_steps_to_island;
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
pub(crate) struct ExplorationModule;

impl DecisionModule for ExplorationModule {
    fn evaluate(ctx: &DecisionContext<'_>, current: State, candidates: &mut Vec<StateEvaluation>) {
        todo!()
    }

    fn select_action(ctx: &DecisionContext<'_>, state: State) -> Action {
        todo!()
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

#[cfg(test)]
mod tests;
