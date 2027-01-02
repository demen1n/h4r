//! Moving members between armies and garrisons (`decomp/economy.md`).
//!
//! Members can pass between two armies side by side, or between an army at the door of a
//! town, mine or dwelling and its garrison. A passage brings together those at its two ends.

use h4_state::army::{Army, ArmyId, Bonuses, MapArmy, Slot, Stack, SLOTS};
use h4_state::map::{MapObject, ObjectId, Tile};
use h4_state::{Color, GameState, Pos};

use crate::bonuses;
use crate::creatures::CreatureStats;
use crate::exchange::{Exchange, Row};
use crate::movement::{living, raw_movement, step, DIRECTIONS};

/// A player with so many armies can't have another one (`3e1d60`).
pub(crate) const MOST_ARMIES: usize = 8;

/// Where a member goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Army(ArmyId),
    /// The garrison of an object; it begins one if there is none.
    Garrison(ObjectId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferError {
    /// An army or object that isn't there or isn't the current player's.
    NotYours,
    /// They are not side by side.
    TooFar,
    /// The slot is empty, or has fewer creatures.
    NoSuchMember,
    NoRoom,
    /// Only dead heroes would be left on the map, and nobody could fight or move them.
    DeadLeftAlone,
    /// Going over to another army is a step, and there is not enough movement for it.
    Tired,
    /// The garrison of this object has sworn to stay (`MapObject::sworn`).
    Sworn,
    /// Nobody of a whole row can go over.
    NobodyCan,
    /// A hero who still has artifacts can't be sent away.
    CarriesThings,
    /// Whoever finds no room is lost, and that can't be a hero.
    HeroLost,
    /// The army to which creatures have come over can't be left by all.
    LeftEmpty,
}

impl std::fmt::Display for TransferError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            TransferError::NotYours => "not yours",
            TransferError::TooFar => "too far away",
            TransferError::NoSuchMember => "nobody to move",
            TransferError::NoRoom => "no room there",
            TransferError::DeadLeftAlone => "a dead hero can't stay alone",
            TransferError::Tired => "not enough movement left to go over",
            TransferError::Sworn => "the garrison has sworn to stay, and heroes don't join it",
            TransferError::NobodyCan => "nobody can go over",
            TransferError::CarriesThings => "this hero still has artifacts: give them to another one first",
            TransferError::HeroLost => "a hero can't be left behind",
            TransferError::LeftEmpty => "somebody has to stay in the army",
        })
    }
}

/// Put `member` with `left` movement and what it `has` for a while into an army: creatures
/// join the first stack of their kind, and all of it is then as tired as the more tired part
/// and has only the bonuses that both parts had (`23f5d0`, `23ce30`); others take the first
/// empty slot. `false` if there is no room.
pub fn add_member(army: &mut Army, movement: &mut [f32; SLOTS], member: Slot, left: f32, has: &Bonuses) -> bool {
    if let Slot::Creatures(new) = &member {
        for ((slot, movement), bonuses) in army.slots.iter_mut().zip(movement.iter_mut()).zip(&mut army.bonuses) {
            match slot {
                Some(Slot::Creatures(s)) if s.creature == new.creature => {
                    s.count = s.count.saturating_add(new.count);
                    *movement = movement.min(left);
                    bonuses::merge(bonuses, has);
                    return true;
                }
                _ => {}
            }
        }
    }
    let Some(empty) = army.slots.iter().position(Option::is_none) else { return false };
    army.slots[empty] = Some(member);
    movement[empty] = left;
    army.bonuses[empty] = has.clone();
    true
}

pub(crate) fn own_army(state: &GameState, id: ArmyId) -> Result<&MapArmy, TransferError> {
    let color = state.players.get(state.current_player).map(|p| p.color);
    state.army(id).filter(|a| a.owner.is_some() && a.owner == color).ok_or(TransferError::NotYours)
}

pub(crate) fn own_object(state: &GameState, id: ObjectId) -> Result<(), TransferError> {
    let color = state.players.get(state.current_player).map(|p| p.color);
    state.object(id).filter(|o| o.owner.is_some() && o.owner == color).map(|_| ()).ok_or(TransferError::NotYours)
}

/// The tiles touch, perhaps at a corner.
pub(crate) fn beside(a: Pos, b: Pos) -> bool {
    a.level == b.level && (a.row - b.row).abs().max((a.col - b.col).abs()) == 1
}

/// An army on this tile stands at a door of the object.
pub(crate) fn at_door(state: &GameState, object: ObjectId, at: Pos) -> bool {
    state.object(object).is_some_and(|o| o.doors.iter().any(|d| d.outside == at))
}

/// Whether the current player may have one army more on the map (`3e1d60`).
pub(crate) fn can_have_another(state: &GameState) -> bool {
    let color = state.players.get(state.current_player).map(|p| p.color);
    armies_of(state, color) < MOST_ARMIES
}

fn armies_of(state: &GameState, owner: Option<Color>) -> usize {
    state.armies.iter().filter(|a| a.owner == owner && a.garrison_of.is_none()).count()
}

/// The first free tile around an army, in the game's order of directions, where a new army of
/// its player can begin (`f9fe0`). `None` if there is none or the player has too many armies.
pub(crate) fn place_beside(state: &GameState, army: &MapArmy) -> Option<Pos> {
    if armies_of(state, army.owner) >= MOST_ARMIES {
        return None;
    }
    // whoever leaves a ship begins on the shore
    let free = |at: &Pos| state.army_at(*at).is_none() && state.map.tile(*at).is_some_and(Tile::is_walkable);
    (0..DIRECTIONS.len()).map(|direction| step(army.at, direction)).find(free)
}

/// Creatures without room in `army` begin an army of their own beside it, rested (`2b5670`). A
/// garrison has them at its door. `None` if there is no place or the player has too many
/// armies: they are lost then.
pub(crate) fn stand_beside(state: &mut GameState, army: ArmyId, stacks: &[Stack], creatures: &[CreatureStats]) -> Option<ArmyId> {
    let army = state.army(army)?;
    let owner = army.owner;
    let at = match army.garrison_of {
        None => place_beside(state, army)?,
        Some(_) if armies_of(state, owner) >= MOST_ARMIES => return None,
        Some(object) => free_door(state, state.object(object)?)?,
    };
    let id = state.add_army(owner, at, Army::of(stacks));
    let new = state.army_mut(id)?;
    for (left, stack) in new.movement_left.iter_mut().zip(stacks) {
        *left = raw_movement(&Slot::Creatures(*stack), creatures) as f32;
    }
    Some(id)
}

/// Move a member of an army of the current player, or `count` creatures of a stack, to its own
/// kind or the first empty slot. An army that nobody is left in disappears. Where exactly
/// somebody goes, and what that costs, is the matter of [`Exchange`].
pub fn transfer(state: &mut GameState, from: ArmyId, slot: usize, count: Option<i32>, to: Place) -> Result<(), TransferError> {
    let row_of = |army: &MapArmy| army.garrison_of.map_or(Row::Tile(army.at), Row::Garrison);
    let source = row_of(own_army(state, from)?);
    let target = match to {
        Place::Army(id) => row_of(own_army(state, id)?),
        Place::Garrison(object) => Row::Garrison(object),
    };
    let mut exchange = Exchange::between(state, source, target)?;
    let member = exchange.member(state, (0, slot)).ok_or(TransferError::NoSuchMember)?;
    let same_kind = |other: &Option<Slot>| match (member, other) {
        (Slot::Creatures(a), Some(Slot::Creatures(b))) => a.creature == b.creature,
        _ => false,
    };
    let there = exchange.army(state, 1).map(|a| &a.army.slots);
    let target = match there {
        Some(slots) => slots.iter().position(same_kind).or_else(|| slots.iter().position(Option::is_none)),
        None => Some(0),
    };
    exchange.move_member(state, (0, slot), (1, target.ok_or(TransferError::NoRoom)?), count)
}

/// The garrison marches out and stands at a door as an army of the map.
pub fn march_out(state: &mut GameState, object: ObjectId) -> Result<ArmyId, TransferError> {
    own_object(state, object)?;
    if state.object(object).is_some_and(|o| o.sworn) {
        return Err(TransferError::Sworn);
    }
    let garrison = state.garrison(object).ok_or(TransferError::NoSuchMember)?;
    if living(&garrison.army).next().is_none() {
        return Err(TransferError::DeadLeftAlone);
    }
    let garrison = garrison.id;
    let at = state.object(object).and_then(|o| free_door(state, o)).ok_or(TransferError::NoRoom)?;
    if let Some(a) = state.army_mut(garrison) {
        a.garrison_of = None;
        a.at = at;
    }
    Ok(garrison)
}

/// A place at a door of the object where an army can stand, if one is free.
pub(crate) fn free_door(state: &GameState, object: &MapObject) -> Option<Pos> {
    free_door_where(state, object, None, |_| true)
}

/// The same for somebody who doesn't like every place. `who` doesn't stand in its own way.
pub(crate) fn free_door_where(state: &GameState, object: &MapObject, who: Option<ArmyId>, good: impl Fn(Pos) -> bool) -> Option<Pos> {
    let free = |at: Pos| {
        let ok = state.map.tile(at).is_some_and(|t| t.is_walkable());
        ok && state.army_at(at).is_none_or(|a| Some(a.id) == who) && good(at)
    };
    // straight out of the door if possible, not across its corner
    let straight = |d: &h4_state::map::Door| (d.outside.row - d.inside.row).abs() + (d.outside.col - d.inside.col).abs() == 1;
    object.doors.iter().filter(|d| free(d.outside)).max_by_key(|d| straight(d)).map(|d| d.outside)
}
