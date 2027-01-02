//! Ships of the adventure map: getting one, boarding it and going ashore. From the exe, see
//! `decomp/ships.md`; how far a ship sails is in [`crate::movement`].
//!
//! In the game a ship is an army that looks like one, and may have nobody in it. Here an army at
//! sea has [`h4_state::army::MapArmy::ship`], and ships without anybody are
//! [`GameState::ships`]. Whoever goes ashore leaves the ship on its last tile of water; whoever
//! steps onto an empty ship boards it, no matter whose it was. If the army of a ship is beaten or
//! leaves by magic, the ship is gone with it (`122e00`, `108960`).
//!
//! [`crate::movement::move_army`] calls [`board`] and [`land`]; [`buy`] is for the window of a
//! shipyard.

use h4_state::army::{Army, ArmyId, MapArmy, Slot, SLOTS};
use h4_state::map::{Content, MapObject, ObjectId, Tile};
use h4_state::ship::{Aboard, EmptyShip, HULLS};
use h4_state::{GameState, Pos, Resources};

use crate::artifact_effects::{worn_effects, Does};
use crate::creatures::CreatureStats;
use crate::heroes;
use crate::movement::{step, DIRECTIONS};
use crate::towns::{self, TownError};

/// What a ship costs everywhere: 1000 gold and 10 wood (`69850`, `4b9090`).
pub const PRICE: Resources = [1000, 10, 0, 0, 0, 0, 0];

/// The building of a town that sells ships.
pub const SHIPYARD: usize = 6;

/// Who wears this keeps the movement left when boarding a ship and going ashore.
const SEAMANS_HAT: Does = Does::Other(0x28);

/// How far from a shipyard on the map a new ship may lie, in tiles (`6a320`), and how far from a
/// town (`49d980`).
const SHIPYARD_REACH: i32 = 2;
const TOWN_REACH: i32 = 3;

/// Army `id` steps onto the empty ship that lies at `at` (`122540`). The rest of the day is lost
/// with it, unless somebody has the seaman's hat (`241830`).
pub fn board(state: &mut GameState, id: ArmyId, at: Pos) {
    let Some(ship) = state.take_ship(at) else { return };
    let Some(army) = state.army_mut(id) else { return };
    army.at = at;
    army.ship = Some(Aboard { hull: ship.hull, lighthouse: false });
    army.goal = None;
    lose_the_day(army);
    look_for_lights(state);
}

/// Army `id` leaves its ship for the land at `at` (`1214b0`). The ship stays where the army was,
/// with the flag of its player. Somebody who was in the water without a ship (two maps of the game
/// have monsters standing in a river) only steps out.
pub fn land(state: &mut GameState, id: ArmyId, at: Pos) {
    let Some(army) = state.army_mut(id) else { return };
    let (owner, water) = (army.owner, army.at);
    army.at = at;
    army.goal = None;
    let Some(ship) = army.ship.take() else { return };
    lose_the_day(army);
    state.ships.push(EmptyShip { at: water, owner, hull: ship.hull });
}

fn lose_the_day(army: &mut MapArmy) {
    let has_hat = army.army.heroes().any(|hero| worn_effects(hero).iter().any(|&(_, does)| does == SEAMANS_HAT));
    if !has_hat {
        army.movement_left = [0.; SLOTS];
    }
}

/// Tell every ship at sea whether a lighthouse of its team helps it (`e5cf0`). To be called
/// when a lighthouse has got another owner; boarding does it by itself.
pub fn look_for_lights(state: &mut GameState) {
    let lit: Vec<u8> = state
        .objects
        .iter()
        .filter(|o| matches!(o.content, Content::Lighthouse))
        .filter_map(|o| state.team_of(o.owner))
        .collect();
    let lights = |state: &GameState, owner| state.team_of(owner).is_some_and(|team| lit.contains(&team));
    for i in 0..state.armies.len() {
        let lighthouse = lights(state, state.armies[i].owner);
        if let Some(ship) = &mut state.armies[i].ship {
            ship.lighthouse = lighthouse;
        }
    }
}

/// Where a new ship of a shipyard or a town would lie: the first fitting tile below the
/// object, then to its right, its left and above it (`6a320`, `49d980`). `None` if there is no room.
pub fn berth(state: &GameState, object: &MapObject) -> Option<Pos> {
    let free = |at: Pos| state.army_at(at).is_none() && state.ship_at(at).is_none();
    tiles_around(object).find(|&at| free(at) && could_lie_at(state, at))
}

/// Whether a town lies near enough to the sea for a shipyard at all (`49aef0`).
pub fn is_by_the_sea(state: &GameState, town: &MapObject) -> bool {
    tiles_around(town).any(|at| could_lie_at(state, at))
}

/// The tiles near an object in the order in which the game looks at them.
fn tiles_around(object: &MapObject) -> impl Iterator<Item = Pos> {
    let reach = if matches!(object.content, Content::Town(_)) { TOWN_REACH } else { SHIPYARD_REACH };
    let (Pos { level, row, col }, (rows, cols)) = (object.at, object.size);
    let (below, right) = (row + rows, col + cols);
    let parts = [
        (below..below + reach, col - reach..right + reach),
        (row - reach..below, right..right + reach),
        (row..below, col - reach..col),
        (row - reach..row, col - reach..right),
    ];
    parts.into_iter().flat_map(move |(rows, cols)| rows.flat_map(move |row| cols.clone().map(move |col| Pos { level, row, col })))
}

/// Water beside the shore from which a ship can also sail away (`de8d0`). Who is there now
/// doesn't matter here.
fn could_lie_at(state: &GameState, at: Pos) -> bool {
    let tile = |at: Pos| state.map.tile(at).filter(|t| t.inside);
    if !tile(at).is_some_and(|t| t.is_navigable() && !t.bridge) {
        return false;
    }
    let around: [Option<&Tile>; 8] = std::array::from_fn(|direction| tile(step(at, direction)));
    let by_land = around.iter().flatten().any(|t| !t.is_water());
    let mut closed = around.map(|t| !t.is_some_and(Tile::is_navigable));
    // a ship doesn't sail across the corner of what is beside it
    for side in (0..DIRECTIONS.len()).step_by(2).filter(|&side| !around[side].is_some_and(Tile::is_navigable)) {
        closed[(side + 1) % 8] = true;
        closed[(side + 7) % 8] = true;
    }
    by_land && closed.contains(&false)
}

/// Why there is no ship to be had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShipError {
    /// No shipyard, or somebody else's.
    NotYours,
    /// There is no free place in the water near by.
    NoRoom,
    TooExpensive,
}

impl std::fmt::Display for ShipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ShipError::NotYours => "there is no shipyard of yours",
            ShipError::NoRoom => "there is no room in the water for a ship",
            ShipError::TooExpensive => "there is not enough gold or wood for a ship",
        })
    }
}

/// Whether the player whose turn it is could buy a ship here now, and where it would lie. The
/// place is looked for first, as in the game, whose windows tell these reasons apart.
pub fn can_buy(state: &GameState, shipyard: ObjectId) -> Result<Pos, ShipError> {
    let buyer = state.players.get(state.current_player).ok_or(ShipError::NotYours)?;
    let object = state.object(shipyard).ok_or(ShipError::NotYours)?;
    let ours = match &object.content {
        Content::Shipyard => object.owner.is_some() && state.team_of(object.owner) == Some(buyer.team),
        Content::Town(town) => object.owner == Some(buyer.color) && town.built.contains(SHIPYARD),
        _ => false,
    };
    if !ours {
        return Err(ShipError::NotYours);
    }
    let at = berth(state, object).ok_or(ShipError::NoRoom)?;
    if towns::affordable(&buyer.resources, &PRICE, 1) < 1 {
        return Err(ShipError::TooExpensive);
    }
    Ok(at)
}

/// Buy a ship from a shipyard on the map or from that of a town. It carries the flag of the
/// shipyard's owner. A town builds ships of its own kind; a shipyard on the map builds what
/// suits the leader of `customer`, the army that stands there. Returns where the ship lies.
pub fn buy(state: &mut GameState, shipyard: ObjectId, customer: Option<ArmyId>, creatures: &[CreatureStats]) -> Result<Pos, ShipError> {
    let at = can_buy(state, shipyard)?;
    let object = state.object(shipyard).ok_or(ShipError::NotYours)?;
    let owner = object.owner;
    let hull = match &object.content {
        Content::Town(town) => town.town_type,
        _ => customer.and_then(|id| state.army(id)).map_or(0, |army| hull_for(&army.army, creatures)),
    };
    let color = state.players.get(state.current_player).map(|p| p.color).ok_or(ShipError::NotYours)?;
    towns::pay(state, color, &PRICE).map_err(|why| match why {
        TownError::TooExpensive => ShipError::TooExpensive,
        _ => ShipError::NotYours,
    })?;
    state.ships.push(EmptyShip { at, owner, hull: hull.min(HULLS - 1) });
    Ok(at)
}

/// The kind of ship that suits an army: that of the town its leader comes from.
pub fn hull_for(army: &Army, creatures: &[CreatureStats]) -> usize {
    match leader(army, creatures) {
        Some(Slot::Hero(hero)) => heroes::BASE_CLASSES.get(hero.class).map_or(0, |class| class.alignment),
        Some(Slot::Creatures(stack)) => creatures.get(stack.creature).map_or(0, |c| c.alignment),
        None => 0,
    }
}

/// Who leads an army (`23fa30`): the living before the dead, heroes before creatures, then the
/// highest level or the strongest creature, and of equals the first.
fn leader<'a>(army: &'a Army, creatures: &[CreatureStats]) -> Option<&'a Slot> {
    let rank = |slot: &Slot| match slot {
        Slot::Hero(hero) => (!hero.dead, true, i64::from(hero.level)),
        Slot::Creatures(stack) => (true, false, creatures.get(stack.creature).map_or(0, |c| i64::from(c.experience))),
    };
    // the last of the largest in the reversed order is the first one of them
    army.slots.iter().flatten().rev().max_by_key(|slot| rank(slot))
}
