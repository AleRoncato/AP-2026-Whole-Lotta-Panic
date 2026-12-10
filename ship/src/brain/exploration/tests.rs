use super::scoring::*;
use super::*;
use crate::clues::ClueInfos;
use crate::diplomacy::DiplomaticReport;
use crate::memory::{Expectation, ExpectationKind, ShipMemory, update_memory};
use crate::opponents::OpponentMemory;
use crate::routing::{NavigationPlan, RouteStep, SearchParams, island_footprints, plan_route};
use crate::world::test_support::SnapshotBuilder;
use crate::world::{GameSnapshot, IslandEvent, Observation, ObservationEvent, StaticWorld, SystemEvent};
use clue::Clue;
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

/// Runs `evaluate_explore` with an empty memory and returns what it proposed.
fn evaluate(
    world: &StaticWorld,
    snapshot: &GameSnapshot,
    islands: &HashMap<IslandId, Vec<Cell>>,
) -> Vec<StateEvaluation> {
    evaluate_with_memory(world, snapshot, islands, &ShipMemory::new())
}

/// Runs `evaluate_explore` with `memory` and returns what it proposed.
fn evaluate_with_memory(
    world: &StaticWorld,
    snapshot: &GameSnapshot,
    islands: &HashMap<IslandId, Vec<Cell>>,
    memory: &ShipMemory,
) -> Vec<StateEvaluation> {
    with_full_context(world, snapshot, memory, None, |ctx| {
        let mut candidates = Vec::new();
        evaluate_explore(ctx, islands, &mut candidates);
        candidates
    })
}

/// Runs `select_action_explore` towards `island`, with the islands of the
/// world's map.
fn explore_action(world: &StaticWorld, snapshot: &GameSnapshot, island: IslandId) -> Action {
    let islands = island_footprints(world.map());

    with_context(world, snapshot, |ctx| select_action_explore(ctx, &islands, island))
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
fn utility_of(candidates: &[StateEvaluation], id: u8) -> u32 {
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
fn an_island_out_of_time_does_not_hide_the_next_ones() {
    // Islands are visited in id order: the first one does not fit before
    // the round cap, the next one does, and must still be proposed.
    let world = test_world(10);
    let snapshot = SnapshotBuilder::new().round(1).build();
    let islands = islands(&[
        (1, &[Cell { q: -11, r: 0 }]), // 10 steps
        (2, &[Cell { q: 10, r: 0 }]),  // 9 steps
    ]);

    let candidates = evaluate(&world, &snapshot, &islands);

    assert_eq!(proposed_islands(&candidates), vec![IslandId(2)]);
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
fn risk_is_capped() {
    // A far island with many enemies around: past the cap, more enemies
    // change nothing.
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
    with_memory_context(world, snapshot, &ShipMemory::new(), f)
}

/// Calls `f` with a context made of `world`, `snapshot` and `memory`, no
/// treasure cell and no diplomacy.
fn with_memory_context<T>(
    world: &StaticWorld,
    snapshot: &GameSnapshot,
    memory: &ShipMemory,
    f: impl FnOnce(&DecisionContext<'_>) -> T,
) -> T {
    with_full_context(world, snapshot, memory, None, f)
}

/// Calls `f` with a context made of `world`, `snapshot`, an empty memory
/// and `treasure` as the certain treasure cell.
fn with_treasure_context<T>(
    world: &StaticWorld,
    snapshot: &GameSnapshot,
    treasure: Option<Cell>,
    f: impl FnOnce(&DecisionContext<'_>) -> T,
) -> T {
    with_full_context(world, snapshot, &ShipMemory::new(), treasure, f)
}

/// Calls `f` with a context made of the given parts, no Clues and no
/// diplomacy.
fn with_full_context<T>(
    world: &StaticWorld,
    snapshot: &GameSnapshot,
    memory: &ShipMemory,
    trusted_treasure: Option<Cell>,
    f: impl FnOnce(&DecisionContext<'_>) -> T,
) -> T {
    let report = DiplomaticReport::default();
    let clues = ClueInfos::new(world.map().clone());
    let opponents = OpponentMemory::new();
    let ctx = DecisionContext {
        world,
        snapshot,
        report: &report,
        observations: &[],
        memory,
        opponents: &opponents,
        trusted_treasure,
        deadline: Instant::now() + Duration::from_secs(1),
        clues: &clues,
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
fn module_select_action_holds_for_explore_without_an_island() {
    let world = world_on(test_map(&[(Cell { q: 1, r: 0 }, Terrain::Island(IslandId(1)))]), 200);
    let snapshot = SnapshotBuilder::new().build();

    let action = with_context(&world, &snapshot, |ctx| {
        ExplorationModule::select_action(ctx, State::Explore { island: None })
    });

    assert_eq!(action, Action::Hold);
}

/// The island the memory tests are about.
const ISLAND: IslandId = IslandId(1);

/// An event of `ISLAND` observed in `round`.
fn island_event(round: Round, event: IslandEvent) -> Observation {
    Observation {
        round,
        observation_event: ObservationEvent::Island(event),
    }
}

/// A Clue `ISLAND` gave us in `round`.
fn clue_received(round: Round) -> Observation {
    island_event(
        round,
        IslandEvent::ClueReceived {
            island: ISLAND,
            clue: Clue::Within {
                centre: ORIGIN,
                radius: 3,
            },
        },
    )
}

/// The memory after `observations`, processed in the round after the last one.
fn memory_after(observations: &[Observation]) -> ShipMemory {
    let last = observations
        .iter()
        .map(|observation| observation.round)
        .max()
        .unwrap_or(0);
    let snapshot = SnapshotBuilder::new().round(last + 1).build();

    update_memory(&snapshot, observations, ShipMemory::new(), MY_ID)
}

/// The memory after `observations` and our `Moor` at `ISLAND`, rejected in
/// round `rejected`.
fn memory_after_rejected_moor(rejected: Round, observations: &[Observation]) -> ShipMemory {
    let mut memory = ShipMemory::new();
    memory.record_expectation(Expectation::new(rejected, ExpectationKind::Moor { island_id: ISLAND }));
    let mut observations = observations.to_vec();
    observations.push(Observation {
        round: rejected,
        observation_event: ObservationEvent::System(SystemEvent::ActionRejected {
            reason: views::Rejection::NoBerth,
        }),
    });
    let snapshot = SnapshotBuilder::new().round(rejected + 1).build();

    update_memory(&snapshot, &observations, memory, MY_ID)
}

/// The status of `ISLAND` in `memory` at round `now`.
fn status_of(memory: &ShipMemory, now: Round) -> IslandStatus {
    island_status(memory.island_stats(ISLAND), now)
}

#[test]
fn island_without_stats_is_unvisited() {
    assert_eq!(island_status(None, 20), IslandStatus::Unvisited);
}

#[test]
fn island_with_only_an_unfinished_wait_is_unvisited() {
    let memory = memory_after(&[island_event(
        5,
        IslandEvent::WaitingForClue {
            island: ISLAND,
            rounds: 3,
        },
    )]);

    assert_eq!(status_of(&memory, 20), IslandStatus::Unvisited);
}

#[test]
fn a_clue_received_counts_however_old() {
    let memory = memory_after(&[clue_received(1)]);

    assert_eq!(status_of(&memory, 2), IslandStatus::ClueReceived);
    assert_eq!(status_of(&memory, 150), IslandStatus::ClueReceived);
}

#[test]
fn exhausted_island_stays_exhausted_whatever_else_happened() {
    let memory = memory_after_rejected_moor(
        19,
        &[
            clue_received(5),
            island_event(6, IslandEvent::IslandOffersNothingMore { island: ISLAND }),
            island_event(18, IslandEvent::ClueRefused { island: ISLAND }),
        ],
    );

    assert_eq!(status_of(&memory, 20), IslandStatus::Exhausted);
}

#[test]
fn moor_rejection_counts_for_the_cooldown_only() {
    let memory = memory_after_rejected_moor(15, &[]);

    assert_eq!(status_of(&memory, 16), IslandStatus::MoorRejected);
    assert_eq!(
        status_of(&memory, 15 + REFUSAL_COOLDOWN - 1),
        IslandStatus::MoorRejected
    );
    assert_eq!(status_of(&memory, 15 + REFUSAL_COOLDOWN), IslandStatus::Unvisited);
}

#[test]
fn recent_moor_rejection_hides_a_clue_refusal_and_a_clue() {
    let memory = memory_after_rejected_moor(
        15,
        &[
            clue_received(5),
            island_event(14, IslandEvent::ClueRefused { island: ISLAND }),
        ],
    );

    assert_eq!(status_of(&memory, 16), IslandStatus::MoorRejected);
}

#[test]
fn clue_refusal_counts_for_the_cooldown_only_and_then_the_clue_shows() {
    let memory = memory_after(&[
        clue_received(5),
        island_event(15, IslandEvent::ClueRefused { island: ISLAND }),
    ]);

    assert_eq!(status_of(&memory, 16), IslandStatus::ClueRefused);
    assert_eq!(status_of(&memory, 15 + REFUSAL_COOLDOWN - 1), IslandStatus::ClueRefused);
    assert_eq!(status_of(&memory, 15 + REFUSAL_COOLDOWN), IslandStatus::ClueReceived);
}

#[test]
fn exhausted_and_moor_rejected_islands_are_not_worth_exploring() {
    assert_eq!(island_benefit(IslandStatus::Exhausted), None);
    assert_eq!(island_benefit(IslandStatus::MoorRejected), None);
}

#[test]
fn unvisited_islands_are_worth_more_than_visited_ones() {
    let unvisited = island_benefit(IslandStatus::Unvisited).expect("worth exploring");
    let clue_received = island_benefit(IslandStatus::ClueReceived).expect("worth exploring");
    let clue_refused = island_benefit(IslandStatus::ClueRefused).expect("worth exploring");

    assert!(unvisited > clue_received);
    assert!(clue_received > clue_refused);
}

#[test]
fn explore_skips_exhausted_islands_and_prefers_unvisited_ones() {
    // Islands 1, 2 and 3 lie at the same distance: 1 has given us a Clue,
    // 2 has nothing more for us, 3 was never visited.
    let world = test_world(200);
    let snapshot = SnapshotBuilder::new().round(20).build();
    let islands = islands(&[
        (1, &[Cell { q: 5, r: 0 }]),
        (2, &[Cell { q: -5, r: 0 }]),
        (3, &[Cell { q: 0, r: 5 }]),
    ]);
    let memory = memory_after(&[
        clue_received(5),
        island_event(6, IslandEvent::IslandOffersNothingMore { island: IslandId(2) }),
    ]);

    let candidates = evaluate_with_memory(&world, &snapshot, &islands, &memory);

    assert_eq!(proposed_islands(&candidates), vec![IslandId(1), IslandId(3)]);
    assert!(utility_of(&candidates, 3) > utility_of(&candidates, 1));
}

/// `ISLAND` asking us, in `round`, to wait `rounds` rounds.
fn waiting(round: Round, rounds: u32) -> Observation {
    island_event(round, IslandEvent::WaitingForClue { island: ISLAND, rounds })
}

/// The cell of `ISLAND` in the `GatherClue` tests, next to `ORIGIN`.
const ISLAND_CELL: Cell = Cell { q: 1, r: 0 };

/// A snapshot in `round` where we are at `ORIGIN`, moored at `moored_at`.
fn moored_snapshot(round: Round, moored_at: Option<IslandId>) -> SnapshotBuilder {
    SnapshotBuilder::new().round(round).moored_at(moored_at)
}

/// Runs `evaluate_gather` with `ISLAND` on `ISLAND_CELL` and returns what
/// it proposed.
fn evaluate_gather_with(world: &StaticWorld, snapshot: &GameSnapshot, memory: &ShipMemory) -> Vec<StateEvaluation> {
    let islands = islands(&[(ISLAND.0, &[ISLAND_CELL])]);

    with_memory_context(world, snapshot, memory, |ctx| {
        let mut candidates = Vec::new();
        evaluate_gather(ctx, &islands, &mut candidates);
        candidates
    })
}

/// The utility of the only candidate, which must be `GatherClue` at `ISLAND`.
fn gather_utility(candidates: &[StateEvaluation]) -> u32 {
    match candidates {
        [candidate] if candidate.state == (State::GatherClue { island: ISLAND }) => candidate.utility,
        other => panic!("expected only GatherClue at {ISLAND:?}, got {other:?}"),
    }
}

/// Runs `select_action_gather` for `ISLAND`.
fn gather_action(snapshot: &GameSnapshot, memory: &ShipMemory) -> Action {
    let world = test_world(200);

    with_memory_context(&world, snapshot, memory, |ctx| select_action_gather(ctx, ISLAND))
}

#[test]
fn there_is_nothing_to_wait_without_a_wait() {
    assert_eq!(remaining_wait(None, 20), 0);

    let memory = memory_after(&[clue_received(5)]);
    assert_eq!(remaining_wait(memory.island_stats(ISLAND), 20), 0);
}

#[test]
fn the_wait_counts_down_from_what_the_island_said() {
    let memory = memory_after(&[waiting(5, 4)]);
    let stats = memory.island_stats(ISLAND);

    assert_eq!(remaining_wait(stats, 5), 4);
    assert_eq!(remaining_wait(stats, 6), 3);
    assert_eq!(remaining_wait(stats, 9), 0);
    assert_eq!(remaining_wait(stats, 30), 0, "no underflow once the wait is over");
}

#[test]
fn gather_is_not_proposed_when_we_are_not_moored() {
    let world = test_world(200);
    let snapshot = moored_snapshot(20, None).build();

    assert!(evaluate_gather_with(&world, &snapshot, &ShipMemory::new()).is_empty());
}

#[test]
fn gather_is_proposed_for_the_island_we_are_moored_at() {
    let world = test_world(200);
    let snapshot = moored_snapshot(20, Some(ISLAND)).build();

    let candidates = evaluate_gather_with(&world, &snapshot, &ShipMemory::new());

    // No wait and no enemies: nothing to pay, and safe.
    assert_eq!(gather_utility(&candidates), utility(BENEFIT_UNVISITED, 0, 0));
}

#[test]
fn gather_is_not_proposed_once_the_island_has_nothing_more() {
    let world = test_world(200);
    let snapshot = moored_snapshot(20, Some(ISLAND)).build();
    let memory = memory_after(&[
        clue_received(5),
        island_event(6, IslandEvent::IslandOffersNothingMore { island: ISLAND }),
    ]);

    assert!(evaluate_gather_with(&world, &snapshot, &memory).is_empty());
}

#[test]
fn gather_is_proposed_only_if_the_wait_and_the_ask_fit_before_the_round_cap() {
    // Told in round 5 to wait 4 rounds: in round 6, 3 rounds are left to
    // wait, then one to ask. Round 6 up to the cap must hold 4 rounds.
    let memory = memory_after(&[waiting(5, 4)]);
    let snapshot = moored_snapshot(6, Some(ISLAND)).build();

    assert_eq!(evaluate_gather_with(&test_world(9), &snapshot, &memory).len(), 1);
    assert!(evaluate_gather_with(&test_world(8), &snapshot, &memory).is_empty());
}

#[test]
fn a_longer_wait_lowers_the_utility_of_gathering() {
    let world = test_world(30);
    let snapshot = moored_snapshot(6, Some(ISLAND)).build();
    let short_wait = memory_after(&[waiting(5, 3)]);
    let long_wait = memory_after(&[waiting(5, 12)]);

    let short_utility = gather_utility(&evaluate_gather_with(&world, &snapshot, &short_wait));
    let long_utility = gather_utility(&evaluate_gather_with(&world, &snapshot, &long_wait));

    assert!(long_utility < short_utility);
}

#[test]
fn enemy_near_the_island_lowers_the_utility_of_gathering() {
    let world = test_world(200);
    let calm = moored_snapshot(20, Some(ISLAND)).build();
    let threatened = moored_snapshot(20, Some(ISLAND))
        .add_visible_ship(ENEMY, Cell { q: 3, r: 0 }) // at BOMBARD_RANGE from ISLAND_CELL
        .build();
    let memory = ShipMemory::new();

    let calm_utility = gather_utility(&evaluate_gather_with(&world, &calm, &memory));
    let threatened_utility = gather_utility(&evaluate_gather_with(&world, &threatened, &memory));

    assert!(threatened_utility < calm_utility);
}

#[test]
fn gather_asks_for_the_clue_when_moored_and_not_waiting() {
    let snapshot = moored_snapshot(20, Some(ISLAND)).build();

    assert_eq!(gather_action(&snapshot, &ShipMemory::new()), Action::AskClue);
}

#[test]
fn gather_holds_while_the_island_makes_us_wait_then_asks() {
    let memory = memory_after(&[waiting(5, 4)]);

    let waiting_snapshot = moored_snapshot(8, Some(ISLAND)).build();
    assert_eq!(gather_action(&waiting_snapshot, &memory), Action::Hold);

    let done_snapshot = moored_snapshot(9, Some(ISLAND)).build();
    assert_eq!(gather_action(&done_snapshot, &memory), Action::AskClue);
}

#[test]
fn gather_holds_unless_moored_at_its_island() {
    let memory = ShipMemory::new();

    for moored_at in [None, Some(IslandId(2))] {
        let snapshot = moored_snapshot(20, moored_at).build();

        assert_eq!(
            gather_action(&snapshot, &memory),
            Action::Hold,
            "moored at {moored_at:?}"
        );
    }
}

#[test]
fn module_evaluate_prefers_gathering_where_we_are_moored() {
    // Moored at island 1 early in the game; island 2 is just as unvisited,
    // a few steps away. Staying must win on its own, not by the order of
    // the candidates.
    let world = world_on(
        test_map(&[
            (ISLAND_CELL, Terrain::Island(ISLAND)),
            (Cell { q: -4, r: 0 }, Terrain::Island(IslandId(2))),
        ]),
        200,
    );
    let snapshot = moored_snapshot(20, Some(ISLAND)).build();

    let candidates = with_context(&world, &snapshot, |ctx| {
        let mut candidates = Vec::new();
        ExplorationModule::evaluate(ctx, State::default(), &mut candidates);
        candidates
    });

    let utility_of_state = |state: State| {
        candidates
            .iter()
            .find(|candidate| candidate.state == state)
            .map_or_else(|| panic!("{state:?} should be proposed"), |candidate| candidate.utility)
    };

    assert!(
        utility_of_state(State::GatherClue { island: ISLAND })
            > utility_of_state(State::Explore {
                island: Some(IslandId(2))
            })
    );
}

#[test]
fn module_select_action_gathers_the_clue_of_the_state() {
    let world = world_on(test_map(&[(ISLAND_CELL, Terrain::Island(ISLAND))]), 200);
    let snapshot = moored_snapshot(20, Some(ISLAND)).build();

    let action = with_context(&world, &snapshot, |ctx| {
        ExplorationModule::select_action(ctx, State::GatherClue { island: ISLAND })
    });

    assert_eq!(action, Action::AskClue);
}

/// The treasure cell of the `ReachTreasure` tests, 5 cells from `ORIGIN`.
const TREASURE: Cell = Cell { q: 5, r: 0 };

/// Runs `evaluate_treasure` with `treasure` as the certain treasure cell.
fn evaluate_treasure_with(
    world: &StaticWorld,
    snapshot: &GameSnapshot,
    treasure: Option<Cell>,
) -> Vec<StateEvaluation> {
    with_treasure_context(world, snapshot, treasure, |ctx| {
        let mut candidates = Vec::new();
        evaluate_treasure(ctx, &mut candidates);
        candidates
    })
}

/// The utility of the only candidate, which must be `ReachTreasure` at
/// `TREASURE`.
fn treasure_utility(candidates: &[StateEvaluation]) -> u32 {
    match candidates {
        [candidate] if candidate.state == (State::ReachTreasure { destination: TREASURE }) => candidate.utility,
        other => panic!("expected only ReachTreasure at {TREASURE:?}, got {other:?}"),
    }
}

#[test]
fn treasure_is_not_proposed_while_its_cell_is_uncertain() {
    let world = test_world(200);
    let snapshot = SnapshotBuilder::new().build();

    assert!(evaluate_treasure_with(&world, &snapshot, None).is_empty());
}

#[test]
fn treasure_is_proposed_with_the_highest_benefit() {
    let world = test_world(200);
    let snapshot = SnapshotBuilder::new().build();

    let candidates = evaluate_treasure_with(&world, &snapshot, Some(TREASURE));

    // Round 1 of 200: 5 cells over 200 rounds left, and no enemies.
    assert_eq!(
        treasure_utility(&candidates),
        utility(MAX_UTILITY, time_cost(5, 200), 0)
    );
}

#[test]
fn treasure_is_not_proposed_once_we_are_on_it() {
    let world = test_world(200);
    let snapshot = SnapshotBuilder::new().my_position(TREASURE).build();

    assert!(evaluate_treasure_with(&world, &snapshot, Some(TREASURE)).is_empty());
}

#[test]
fn treasure_is_proposed_only_if_sailing_and_declaring_fit_before_the_round_cap() {
    // In round 1, 5 moves and the declaration need 6 rounds: a round cap
    // of 6 leaves exactly 6, one of 5 leaves 5.
    let snapshot = SnapshotBuilder::new().round(1).build();

    assert_eq!(
        evaluate_treasure_with(&test_world(6), &snapshot, Some(TREASURE)).len(),
        1
    );
    assert!(evaluate_treasure_with(&test_world(5), &snapshot, Some(TREASURE)).is_empty());
}

#[test]
fn enemy_near_the_treasure_lowers_its_utility() {
    let world = test_world(200);
    let calm = SnapshotBuilder::new().build();
    let threatened = SnapshotBuilder::new()
        .add_visible_ship(ENEMY, Cell { q: 7, r: 0 }) // at BOMBARD_RANGE from TREASURE
        .build();

    let calm_utility = treasure_utility(&evaluate_treasure_with(&world, &calm, Some(TREASURE)));
    let threatened_utility = treasure_utility(&evaluate_treasure_with(&world, &threatened, Some(TREASURE)));

    assert!(threatened_utility < calm_utility);
}

#[test]
fn treasure_moves_along_the_route_to_its_cell() {
    let world = test_world(200);
    let snapshot = SnapshotBuilder::new().build();
    let plan = plan_route(
        world.map(),
        world.islands(),
        ORIGIN,
        NavGoal::ReachCell(TREASURE),
        &[],
        SearchParams::from_world(&world, &snapshot, false),
    );
    let Some(&RouteStep::Move(first)) = plan.steps.first() else {
        panic!("the route should start with a move");
    };

    let action = with_context(&world, &snapshot, |ctx| select_action_treasure(ctx, TREASURE));

    assert_eq!(action, Action::Move { to: first });
    assert!(ORIGIN.neighbours().contains(&first));
}

#[test]
fn treasure_holds_once_we_are_on_its_cell() {
    let world = test_world(200);
    let snapshot = SnapshotBuilder::new().my_position(TREASURE).build();

    let action = with_context(&world, &snapshot, |ctx| select_action_treasure(ctx, TREASURE));

    assert_eq!(action, Action::Hold);
}

#[test]
fn module_evaluate_prefers_the_treasure_to_an_island_as_far() {
    let island = IslandId(1);
    // The island cell is 6 cells away, so mooring next to it takes 5 steps,
    // as many as reaching the treasure.
    let world = world_on(test_map(&[(Cell { q: -6, r: 0 }, Terrain::Island(island))]), 200);
    let snapshot = SnapshotBuilder::new().build();

    let candidates = with_treasure_context(&world, &snapshot, Some(TREASURE), |ctx| {
        let mut candidates = Vec::new();
        ExplorationModule::evaluate(ctx, State::default(), &mut candidates);
        candidates
    });

    let utility_of_state = |state: State| {
        candidates
            .iter()
            .find(|candidate| candidate.state == state)
            .map_or_else(|| panic!("{state:?} should be proposed"), |candidate| candidate.utility)
    };

    assert!(
        utility_of_state(State::ReachTreasure { destination: TREASURE })
            > utility_of_state(State::Explore { island: Some(island) })
    );
}

#[test]
fn module_select_action_sails_to_the_treasure_of_the_state() {
    let world = test_world(200);
    let snapshot = SnapshotBuilder::new().build();

    let action = with_context(&world, &snapshot, |ctx| {
        ExplorationModule::select_action(ctx, State::ReachTreasure { destination: TREASURE })
    });

    assert!(matches!(action, Action::Move { to } if ORIGIN.neighbours().contains(&to)));
}

#[test]
fn time_cost_grows_with_the_rounds_spent_up_to_the_cap() {
    assert_eq!(time_cost(0, 100), 0);
    assert_eq!(time_cost(3, 181), 16, "a few steps early on still cost something");
    assert_eq!(time_cost(50, 100), MAX_UTILITY / 2);
    assert_eq!(time_cost(100, 100), MAX_UTILITY);
    assert_eq!(time_cost(u32::MAX, 1), MAX_UTILITY, "no overflow, and capped");
}

#[test]
fn utility_stays_between_zero_and_the_maximum() {
    assert_eq!(utility(MAX_UTILITY, 0, 0), MAX_UTILITY);
    assert_eq!(utility(0, MAX_UTILITY, MAX_UTILITY), 0);
    assert_eq!(
        utility(0, u32::MAX, u32::MAX),
        0,
        "factors past the maximum do not underflow"
    );
}

#[test]
fn utility_follows_benefit_cost_and_risk() {
    let base = utility(400, 300, 300);

    assert!(utility(500, 300, 300) > base, "more benefit");
    assert!(utility(400, 200, 300) > base, "less cost");
    assert!(utility(400, 300, 200) > base, "less risk");
}
