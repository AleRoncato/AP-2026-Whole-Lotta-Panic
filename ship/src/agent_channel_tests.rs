//! # AI-Generated Integration Tests
//!
//! This file was entirely generated using AI.
//! Its purpose is to test the ShipAgent communication layer
//! and lifecycle using a simulated Admiralty.
//!
//! The tests run the ShipAgent in a separate thread and use
//! bounded Crossbeam channels to exchange protocol messages.
//!
//! The following scenarios are covered:
//! - Correct execution of 200 consecutive game rounds.
//! - Submission validation, including round, token and action.
//! - Recovery after an expired round deadline.
//! - Prevention of duplicate submissions after rejection.
//! - Correct termination upon receiving GameOver.
//! - Correct termination when either channel is disconnected.
//!
//! This module is compiled exclusively in test configurations
//! through #[cfg(test)] and does not affect production behavior.
//!
//! Minor manual adjustments were made to ensure compatibility
//! with the shared types and their interfaces.

//! Channel-level tests for the temporary ship protocol.
//!
//! Include this as a test-only child module of world.rs so fixtures can
//! construct OwnState without exposing its private fields in production.

use super::OwnState;
use crate::agent::{Action, ShipAgent};
use crate::mock_messages_crate::{AdmiraltyToShip, EndReason, Rejection, ShipToAdmiralty, ShipView, Welcome};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};
use geometry::{Cell, DefaultMap, Direction, Map, Terrain};
use shared::{Params, Round, ShipId, TurnToken};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(10);
const ROUND_BUDGET_MS: u32 = 5_000;

fn welcome() -> AdmiraltyToShip {
    let origin = Cell { q: 0, r: 0 };
    AdmiraltyToShip::Welcome(Welcome {
        ship: ShipId(1),
        roster: vec![ShipId(1), ShipId(2), ShipId(3), ShipId(4), ShipId(5), ShipId(6)],
        params: Params::default(),
        map: DefaultMap::try_new(5, origin.disc(5).map(|cell| (cell, Terrain::Clear))).expect("valid test map"),
        weather_seed: 1234,
    })
}

fn view() -> ShipView {
    ShipView {
        me: OwnState {
            position: Cell { q: 0, r: 0 },
            hull: 6,
            ally: None,
            moored_at: None,
        },
        visible_ships: Vec::new(),
        visible_islands: Vec::new(),
        wind: Direction::West,
    }
}

fn start_agent() -> (Sender<AdmiraltyToShip>, Receiver<ShipToAdmiralty>, JoinHandle<()>) {
    let (to_ship, ship_rx) = bounded(4);
    let (ship_tx, from_ship) = bounded(4);
    let agent = ShipAgent::new(ship_rx, ship_tx);
    let handle = thread::spawn(move || agent.run());
    (to_ship, from_ship, handle)
}

fn open_round(tx: &Sender<AdmiraltyToShip>, round: Round, deadline_ms: u32) {
    tx.send_timeout(
        AdmiraltyToShip::RoundOpen {
            round,
            deadline_ms,
            view: view(),
            // Test-only token, using the tuple constructor in the draft protocol.
            token: TurnToken::new(u64::from(round)),
        },
        WAIT,
    )
    .expect("agent must receive RoundOpen");
}

fn finish_round(tx: &Sender<AdmiraltyToShip>, round: Round) {
    tx.send_timeout(
        AdmiraltyToShip::RoundResult {
            round,
            view: view(),
            events: Vec::new(),
            inbox: Vec::new(),
        },
        WAIT,
    )
    .expect("agent must receive RoundResult");
}

fn expect_hold(rx: &Receiver<ShipToAdmiralty>, expected_round: Round) {
    let ShipToAdmiralty::Submit {
        round,
        token,
        action,
        outbox,
    } = rx.recv_timeout(WAIT).expect("agent must submit within test timeout");
    assert_eq!(round, expected_round);
    assert_eq!(token, TurnToken::new(u64::from(expected_round)));
    assert_eq!(action, Action::Hold);
    assert!(outbox.is_empty());
}

fn end_game(tx: Sender<AdmiraltyToShip>, rx: &Receiver<ShipToAdmiralty>, handle: JoinHandle<()>, round: Round) {
    tx.send_timeout(
        AdmiraltyToShip::GameOver {
            round,
            reason: EndReason::RoundCap,
            outcome: None,
        },
        WAIT,
    )
    .expect("agent must receive GameOver");
    // Keep tx alive here: termination must be caused by GameOver, not EOF.
    // Disconnection also verifies that no unexpected submission is queued.
    assert!(matches!(rx.recv_timeout(WAIT), Err(RecvTimeoutError::Disconnected)));
    handle.join().expect("agent thread must not panic");
}

#[test]
fn agent_completes_200_hold_rounds() {
    let (tx, rx, handle) = start_agent();
    tx.send_timeout(welcome(), WAIT).expect("agent must receive Welcome");
    for round in 1..=200 {
        open_round(&tx, round, ROUND_BUDGET_MS);
        expect_hold(&rx, round);
        finish_round(&tx, round);
    }
    end_game(tx, &rx, handle, 200);
}

#[test]
fn agent_continues_after_zero_budget_round() {
    let (tx, rx, handle) = start_agent();
    tx.send_timeout(welcome(), WAIT).expect("agent must receive Welcome");
    // A zero budget deterministically exercises the missed-submission branch.
    open_round(&tx, 1, 0);
    finish_round(&tx, 1);
    open_round(&tx, 2, ROUND_BUDGET_MS);
    // An unexpected round-1 submission would fail this assertion.
    expect_hold(&rx, 2);
    finish_round(&tx, 2);
    end_game(tx, &rx, handle, 2);
}

#[test]
fn agent_does_not_resubmit_after_rejection_or_duplicate_open() {
    let (tx, rx, handle) = start_agent();
    tx.send_timeout(welcome(), WAIT).expect("agent must receive Welcome");
    open_round(&tx, 1, ROUND_BUDGET_MS);
    expect_hold(&rx, 1);
    tx.send_timeout(
        AdmiraltyToShip::Rejected {
            round: 1,
            reason: Rejection::StaleToken,
        },
        WAIT,
    )
    .expect("agent must receive Rejected");
    open_round(&tx, 1, ROUND_BUDGET_MS);
    finish_round(&tx, 1);
    open_round(&tx, 1, ROUND_BUDGET_MS);
    open_round(&tx, 2, ROUND_BUDGET_MS);
    // A resubmission or duplicate submission would have round == 1.
    expect_hold(&rx, 2);
    finish_round(&tx, 2);
    end_game(tx, &rx, handle, 2);
}

#[test]
fn agent_terminates_when_inbound_channel_disconnects() {
    let (tx, rx, handle) = start_agent();
    drop(tx);
    assert!(matches!(rx.recv_timeout(WAIT), Err(RecvTimeoutError::Disconnected)));
    handle.join().expect("agent thread must not panic");
}

#[test]
fn agent_terminates_when_outbound_channel_disconnects() {
    let (to_ship, ship_rx) = bounded(4);
    let (ship_tx, from_ship) = bounded(4);
    drop(from_ship);
    let (done_tx, done_rx) = bounded(1);
    let agent = ShipAgent::new(ship_rx, ship_tx);
    let handle = thread::spawn(move || {
        agent.run();
        done_tx.send(()).expect("test completion receiver");
    });
    to_ship
        .send_timeout(welcome(), WAIT)
        .expect("agent must receive Welcome");
    open_round(&to_ship, 1, ROUND_BUDGET_MS);
    // Keep the inbound channel alive so only the failed send causes shutdown.
    done_rx.recv_timeout(WAIT).expect("agent must stop after failed send");
    handle.join().expect("agent thread must not panic");
}
