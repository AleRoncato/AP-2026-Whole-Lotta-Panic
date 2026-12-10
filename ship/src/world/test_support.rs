use super::*;

/// Creates `GameSnapshot` values without requiring protocol messages.
pub(crate) struct SnapshotBuilder {
    round: Round,
    deadline_ms: u32,
    me: OwnState,
    visible_ships: Vec<SeenShip>,
    visible_islands: Vec<IslandId>,
    wind: Direction,
}

impl Default for SnapshotBuilder {
    fn default() -> Self {
        // Test values only: do not use these as game-rule defaults.
        Self {
            round: 1,
            deadline_ms: 500,
            me: OwnState {
                position: Cell { q: 0, r: 0 },
                hull: 6,
                ally: None,
                moored: false,
                moored_at: None,
                owned_clues: Default::default(),
            },
            visible_ships: Vec::new(),
            visible_islands: Vec::new(),
            wind: Direction::West,
        }
    }
}

impl SnapshotBuilder {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn round(mut self, round: Round) -> Self {
        self.round = round;
        self
    }

    pub(crate) fn deadline_ms(mut self, deadline_ms: u32) -> Self {
        self.deadline_ms = deadline_ms;
        self
    }

    pub(crate) fn hull(mut self, hull: u32) -> Self {
        self.me.hull = hull;
        self
    }

    pub(crate) fn my_position(mut self, position: Cell) -> Self {
        self.me.position = position;
        self
    }

    pub(crate) fn ally(mut self, ally: Option<ShipId>) -> Self {
        self.me.ally = ally;
        self
    }

    pub(crate) fn moored_at(mut self, island: Option<IslandId>) -> Self {
        self.me.moored = island.is_some();
        self.me.moored_at = island;
        self
    }

    pub(crate) fn wind(mut self, wind: Direction) -> Self {
        self.wind = wind;
        self
    }

    pub(crate) fn add_visible_ship(mut self, id: ShipId, position: Cell) -> Self {
        self.visible_ships.push(SeenShip { id, position });
        self
    }

    pub(crate) fn add_visible_island(mut self, id: IslandId) -> Self {
        self.visible_islands.push(id);
        self
    }

    pub(crate) fn build(self) -> GameSnapshot {
        GameSnapshot::new(
            self.round,
            self.deadline_ms,
            self.me,
            self.visible_ships,
            self.visible_islands,
            self.wind,
        )
    }
}
