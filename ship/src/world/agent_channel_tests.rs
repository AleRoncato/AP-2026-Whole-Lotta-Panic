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
//! Include this as a test-only child module of mod so fixtures can
//! construct OwnState without exposing its private fields in production.

use crate::agent::{Action, ShipAgent};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};
use geometry::{Cell, DefaultMap, Map, Terrain};
use messages::harness_prelude::{
    ChannelGenerationInterface, ChannelGenerator, CommsOutcome, ShipChannelManager, ShipMessageManager,
};
use messages::messages::info_types::EndReason;
use messages::messages::message_types::{AdmiraltyToShip, ShipToAdmiralty};
use shared::{Params, Round, ShipId, TurnToken};
use shiptrait::ship_trait::ShipTrait;
use std::collections::{BTreeMap, BTreeSet};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use views::{KeyedSource, Rejection, ShipStatus, ShipView};
type ShipMessage = AdmiraltyToShip<DefaultMap>;
const WAIT: Duration = Duration::from_secs(10);
const ROUND_BUDGET_MS: u32 = 5_000;

fn welcome() -> ShipMessage {
    let origin = Cell { q: 0, r: 0 };

    AdmiraltyToShip::Welcome {
        ship: ShipId(1),
        roster: vec![ShipId(1), ShipId(2), ShipId(3), ShipId(4), ShipId(5), ShipId(6)],
        params: Params::default(),
        map: DefaultMap::try_new(5, origin.disc(5).map(|cell| (cell, Terrain::Clear))).expect("valid test map"),
        weather_seed: 1234,
    }
}

#[derive(Debug)]
struct TestShipPositions {
    positions: BTreeMap<ShipId, Option<Cell>>,
}

fn test_channels(
    capacity: usize,
) -> (
    ShipChannelManager<DefaultMap>,
    Sender<ShipMessage>,
    Receiver<ShipToAdmiralty>,
) {
    let id = ShipId(1);

    let mut generator = ChannelGenerator::<DefaultMap>::generate_channels(std::iter::once(id), capacity);

    let channels = ShipChannelManager::new(&mut generator, id);

    let mut endpoints = generator.get_admiralty_endpoints();

    let endpoint = endpoints.ships.remove(&id).expect("Admiralty endpoint must exist");

    (channels, endpoint.tx, endpoint.rx)
}

impl KeyedSource for TestShipPositions {
    type Key = ShipId;
    type Value = Option<Cell>;

    fn iter(&self) -> Box<dyn Iterator<Item = (ShipId, &Option<Cell>)> + '_> {
        Box::new(self.positions.iter().map(|(id, cell)| (*id, cell)))
    }

    fn get(&self, key: ShipId) -> &Option<Cell> {
        self.positions.get(&key).unwrap_or(&None)
    }
}

fn view() -> ShipView {
    let position = Cell { q: 0, r: 0 };

    let mut positions = BTreeMap::new();

    for id in 1..=6 {
        positions.insert(ShipId(id), None);
    }

    positions.insert(ShipId(1), Some(position));

    ShipView {
        ship_position: Box::new(TestShipPositions { positions }),
        ship_status: ShipStatus::Afloat {
            position,
            hull: 6,
            moored: false,
            ally: None,
            owned_clues: BTreeSet::new(),
        },
    }
}

fn start_agent() -> (Sender<ShipMessage>, Receiver<ShipToAdmiralty>, JoinHandle<()>) {
    let (channels, tx, rx) = test_channels(4);

    let handle = thread::spawn(move || {
        let mut agent = <ShipAgent as ShipTrait<DefaultMap>>::new(channels);

        <ShipAgent as ShipTrait<DefaultMap>>::run(&mut agent);
    });

    (tx, rx, handle)
}

fn open_round(tx: &Sender<ShipMessage>, round: Round, deadline_ms: u32) {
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

fn finish_round_with_rejection(tx: &Sender<ShipMessage>, round: Round, rejected: Option<Rejection>) {
    tx.send_timeout(
        AdmiraltyToShip::RoundResult {
            round,
            events: Vec::new(),
            inbox: Vec::new(),
            rejected,
        },
        WAIT,
    )
    .expect("agent must receive RoundResult");
}

fn finish_round(tx: &Sender<ShipMessage>, round: Round) {
    finish_round_with_rejection(tx, round, None);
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

fn end_game(tx: Sender<ShipMessage>, rx: &Receiver<ShipToAdmiralty>, handle: JoinHandle<()>, round: Round) {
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

    // Duplicate RoundOpen before receiving the result.
    open_round(&tx, 1, ROUND_BUDGET_MS);

    // Rejection is now part of RoundResult.
    finish_round_with_rejection(&tx, 1, Some(Rejection::NotANeighbour));

    // Duplicate RoundOpen after receiving the result.
    open_round(&tx, 1, ROUND_BUDGET_MS);

    // The next legitimate round must still work.
    open_round(&tx, 2, ROUND_BUDGET_MS);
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
    let (channels, to_ship, from_ship) = test_channels(4);

    // Disconnect only the outbound channel.
    drop(from_ship);

    let (done_tx, done_rx) = bounded(1);

    let handle = thread::spawn(move || {
        let mut agent = <ShipAgent as ShipTrait<DefaultMap>>::new(channels);

        <ShipAgent as ShipTrait<DefaultMap>>::run(&mut agent);

        done_tx.send(()).expect("test completion receiver");
    });

    to_ship
        .send_timeout(welcome(), WAIT)
        .expect("agent must receive Welcome");

    open_round(&to_ship, 1, ROUND_BUDGET_MS);

    // Keep the inbound channel alive so only the failed send
    // causes shutdown.
    done_rx.recv_timeout(WAIT).expect("agent must stop after failed send");

    handle.join().expect("agent thread must not panic");
}

#[test]
fn agent_recovers_after_full_channel() {
    let (channels, to_ship, from_ship) = test_channels(1);

    // Fill the outbound channel before starting the agent.
    assert!(matches!(
        channels.send_to_admiralty(ShipToAdmiralty::Submit {
            round: 0,
            token: TurnToken::new(0),
            action: Action::Hold,
            outbox: Vec::new(),
        }),
        CommsOutcome::Success(None)
    ));

    let handle = thread::spawn(move || {
        let mut agent = <ShipAgent as ShipTrait<DefaultMap>>::new(channels);

        <ShipAgent as ShipTrait<DefaultMap>>::run(&mut agent);
    });

    to_ship.send_timeout(welcome(), WAIT).unwrap();

    // Round 1: the outbound channel is full.
    open_round(&to_ship, 1, ROUND_BUDGET_MS);

    finish_round(&to_ship, 1);

    // Synchronize with the agent before freeing the outbound
    // channel. The inbound channel has capacity one.
    open_round(&to_ship, 1, ROUND_BUDGET_MS);

    // Remove the initial placeholder.
    expect_hold(&from_ship, 0);

    // Round 2: the outbound channel is available again.
    open_round(&to_ship, 2, ROUND_BUDGET_MS);

    expect_hold(&from_ship, 2);

    finish_round(&to_ship, 2);

    end_game(to_ship, &from_ship, handle, 2);
}

fn welcome_world() -> super::StaticWorld {
    let AdmiraltyToShip::Welcome {
        ship,
        roster,
        params,
        map,
        weather_seed,
    } = welcome()
    else {
        panic!("Expected Welcome");
    };

    super::StaticWorld::new(ship, roster, params, map, weather_seed)
}

#[test]
fn adapter_round_open_preserves_ship_state() {
    let world = welcome_world();

    let origin = Cell { q: 0, r: 0 };
    let enemy_cell = Cell { q: 1, r: 0 };
    let island = shared::IslandId(1);

    let positions = BTreeMap::from([
        (ShipId(1), Some(origin)),
        (ShipId(2), Some(enemy_cell)),
        (ShipId(3), None),
    ]);

    let clue = clue::Clue::Within {
        centre: origin,
        radius: 2,
    };

    let view = ShipView {
        ship_position: Box::new(TestShipPositions { positions }),
        ship_status: ShipStatus::Afloat {
            position: origin,
            hull: 4,
            moored: true,
            ally: Some(ShipId(2)),
            owned_clues: BTreeSet::from([clue]),
        },
    };

    let snapshot = super::adapt_round_open(7, 500, view, &world, Some(island)).unwrap();

    assert_eq!(snapshot.round(), 7);
    assert_eq!(snapshot.deadline_ms(), 500);

    assert_eq!(snapshot.me().position(), origin);
    assert_eq!(snapshot.me().hull(), 4);
    assert!(snapshot.me().is_moored());
    assert_eq!(snapshot.me().moored_at(), Some(island));
    assert_eq!(snapshot.me().ally(), Some(ShipId(2)));

    assert!(snapshot.me().owned_clues().contains(&clue));

    assert_eq!(snapshot.visible_ships().len(), 1);
    assert!(snapshot.is_ship_visible(ShipId(2)));
    assert!(!snapshot.is_ship_visible(ShipId(1)));
    assert!(!snapshot.is_ship_visible(ShipId(3)));

    assert_eq!(snapshot.wind(), wind::wind_at(world.weather_seed(), 7));
}
#[test]
fn adapter_round_open_rejects_sunk_ship() {
    let world = welcome_world();

    let mut sunk_view = view();

    sunk_view.ship_status = ShipStatus::Sunk {
        sunk_round: 6,
        full_strength_clues_at_sinking: 0,
    };

    assert!(super::adapt_round_open(7, 500, sunk_view, &world, None,).is_none());
}
