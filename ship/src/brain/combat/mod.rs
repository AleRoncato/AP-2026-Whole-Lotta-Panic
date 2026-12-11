//! Combat decision module.
//!
//! Evaluates offensive opportunities against visible ships using
//! utility-based scoring and selects the corresponding combat action.
//!
//! Combat objectives are divided into two states:
//! - `Attack`: bombard a target within firing range.
//! - `Chase`: approach a target until it can be bombarded.
//!
//! Candidate evaluation relies on inexpensive geometric estimates,
//! while actual route planning is performed only after a combat
//! objective has been selected.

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
use geometry::{Cell, Map};
use shared::ShipId;

/// Combat-related features of a visible ship.
struct Enemy {
    ship_id: ShipId,
    position: Cell,
    distance: u32,
    hp: Option<Observed<u32>>,
    can_bombard: bool,

    /// Whether the ship is adjacent to an island.
    /// This does not guarantee that the ship is moored.
    possibly_moored: bool,

    ally: bool,
}

/// Shared context for combat utility evaluation.
struct CombatContext {
    /// Current state
    state: State,

    /// Number of visible ships within bombardment range.
    threats: u32,
}

/// Evaluates and executes offensive objectives against visible ships.
///
/// Uses weighted utility functions to assess combat opportunities
/// and delegates navigation to the routing module when pursuing
/// a target.
pub(crate) struct CombatModule;

impl DecisionModule for CombatModule {
    /// Evaluates attack and chase candidates for visible ships.
    ///
    /// Extracts tactical features from the current snapshot and computes
    /// the utility of each applicable combat objective.
    ///
    /// Route planning is deliberately excluded from this stage to limit
    /// computational costs.
    fn evaluate(ctx: &DecisionContext<'_>, current: State, candidates: &mut Vec<StateEvaluation>) {
        let bombard_range = ctx.world.params().bombard_range;
        let my_position = ctx.snapshot.me().position();
        let _partial_candidates: Vec<StateEvaluation> = Vec::new();

        let threats = ctx
            .snapshot
            .visible_ships()
            .iter()
            .filter(|s| s.position().distance(my_position) <= bombard_range)
            .count() as u32;

        let combat_ctx = CombatContext {
            state: current,
            threats,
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

            if let Some(utility) = attack_utility(ctx, &enemy, &combat_ctx) {
                candidates.push(StateEvaluation {
                    state: Attack { target: enemy.ship_id },
                    utility,
                });
            }

            if let Some(utility) = chase_utility(ctx, &enemy, &combat_ctx) {
                candidates.push(StateEvaluation {
                    state: Chase { target: enemy.ship_id },
                    utility,
                });
            }
        }
    }

    /// Selects the next action for a combat objective.
    ///
    /// Attack objectives produce a bombardment action directly.
    /// Chase objectives use the routing module to approach the target.
    ///
    /// Only the first step of the computed route is executed, allowing
    /// the route to be recomputed as the target moves.
    ///
    /// Returns `Action::Hold` if the target is no longer visible,
    /// no movement step is available, or the state is unsupported.
    fn select_action(ctx: &DecisionContext<'_>, state: State) -> Action {
        //da cui dobbiamo gestire gli stati Chase/Attack.
        //se un altro stato è passato in questa funzione la nave Holda come fallback

        match state {
            Attack { target } => Action::Bombard { target },
            Chase { target } => {
                // Use an adaptive approach radius to account for the uncertainty
                // of a moving target's future position.
                //
                // Rather than planning all the way to bombardment range, aim to
                // close approximately half of the remaining geometric gap.
                //
                // As the target gets closer, the approach radius converges towards
                // the actual bombardment range. The route is recomputed each round.

                let bombard_range = ctx.world.params().bombard_range;
                let myposition = ctx.snapshot.me().position();

                let Some(ship) = ctx.snapshot.visible_ship(target) else {
                    return Action::Hold;
                };

                let target_position = ship.position();
                let occupied: Vec<Cell> = ctx
                    .snapshot
                    .visible_ships()
                    .iter()
                    .map(super::super::world::SeenShip::position)
                    .collect();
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
