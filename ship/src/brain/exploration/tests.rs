use super::*;
use crate::diplomacy::DiplomaticReport;
use crate::memory::ShipMemory;
use crate::routing::{NavigationPlan, island_footprints};
use crate::world::test_support::SnapshotBuilder;
use crate::world::{GameSnapshot, StaticWorld};
use geometry::{DefaultMap, Direction, Terrain};
use shared::{Params, Round, Seed, ShipId};
use std::time::{Duration, Instant};
use wind::wind_at;

const MY_ID: ShipId = ShipId(0);
const ALLY: ShipId = ShipId(2);
const ENEMY: ShipId = ShipId(3);
const OTHER_ENEMY: ShipId = ShipId(4);
const THIRD_ENEMY: ShipId = ShipId(5);
const BOMBARD_RANGE: u32 = 2;
const ORIGIN: Cell = Cell { q: 0, r: 0 };
const SEED: Seed = 0;

/// Map of radius 12: clear water everywhere except the cells listed in
/// `special`, which take the given terrain.
fn test_map(special: &[(Cell, Terrain)]) -> DefaultMap {
    DefaultMap::try_new(
        12,
        ORIGIN.disc(12).map(|cell| {
            let terrain = special
                .iter()
                .find(|(special_cell, _)| *special_cell == cell)
                .map_or(Terrain::Clear, |(_, terrain)| *terrain);
            (cell, terrain)
        }),
    )
    .expect("test map should be valid")
}

/// World on `map` where we are `MY_ID`, with the given round cap,
/// `BOMBARD_RANGE` and `SEED`.
fn world_on(map: DefaultMap, round_cap: Round) -> StaticWorld {
    let params = Params::default()
        .with_round_cap(round_cap)
        .with_bombard_range(BOMBARD_RANGE);

    StaticWorld::new(MY_ID, ShipId::ALL.to_vec(), params, map, SEED)
}

/// World on an open sea. `evaluate_explore` does not read the map.
fn test_world(round_cap: Round) -> StaticWorld {
    world_on(test_map(&[]), round_cap)
}

/// Islands made of the given cells, keyed by id.
fn islands(list: &[(u8, &[Cell])]) -> HashMap<IslandId, Vec<Cell>> {
    list.iter().map(|&(id, cells)| (IslandId(id), cells.to_vec())).collect()
}

/// Runs `evaluate_explore` and returns what it proposed.
fn evaluate(
    world: &StaticWorld,
    snapshot: &GameSnapshot,
    islands: &HashMap<IslandId, Vec<Cell>>,
) -> Vec<StateEvaluation> {
    let report = DiplomaticReport::default();
    let memory = ShipMemory::new();
    let ctx = DecisionContext {
        world,
        snapshot,
        report: &report,
        observations: &[],
        memory: &memory,
        trusted_treasure: None,
        deadline: Instant::now() + Duration::from_secs(1),
    };
    let mut candidates = Vec::new();

    evaluate_explore(&ctx, islands, &mut candidates);

    candidates
}

/// Runs `select_action_explore` towards `island`, with the islands of the
/// world's map.
fn explore_action(world: &StaticWorld, snapshot: &GameSnapshot, island: IslandId) -> Action {
    let islands = island_footprints(world.map());
    let report = DiplomaticReport::default();
    let memory = ShipMemory::new();
    let ctx = DecisionContext {
        world,
        snapshot,
        report: &report,
        observations: &[],
        memory: &memory,
        trusted_treasure: None,
        deadline: Instant::now() + Duration::from_secs(1),
    };

    select_action_explore(&ctx, &islands, island)
}

/// The plan the routing makes for `select_action_explore`, to check that
/// a test sets up the case it means to.
fn explore_plan(world: &StaticWorld, snapshot: &GameSnapshot, island: IslandId) -> NavigationPlan {
    plan_route(
        world.map(),
        &island_footprints(world.map()),
        snapshot.me().position(),
        NavGoal::ReachIsland(island),
        &[],
        SearchParams::from_world(world, snapshot, false),
    )
}

/// The islands proposed for `Explore`, in the order they were pushed.
fn proposed_islands(candidates: &[StateEvaluation]) -> Vec<IslandId> {
    candidates
        .iter()
        .map(|candidate| match candidate.state {
            State::Explore { island: Some(id) } => id,
            other => panic!("expected Explore with an island, got {other:?}"),
        })
        .collect()
}

/// The utility proposed for exploring `id`.
fn utility_of(candidates: &[StateEvaluation], id: u8) -> i32 {
    candidates
        .iter()
        .find(|candidate| {
            candidate.state
                == State::Explore {
                    island: Some(IslandId(id)),
                }
        })
        .map(|candidate| candidate.utility)
        .expect("the island should be proposed")
}

#[test]
fn no_islands_give_no_candidates() {
    let world = test_world(200);
    let snapshot = SnapshotBuilder::new().build();

    assert!(evaluate(&world, &snapshot, &HashMap::new()).is_empty());
}

#[test]
fn every_reachable_island_is_proposed_in_ascending_id_order() {
    let world = test_world(200);
    let snapshot = SnapshotBuilder::new().build();
    let islands = islands(&[
        (3, &[Cell { q: 4, r: 0 }]),
        (1, &[Cell { q: 0, r: 5 }]),
        (2, &[Cell { q: -3, r: 3 }]),
    ]);

    let candidates = evaluate(&world, &snapshot, &islands);

    assert_eq!(
        proposed_islands(&candidates),
        vec![IslandId(1), IslandId(2), IslandId(3)]
    );
}

#[test]
fn island_where_we_are_moored_is_not_proposed() {
    let world = test_world(200);
    let snapshot = SnapshotBuilder::new().moored_at(Some(IslandId(1))).build();
    let islands = islands(&[(1, &[Cell { q: 1, r: 0 }]), (2, &[Cell { q: -4, r: 0 }])]);

    let candidates = evaluate(&world, &snapshot, &islands);

    assert_eq!(proposed_islands(&candidates), vec![IslandId(2)]);
}

#[test]
fn island_without_cells_is_not_proposed() {
    let world = test_world(200);
    let snapshot = SnapshotBuilder::new().build();
    let islands = islands(&[(1, &[]), (2, &[Cell { q: 3, r: 0 }])]);

    let candidates = evaluate(&world, &snapshot, &islands);

    assert_eq!(proposed_islands(&candidates), vec![IslandId(2)]);
}

#[test]
fn island_is_proposed_only_if_reaching_and_mooring_fit_before_the_round_cap() {
    // From round 1 with cap 10 we can act in 10 rounds: 9 steps plus the
    // Moor fit, 10 steps plus the Moor do not.
    let world = test_world(10);
    let snapshot = SnapshotBuilder::new().round(1).build();
    let islands = islands(&[
        (1, &[Cell { q: 10, r: 0 }]),  // 9 steps
        (2, &[Cell { q: -11, r: 0 }]), // 10 steps
    ]);

    let candidates = evaluate(&world, &snapshot, &islands);

    assert_eq!(proposed_islands(&candidates), vec![IslandId(1)]);
}

#[test]
fn in_the_last_round_only_an_island_already_next_to_us_is_proposed() {
    let world = test_world(10);
    let snapshot = SnapshotBuilder::new().round(10).build();
    let islands = islands(&[
        (1, &[Cell { q: 1, r: 0 }]), // 0 steps
        (2, &[Cell { q: 2, r: 0 }]), // 1 step
    ]);

    let candidates = evaluate(&world, &snapshot, &islands);

    assert_eq!(proposed_islands(&candidates), vec![IslandId(1)]);
}

#[test]
fn closer_island_has_higher_utility() {
    let world = test_world(20);
    let snapshot = SnapshotBuilder::new().build();
    let islands = islands(&[
        (1, &[Cell { q: 1, r: 0 }]),   // 0 steps
        (2, &[Cell { q: -11, r: 0 }]), // 10 steps
    ]);

    let candidates = evaluate(&world, &snapshot, &islands);

    assert!(utility_of(&candidates, 1) > utility_of(&candidates, 2));
}

#[test]
fn enemy_near_an_island_lowers_its_utility() {
    let world = test_world(200);
    let island = Cell { q: 5, r: 0 };
    let islands = islands(&[(1, &[island])]);
    let calm = SnapshotBuilder::new().build();
    let threatened = SnapshotBuilder::new()
        .add_visible_ship(ENEMY, Cell { q: 7, r: 0 }) // at BOMBARD_RANGE
        .build();

    let calm_utility = utility_of(&evaluate(&world, &calm, &islands), 1);
    let threatened_utility = utility_of(&evaluate(&world, &threatened, &islands), 1);

    assert!(threatened_utility < calm_utility);
}

#[test]
fn enemy_beyond_bombard_range_does_not_lower_utility() {
    let world = test_world(200);
    let islands = islands(&[(1, &[Cell { q: 5, r: 0 }])]);
    let calm = SnapshotBuilder::new().build();
    let far_enemy = SnapshotBuilder::new()
        .add_visible_ship(ENEMY, Cell { q: 8, r: 0 }) // BOMBARD_RANGE + 1
        .build();

    assert_eq!(
        utility_of(&evaluate(&world, &far_enemy, &islands), 1),
        utility_of(&evaluate(&world, &calm, &islands), 1),
    );
}

#[test]
fn enemy_near_any_cell_of_the_island_counts() {
    let world = test_world(200);
    // A three-cell island: the enemy is close only to the last cell.
    let islands = islands(&[(1, &[Cell { q: 3, r: 0 }, Cell { q: 4, r: 0 }, Cell { q: 5, r: 0 }])]);
    let calm = SnapshotBuilder::new().build();
    let threatened = SnapshotBuilder::new()
        .add_visible_ship(ENEMY, Cell { q: 7, r: 0 })
        .build();

    assert!(
        utility_of(&evaluate(&world, &threatened, &islands), 1) < utility_of(&evaluate(&world, &calm, &islands), 1)
    );
}

#[test]
fn our_ship_and_our_ally_are_not_a_risk() {
    let world = test_world(200);
    let islands = islands(&[(1, &[Cell { q: 5, r: 0 }])]);
    let calm = SnapshotBuilder::new().build();
    let friends = SnapshotBuilder::new()
        .ally(Some(ALLY))
        .add_visible_ship(MY_ID, Cell { q: 6, r: 0 })
        .add_visible_ship(ALLY, Cell { q: 7, r: 0 })
        .build();

    assert_eq!(
        utility_of(&evaluate(&world, &friends, &islands), 1),
        utility_of(&evaluate(&world, &calm, &islands), 1),
    );
}

#[test]
fn risk_is_capped_and_utility_may_be_negative() {
    // A far island with many enemies around: the subtraction must not
    // overflow, and past the cap more enemies change nothing.
    let world = test_world(20);
    let islands = islands(&[(1, &[Cell { q: -11, r: 0 }])]); // 10 steps
    let two_enemies = SnapshotBuilder::new()
        .add_visible_ship(ENEMY, Cell { q: -12, r: 0 })
        .add_visible_ship(OTHER_ENEMY, Cell { q: -10, r: 1 })
        .build();
    let three_enemies = SnapshotBuilder::new()
        .add_visible_ship(ENEMY, Cell { q: -12, r: 0 })
        .add_visible_ship(OTHER_ENEMY, Cell { q: -10, r: 1 })
        .add_visible_ship(THIRD_ENEMY, Cell { q: -11, r: 2 })
        .build();

    assert_eq!(
        utility_of(&evaluate(&world, &three_enemies, &islands), 1),
        utility_of(&evaluate(&world, &two_enemies, &islands), 1),
    );
}

#[test]
fn explore_moors_once_next_to_the_island() {
    let island = IslandId(1);
    let world = world_on(test_map(&[(Cell { q: 1, r: 0 }, Terrain::Island(island))]), 200);
    let snapshot = SnapshotBuilder::new().build();

    assert_eq!(explore_action(&world, &snapshot, island), Action::Moor { island });
}

#[test]
fn explore_moves_along_the_route_to_a_far_island() {
    let island = IslandId(1);
    let world = world_on(test_map(&[(Cell { q: 6, r: 0 }, Terrain::Island(island))]), 200);
    let snapshot = SnapshotBuilder::new().build();
    let Some(&RouteStep::Move(first)) = explore_plan(&world, &snapshot, island).steps.first() else {
        panic!("the route should start with a move");
    };

    assert_eq!(explore_action(&world, &snapshot, island), Action::Move { to: first });
    assert!(ORIGIN.neighbours().contains(&first));
}

#[test]
fn explore_holds_if_the_island_cannot_be_reached_before_the_round_cap() {
    // Three rounds to act, nine steps to the island.
    let island = IslandId(1);
    let world = world_on(test_map(&[(Cell { q: 10, r: 0 }, Terrain::Island(island))]), 3);
    let snapshot = SnapshotBuilder::new().round(1).build();

    assert_eq!(
        explore_plan(&world, &snapshot, island).status,
        RouteStatus::NoRouteWithinHorizon
    );
    assert_eq!(explore_action(&world, &snapshot, island), Action::Hold);
}

#[test]
fn explore_holds_while_the_wind_shuts_the_only_way_out() {
    // Rocks all around the start except upwind, where the island lies two
    // cells away: the ship has to wait for the wind to turn.
    let wind = wind_at(SEED, 1);
    let upwind = [
        Direction::East,
        Direction::NorthEast,
        Direction::NorthWest,
        Direction::West,
        Direction::SouthWest,
        Direction::SouthEast,
    ]
    .into_iter()
    .find(|direction| direction.relative_angle(wind) == 3)
    .expect("a direction against the wind should always exist");
    let way_out = ORIGIN.neighbour(upwind);
    let island = IslandId(1);
    let mut special: Vec<(Cell, Terrain)> = ORIGIN
        .neighbours()
        .into_iter()
        .filter(|&cell| cell != way_out)
        .map(|cell| (cell, Terrain::Rock))
        .collect();
    special.push((way_out.neighbour(upwind), Terrain::Island(island)));
    let world = world_on(test_map(&special), 200);
    let snapshot = SnapshotBuilder::new().round(1).build();
    let plan = explore_plan(&world, &snapshot, island);

    assert_eq!(plan.status, RouteStatus::ReachedGoal);
    assert_eq!(plan.steps.first(), Some(&RouteStep::Hold));
    assert_eq!(explore_action(&world, &snapshot, island), Action::Hold);
}

#[test]
fn explore_does_not_enter_a_cell_taken_by_a_visible_ship() {
    // The only way out of the start lies downwind, so the wind leaves it
    // open, but an enemy is there: the ship waits instead of moving in.
    let downwind = wind_at(SEED, 1);
    let way_out = ORIGIN.neighbour(downwind);
    let island = IslandId(1);
    let mut special: Vec<(Cell, Terrain)> = ORIGIN
        .neighbours()
        .into_iter()
        .filter(|&cell| cell != way_out)
        .map(|cell| (cell, Terrain::Rock))
        .collect();
    special.push((way_out.neighbour(downwind).neighbour(downwind), Terrain::Island(island)));
    let world = world_on(test_map(&special), 200);
    let free = SnapshotBuilder::new().build();
    let taken = SnapshotBuilder::new().add_visible_ship(ENEMY, way_out).build();

    assert_eq!(explore_action(&world, &free, island), Action::Move { to: way_out });
    assert_eq!(explore_action(&world, &taken, island), Action::Hold);
}

/// Calls `f` with a context made of `world` and `snapshot`, an empty
/// memory and no diplomacy.
fn with_context<T>(world: &StaticWorld, snapshot: &GameSnapshot, f: impl FnOnce(&DecisionContext<'_>) -> T) -> T {
    let report = DiplomaticReport::default();
    let memory = ShipMemory::new();
    let ctx = DecisionContext {
        world,
        snapshot,
        report: &report,
        observations: &[],
        memory: &memory,
        trusted_treasure: None,
        deadline: Instant::now() + Duration::from_secs(1),
    };

    f(&ctx)
}

#[test]
fn module_evaluate_proposes_the_islands_of_the_world() {
    let world = world_on(
        test_map(&[
            (Cell { q: -4, r: 0 }, Terrain::Island(IslandId(2))),
            (Cell { q: 3, r: 0 }, Terrain::Island(IslandId(1))),
        ]),
        200,
    );
    let snapshot = SnapshotBuilder::new().build();

    let candidates = with_context(&world, &snapshot, |ctx| {
        let mut candidates = Vec::new();
        ExplorationModule::evaluate(ctx, State::default(), &mut candidates);
        candidates
    });

    assert_eq!(proposed_islands(&candidates), vec![IslandId(1), IslandId(2)]);
}

#[test]
fn module_select_action_explores_the_island_of_the_state() {
    let island = IslandId(1);
    let world = world_on(test_map(&[(Cell { q: 1, r: 0 }, Terrain::Island(island))]), 200);
    let snapshot = SnapshotBuilder::new().build();

    let action = with_context(&world, &snapshot, |ctx| {
        ExplorationModule::select_action(ctx, State::Explore { island: Some(island) })
    });

    assert_eq!(action, Action::Moor { island });
}

#[test]
fn module_select_action_holds_for_the_states_it_cannot_play_yet() {
    let island = IslandId(1);
    let world = world_on(test_map(&[(Cell { q: 1, r: 0 }, Terrain::Island(island))]), 200);
    let snapshot = SnapshotBuilder::new().build();
    let states = [
        State::Explore { island: None },
        State::GatherClue { island },
        State::ReachTreasure {
            destination: Cell { q: 5, r: 0 },
        },
    ];

    for state in states {
        let action = with_context(&world, &snapshot, |ctx| ExplorationModule::select_action(ctx, state));

        assert_eq!(action, Action::Hold, "state {state:?}");
    }
}
