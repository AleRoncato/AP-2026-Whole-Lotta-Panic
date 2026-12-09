use crate::agent::Action;
use crate::brain::state::State;
use crate::brain::state::State::{Attack, Chase};
use crate::brain::{DecisionContext, DecisionModule, StateEvaluation};
use crate::memory::Observed;
use geometry::Terrain::Island;
use geometry::{Cell, Map, Terrain};
use shared::ShipId;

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

//piu è alto piu è alto il rischio
fn affidability(age: u32) -> f64 {
    2.0_f64.powf(-f64::from(age) / 4.0)
}

//prendiamo come scala da 0 a 1000

//COMMON
const OWN_HP: u32 = 200;
const CONTINUE_ATTACK: u32 = 150;
// ATTACK

const NUMBER_OF_THREATS_ATK: u32 = 175;
const ATTACK_ALLY: u32 = 200; //per Backstabber dovrebbe essere abbastanza alto
const ADJ_TO_ISLAND: u32 = 75;
const ENEMY_HP: u32 = 200;
//CHASE
const NUMBER_OF_THREATS_CHS: u32 = 200;
const CHASE_ALLY: u32 = 150;
const DISTANCE: u32 = 300;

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
    fn select_action(ctx: &DecisionContext<'_>, state: State) -> Action {
        todo!()
    }
}

fn attack_utility(ctx: &DecisionContext<'_>, enemy: &Enemy, combat: &CombatContext) -> Option<u32> {
    if !enemy.can_bombard {
        return None;
    }

    let max_hp = ctx.world.params().hull_strength;
    let own_hp = ctx.snapshot.me().hull();
    let round = ctx.snapshot.round();

    // Own hull strength.
    let damage = max_hp - own_hp;
    let hp_range = max_hp - 1;

    let hp_score = OWN_HP * (hp_range.pow(2) - damage.pow(2)) / hp_range.pow(2);
    // Combat continuity.2
    let continuity_score = match combat.state {
        Attack { target } | Chase { target } if target == enemy.ship_id => CONTINUE_ATTACK,
        _ => 0,
    };

    // Exposure to multiple opponents.
    let max_threats = ctx.world.roster().len().saturating_sub(1) as u32;

    let threat_score = if max_threats == 0 {
        NUMBER_OF_THREATS_ATK
    } else {
        NUMBER_OF_THREATS_ATK * (max_threats.pow(2) - combat.threats.pow(2)) / max_threats.pow(2)
    };

    // Betrayal opportunity.
    let round_cap = ctx.world.params().round_cap;

    let ally_score = if enemy.ally {
        ATTACK_ALLY * round.pow(2) / round_cap.pow(2)
    } else {
        0
    };

    // Potentially stationary target.
    let island_score = if enemy.possibly_moored { ADJ_TO_ISLAND } else { 0 };

    // Estimated enemy vulnerability.
    let enemy_hp_score = match &enemy.hp {
        Some(ob) => {
            let hp = *ob.value();
            let confidence = affidability(ob.age(round));

            let vulnerability = ENEMY_HP / hp.max(1);

            (f64::from(vulnerability) * confidence).round() as u32
        }
        None => ENEMY_HP / max_hp.max(1),
    };

    Some(hp_score + continuity_score + threat_score + ally_score + island_score + enemy_hp_score)
}

fn chase_utility(ctx: &DecisionContext<'_>, enemy: &Enemy, combat_context: &CombatContext) -> Option<u32> {
    //prio su chi ho bombardato il turno precedente in assoluto.

    // TODO: Calculate chase utility.
    Some(0)
}
