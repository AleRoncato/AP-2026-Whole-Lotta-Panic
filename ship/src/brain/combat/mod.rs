mod compute_utility;

use self::compute_utility::{attack_utility, chase_utility};
use crate::agent::Action;
use crate::agent::Action::Hold;
use crate::brain::state::State;
use crate::brain::state::State::{Attack, Chase};
use crate::brain::{DecisionContext, DecisionModule, StateEvaluation};
use crate::memory::Observed;
use crate::routing::{NavGoal, RouteStep, SearchParams, plan_route};
use geometry::Terrain::Island;
use geometry::{Cell, Map, Terrain};
use shared::ShipId;
use std::ops::Deref;

struct Enemy {
    ship_id: ShipId,
    position: Cell,
    distance: u32,
    hp: Option<Observed<u32>>,
    can_bombard: bool,
    possibly_moored: bool,
    ally: bool,
}

struct CombatContext {
    state: State,
    threats: u32,
}

/// Evaluates combat objectives for visible ships.
pub(crate) struct CombatModule;
impl DecisionModule for CombatModule {
    fn evaluate(ctx: &DecisionContext<'_>, current: State, candidates: &mut Vec<StateEvaluation>) {
        let bombard_range = ctx.world.params().bombard_range;
        let my_position = ctx.snapshot.me().position();
        let mut partial_candidates: Vec<StateEvaluation> = Vec::new();

        let mut combat_ctx = CombatContext {
            state: current,
            threats: 0,
        };
        // combat module rilevante solo per le navi di cui ho visione
        for s in ctx.snapshot.visible_ships() {
            let distance = s.position().distance(my_position);
            let ally = {
                match ctx.snapshot.me().ally() {
                    Some(id) => id == s.id(),
                    None => false,
                }
            };
            let enemy = Enemy {
                ship_id: s.id(),
                position: s.position(),
                distance,
                hp: None, // TODO: Memory integration.
                can_bombard: distance <= bombard_range,
                possibly_moored: s
                    .position()
                    .neighbours()
                    .iter()
                    .any(|c| match ctx.world.map().terrain(*c) {
                        Some(Island(_)) => true,
                        _ => false,
                    }),
                ally,
            };

            if enemy.can_bombard {
                combat_ctx.threats += 1;
            }

            if let Some(utility) = attack_utility(ctx, &enemy, &combat_ctx) {
                partial_candidates.push(StateEvaluation {
                    state: Attack { target: enemy.ship_id },
                    utility,
                });
            }

            if let Some(utility) = chase_utility(ctx, &enemy, &combat_ctx) {
                partial_candidates.push(StateEvaluation {
                    state: Chase { target: enemy.ship_id },
                    utility,
                });
            }
        }
    }
    /// # Panics
    ///
    /// Always panics while combat action selection is unimplemented.
    fn select_action(ctx: &DecisionContext<'_>, state: State) -> Action {
        //da cui dobbiamo gestire gli stati Chase/Attack.
        //se un altro stato è passato in questa funzione la nave Holda come fallback

        match state {
            Attack { target } => Action::Bombard { target },
            Chase { target } => {
                /*
                idea se il bersaglio è lontano probabilmente si muoverà: inutile
                calcolare in modo preciso fino a bombard_range, ha piu senso arriavare
                a k * bombard_range con k in funzione della distanza dalla nave.

                L'obiettivo è il raggio di attacco dunque usiamo come distanza la distanza da qiel raggio
                 */
                let bombard_range = ctx.world.params().bombard_range;
                let myposition = ctx.snapshot.me().position();

                let Some(ship) = ctx.snapshot.visible_ship(target) else {
                    return Action::Hold;
                };

                let target_position = ship.position();
                let occupied: Vec<Cell> = ctx.snapshot.visible_ships().iter().map(|s| s.position()).collect();
                let distance = myposition.distance(target_position);
                let gap = distance.saturating_sub(bombard_range);
                let approach_range = bombard_range + gap / 2;

                let goal = NavGoal::Approach {
                    target: target_position,
                    within: approach_range,
                };
                let search_params = SearchParams {
                    start_round: ctx.snapshot.round(),
                    last_round: ctx.world.params().round_cap,
                    weather_seed: ctx.world.weather_seed(),
                    allow_rock_hit: false,
                    budget: 1000,
                };

                let plan = plan_route(
                    ctx.world.map(),
                    ctx.world.islands(),
                    myposition,
                    goal,
                    occupied.as_slice(),
                    search_params,
                );

                let step = plan.steps.first();
                match step {
                    Some(RouteStep::Move(cell)) => Action::Move { to: *cell },
                    _ => Hold,
                }
            }
            _ => Action::Hold,
        }
    }
}
