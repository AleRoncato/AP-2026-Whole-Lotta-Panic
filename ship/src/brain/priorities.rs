#![expect(dead_code)]

use crate::world::{GameSnapshot, StaticWorld};
use geometry::{Cell, visible};
use shared::ShipId;

//pub(crate) fn flee_threat(world_model: &WorldModel, ship_id: ShipId) -> Action {}
pub(crate) fn can_declare(treasure: Option<Cell>, current_cell: Cell) -> bool {
    if let Some(c) = treasure
        && c == current_cell
    {
        true
    } else {
        false
    }
}

pub(crate) fn is_in_critical_danger(world: &StaticWorld, snapshot: &GameSnapshot) -> bool {
    if snapshot.me().hull() > 1 {
        return false;
    }

    let position = snapshot.me().position();
    let range = world.params().bombard_range;

    snapshot
        .visible_ships()
        .iter()
        .any(|ship| ship.id() != world.id() && visible(world.map(), ship.position(), position, range))
}

fn turn_priority(ship_id: ShipId, round: u32, seed_offset: u32) -> u32 {
    let start: u32 = (seed_offset % 6_u32 + round.saturating_sub(1) % 6_u32) % 6_u32;

    (u32::from(ship_id.0) + 6 - start) % 6_u32
}
