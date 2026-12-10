//! Routing of the Ship: plans the shortest route towards a goal, taking
//! wind, holds, rocks and the last playable round into account.
//!
//! [`plan_route`] is the entry point; [`shortest_path`] is the search behind it.

use std::collections::HashMap;

use geometry::{Cell, Map, Terrain};
use shared::{IslandId, Round, Seed};

use crate::world::{GameSnapshot, SeenShip, StaticWorld};

mod search;

use search::{DIRECTIONS, SearchOutcome, shortest_path};

/// The routing may use one part in this many of the round deadline, over
/// all its searches of the round: the rest is left to the other work of
/// the ship. A first guess, until the team decides how the deadline is
/// shared.
const DEADLINE_SHARE_DIVISOR: u32 = 5;
/// The most searches the routing runs in one round: one that avoids rocks
/// and one that may enter a rock, to compare the two routes.
const MAX_SEARCHES_PER_ROUND: u32 = 2;
/// The nodes the search expands per millisecond: about half of the 1,900
/// measured in a release build on a map of radius 400 (see the benchmark
/// `route_search_time_on_map_with_radius_400`), as a margin for slower
/// machines.
const NODES_PER_MS: u32 = 1_000;

/// Where a route should lead: each goal decides which cells end the route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "The coordinator does not call the routing yet")
)]
pub(crate) enum NavGoal {
    /// Reach a water cell next to the island, where the ship can moor.
    /// Mooring is a separate action and is not part of the route.
    ReachIsland(IslandId),
    /// Reach this exact cell.
    ReachCell(Cell),
    /// Reach a cell at most `within` cells away from `target`.
    Approach { target: Cell, within: u32 },
    /// Reach a cell at least `at_least` cells away from `from`.
    Flee { from: Cell, at_least: u32 },
}

impl NavGoal {
    /// Returns whether a route towards this goal can end in `cell`.
    /// `map` is only read for [`NavGoal::ReachIsland`].
    fn is_reached(self, map: &impl Map, cell: Cell) -> bool {
        match self {
            Self::ReachIsland(target) => cell
                .neighbours()
                .iter()
                .any(|neighbour| map.terrain(*neighbour) == Some(Terrain::Island(target))),

            Self::ReachCell(target) => cell == target,

            Self::Approach { target, within } => cell.distance(target) <= within,

            Self::Flee { from, at_least } => cell.distance(from) >= at_least,
        }
    }

    /// Returns a lower bound on the rounds needed to reach this goal from
    /// `cell`, used by the search to look at the most promising cells first.
    ///
    /// The ship moves at most one cell per round, so every distance changes
    /// by at most one per round: the bound is never larger than the true
    /// number of rounds, however the wind blows and whatever land is in the
    /// way. It is zero on every cell where [`is_reached`](Self::is_reached)
    /// holds.
    ///
    /// `island_cells` are the cells of the target island, and are only read
    /// for [`NavGoal::ReachIsland`]: the caller picks them by its id. When
    /// they are empty the bound is zero, which is always safe.
    fn estimate(self, island_cells: &[Cell], cell: Cell) -> u32 {
        match self {
            Self::ReachCell(target) => cell.distance(target),
            Self::ReachIsland(_) => min_steps_to_island(island_cells, cell).unwrap_or(0),
            Self::Approach { target, within } => cell.distance(target).saturating_sub(within),
            Self::Flee { from, at_least } => at_least.saturating_sub(cell.distance(from)),
        }
    }
}

/// How the search for a [`NavigationPlan`] ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RouteStatus {
    /// The plan reaches the goal.
    ReachedGoal,
    /// The budget ran out before a goal was found. A route may still
    /// exist, so a search with a larger budget may find it. The plan holds
    /// a partial route towards the cell that looked closest to the goal.
    BudgetExhausted,
    /// No goal can be reached by the last playable round, or the start
    /// is not a water cell.
    NoRouteWithinHorizon,
}

/// The result of [`plan_route`]: the route, if any, and how the search ended.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "The coordinator does not call the routing yet")
)]
pub(crate) struct NavigationPlan {
    /// One step per round, starting from the start round. With
    /// [`RouteStatus::BudgetExhausted`] it is a partial route, which ends in
    /// the cell that looked closest to the goal (see [`shortest_path`]).
    /// Empty when no route exists, when the start already reaches the goal,
    /// or when no cell looked closer than the start.
    pub(crate) steps: Vec<RouteStep>,
    /// The rounds needed to reach the goal, that is the number of steps,
    /// not counting the round spent mooring. `None` unless the goal is
    /// reached, also with a partial route.
    pub(crate) eta: Option<u32>,
    /// How the search ended.
    pub(crate) status: RouteStatus,
    /// Whether the route, even a partial one, enters a rock, which costs half
    /// of the initial hull. Never true unless [`SearchParams::allow_rock_hit`]
    /// was set.
    pub(crate) hits_rock: bool,
}

impl NavigationPlan {
    /// The cell of the first step, if the route starts with a move.
    pub(crate) fn first_move(&self) -> Option<Cell> {
        if let Some(RouteStep::Move(cell)) = self.steps.first() {
            Some(*cell)
        } else {
            None
        }
    }
}

/// How a route search is run: when it starts and ends, under which wind,
/// whether it may enter a rock, and how much work it may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SearchParams {
    /// The round in which the first action is taken.
    pub(crate) start_round: Round,
    /// The last round in which an action can be taken.
    pub(crate) last_round: Round,
    /// The seed the wind of every round is computed from.
    pub(crate) weather_seed: Seed,
    /// Whether the route may enter one rock (see [`shortest_path`]). A shorter
    /// route through a rock is then preferred to a longer one that avoids it.
    pub(crate) allow_rock_hit: bool,
    /// The largest number of nodes the search may expand.
    pub(crate) budget: usize,
}

impl SearchParams {
    /// Builds the parameters of a search that starts in the current round
    /// of `snapshot` and may last until the round cap of the game.
    ///
    /// The weather seed is taken from `world`. The budget is the number of
    /// nodes the search can expand in its share of the deadline of the round,
    /// that is the deadline of `snapshot`, divided by [`DEADLINE_SHARE_DIVISOR`]
    /// and by [`MAX_SEARCHES_PER_ROUND`], times [`NODES_PER_MS`]: 50,000 with
    /// a deadline of 500 ms. It saturates instead of overflowing, and it is
    /// zero with a deadline under 10 ms, in which case a partial route is
    /// always empty.
    ///
    /// A rock may be entered only if the caller allows it with `allow_rock_hit`
    /// and the ship would survive the hit, that is its current hull is greater
    /// than the rock damage: otherwise `allow_rock_hit` is set to `false`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "The coordinator does not call the routing yet")
    )]
    pub(crate) fn from_world(world: &StaticWorld, snapshot: &GameSnapshot, allow_rock_hit: bool) -> Self {
        Self {
            start_round: snapshot.round(),
            last_round: world.params().round_cap,
            weather_seed: world.weather_seed(),
            allow_rock_hit: allow_rock_hit && snapshot.me().hull() > world.params().rock_damage(),
            budget: (snapshot.deadline_ms() / DEADLINE_SHARE_DIVISOR / MAX_SEARCHES_PER_ROUND)
                .saturating_mul(NODES_PER_MS) as usize,
        }
    }
}

/// Plans a route from `start` towards `goal`, taking the fewest rounds.
///
/// This is the entry point of the routing: it turns `goal` into the
/// condition and the estimate used by [`shortest_path`], and the outcome of
/// the search into a [`NavigationPlan`]. `occupied` and `params` are passed
/// on unchanged: see [`SearchParams`] and [`shortest_path`] for rounds, wind,
/// rocks and `budget`.
///
/// `islands` holds the cells of every island, as built once per game by
/// [`island_footprints`]. Only the cells of the target island of a
/// [`NavGoal::ReachIsland`] are read, to estimate the distance to it; for
/// the other goals it is not read. An island missing from it makes the
/// search slower, never wrong, but its partial route, if the budget runs
/// out, is then always empty, since no cell looks closer than another.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "The coordinator does not call the routing yet")
)]
pub(crate) fn plan_route(
    map: &impl Map,
    islands: &HashMap<IslandId, Vec<Cell>>,
    start: Cell,
    goal: NavGoal,
    occupied: &[Cell],
    params: SearchParams,
) -> NavigationPlan {
    let island_cells: &[Cell] = match goal {
        NavGoal::ReachIsland(id) => islands.get(&id).map(Vec::as_slice).unwrap_or_default(),
        _ => &[],
    };

    let outcome = shortest_path(
        map,
        start,
        |cell| goal.is_reached(map, cell),
        |cell| goal.estimate(island_cells, cell),
        occupied,
        params,
    );

    match outcome {
        SearchOutcome::Found { route, hit_rock } => {
            let eta = u32::try_from(route.len()).ok();

            NavigationPlan {
                steps: route,
                eta,
                status: RouteStatus::ReachedGoal,
                hits_rock: hit_rock,
            }
        }

        SearchOutcome::BudgetExhausted { partial, hit_rock } => NavigationPlan {
            steps: partial,
            eta: None,
            status: RouteStatus::BudgetExhausted,
            hits_rock: hit_rock,
        },

        SearchOutcome::NoRoute => NavigationPlan {
            steps: vec![],
            eta: None,
            status: RouteStatus::NoRouteWithinHorizon,
            hits_rock: false,
        },
    }
}

/// Returns the cells the ship can move to in the current round of `snapshot`.
///
/// A cell is returned when it is a neighbour of the ship, it is water inside
/// the map, the course to it is not shut by the wind of `snapshot`, and no
/// visible ship is in it. Rocks are water, so they are returned too: entering
/// one is legal, only costly, and checking for them is left to the caller.
///
/// The cells follow a fixed order of directions, so the result is
/// deterministic. It is empty when the ship cannot move at all.
pub(crate) fn legal_moves(world: &StaticWorld, snapshot: &GameSnapshot) -> Vec<Cell> {
    let wind = snapshot.wind();

    let here = snapshot.me().position();

    let mut moves = vec![];

    for direction in DIRECTIONS {
        let neighbour = here.neighbour(direction);

        let is_neighbour_water = world.map().is_water(neighbour);
        let is_neighbour_upwind = direction.relative_angle(wind) == 3;
        let is_neighbour_occupied = snapshot.visible_ships().iter().any(|ship| ship.position() == neighbour);

        if is_neighbour_water && !is_neighbour_upwind && !is_neighbour_occupied {
            moves.push(neighbour);
        }
    }

    moves
}

/// One action of a route, taking one round.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RouteStep {
    /// Move to this cell, a neighbour of the current one.
    Move(Cell),
    /// Stay in the current cell.
    Hold,
}

/// Returns the cells of every island, grouped by island.
///
/// It visits every cell of `map`, so it is meant to be called once per
/// game, when the map arrives, and its result kept.
pub(crate) fn island_footprints(map: &impl Map) -> HashMap<IslandId, Vec<Cell>> {
    let mut islands: HashMap<IslandId, Vec<Cell>> = HashMap::new();

    // Every map is centered on the origin (see the docs of `Map`),
    // so this disc covers all its cells.
    let origin = Cell { q: 0, r: 0 };

    for cell in origin.disc(map.radius()) {
        if let Some(Terrain::Island(id)) = map.terrain(cell) {
            islands.entry(id).or_default().push(cell);
        }
    }

    islands
}

/// Returns a lower bound on the steps needed to reach a water cell next
/// to the island made of `island_cells`, starting from `cell`.
///
/// This is the distance to the closest island cell minus one. It ignores
/// wind, rocks and ships, so the real route may take longer.
/// Returns `None` if `island_cells` is empty.
pub(crate) fn min_steps_to_island(island_cells: &[Cell], cell: Cell) -> Option<u32> {
    island_cells
        .iter()
        .map(|&island| island.distance(cell))
        .min()
        .map(|min| min.saturating_sub(1))
}

/// Plans one route from our position towards `goal`, avoiding this
/// round's visible ships and every rock.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "The coordinator does not call the routing yet")
)]
pub(crate) fn plan_from_here(
    world: &StaticWorld,
    snapshot: &GameSnapshot,
    islands: &HashMap<IslandId, Vec<Cell>>,
    goal: NavGoal,
) -> NavigationPlan {
    // Visible ships block their cells only now: the routing lets us
    // enter them from the next round, when they may have moved.
    let occupied: Vec<Cell> = snapshot.visible_ships().iter().map(SeenShip::position).collect();

    // No rock hits: one search for now. Weighing a rock needs a
    // second search with rock hits allowed, to compare the two.
    let params = SearchParams::from_world(world, snapshot, false);

    plan_route(world.map(), islands, snapshot.me().position(), goal, &occupied, params)
}

#[cfg(test)]
mod tests;
