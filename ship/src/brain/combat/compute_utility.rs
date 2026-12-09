//! Utility functions for combat decision-making.
//!
//! Attack and chase objectives are evaluated through weighted tactical and
//! strategic factors. Chase additionally applies a global temporal attenuation
//! based on an inexpensive estimate of the time required to reach firing range.
//! Route planning is deliberately excluded from utility evaluation.

use super::{CombatContext, DecisionContext, Enemy};
use crate::brain::state::State;
use crate::brain::state::State::{Attack, Chase};
use shared::ShipId;

/// Shared bonus for maintaining the current combat target.
const CONTINUE_ATTACK: u32 = 150;

// Attack-specific utility weights.
const ATTACK_OWN_HP: u32 = 200;
const ATTACK_THREATS: u32 = 175;
const ATTACK_ALLY: u32 = 200;
const ADJ_TO_ISLAND: u32 = 75;
const ENEMY_HP: u32 = 200;
const RELIABILITY: u32 = 100;

/// Number of received clues at which reliability confidence reaches one half.
const CLUE_CONFIDENCE_OFFSET: f64 = 3.0;

// Chase-specific utility weights.
const CHASE_OWN_HP: u32 = 1;
const CHASE_THREATS: u32 = 200;
const CHASE_ALLY: u32 = 150;
const DISTANCE: u32 = 300;

/// Scores an attack against a target in bombardment range.
///
/// Combines shared combat factors with target vulnerability, proximity to
/// an island, and the strategic value of preserving reliable clue sources.
///
/// # Returns
///
/// `None` if the target is outside bombardment range; otherwise, the
/// weighted attack utility.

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

/// Scores the pursuit of a target outside bombardment range.
///
/// Uses the geometric distance to firing range as an optimistic ETA,
/// avoiding the computational cost of route planning during evaluation.
///
/// A reciprocal distance score rewards shorter pursuits.
/// The entire utility is attenuated by the fraction of remaining rounds
/// left after the estimated pursuit, so long pursuits become less attractive
/// as the round cap approaches.
///
/// # Returns
///
/// `None` if the target is already within bombardment range or the estimated
/// pursuit consumes all remaining rounds. Otherwise, the attenuated utility.
/// A positive result does not guarantee that a navigable route exists.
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

/// Computes the utility factors shared by attack and chase objectives.
///
/// Evaluates own hull strength, target continuity, exposure to nearby ships,
/// and the incentive to betray an ally. State-specific weights allow attack
/// and chase to assign different priorities to the same factors.
///
/// Threat exposure uses a complementary quadratic curve to impose increasingly
/// severe penalties as the number of threats grows. The allied-target bonus
/// grows quadratically with game progress, favouring betrayal in later rounds.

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

/// Computes the complementary quadratic hull response before weighting.
///
/// The intended curve tolerates initial damage while penalising damage more
/// strongly as the hull approaches critical health.
///
/// The current integer division truncates the response to zero for any
/// positive damage within the valid hull range, and returns one at full health.

fn hp_score(hp_range: u32, damage: u32) -> u32 {
    (hp_range.pow(2) - damage.pow(2)) / hp_range.pow(2).max(1)
}

/// Rewards persistence on the current combat target.
///
/// Applies the same bonus across attack and chase states when the target
/// remains unchanged, including transitions between the two states.
fn continuity_score(state: &State, enemy: ShipId) -> u32 {
    match state {
        Attack { target } | Chase { target } if *target == enemy => CONTINUE_ATTACK,
        _ => 0,
    }
}

/// Scores enemy vulnerability using observed hull strength.
///
/// A reciprocal response favours targets with fewer remaining hit points.
/// The contribution decays exponentially with observation age, with a
/// half-life of four rounds, to account for potentially outdated information.
///
/// If no hull observation is available, assumes maximum hull strength for
/// scoring purposes.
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

/// Scores the strategic incentive to eliminate a potential clue source.
///
/// Reliable ships that have provided many clues receive a lower offensive
/// bonus, as preserving them may provide further useful information.
///
/// Confidence in reliability grows with the number of received clues,
/// following a saturating response. This reduces the influence of reliability
/// when little evidence is available.
///
/// The preservation incentive decreases quadratically with game progress,
/// making reliable ships less protected by this factor towards the endgame.
///
/// Unknown reliability defaults to zero and therefore yields the maximum
/// offensive bonus. Assumes a positive round cap and reliability in 0..=100.
fn reliability_score(ctx: &DecisionContext<'_>, enemy: ShipId) -> u32 {
    let clue_count = ctx.clues.unverified_sent_by_ship(enemy) as f64;
    let reliability = f64::from(ctx.clues.sender_reliability(enemy).unwrap_or(0)) / 100.0;
    let confidence = clue_count / (clue_count + CLUE_CONFIDENCE_OFFSET);
    let progress = f64::from(ctx.snapshot.round()) / f64::from(ctx.world.params().round_cap);

    (f64::from(RELIABILITY) * (1.0 - reliability * confidence * (1.0 - progress.powi(2)))).round() as u32
}

#[cfg(test)]
mod test;
