use super::*;
use crate::diplomacy::DiplomaticReport;
use crate::world::test_support::SnapshotBuilder;
use crate::world::{GameSnapshot, StaticWorld};
use geometry::{DefaultMap, Terrain};
use shared::{Params, Round, ShipId};
use std::time::{Duration, Instant};

const MY_ID: ShipId = ShipId(0);
const ALLY: ShipId = ShipId(2);
const ENEMY: ShipId = ShipId(3);
const OTHER_ENEMY: ShipId = ShipId(4);
const THIRD_ENEMY: ShipId = ShipId(5);
const BOMBARD_RANGE: u32 = 2;
const ORIGIN: Cell = Cell { q: 0, r: 0 };

/// World where we are `MY_ID`, with the given round cap and `BOMBARD_RANGE`.
/// `evaluate_explore` does not read the map, so an open sea is enough.
fn test_world(round_cap: Round) -> StaticWorld {
    let map =
        DefaultMap::try_new(12, ORIGIN.disc(12).map(|cell| (cell, Terrain::Clear))).expect("test map should be valid");
    let params = Params::default()
        .with_round_cap(round_cap)
        .with_bombard_range(BOMBARD_RANGE);

    StaticWorld::new(MY_ID, ShipId::ALL.to_vec(), params, map, 0)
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
    let ctx = DecisionContext {
        world,
        snapshot,
        report: &report,
        observations: &[],
        trusted_treasure: None,
        deadline: Instant::now() + Duration::from_secs(1),
    };
    let mut candidates = Vec::new();

    evaluate_explore(&ctx, islands, &mut candidates);

    candidates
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
