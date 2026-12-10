use super::{Attack, Chase, ShipId, continuity_score, hp_score};

#[test]
fn full_hull_has_maximum_score() {
    assert_eq!(hp_score(2, 0), 1);
}

#[test]
fn damaged_hull_score_is_truncated() {
    // Documents the current integer-division behaviour.
    assert_eq!(hp_score(2, 1), 0);
    assert_eq!(hp_score(2, 2), 0);
}

#[test]
fn single_point_hull_does_not_divide_by_zero() {
    assert_eq!(hp_score(0, 0), 0);
}

#[test]
fn continuity_rewards_same_target_in_both_states() {
    let target = ShipId(1);
    assert_eq!(continuity_score(&Attack { target }, target), 150);
    assert_eq!(continuity_score(&Chase { target }, target), 150);
}

#[test]
fn continuity_does_not_reward_target_switch() {
    let target = ShipId(1);
    let other = ShipId(2);
    assert_eq!(continuity_score(&Attack { target }, other), 0);
    assert_eq!(continuity_score(&Chase { target }, other), 0);
}
