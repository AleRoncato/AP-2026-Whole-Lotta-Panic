use crate::agent::Action;
use crate::brain::state::State;
use crate::brain::{DecisionContext, DecisionModule, StateEvaluation};
use crate::routing::{NavGoal, RouteStatus, RouteStep, min_steps_to_island, plan_from_here};
use crate::world::SeenShip;

use shared::IslandId;

#[cfg_attr(not(test), expect(dead_code, reason = "The Agent does not run the Brain yet"))]
pub(crate) struct SurvivalModule;

/// The top of the 0-1000 scale shared by utilities of all the modules.
const MAX_FACTOR: u32 = 1_000;

/// Cells to keep beyond the bombard range of the ship we flee: it moves
/// too in the next round. A placeholder.
const FLEE_MARGIN: u32 = 3;

/// Danger added by each enemy within reach: two enemies are as bad as it
/// gets. A placeholder.
const RISK_PER_ENEMY: u32 = 500;

/// Utility lost for each step to the island. A placeholder.
const COST_PER_STEP: u32 = 50;

impl DecisionModule for SurvivalModule {
    fn evaluate(ctx: &DecisionContext<'_>, _current: State, candidates: &mut Vec<StateEvaluation>) {
        evaluate_flee(ctx, candidates);
        evaluate_repair(ctx, candidates);
    }

    fn select_action(ctx: &DecisionContext<'_>, state: State) -> Action {
        match state {
            State::Flee => select_action_flee(ctx),
            State::Repair { island } => select_action_repair(ctx, island),
            _ => Action::Hold,
        }
    }
}

/// Proposes `Flee` when enemies are within reach, worth more the more
/// damaged we are and the more enemies there are. The critical case, a
/// hull of 1 with an enemy in sight, is forced by the Brain.
#[cfg_attr(not(test), expect(dead_code, reason = "The Agent does not run the Brain yet"))]
fn evaluate_flee(ctx: &DecisionContext<'_>, candidates: &mut Vec<StateEvaluation>) {
    let position = ctx.snapshot.me().position();
    // An enemy one cell beyond its range can hit us next round, after moving.
    let reach = ctx.world.params().bombard_range.saturating_add(1);

    let threats = enemies(ctx)
        .filter(|enemy| enemy.position().distance(position) <= reach)
        .count();

    if threats == 0 {
        return;
    }

    let damage = damage_taken(ctx);

    let threats = u32::try_from(threats).unwrap_or(u32::MAX);
    let risk = threats.saturating_mul(RISK_PER_ENEMY).min(MAX_FACTOR);

    let utility = damage.midpoint(risk);

    candidates.push(StateEvaluation {
        state: State::Flee,
        utility,
    });
}

/// Proposes `Repair` for each island known to repair us, when the hull
/// is not full: worth more the more damaged we are and the closer the
/// island. The island we are moored at costs nothing, so we stay until
/// the hull is full.
#[cfg_attr(not(test), expect(dead_code, reason = "The Agent does not run the Brain yet"))]
fn evaluate_repair(ctx: &DecisionContext<'_>, candidates: &mut Vec<StateEvaluation>) {
    let damage = damage_taken(ctx);
    if damage == 0 {
        return;
    }

    let islands = ctx.world.islands();

    // Sorting by ids to keep a deterministic order, as the HashMap
    // does not keep a fixed order.
    let mut island_ids: Vec<IslandId> = islands.keys().copied().collect();
    island_ids.sort_unstable();

    let position = ctx.snapshot.me().position();

    for id in island_ids {
        let island_cells = &islands[&id];
        // Skip this island if it does not offer a repair or if we don't know
        // whether it does.
        if ctx
            .memory
            .island_stats(id)
            .is_none_or(|stats| stats.offers_repair() != Some(true))
        {
            continue;
        }

        let Some(steps) = min_steps_to_island(island_cells, position) else {
            continue;
        };

        let cost = steps.saturating_mul(COST_PER_STEP).min(MAX_FACTOR);

        // No need to use saturating sub as cost is capped at `MAX_FACTOR`.
        let utility = damage.midpoint(MAX_FACTOR - cost);

        candidates.push(StateEvaluation {
            state: State::Repair { island: id },
            utility,
        });
    }
}

/// Returns this round's action to flee the nearest visible enemy.
///
/// Plans one route to a cell beyond its bombard range, with
/// `FLEE_MARGIN` cells to spare, and returns its first move. Holds if no
/// enemy is in sight, or if the wind or the land leave no way out now.
#[cfg_attr(not(test), expect(dead_code, reason = "The Agent does not run the Brain yet"))]
fn select_action_flee(ctx: &DecisionContext<'_>) -> Action {
    let position = ctx.snapshot.me().position();

    let Some(nearest_ship) = enemies(ctx).min_by_key(|ship| ship.position().distance(position)) else {
        return Action::Hold;
    };

    let plan = plan_from_here(
        ctx.world,
        ctx.snapshot,
        ctx.world.islands(),
        NavGoal::Flee {
            from: nearest_ship.position(),
            at_least: ctx.world.params().bombard_range.saturating_add(FLEE_MARGIN),
        },
    );

    match plan.steps.first() {
        Some(RouteStep::Move(cell)) => Action::Move { to: *cell },
        // A wait for the wind, or no way to get far enough.
        _ => Action::Hold,
    }
}

/// Returns this round's action to get repaired at `island`.
///
/// Holds while moored there, as the island repairs us every round;
/// otherwise plans one route next to it and returns its first move, or
/// moors once there.
#[cfg_attr(not(test), expect(dead_code, reason = "The Agent does not run the Brain yet"))]
fn select_action_repair(ctx: &DecisionContext<'_>, island: IslandId) -> Action {
    if ctx.snapshot.me().moored_at() == Some(island) {
        return Action::Hold;
    }

    let plan = plan_from_here(
        ctx.world,
        ctx.snapshot,
        ctx.world.islands(),
        NavGoal::ReachIsland(island),
    );

    match plan.steps.first() {
        Some(RouteStep::Move(cell)) => Action::Move { to: *cell },
        // Next to the island: moor. Once moored, the island repairs us every
        // round and we hold.
        None if plan.status == RouteStatus::ReachedGoal => Action::Moor { island },
        // A planned wait for the wind, no route before the round cap, or a
        // partial plan that found no closer cell.
        Some(RouteStep::Hold) | None => Action::Hold,
    }
}

/// Returns an iterator over the visible ships that does not include
/// us nor our ally.
fn enemies<'a>(ctx: &'a DecisionContext<'_>) -> impl Iterator<Item = &'a SeenShip> {
    let my_id = ctx.world.id();
    let ally = ctx.snapshot.me().ally();

    ctx.snapshot
        .visible_ships()
        .iter()
        .filter(move |ship| ship.id() != my_id && Some(ship.id()) != ally)
}

/// How damaged we are, on the 0-1000 scale: 0 with a full hull,
/// `MAX_FACTOR` with a hull of 1.
fn damage_taken(ctx: &DecisionContext<'_>) -> u32 {
    let hull_strength = ctx.world.params().hull_strength;
    let hull = ctx.snapshot.me().hull();

    // damage_taken = (hull_strength - hull) * MAX_FACTOR / (hull_strength - 1)
    // 0 with a full hull, MAX_FACTOR with a hull of 1. With a hull strength
    // of 1 every hit sinks us: as damaged as we can be. Saturating and checked
    // operations keep odd parameters from panicking.
    hull_strength
        .saturating_sub(hull)
        .saturating_mul(MAX_FACTOR)
        .checked_div(hull_strength.saturating_sub(1))
        .map_or(MAX_FACTOR, |damage| damage.min(MAX_FACTOR))
}

#[cfg(test)]
mod tests;
