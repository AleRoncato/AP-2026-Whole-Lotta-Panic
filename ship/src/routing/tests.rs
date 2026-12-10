use super::search::DIRECTIONS;
use super::*;
use crate::world::test_support::SnapshotBuilder;
use geometry::{DefaultMap, Direction};
use shared::{Params, ShipId};
use wind::wind_at;

const MAP_RADIUS: u32 = 16;
const ISLANDS: [(Cell, Terrain); 3] = [
    (Cell { q: -1, r: 1 }, Terrain::Island(IslandId(1))),
    (Cell { q: 1, r: 2 }, Terrain::Island(IslandId(2))),
    (Cell { q: -3, r: 4 }, Terrain::Island(IslandId(3))),
];
const START_ROUND: Round = 1;
const LAST_ROUND: Round = 69;
const SEED: Seed = 1001;
const BUDGET: usize = usize::MAX;
const ALLOW_ROCK_HIT: bool = false;
const PARAMS: SearchParams = SearchParams {
    start_round: START_ROUND,
    last_round: LAST_ROUND,
    weather_seed: SEED,
    allow_rock_hit: ALLOW_ROCK_HIT,
    budget: BUDGET,
};

/// Map of radius [`MAP_RADIUS`]: clear water everywhere except the
/// cells listed in `special`, which take the given terrain.
fn test_map(special: &[(Cell, Terrain)]) -> DefaultMap {
    let origin = Cell { q: 0, r: 0 };

    DefaultMap::try_new(
        MAP_RADIUS,
        origin.disc(MAP_RADIUS).map(|cell| {
            let terrain = special
                .iter()
                .find(|(special_cell, _)| *special_cell == cell)
                .map_or(Terrain::Clear, |(_, terrain)| *terrain);
            (cell, terrain)
        }),
    )
    .expect("test map should be valid")
}

/// Map of the given radius, all clear water.
fn open_map(radius: u32) -> DefaultMap {
    let origin = Cell { q: 0, r: 0 };

    DefaultMap::try_new(radius, origin.disc(radius).map(|cell| (cell, Terrain::Clear)))
        .expect("test map should be valid")
}

/// Map with island 1 two cells upwind of the origin in [`START_ROUND`].
/// Returns the map, the start cell (the origin) and the target island.
fn upwind_setup() -> (DefaultMap, Cell, IslandId) {
    let wind = wind_at(SEED, START_ROUND);

    let upwind = DIRECTIONS
        .iter()
        .find(|direction| direction.relative_angle(wind) == 3)
        .expect("a direction against the wind should always exist");

    let start = Cell { q: 0, r: 0 };
    // Island two cells upwind: the direct course is shut in the first round.
    let island = start.neighbour(*upwind).neighbour(*upwind);
    let target = IslandId(1);
    let special = [(island, Terrain::Island(target))];

    let map = test_map(&special);

    (map, start, target)
}

/// Map with island 3 surrounded by rocks, so it cannot be reached
/// while the rocks are avoided.
/// Returns the map, the start cell (the origin) and the target island.
fn surrounded_island_setup() -> (DefaultMap, Cell, IslandId) {
    let mut special = ISLANDS.to_vec();
    // `ISLANDS[2]` is island 3.
    special.extend(ISLANDS[2].0.neighbours().map(|neighbour| (neighbour, Terrain::Rock)));

    let map = test_map(&special);

    let target = IslandId(3);
    let start = Cell { q: 0, r: 0 };

    (map, start, target)
}

/// Goal condition for [`shortest_path`]: whether a cell is next to island `target`.
fn reach_island(map: &impl Map, target: IslandId) -> impl Fn(Cell) -> bool {
    move |cell| NavGoal::ReachIsland(target).is_reached(map, cell)
}

/// Helper function to assert that a route
/// yielded by [`shortest_path`] is valid.
#[track_caller]
fn assert_valid_route(
    map: &impl Map,
    start: Cell,
    target: IslandId,
    start_round: Round,
    last_round: Round,
    weather_seed: Seed,
    route: &[RouteStep],
) {
    let mut curr_cell = start;
    let mut curr_round = start_round;

    for step in route {
        let wind = wind_at(weather_seed, curr_round);

        match step {
            RouteStep::Move(next) => {
                // Find the direction `dir` such that `curr_cell.neighbour(dir) == *next`.
                // If there is none, `next` is not a neighbour and the function panics.
                let direction = DIRECTIONS
                    .iter()
                    .find(|&dir| curr_cell.neighbour(*dir) == *next)
                    .unwrap_or_else(|| panic!("{next:?} is not a neighbour of {curr_cell:?}"));

                assert_eq!(
                    map.terrain(*next),
                    Some(Terrain::Clear),
                    "cell {next:?} is not clear water"
                );

                assert_ne!(
                    wind.relative_angle(*direction),
                    3,
                    "move against the wind at round {curr_round}"
                );

                curr_cell = *next;
            }

            RouteStep::Hold => {
                // The cell doesn't change.
            }
        }

        curr_round += 1;
    }

    assert!(
        curr_cell
            .neighbours()
            .iter()
            .any(|cell| map.terrain(*cell) == Some(Terrain::Island(target))),
        "last cell is not neighbouring the goal"
    );

    assert!(curr_round <= last_round + 1, "route ends after last_round + 1");
}

#[test]
fn starting_adjacent_to_island() {
    let map = test_map(&ISLANDS);
    // The start cell (0, 0) is adjacent to `ISLANDS[0].0`,
    // with coordinates (-1, 1) (its south-west neighbour).
    let start = Cell { q: 0, r: 0 };

    let target = IslandId(1);

    assert_eq!(
        shortest_path(&map, start, reach_island(&map, target), |_| 0, &[], PARAMS),
        SearchOutcome::Found {
            route: vec![],
            hit_rock: false
        }
    );
}

#[test]
fn starting_from_land() {
    let map = test_map(&ISLANDS);
    // Start on the island cell itself.
    let start = ISLANDS[0].0;

    let target = IslandId(1);

    assert_eq!(
        shortest_path(&map, start, reach_island(&map, target), |_| 0, &[], PARAMS),
        SearchOutcome::NoRoute
    );
}

#[test]
fn starting_from_out_of_bounds() {
    let map = test_map(&ISLANDS);
    let start = Cell { q: 1001, r: 1001 };

    let target = IslandId(1);

    assert_eq!(
        shortest_path(&map, start, reach_island(&map, target), |_| 0, &[], PARAMS),
        SearchOutcome::NoRoute
    );
}

#[test]
fn route_to_distant_island_is_valid() {
    let map = test_map(&ISLANDS);
    let start = Cell { q: 0, r: 0 };
    let target = IslandId(3);

    let SearchOutcome::Found { route, .. } = shortest_path(&map, start, reach_island(&map, target), |_| 0, &[], PARAMS)
    else {
        panic!("a route to island 3 should exist");
    };

    // It is only checked whether the route is valid and not the length of it
    // as with a pseudo-random wind the exact route length is not known beforehand.
    assert_valid_route(&map, start, target, START_ROUND, LAST_ROUND, SEED, &route);
}

#[test]
fn route_upwind_takes_two_steps() {
    let (map, start, target) = upwind_setup();

    let SearchOutcome::Found { route, .. } = shortest_path(&map, start, reach_island(&map, target), |_| 0, &[], PARAMS)
    else {
        panic!("a route to island 1 should exist");
    };

    assert_valid_route(&map, start, target, START_ROUND, LAST_ROUND, SEED, &route);

    // The only mooring cell one step away is `start + upwind`, and that move is
    // shut in the first round, so one step is not enough. The wind turns at most
    // one step per round, so in the second round at least one of these stays
    // open: hold then move upwind, or the two side moves (`upwind - 1`, `upwind + 1`)
    // in either order. So it takes exactly two steps.
    assert_eq!(route.len(), 2);
}

#[test]
fn route_with_wind_takes_one_step() {
    let wind = wind_at(SEED, START_ROUND);

    let start = Cell { q: 0, r: 0 };

    let island = start.neighbour(wind).neighbour(wind);
    let target = IslandId(1);
    let special = [(island, Terrain::Island(target))];

    let map = test_map(&special);

    let SearchOutcome::Found { route, .. } = shortest_path(&map, start, reach_island(&map, target), |_| 0, &[], PARAMS)
    else {
        panic!("a route to island 1 should exist");
    };

    assert_valid_route(&map, start, target, START_ROUND, LAST_ROUND, SEED, &route);

    assert_eq!(
        route,
        vec![RouteStep::Move(start.neighbour(wind))],
        "with the wind, a single direct move should reach the island"
    );
}

#[test]
fn route_upwind_with_one_action_is_none() {
    let (map, start, target) = upwind_setup();

    assert_eq!(
        shortest_path(
            &map,
            start,
            reach_island(&map, target),
            |_| 0,
            &[],
            SearchParams {
                last_round: START_ROUND,
                ..PARAMS
            }
        ),
        SearchOutcome::NoRoute,
        "with a single action, an island two cells upwind cannot be reached"
    );
}

#[test]
fn route_upwind_with_just_enough_actions_takes_two_steps() {
    let (map, start, target) = upwind_setup();

    let SearchOutcome::Found { route, .. } = shortest_path(
        &map,
        start,
        reach_island(&map, target),
        |_| 0,
        &[],
        SearchParams {
            last_round: START_ROUND + 1,
            ..PARAMS
        },
    ) else {
        panic!("a route to island 1 should exist");
    };

    assert_valid_route(&map, start, target, START_ROUND, START_ROUND + 1, SEED, &route);

    assert_eq!(
        route.len(),
        2,
        "there should be just enough rounds to make it to the island"
    );
}

#[test]
fn starting_from_rock_can_leave() {
    let rock = (Cell { q: 0, r: 0 }, Terrain::Rock);
    let mut special = ISLANDS.to_vec();
    special.push(rock);

    let target = IslandId(3);

    let map = test_map(&special);

    let SearchOutcome::Found { route, .. } =
        shortest_path(&map, rock.0, reach_island(&map, target), |_| 0, &[], PARAMS)
    else {
        panic!("a route to island 3 should exist");
    };

    assert_valid_route(&map, rock.0, target, START_ROUND, LAST_ROUND, SEED, &route);

    assert!(
        !route.is_empty(),
        "the rock is not next to island 3, so the ship has to move off it"
    );
}

#[test]
fn island_surrounded_by_rocks_is_unreachable() {
    let (map, start, target) = surrounded_island_setup();

    let route = shortest_path(&map, start, reach_island(&map, target), |_| 0, &[], PARAMS);

    // `None` is the expected value for now, because the current implementation
    // of `shortest_path()` doesn't let the ship navigate on rocks.
    assert_eq!(
        route,
        SearchOutcome::NoRoute,
        "island surrounded by rocks should be unreachable"
    );
}

#[test]
fn route_to_cell_with_wind_takes_one_step() {
    let map = test_map(&[]);

    let wind = wind_at(SEED, START_ROUND);

    let start = Cell { q: 0, r: 0 };
    let goal_cell = start.neighbour(wind);

    let SearchOutcome::Found { route, .. } = shortest_path(&map, start, |cell| cell == goal_cell, |_| 0, &[], PARAMS)
    else {
        panic!("a route to the goal cell should exist");
    };

    assert_eq!(
        route,
        vec![RouteStep::Move(goal_cell)],
        "with the wind, a cell next to the start is one move away"
    );
}

#[test]
fn starting_adjacent_to_island_with_no_budget() {
    let map = test_map(&ISLANDS);
    let start = Cell { q: 0, r: 0 };
    let target = IslandId(1);

    let outcome = shortest_path(
        &map,
        start,
        reach_island(&map, target),
        |_| 0,
        &[],
        SearchParams { budget: 0, ..PARAMS },
    );

    assert_eq!(
        outcome,
        SearchOutcome::Found {
            route: vec![],
            hit_rock: false
        },
        "a start that is already a goal needs no expansion"
    );
}

#[test]
fn route_upwind_with_budget_one_is_exhausted() {
    let (map, start, target) = upwind_setup();

    let outcome = shortest_path(
        &map,
        start,
        reach_island(&map, target),
        |_| 0,
        &[],
        SearchParams { budget: 1, ..PARAMS },
    );

    // The island is two cells upwind, so the route takes exactly two steps
    // (see `route_upwind_takes_two_steps`). Reaching a state two rounds ahead
    // needs expanding the start and one state of the next round: at least
    // two expansions, whatever the wind.
    assert!(
        matches!(outcome, SearchOutcome::BudgetExhausted { .. }),
        "two steps need at least two expansions"
    );
}

#[test]
fn small_budget_on_unreachable_island_is_exhausted() {
    let (map, start, target) = surrounded_island_setup();

    let outcome = shortest_path(
        &map,
        start,
        reach_island(&map, target),
        |_| 0,
        &[],
        SearchParams { budget: 10, ..PARAMS },
    );

    // Telling that no route exists means expanding every reachable state
    // up to `LAST_ROUND`, far more than 10.
    assert!(
        matches!(outcome, SearchOutcome::BudgetExhausted { .. }),
        "a small budget runs out before the search can tell that no route exists"
    );
}

#[test]
fn route_with_rock_allowed_avoids_it_when_as_short() {
    let wind = wind_at(SEED, START_ROUND);

    let side = DIRECTIONS
        .iter()
        .find(|direction| direction.relative_angle(wind) == 1)
        .expect("a direction next to the wind should always exist");

    let start = Cell { q: 0, r: 0 };
    let rock = start.neighbour(wind);
    let goal_cell = rock.neighbour(*side);

    let map = test_map(&[(rock, Terrain::Rock)]);

    let SearchOutcome::Found { route, hit_rock } = shortest_path(
        &map,
        start,
        |cell| cell == goal_cell,
        |_| 0,
        &[],
        SearchParams {
            allow_rock_hit: true,
            ..PARAMS
        },
    ) else {
        panic!("a route to the goal cell should exist");
    };

    // The goal is `wind` plus `side`, and two steps reach it in either order,
    // whatever the seed: `wind` then `side` over the rock, or `side` then
    // `wind` on clear water. Both courses are open in the first round, where
    // only the one opposite to `wind` is shut, and in the second, as the wind
    // turns at most one step per round. The clear route is as short and costs
    // no hull, so it is the one returned.
    assert_eq!(route.len(), 2, "the goal is two steps away either way");
    assert!(
        !route.contains(&RouteStep::Move(rock)),
        "a route as short as the one over the rock avoids it"
    );
    assert!(!hit_rock, "the route returned enters no rock");
}

#[test]
fn surrounded_island_is_reached_with_rock_allowed() {
    let (map, start, target) = surrounded_island_setup();

    let SearchOutcome::Found { route, hit_rock } = shortest_path(
        &map,
        start,
        reach_island(&map, target),
        |_| 0,
        &[],
        SearchParams {
            allow_rock_hit: true,
            ..PARAMS
        },
    ) else {
        panic!("a route to island 3 should exist when a rock may be entered");
    };

    let rocks_entered = route
        .iter()
        .filter(|step| matches!(step, RouteStep::Move(cell) if map.terrain(*cell) == Some(Terrain::Rock)))
        .count();

    // Every cell next to island 3 is a rock, so the route has to enter one,
    // and it never enters more than one.
    assert_eq!(rocks_entered, 1, "the route enters exactly one rock");
    assert!(hit_rock, "the search reports the rock it entered");
}

#[test]
fn route_without_rocks_is_unchanged_with_rock_allowed() {
    let (map, start, target) = upwind_setup();

    let without = shortest_path(&map, start, reach_island(&map, target), |_| 0, &[], PARAMS);
    let with = shortest_path(
        &map,
        start,
        reach_island(&map, target),
        |_| 0,
        &[],
        SearchParams {
            allow_rock_hit: true,
            ..PARAMS
        },
    );

    assert_eq!(with, without, "allowing a rock changes nothing on a map without rocks");
}

#[test]
fn reach_island_next_to_island_is_reached() {
    let map = test_map(&ISLANDS);
    let origin = Cell { q: 0, r: 0 };
    let target = IslandId(1);

    assert!(
        NavGoal::ReachIsland(target).is_reached(&map, origin),
        "the origin is next to island 1"
    );
}

#[test]
fn reach_island_two_cells_away_is_not_reached() {
    let map = test_map(&ISLANDS);
    let origin = Cell { q: 0, r: 0 };
    let target = IslandId(1);

    let cell = origin.neighbour(Direction::East);

    assert!(
        !NavGoal::ReachIsland(target).is_reached(&map, cell),
        "cell is not next to island 1"
    );
}

#[test]
fn reach_island_next_to_another_island_is_not_reached() {
    let map = test_map(&ISLANDS);
    let origin = Cell { q: 0, r: 0 };
    let target = IslandId(3);

    assert!(
        !NavGoal::ReachIsland(target).is_reached(&map, origin),
        "origin is not next to island 3"
    );
}

#[test]
fn reach_cell_on_target_is_reached() {
    let map = test_map(&ISLANDS);
    let origin = Cell { q: 0, r: 0 };
    let target = origin;

    assert!(
        NavGoal::ReachCell(target).is_reached(&map, origin),
        "cell reaches itself"
    );
}

#[test]
fn reach_cell_on_neighbour_is_not_reached() {
    let map = test_map(&ISLANDS);
    let origin = Cell { q: 0, r: 0 };
    let target = origin.neighbour(Direction::East);

    assert!(
        !NavGoal::ReachCell(target).is_reached(&map, origin),
        "cell does not reach target"
    );
}

#[test]
fn approach_at_exact_distance_is_reached() {
    let map = test_map(&ISLANDS);
    let origin = Cell { q: 0, r: 0 };
    let target = origin.neighbour(Direction::East).neighbour(Direction::East);

    assert!(
        NavGoal::Approach { target, within: 2 }.is_reached(&map, origin),
        "target is within 2 from origin"
    );
}

#[test]
fn approach_one_cell_too_far_is_not_reached() {
    let map = test_map(&ISLANDS);
    let origin = Cell { q: 0, r: 0 };
    let target = origin.neighbour(Direction::East).neighbour(Direction::East);

    assert!(
        !NavGoal::Approach { target, within: 1 }.is_reached(&map, origin),
        "target is not within 1 from origin"
    );
}

#[test]
fn approach_on_target_is_reached() {
    let map = test_map(&ISLANDS);
    let origin = Cell { q: 0, r: 0 };
    let target = origin;

    assert!(
        NavGoal::Approach { target, within: 2 }.is_reached(&map, origin),
        "origin is within 2 from itself"
    );
}

#[test]
fn flee_at_exact_distance_is_reached() {
    let map = test_map(&ISLANDS);
    let origin = Cell { q: 0, r: 0 };
    let target = origin.neighbour(Direction::East).neighbour(Direction::East);

    assert!(
        NavGoal::Flee {
            from: target,
            at_least: 2
        }
        .is_reached(&map, origin),
        "target is at least 2 away from origin"
    );
}

#[test]
fn flee_one_cell_too_close_is_not_reached() {
    let map = test_map(&ISLANDS);
    let origin = Cell { q: 0, r: 0 };
    let target = origin.neighbour(Direction::East).neighbour(Direction::East);

    assert!(
        !NavGoal::Flee {
            from: target,
            at_least: 3
        }
        .is_reached(&map, origin),
        "target is not at least 3 away from origin"
    );
}

#[test]
fn flee_on_from_cell_is_not_reached() {
    let map = test_map(&ISLANDS);
    let origin = Cell { q: 0, r: 0 };
    let target = origin;

    assert!(
        !NavGoal::Flee {
            from: target,
            at_least: 2
        }
        .is_reached(&map, origin),
        "origin is not at least 2 away from itself"
    );
}

#[test]
fn plan_route_upwind_reaches_goal_in_two_rounds() {
    let (map, start, target) = upwind_setup();

    let plan = plan_route(
        &map,
        &island_footprints(&map),
        start,
        NavGoal::ReachIsland(target),
        &[],
        PARAMS,
    );

    assert_eq!(plan.status, RouteStatus::ReachedGoal);

    assert_eq!(plan.eta, Some(2));

    assert_eq!(plan.steps.len(), 2);

    assert!(!plan.hits_rock);
}

#[test]
fn plan_route_with_small_budget_is_exhausted() {
    let (map, start, target) = upwind_setup();

    let plan = plan_route(
        &map,
        &island_footprints(&map),
        start,
        NavGoal::ReachIsland(target),
        &[],
        SearchParams { budget: 1, ..PARAMS },
    );

    assert_eq!(plan.status, RouteStatus::BudgetExhausted);

    assert_eq!(plan.eta, None);
}

/// Follows `route` from `start`, from [`START_ROUND`] under the wind of
/// [`SEED`], checking that every move goes to a neighbour, onto water, and
/// not against the wind. Returns the cell where the route ends.
#[track_caller]
fn walk_route(map: &impl Map, start: Cell, route: &[RouteStep]) -> Cell {
    let mut cell = start;

    for (round, step) in (START_ROUND..).zip(route) {
        if let RouteStep::Move(next) = step {
            let direction = DIRECTIONS
                .iter()
                .find(|&&direction| cell.neighbour(direction) == *next)
                .unwrap_or_else(|| panic!("{next:?} is not a neighbour of {cell:?}"));

            assert!(map.is_water(*next), "cell {next:?} is not water");
            assert_ne!(
                direction.relative_angle(wind_at(SEED, round)),
                3,
                "move against the wind at round {round}"
            );

            cell = *next;
        }
    }

    cell
}

/// Map with a rock and a clear cell next to the origin, and a goal cell
/// one step closer from either of them than from the origin.
///
/// The two cells are the neighbours of the origin towards two directions
/// next to each other, both open in [`START_ROUND`], and the goal is three
/// steps of each direction away. The rock is the smaller of the two cells,
/// so that the order of the cells alone would pick it over the clear one.
/// Returns the map, the start (the origin), the rock, the clear cell and
/// the goal cell.
fn rock_or_clear_setup() -> (DefaultMap, Cell, Cell, Cell, Cell) {
    let wind = wind_at(SEED, START_ROUND);

    // Of the five pairs of neighbouring directions in `DIRECTIONS`, at most
    // two contain the one against the wind.
    let (first, second) = DIRECTIONS
        .windows(2)
        .map(|pair| (pair[0], pair[1]))
        .find(|(first, second)| first.relative_angle(wind) != 3 && second.relative_angle(wind) != 3)
        .expect("a pair of directions open in the first round should always exist");

    let start = Cell { q: 0, r: 0 };
    let rock = start.neighbour(first).min(start.neighbour(second));
    let clear = start.neighbour(first).max(start.neighbour(second));

    let mut goal_cell = start;
    for _ in 0..3 {
        goal_cell = goal_cell.neighbour(first).neighbour(second);
    }

    let map = test_map(&[(rock, Terrain::Rock)]);

    (map, start, rock, clear, goal_cell)
}

/// Map with a rock on every neighbour of the origin, and a goal cell twelve
/// cells east of it, so every route leaves the start through a rock.
/// Returns the map, the start (the origin) and the goal cell.
fn rocks_around_start_setup() -> (DefaultMap, Cell, Cell) {
    let start = Cell { q: 0, r: 0 };
    let goal_cell = Cell { q: 12, r: 0 };

    let rocks: Vec<(Cell, Terrain)> = start.neighbours().map(|cell| (cell, Terrain::Rock)).to_vec();
    let map = test_map(&rocks);

    (map, start, goal_cell)
}

#[test]
fn budget_zero_gives_empty_partial_route() {
    let map = open_map(MAP_RADIUS);
    let start = Cell { q: 0, r: 0 };
    let goal_cell = Cell { q: 5, r: 0 };

    let outcome = shortest_path(
        &map,
        start,
        |cell| cell == goal_cell,
        |cell| cell.distance(goal_cell),
        &[],
        SearchParams { budget: 0, ..PARAMS },
    );

    // Only the start is popped before the budget runs out, so it is the
    // closest node, and the partial route to it is empty: the ship holds.
    assert_eq!(
        outcome,
        SearchOutcome::BudgetExhausted {
            partial: vec![],
            hit_rock: false
        }
    );
}

#[test]
fn partial_route_is_valid_and_gets_closer_with_more_budget() {
    let map = open_map(MAP_RADIUS);
    let start = Cell { q: 0, r: 0 };
    let goal_cell = Cell { q: 12, r: 0 };

    let mut last_distance = start.distance(goal_cell);

    for budget in 1..=30 {
        let SearchOutcome::BudgetExhausted { partial, hit_rock } = shortest_path(
            &map,
            start,
            |cell| cell == goal_cell,
            |cell| cell.distance(goal_cell),
            &[],
            SearchParams { budget, ..PARAMS },
        ) else {
            panic!("a budget of {budget} should run out before the goal, 12 cells away");
        };

        let end = walk_route(&map, start, &partial);
        let distance = end.distance(goal_cell);

        // The search is deterministic, so with a larger budget it pops the
        // same nodes and then some more: the closest one can only get closer.
        assert!(
            distance <= last_distance,
            "with budget {budget} the partial route ends {distance} cells away, after {last_distance}"
        );
        assert!(!hit_rock, "there are no rocks on the map");

        last_distance = distance;
    }

    assert!(
        last_distance < start.distance(goal_cell),
        "the partial route should end closer to the goal than the start"
    );
}

#[test]
fn partial_route_through_rock_reports_hit_rock() {
    let (map, start, goal_cell) = rocks_around_start_setup();

    let outcome = shortest_path(
        &map,
        start,
        |cell| cell == goal_cell,
        |cell| cell.distance(goal_cell),
        &[],
        SearchParams {
            allow_rock_hit: true,
            budget: 10,
            ..PARAMS
        },
    );

    // Ten expansions cannot reach a goal twelve cells away, but they get
    // closer than the start. Every node but the start lies past a rock.
    let SearchOutcome::BudgetExhausted { partial, hit_rock } = outcome else {
        panic!("a budget of 10 should run out before the goal, 12 cells away");
    };

    let end = walk_route(&map, start, &partial);
    assert!(
        end.distance(goal_cell) < start.distance(goal_cell),
        "the partial route should end closer to the goal than the start"
    );

    let first_move = partial.iter().find_map(|step| match step {
        RouteStep::Move(cell) => Some(*cell),
        RouteStep::Hold => None,
    });
    assert_eq!(
        first_move.and_then(|cell| map.terrain(cell)),
        Some(Terrain::Rock),
        "the partial route leaves the start through a rock"
    );
    assert!(hit_rock, "the search reports the rock the partial route enters");
}

#[test]
fn partial_route_prefers_clear_cell_to_rock_as_close() {
    let (map, start, _, clear, goal_cell) = rock_or_clear_setup();

    let outcome = shortest_path(
        &map,
        start,
        |cell| cell == goal_cell,
        |cell| cell.distance(goal_cell),
        &[],
        SearchParams {
            allow_rock_hit: true,
            budget: 2,
            ..PARAMS
        },
    );

    // The rock and the clear cell are reached in the same round, equally
    // close to the goal, so they have the same estimated arrival: the start
    // and the first of them are expanded, and the budget runs out when the
    // second is popped, before any node after them, which arrive one round
    // later. Both are then compared: the clear cell wins, although the rock
    // is the smaller cell.
    assert_eq!(
        outcome,
        SearchOutcome::BudgetExhausted {
            partial: vec![RouteStep::Move(clear)],
            hit_rock: false
        }
    );
}

#[test]
fn plan_route_with_exhausted_budget_keeps_partial_route() {
    let (map, start, goal_cell) = rocks_around_start_setup();

    let params = SearchParams {
        allow_rock_hit: true,
        budget: 10,
        ..PARAMS
    };

    let SearchOutcome::BudgetExhausted { partial, .. } = shortest_path(
        &map,
        start,
        |cell| cell == goal_cell,
        |cell| cell.distance(goal_cell),
        &[],
        params,
    ) else {
        panic!("a budget of 10 should run out before the goal, 12 cells away");
    };

    let plan = plan_route(
        &map,
        &island_footprints(&map),
        start,
        NavGoal::ReachCell(goal_cell),
        &[],
        params,
    );

    // `plan_route` runs the same search, with the same estimate.
    assert_eq!(plan.status, RouteStatus::BudgetExhausted);
    assert_eq!(plan.steps, partial, "the plan keeps the partial route");
    assert_eq!(plan.eta, None, "a partial route does not reach the goal");
    assert!(plan.hits_rock, "every route leaves the start through a rock");
}

#[test]
fn plan_route_to_surrounded_island_finds_no_route() {
    let (map, start, target) = surrounded_island_setup();

    let plan = plan_route(
        &map,
        &island_footprints(&map),
        start,
        NavGoal::ReachIsland(target),
        &[],
        PARAMS,
    );

    assert_eq!(plan.status, RouteStatus::NoRouteWithinHorizon);

    assert_eq!(plan.eta, None);
}

#[test]
fn plan_route_to_surrounded_island_with_rock_allowed_hits_rock() {
    let (map, start, target) = surrounded_island_setup();

    let plan = plan_route(
        &map,
        &island_footprints(&map),
        start,
        NavGoal::ReachIsland(target),
        &[],
        SearchParams {
            allow_rock_hit: true,
            ..PARAMS
        },
    );

    assert_eq!(plan.status, RouteStatus::ReachedGoal);

    assert!(plan.hits_rock, "every cell next to island 3 is a rock");
}

/// World with the given map, round cap and weather seed. The ship ids and
/// the other game parameters are not read by the routing.
fn test_world(map: DefaultMap, round_cap: Round, weather_seed: Seed) -> StaticWorld {
    let params = Params::default().with_round_cap(round_cap);

    StaticWorld::new(ShipId(1), vec![ShipId(1)], params, map, weather_seed)
}

#[test]
fn from_world_takes_rounds_and_seed_from_world_and_snapshot() {
    // Values all different from each other, so that a swapped field is caught.
    let world = test_world(test_map(&[]), 120, 77);
    // Full hull: a rock hit is survived, so the caller's choice is kept.
    let snapshot = SnapshotBuilder::new()
        .round(15)
        .deadline_ms(1000)
        .hull(world.params().hull_strength)
        .build();

    let params = SearchParams::from_world(&world, &snapshot, true);

    assert_eq!(
        params,
        SearchParams {
            start_round: 15,
            last_round: 120,
            weather_seed: 77,
            allow_rock_hit: true,
            // 1000 ms / 5 / 2 searches * 1000 nodes per ms.
            budget: 100_000,
        }
    );
}

#[test]
fn from_world_keeps_rocks_forbidden_with_full_hull() {
    let world = test_world(test_map(&[]), LAST_ROUND, SEED);
    let snapshot = SnapshotBuilder::new()
        .round(START_ROUND)
        .hull(world.params().hull_strength)
        .build();

    let params = SearchParams::from_world(&world, &snapshot, false);

    assert!(!params.allow_rock_hit);
}

#[test]
fn from_world_forbids_rocks_when_hit_would_sink() {
    let world = test_world(test_map(&[]), LAST_ROUND, SEED);
    // The hit would bring the hull exactly to zero.
    let snapshot = SnapshotBuilder::new()
        .round(START_ROUND)
        .hull(world.params().rock_damage())
        .build();

    let params = SearchParams::from_world(&world, &snapshot, true);

    assert!(!params.allow_rock_hit, "a hit that leaves no hull must not be planned");
}

#[test]
fn from_world_allows_rocks_when_hit_leaves_one_hull_point() {
    let world = test_world(test_map(&[]), LAST_ROUND, SEED);
    let snapshot = SnapshotBuilder::new()
        .round(START_ROUND)
        .hull(world.params().rock_damage() + 1)
        .build();

    let params = SearchParams::from_world(&world, &snapshot, true);

    assert!(params.allow_rock_hit);
}

#[test]
fn from_world_budget_saturates_with_huge_deadline() {
    let world = test_world(test_map(&[]), LAST_ROUND, SEED);
    let snapshot = SnapshotBuilder::new().round(START_ROUND).deadline_ms(u32::MAX).build();

    let params = SearchParams::from_world(&world, &snapshot, false);

    assert_eq!(
        params.budget,
        u32::MAX as usize,
        "the budget saturates instead of overflowing"
    );
}

#[test]
fn from_world_budget_is_zero_with_tiny_deadline() {
    let world = test_world(test_map(&[]), LAST_ROUND, SEED);
    let snapshot = SnapshotBuilder::new().round(START_ROUND).deadline_ms(9).build();

    let params = SearchParams::from_world(&world, &snapshot, false);

    assert_eq!(params.budget, 0, "9 ms / 5 / 2 searches rounds down to 0 ms");
}

#[test]
fn plan_route_with_params_from_world_reaches_goal() {
    let (map, start, target) = upwind_setup();
    let world = test_world(map, LAST_ROUND, SEED);
    let snapshot = SnapshotBuilder::new().round(START_ROUND).my_position(start).build();

    let params = SearchParams::from_world(&world, &snapshot, ALLOW_ROCK_HIT);
    // The default deadline of a snapshot, 500 ms, gives a budget of 50,000
    // nodes, far more than this route needs.
    assert_eq!(
        params,
        SearchParams {
            budget: 50_000,
            ..PARAMS
        }
    );

    let plan = plan_route(
        world.map(),
        &island_footprints(world.map()),
        snapshot.me().position(),
        NavGoal::ReachIsland(target),
        &[],
        params,
    );

    assert_eq!(plan.status, RouteStatus::ReachedGoal);
    assert_eq!(plan.eta, Some(2));
    assert_valid_route(world.map(), start, target, START_ROUND, LAST_ROUND, SEED, &plan.steps);
}

#[test]
fn ship_on_goal_cell_delays_the_route_by_one_round() {
    let map = test_map(&[]);
    let wind = wind_at(SEED, START_ROUND);

    let start = Cell { q: 0, r: 0 };
    // Downwind: one move away, but a ship is sitting there now.
    let goal_cell = start.neighbour(wind);

    let SearchOutcome::Found { route, .. } =
        shortest_path(&map, start, |cell| cell == goal_cell, |_| 0, &[goal_cell], PARAMS)
    else {
        panic!("a route to the goal cell should exist");
    };

    // The wind turns at most one step per round, so in the second round the
    // move along `wind` is still open: holding and then moving always works.
    assert_eq!(route.len(), 2, "the occupied cell cannot be entered in the first round");
    assert_ne!(route[0], RouteStep::Move(goal_cell));
    assert_eq!(route[1], RouteStep::Move(goal_cell));
}

#[test]
fn ship_on_every_neighbour_still_allows_holding() {
    let map = test_map(&[]);
    let wind = wind_at(SEED, START_ROUND);

    let start = Cell { q: 0, r: 0 };
    let goal_cell = start.neighbour(wind);
    let occupied = start.neighbours();

    let SearchOutcome::Found { route, .. } =
        shortest_path(&map, start, |cell| cell == goal_cell, |_| 0, &occupied, PARAMS)
    else {
        panic!("a route to the goal cell should exist");
    };

    assert_eq!(route, vec![RouteStep::Hold, RouteStep::Move(goal_cell)]);
}

#[test]
fn ship_is_ignored_after_the_first_step() {
    let map = test_map(&[]);
    let wind = wind_at(SEED, START_ROUND);

    let start = Cell { q: 0, r: 0 };
    // Two cells downwind: the occupied cell can only be entered by the second step.
    let goal_cell = start.neighbour(wind).neighbour(wind);

    let free = shortest_path(&map, start, |cell| cell == goal_cell, |_| 0, &[], PARAMS);
    let with_ship = shortest_path(&map, start, |cell| cell == goal_cell, |_| 0, &[goal_cell], PARAMS);

    let SearchOutcome::Found { ref route, .. } = with_ship else {
        panic!("a route to the goal cell should exist");
    };
    assert_eq!(route.len(), 2, "the other ship may have moved by the second round");
    assert_eq!(with_ship, free);
}

#[test]
fn plan_route_avoids_ship_on_first_step() {
    let map = test_map(&[]);
    let wind = wind_at(SEED, START_ROUND);

    let start = Cell { q: 0, r: 0 };
    let goal_cell = start.neighbour(wind);

    let plan = plan_route(
        &map,
        &island_footprints(&map),
        start,
        NavGoal::ReachCell(goal_cell),
        &[goal_cell],
        PARAMS,
    );

    assert_eq!(plan.status, RouteStatus::ReachedGoal);
    assert_eq!(plan.eta, Some(2));
    assert_ne!(plan.steps.first(), Some(&RouteStep::Move(goal_cell)));
}

/// Snapshot of a ship at the origin, in [`START_ROUND`], under `wind`.
fn snapshot_at_origin(wind: Direction) -> SnapshotBuilder {
    SnapshotBuilder::new()
        .round(START_ROUND)
        .my_position(Cell { q: 0, r: 0 })
        .wind(wind)
}

#[test]
fn legal_moves_in_open_sea_are_all_but_upwind() {
    let world = test_world(test_map(&[]), LAST_ROUND, SEED);
    let here = Cell { q: 0, r: 0 };
    // The wind blows towards east, so the course to the west is shut.
    let snapshot = snapshot_at_origin(Direction::East).build();

    assert_eq!(
        legal_moves(&world, &snapshot),
        vec![
            here.neighbour(Direction::East),
            here.neighbour(Direction::NorthEast),
            here.neighbour(Direction::NorthWest),
            here.neighbour(Direction::SouthWest),
            here.neighbour(Direction::SouthEast),
        ]
    );
}

#[test]
fn legal_moves_exclude_land() {
    let here = Cell { q: 0, r: 0 };
    let island = here.neighbour(Direction::East);
    let cliff = here.neighbour(Direction::NorthEast);
    let special = [(island, Terrain::Island(IslandId(1))), (cliff, Terrain::Cliff)];
    let world = test_world(test_map(&special), LAST_ROUND, SEED);
    let snapshot = snapshot_at_origin(Direction::East).build();

    let moves = legal_moves(&world, &snapshot);

    assert!(!moves.contains(&island), "an island cannot be entered");
    assert!(!moves.contains(&cliff), "a cliff cannot be entered");
    assert_eq!(moves.len(), 3);
}

#[test]
fn legal_moves_include_rock() {
    let here = Cell { q: 0, r: 0 };
    let rock = here.neighbour(Direction::East);
    let world = test_world(test_map(&[(rock, Terrain::Rock)]), LAST_ROUND, SEED);
    let snapshot = snapshot_at_origin(Direction::East).build();

    // Entering a rock is legal, only costly: the caller decides.
    assert!(legal_moves(&world, &snapshot).contains(&rock));
}

#[test]
fn legal_moves_exclude_cells_with_visible_ships() {
    let world = test_world(test_map(&[]), LAST_ROUND, SEED);
    let here = Cell { q: 0, r: 0 };
    let occupied = here.neighbour(Direction::SouthEast);
    let snapshot = snapshot_at_origin(Direction::East)
        .add_visible_ship(ShipId(2), occupied)
        .build();

    let moves = legal_moves(&world, &snapshot);

    assert!(!moves.contains(&occupied), "two ships may never share a cell");
    assert_eq!(moves.len(), 4);
}

#[test]
fn legal_moves_exclude_cells_outside_the_map() {
    let world = test_world(test_map(&[]), LAST_ROUND, SEED);
    // On the eastern edge: the cells to the east, north-east and south-east are
    // outside the map, and the one to the west is shut by the wind.
    let here = Cell {
        q: i32::try_from(MAP_RADIUS).expect("the map radius fits in i32"),
        r: 0,
    };
    let snapshot = SnapshotBuilder::new()
        .round(START_ROUND)
        .my_position(here)
        .wind(Direction::East)
        .build();

    assert_eq!(
        legal_moves(&world, &snapshot),
        vec![
            here.neighbour(Direction::NorthWest),
            here.neighbour(Direction::SouthWest)
        ]
    );
}

#[test]
fn legal_moves_are_empty_when_hemmed_in() {
    let here = Cell { q: 0, r: 0 };
    // Land on every side but the west, and the west is shut by the wind.
    let special: Vec<(Cell, Terrain)> = DIRECTIONS
        .iter()
        .filter(|&&direction| direction != Direction::West)
        .map(|&direction| (here.neighbour(direction), Terrain::Cliff))
        .collect();
    let world = test_world(test_map(&special), LAST_ROUND, SEED);
    let snapshot = snapshot_at_origin(Direction::East).build();

    assert_eq!(legal_moves(&world, &snapshot), vec![]);
}

#[test]
fn island_footprints_groups_cells_by_island() {
    // Island 1 gets a second cell, next to its first one.
    let second_cell = ISLANDS[0].0.neighbour(Direction::West);
    let cliff = Cell { q: 4, r: -4 };
    let rock = Cell { q: 5, r: -4 };

    let mut special = ISLANDS.to_vec();
    special.extend([
        (second_cell, Terrain::Island(IslandId(1))),
        (cliff, Terrain::Cliff),
        (rock, Terrain::Rock),
    ]);
    let map = test_map(&special);

    let islands = island_footprints(&map);

    assert_eq!(islands.len(), 3, "cliffs and rocks are not islands");
    let mut island_1 = islands[&IslandId(1)].clone();
    island_1.sort();
    let mut expected = vec![ISLANDS[0].0, second_cell];
    expected.sort();
    assert_eq!(island_1, expected);
    assert_eq!(islands[&IslandId(2)], vec![ISLANDS[1].0]);
    assert_eq!(islands[&IslandId(3)], vec![ISLANDS[2].0]);
}

#[test]
fn island_footprints_of_open_sea_is_empty() {
    assert!(island_footprints(&test_map(&[])).is_empty());
}

#[test]
fn min_steps_to_island_without_cells_is_none() {
    assert_eq!(min_steps_to_island(&[], Cell { q: 0, r: 0 }), None);
}

#[test]
fn min_steps_to_island_is_zero_next_to_the_island() {
    let island = Cell { q: 0, r: 0 };

    for direction in DIRECTIONS {
        let cell = island.neighbour(direction);
        assert_eq!(min_steps_to_island(&[island], cell), Some(0), "{cell:?}");
    }
}

#[test]
fn min_steps_to_island_does_not_underflow_on_the_island() {
    let island = Cell { q: 0, r: 0 };

    assert_eq!(min_steps_to_island(&[island], island), Some(0));
}

#[test]
fn min_steps_to_island_is_the_distance_minus_one() {
    let island = Cell { q: 0, r: 0 };

    // 5 cells from the island: 4 steps reach the water cell next to it.
    assert_eq!(min_steps_to_island(&[island], Cell { q: 5, r: 0 }), Some(4));
    assert_eq!(min_steps_to_island(&[island], Cell { q: -3, r: 3 }), Some(2));
}

#[test]
fn min_steps_to_island_uses_the_closest_island_cell() {
    // A long island: its closest cell is 2 cells from `cell`,
    // its farthest one 6 cells away.
    let island = [Cell { q: 0, r: 0 }, Cell { q: 1, r: 0 }, Cell { q: 4, r: 0 }];
    let cell = Cell { q: 6, r: 0 };

    assert_eq!(min_steps_to_island(&island, cell), Some(1));

    // The order of the cells does not matter.
    let mut reversed = island;
    reversed.reverse();
    assert_eq!(min_steps_to_island(&reversed, cell), Some(1));
}

/// One goal of each kind, all reachable on `test_map(&ISLANDS)` from the origin.
fn sample_goals() -> [NavGoal; 4] {
    [
        NavGoal::ReachIsland(IslandId(3)),
        NavGoal::ReachCell(Cell { q: 5, r: -7 }),
        NavGoal::Approach {
            target: Cell { q: -6, r: 2 },
            within: 3,
        },
        NavGoal::Flee {
            from: Cell { q: 0, r: 0 },
            at_least: 6,
        },
    ]
}

/// The cells of the island of `goal`, if it is a [`NavGoal::ReachIsland`].
fn island_cells_of(islands: &HashMap<IslandId, Vec<Cell>>, goal: NavGoal) -> &[Cell] {
    match goal {
        NavGoal::ReachIsland(id) => islands.get(&id).map(Vec::as_slice).unwrap_or_default(),
        _ => &[],
    }
}

#[test]
fn estimate_is_zero_where_goal_is_reached() {
    let map = test_map(&ISLANDS);
    let islands = island_footprints(&map);

    for goal in sample_goals() {
        let island_cells = island_cells_of(&islands, goal);

        for cell in map.water_cells() {
            if goal.is_reached(&map, cell) {
                assert_eq!(goal.estimate(island_cells, cell), 0, "{goal:?} is reached in {cell:?}");
            }
        }
    }
}

#[test]
fn estimate_never_exceeds_the_rounds_needed() {
    let map = test_map(&ISLANDS);
    let islands = island_footprints(&map);
    let starts = [
        Cell { q: 0, r: 0 },
        Cell { q: 7, r: -3 },
        Cell { q: -5, r: -5 },
        Cell { q: 2, r: 9 },
    ];

    for goal in sample_goals() {
        let island_cells = island_cells_of(&islands, goal);

        for start in starts {
            let SearchOutcome::Found { route, .. } =
                shortest_path(&map, start, |cell| goal.is_reached(&map, cell), |_| 0, &[], PARAMS)
            else {
                panic!("{goal:?} should be reachable from {start:?}");
            };
            let rounds = u32::try_from(route.len()).expect("the route length fits in u32");

            assert!(
                goal.estimate(island_cells, start) <= rounds,
                "the estimate of {goal:?} from {start:?} exceeds the {rounds} rounds needed"
            );
        }
    }
}

#[test]
fn estimate_does_not_change_the_route_length() {
    // With the estimate the search looks at fewer cells, but it must still
    // find a route as short as without it, and avoid rocks in the same way.
    let mut special = ISLANDS.to_vec();
    special.extend([
        (Cell { q: 2, r: -3 }, Terrain::Rock),
        (Cell { q: 3, r: -3 }, Terrain::Rock),
    ]);
    let map = test_map(&special);
    let islands = island_footprints(&map);
    let start = Cell { q: 0, r: 0 };

    for allow_rock_hit in [false, true] {
        let params = SearchParams {
            allow_rock_hit,
            ..PARAMS
        };

        for goal in sample_goals() {
            let island_cells = island_cells_of(&islands, goal);
            let is_goal = |cell| goal.is_reached(&map, cell);

            let without = shortest_path(&map, start, is_goal, |_| 0, &[], params);
            let with = shortest_path(
                &map,
                start,
                is_goal,
                |cell| goal.estimate(island_cells, cell),
                &[],
                params,
            );

            let (
                SearchOutcome::Found {
                    route: route_without,
                    hit_rock: rock_without,
                },
                SearchOutcome::Found {
                    route: route_with,
                    hit_rock: rock_with,
                },
            ) = (without, with)
            else {
                panic!("{goal:?} should be reachable");
            };

            assert_eq!(
                route_with.len(),
                route_without.len(),
                "{goal:?}, rocks allowed: {allow_rock_hit}"
            );
            assert_eq!(rock_with, rock_without, "{goal:?}, rocks allowed: {allow_rock_hit}");
            let end = route_with.iter().fold(start, |cell, step| match step {
                RouteStep::Move(next) => *next,
                RouteStep::Hold => cell,
            });
            assert!(goal.is_reached(&map, end), "the route to {goal:?} ends in {end:?}");
        }
    }
}

#[test]
#[ignore = "slow: run with --release -- --ignored --nocapture"]
fn route_search_time_on_map_with_radius_400() {
    use std::time::Instant;

    let map = open_map(400);

    let origin = Cell { q: 0, r: 0 };
    let goal = Cell { q: 120, r: 0 };

    // Typical case: goal is 120 cells distant from origin,
    // thus it should be reached within 200 rounds
    let started = Instant::now();
    let outcome = shortest_path(
        &map,
        origin,
        |cell| cell == goal,
        |cell| cell.distance(goal),
        &[],
        SearchParams {
            last_round: 200,
            ..PARAMS
        },
    );
    let elapsed = started.elapsed();

    let SearchOutcome::Found { route, .. } = &outcome else {
        panic!("a route should be found");
    };

    println!("typical case: {elapsed:?}, {} steps", route.len());

    // Worst case: goal is 201 cells distant from origin,
    // thus it should not be reached within 200 rounds
    let goal = Cell { q: 201, r: 0 };

    let started = Instant::now();
    let outcome = shortest_path(
        &map,
        origin,
        |cell| cell == goal,
        |cell| cell.distance(goal),
        &[],
        SearchParams {
            last_round: 200,
            ..PARAMS
        },
    );
    let elapsed = started.elapsed();

    assert_eq!(
        outcome,
        SearchOutcome::NoRoute,
        "with distant goal, no route should be found"
    );

    println!("worst case: {elapsed:?}, {outcome:?}");

    // Estimate the number of states expanded per ms,
    // dividing a fixed, surely exhausted `budget` by `elapsed`.
    let budget: u32 = 100_000;

    let started = Instant::now();
    let outcome = shortest_path(
        &map,
        origin,
        |cell| cell == goal,
        |cell| cell.distance(goal),
        &[],
        SearchParams {
            budget: budget as usize,
            last_round: 200,
            ..PARAMS
        },
    );
    let elapsed = started.elapsed();

    assert!(
        matches!(outcome, SearchOutcome::BudgetExhausted { .. }),
        "with a budget smaller than the full search and distant goal, budget should be exhausted"
    );

    let states_per_ms = f64::from(budget) / (elapsed.as_secs_f64() * 1000.0);
    println!("{budget} states in {elapsed:?}: {states_per_ms:.0} states/ms");
}

#[test]
fn plan_from_here_searches_from_our_position_with_the_world_params() {
    let map = test_map(&ISLANDS);
    let world = test_world(map, LAST_ROUND, SEED);
    let start = Cell { q: 0, r: 0 };
    let snapshot = SnapshotBuilder::new().round(START_ROUND).my_position(start).build();
    let goal = NavGoal::ReachIsland(IslandId(3));

    let plan = plan_from_here(&world, &snapshot, world.islands(), goal);
    let expected = plan_route(
        world.map(),
        world.islands(),
        start,
        goal,
        &[],
        SearchParams::from_world(&world, &snapshot, false),
    );

    assert_eq!(plan.steps, expected.steps);
    assert_eq!(plan.status, RouteStatus::ReachedGoal);
}

#[test]
fn plan_from_here_does_not_start_into_a_visible_ship() {
    let world = test_world(test_map(&ISLANDS), LAST_ROUND, SEED);
    let start = Cell { q: 0, r: 0 };
    let free = SnapshotBuilder::new().round(START_ROUND).my_position(start).build();
    // An island whose free route starts with a move, not with a wait for
    // the wind.
    let (goal, first) = (1..=3)
        .map(|id| NavGoal::ReachIsland(IslandId(id)))
        .find_map(
            |goal| match plan_from_here(&world, &free, world.islands(), goal).steps.first() {
                Some(&RouteStep::Move(first)) => Some((goal, first)),
                _ => None,
            },
        )
        .expect("some island should be reached by starting with a move");
    let blocked = SnapshotBuilder::new()
        .round(START_ROUND)
        .my_position(start)
        .add_visible_ship(ShipId(2), first)
        .build();

    let plan = plan_from_here(&world, &blocked, world.islands(), goal);

    assert_ne!(plan.steps.first(), Some(&RouteStep::Move(first)));
}

#[test]
fn plan_from_here_never_enters_a_rock() {
    // Island 3 is ringed by rocks: with a full hull a rock hit is survived,
    // but `plan_from_here` never allows one.
    let (map, start, target) = surrounded_island_setup();
    let world = test_world(map, LAST_ROUND, SEED);
    let snapshot = SnapshotBuilder::new()
        .round(START_ROUND)
        .my_position(start)
        .hull(world.params().hull_strength)
        .build();

    let plan = plan_from_here(&world, &snapshot, world.islands(), NavGoal::ReachIsland(target));

    assert!(!plan.hits_rock);
    assert_ne!(plan.status, RouteStatus::ReachedGoal);
}

/// A plan that reaches its goal with `steps`.
fn plan_with(steps: Vec<RouteStep>) -> NavigationPlan {
    NavigationPlan {
        eta: u32::try_from(steps.len()).ok(),
        steps,
        status: RouteStatus::ReachedGoal,
        hits_rock: false,
    }
}

#[test]
fn first_move_is_the_cell_of_a_leading_move() {
    let cell = Cell { q: 1, r: 0 };
    let plan = plan_with(vec![RouteStep::Move(cell), RouteStep::Hold]);

    assert_eq!(plan.first_move(), Some(cell));
}

#[test]
fn first_move_is_none_when_the_plan_starts_with_a_hold() {
    let plan = plan_with(vec![RouteStep::Hold, RouteStep::Move(Cell { q: 1, r: 0 })]);

    assert_eq!(plan.first_move(), None);
}

#[test]
fn first_move_is_none_for_an_empty_plan() {
    assert_eq!(plan_with(vec![]).first_move(), None);
}
