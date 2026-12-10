use super::*;
use crate::clues::ClueInfos;
use crate::diplomacy::DiplomaticReport;
use crate::memory::ShipMemory;
use crate::opponents::OpponentMemory;
use crate::routing::NavigationPlan;
use crate::world::test_support::SnapshotBuilder;
use crate::world::{GameSnapshot, StaticWorld};
use geometry::{Cell, DefaultMap, Terrain};
use shared::{Params, ShipId};
use std::time::{Duration, Instant};

const MY_ID: ShipId = ShipId(0);
const ALLY: ShipId = ShipId(2);
const ENEMY: ShipId = ShipId(3);
const OTHER_ENEMY: ShipId = ShipId(4);
const BOMBARD_RANGE: u32 = 2;
const HULL_STRENGTH: u32 = 3;
const ORIGIN: Cell = Cell { q: 0, r: 0 };

/// Open sea of radius 12 where we are `MY_ID`, with `BOMBARD_RANGE` and
/// the given hull strength.
fn world_with_hull(hull_strength: u32) -> StaticWorld {
    let map =
        DefaultMap::try_new(12, ORIGIN.disc(12).map(|cell| (cell, Terrain::Clear))).expect("test map should be valid");
    let params = Params::default()
        .with_bombard_range(BOMBARD_RANGE)
        .with_hull_strength(hull_strength);

    StaticWorld::new(MY_ID, ShipId::ALL.to_vec(), params, map, 0)
}

/// Open sea with a hull strength of `HULL_STRENGTH`.
fn test_world() -> StaticWorld {
    world_with_hull(HULL_STRENGTH)
}

/// Calls `f` with a context made of `world` and `snapshot`, empty
/// memories, no Clues and no diplomacy.
fn with_context<T>(world: &StaticWorld, snapshot: &GameSnapshot, f: impl FnOnce(&DecisionContext<'_>) -> T) -> T {
    let report = DiplomaticReport::default();
    let memory = ShipMemory::new();
    let clues = ClueInfos::new(world.map().clone());
    let opponents = OpponentMemory::new();
    let ctx = DecisionContext {
        world,
        snapshot,
        report: &report,
        observations: &[],
        memory: &memory,
        opponents: &opponents,
        trusted_treasure: None,
        deadline: Instant::now() + Duration::from_secs(1),
        clues: &clues,
    };

    f(&ctx)
}

/// Runs `evaluate_flee` and returns what it proposed.
fn evaluate(world: &StaticWorld, snapshot: &GameSnapshot) -> Vec<StateEvaluation> {
    with_context(world, snapshot, |ctx| {
        let mut candidates = Vec::new();
        evaluate_flee(ctx, &mut candidates);
        candidates
    })
}

/// The utility of the only candidate, which must be `Flee`.
fn flee_utility(candidates: &[StateEvaluation]) -> u32 {
    match candidates {
        [candidate] if candidate.state == State::Flee => candidate.utility,
        other => panic!("expected only Flee, got {other:?}"),
    }
}

/// A snapshot where we are at `ORIGIN` with `hull`, and the given ships
/// are in sight.
fn snapshot(hull: u32, ships: &[(ShipId, Cell)]) -> GameSnapshot {
    ships
        .iter()
        .fold(
            SnapshotBuilder::new().hull(hull).ally(Some(ALLY)),
            |builder, &(id, cell)| builder.add_visible_ship(id, cell),
        )
        .build()
}

/// The plan `select_action_flee` should follow when fleeing from `from`.
fn flee_plan(world: &StaticWorld, snapshot: &GameSnapshot, from: Cell) -> NavigationPlan {
    plan_from_here(
        world,
        snapshot,
        world.islands(),
        NavGoal::Flee {
            from,
            at_least: BOMBARD_RANGE + FLEE_MARGIN,
        },
    )
}

#[test]
fn enemies_leave_out_us_and_our_ally() {
    let world = test_world();
    let snapshot = snapshot(
        HULL_STRENGTH,
        &[
            (MY_ID, ORIGIN),
            (ALLY, Cell { q: 1, r: 0 }),
            (ENEMY, Cell { q: 2, r: 0 }),
        ],
    );

    let ids: Vec<ShipId> = with_context(&world, &snapshot, |ctx| enemies(ctx).map(SeenShip::id).collect());

    assert_eq!(ids, vec![ENEMY]);
}

#[test]
fn flee_is_not_proposed_without_enemies_within_reach() {
    let world = test_world();
    // Our ally next to us, an enemy two cells beyond the bombard range.
    let snapshot = snapshot(1, &[(ALLY, Cell { q: 1, r: 0 }), (ENEMY, Cell { q: 4, r: 0 })]);

    assert!(evaluate(&world, &snapshot).is_empty());
}

#[test]
fn an_enemy_one_cell_beyond_the_bombard_range_is_a_threat() {
    let world = test_world();
    let snapshot = snapshot(HULL_STRENGTH, &[(ENEMY, Cell { q: 3, r: 0 })]);

    // Full hull, one enemy: no damage, half the danger.
    assert_eq!(
        flee_utility(&evaluate(&world, &snapshot)),
        u32::midpoint(0, RISK_PER_ENEMY)
    );
}

#[test]
fn flee_is_worth_more_the_more_damaged_we_are() {
    let world = test_world();
    let enemy = [(ENEMY, Cell { q: 2, r: 0 })];

    let full = flee_utility(&evaluate(&world, &snapshot(3, &enemy)));
    let damaged = flee_utility(&evaluate(&world, &snapshot(2, &enemy)));
    let critical = flee_utility(&evaluate(&world, &snapshot(1, &enemy)));

    assert!(full < damaged && damaged < critical);
    assert_eq!(critical, u32::midpoint(MAX_FACTOR, RISK_PER_ENEMY));
}

#[test]
fn flee_is_worth_more_with_more_enemies_up_to_the_cap() {
    let world = test_world();
    let one = snapshot(2, &[(ENEMY, Cell { q: 2, r: 0 })]);
    let two = snapshot(2, &[(ENEMY, Cell { q: 2, r: 0 }), (OTHER_ENEMY, Cell { q: -2, r: 0 })]);
    let three = snapshot(
        2,
        &[
            (ENEMY, Cell { q: 2, r: 0 }),
            (OTHER_ENEMY, Cell { q: -2, r: 0 }),
            (ShipId(5), Cell { q: 0, r: 2 }),
        ],
    );

    let one = flee_utility(&evaluate(&world, &one));
    let two = flee_utility(&evaluate(&world, &two));
    let three = flee_utility(&evaluate(&world, &three));

    assert!(one < two);
    assert_eq!(two, three, "past the cap, more enemies change nothing");
}

#[test]
fn a_hull_strength_of_one_counts_as_fully_damaged_without_panicking() {
    let world = world_with_hull(1);
    let snapshot = snapshot(1, &[(ENEMY, Cell { q: 2, r: 0 })]);

    assert_eq!(
        flee_utility(&evaluate(&world, &snapshot)),
        u32::midpoint(MAX_FACTOR, RISK_PER_ENEMY)
    );
}

#[test]
fn flee_holds_without_enemies_in_sight() {
    let world = test_world();
    let snapshot = snapshot(1, &[(ALLY, Cell { q: 1, r: 0 })]);

    assert_eq!(with_context(&world, &snapshot, select_action_flee), Action::Hold);
}

#[test]
fn flee_follows_the_route_away_from_the_nearest_enemy() {
    let world = test_world();
    let nearest = Cell { q: 2, r: 0 };
    let snapshot = snapshot(1, &[(ENEMY, nearest), (OTHER_ENEMY, Cell { q: -5, r: 0 })]);
    let Some(&RouteStep::Move(first)) = flee_plan(&world, &snapshot, nearest).steps.first() else {
        panic!("the way away from the nearest enemy should start with a move");
    };

    assert_eq!(
        with_context(&world, &snapshot, select_action_flee),
        Action::Move { to: first }
    );
    assert!(
        first.distance(nearest) > ORIGIN.distance(nearest),
        "the move takes us away from it"
    );
}

#[test]
fn module_evaluate_proposes_flee() {
    let world = test_world();
    let snapshot = snapshot(2, &[(ENEMY, Cell { q: 2, r: 0 })]);

    let candidates = with_context(&world, &snapshot, |ctx| {
        let mut candidates = Vec::new();
        SurvivalModule::evaluate(ctx, State::default(), &mut candidates);
        candidates
    });

    assert_eq!(flee_utility(&candidates), u32::midpoint(500, RISK_PER_ENEMY));
}

#[test]
fn module_select_action_flees_and_holds_for_the_other_states() {
    let world = test_world();
    let snapshot = snapshot(1, &[(ENEMY, Cell { q: 2, r: 0 })]);

    let flee = with_context(&world, &snapshot, |ctx| SurvivalModule::select_action(ctx, State::Flee));
    let expected = with_context(&world, &snapshot, select_action_flee);
    assert_eq!(flee, expected);

    let repair = with_context(&world, &snapshot, |ctx| {
        SurvivalModule::select_action(
            ctx,
            State::Repair {
                island: shared::IslandId(1),
            },
        )
    });
    assert_eq!(repair, Action::Hold);
}
