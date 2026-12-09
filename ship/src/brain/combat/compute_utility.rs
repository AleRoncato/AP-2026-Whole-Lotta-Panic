use super::{CombatContext, DecisionContext, Enemy};
use crate::brain::state::State;
use crate::brain::state::State::{Attack, Chase};
use shared::ShipId;

const CONTINUE_ATTACK: u32 = 150;

const ATTACK_OWN_HP: u32 = 200;
const ATTACK_THREATS: u32 = 175;
const ATTACK_ALLY: u32 = 200;
const ADJ_TO_ISLAND: u32 = 75;
const ENEMY_HP: u32 = 200;
const RELIABILITY: u32 = 100;
const CLUE_CONFIDENCE_OFFSET: f64 = 3.0;

const CHASE_OWN_HP: u32 = 1;
const CHASE_THREATS: u32 = 200;
const CHASE_ALLY: u32 = 150;
const DISTANCE: u32 = 300;

/// Scores an attack against a target in bombardment range, returning `None` outside that range.
///
/// # Panics
///
/// Panics if a squared divisor for hull range, threat capacity, or allied-target round cap
/// is zero. With overflow checks enabled, panics if score arithmetic exceeds the `u32` range.
pub(super) fn attack_utility(ctx: &DecisionContext<'_>, enemy: &Enemy, combat: &CombatContext) -> Option<u32> {
    if !enemy.can_bombard {
        return None;
    }

    let utility = common_utility(ctx, enemy, combat, ATTACK_OWN_HP, ATTACK_THREATS, ATTACK_ALLY);
    let island_score = if enemy.possibly_moored { ADJ_TO_ISLAND } else { 0 };
    let enemy_hp_score = enemy_hp_score(ctx, enemy);
    let reliability_score = reliability_score(ctx, enemy.ship_id);

    Some(utility + island_score + enemy_hp_score + reliability_score)
}

/// Scores a pursuit if the target is out of bombardment range and can be reached before the round cap.
///
/// # Panics
///
/// Panics if a squared divisor for hull range, threat capacity, or allied-target round cap
/// is zero. With overflow checks enabled, panics if score arithmetic exceeds the `u32` range.
pub(super) fn chase_utility(ctx: &DecisionContext<'_>, enemy: &Enemy, combat: &CombatContext) -> Option<u32> {
    if enemy.can_bombard {
        return None;
    }

    let utility = common_utility(ctx, enemy, combat, CHASE_OWN_HP, CHASE_THREATS, CHASE_ALLY);
    let remaining_rounds = ctx.world.params().round_cap.saturating_sub(ctx.snapshot.round());
    let estimated_eta = enemy.distance.saturating_sub(ctx.world.params().bombard_range);

    if estimated_eta >= remaining_rounds {
        return None;
    }

    let distance_score = DISTANCE / (1 + estimated_eta);
    Some((utility + distance_score) * (remaining_rounds - estimated_eta) / remaining_rounds)
}

/// # Panics
///
/// Panics if a squared divisor in an evaluated score is zero or if checked `u32` arithmetic overflows.
fn common_utility(
    ctx: &DecisionContext<'_>,
    enemy: &Enemy,
    combat: &CombatContext,
    hull_weight: u32,
    threat_weight: u32,
    ally_weight: u32,
) -> u32 {
    let params = ctx.world.params();
    let damage = params.hull_strength - ctx.snapshot.me().hull();
    let hp_range = params.hull_strength - 1;

    let hull_score = hull_weight * hp_score(hp_range, damage);
    let continuity_score = continuity_score(&combat.state, enemy.ship_id);
    let max_threats = ctx.world.roster().len().saturating_sub(1) as u32;

    let threat_score = if max_threats == 0 {
        threat_weight
    } else {
        threat_weight * (max_threats.pow(2) - combat.threats.pow(2)) / max_threats.pow(2)
    };

    let ally_score = if enemy.ally {
        ally_weight * ctx.snapshot.round().pow(2) / params.round_cap.pow(2)
    } else {
        0
    };

    hull_score + continuity_score + threat_score + ally_score
}

/// # Panics
///
/// Panics if the squared hull range is zero or if checked `u32` arithmetic overflows.
fn hp_score(hp_range: u32, damage: u32) -> u32 {
    (hp_range.pow(2) - damage.pow(2)) / hp_range.pow(2)
}

fn continuity_score(state: &State, enemy: ShipId) -> u32 {
    match state {
        Attack { target } | Chase { target } if *target == enemy => CONTINUE_ATTACK,
        _ => 0,
    }
}

fn enemy_hp_score(ctx: &DecisionContext<'_>, enemy: &Enemy) -> u32 {
    match &enemy.hp {
        Some(ob) => {
            let age = ob.age(ctx.snapshot.round());
            let confidence = 2.0_f64.powf(-f64::from(age) / 4.0);
            let vulnerability = ENEMY_HP / (*ob.value()).max(1);
            (f64::from(vulnerability) * confidence).round() as u32
        }
        None => ENEMY_HP / ctx.world.params().hull_strength.max(1),
    }
}

fn reliability_score(ctx: &DecisionContext<'_>, enemy: ShipId) -> u32 {
    let clue_count = ctx.clues.unverified_sent_by_ship(enemy) as f64;
    let reliability = f64::from(ctx.clues.sender_reliability(enemy).unwrap_or(0)) / 100.0;
    let confidence = clue_count / (clue_count + CLUE_CONFIDENCE_OFFSET);
    let progress = f64::from(ctx.snapshot.round()) / f64::from(ctx.world.params().round_cap);

    (f64::from(RELIABILITY) * (1.0 - reliability * confidence * (1.0 - progress.powi(2)))).round() as u32
}
