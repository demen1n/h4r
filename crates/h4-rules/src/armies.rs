//! Moving members between armies and garrisons (`decomp/economy.md`).
//!
//! Members can pass between two armies side by side, or between an army at the door of a
//! town, mine or dwelling and its garrison. A passage brings together those at its two ends.

use h4_state::army::{Army, ArmyId, Bonuses, MapArmy, Slot, Stack, SLOTS};
use h4_state::map::{MapObject, ObjectId};
use h4_state::{GameState, Pos};

use crate::bonuses;
use crate::movement::living;
use crate::passages;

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
}

impl std::fmt::Display for TransferError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            TransferError::NotYours => "not yours",
            TransferError::TooFar => "too far away",
            TransferError::NoSuchMember => "nobody to move",
            TransferError::NoRoom => "no room there",
            TransferError::DeadLeftAlone => "a dead hero can't stay alone",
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

fn own_army(state: &GameState, id: ArmyId) -> Result<&MapArmy, TransferError> {
    let color = state.players.get(state.current_player).map(|p| p.color);
    state.army(id).filter(|a| a.owner.is_some() && a.owner == color).ok_or(TransferError::NotYours)
}

fn own_object(state: &GameState, id: ObjectId) -> Result<(), TransferError> {
    let color = state.players.get(state.current_player).map(|p| p.color);
    state.object(id).filter(|o| o.owner.is_some() && o.owner == color).map(|_| ()).ok_or(TransferError::NotYours)
}

/// Where a member of army `from` can go to `to`.
fn can_meet(state: &GameState, from: &MapArmy, to: Place) -> Result<(), TransferError> {
    let at_door = |object: ObjectId, army: &MapArmy| {
        army.garrison_of.is_none() && state.object(object).is_some_and(|o| o.doors.iter().any(|d| d.outside == army.at))
    };
    let near = match to {
        Place::Garrison(object) => {
            own_object(state, object)?;
            at_door(object, from)
        }
        Place::Army(id) => {
            let to = own_army(state, id)?;
            match (from.garrison_of, to.garrison_of) {
                (Some(object), _) => at_door(object, to),
                (_, Some(object)) => at_door(object, from),
                _ => {
                    let apart = (from.at.row - to.at.row).abs().max((from.at.col - to.at.col).abs());
                    from.at.level == to.at.level && apart == 1 || passages::join(state, from.at, to.at)
                }
            }
        }
    };
    if near { Ok(()) } else { Err(TransferError::TooFar) }
}

/// Move a member of an army of the current player, or `count` creatures of a stack. An army
/// that nobody is left in disappears.
pub fn transfer(state: &mut GameState, from: ArmyId, slot: usize, count: Option<i32>, to: Place) -> Result<(), TransferError> {
    let giver = own_army(state, from)?;
    // a garrison named by its object may be the army itself
    let receiver = match to {
        Place::Army(id) => Some(id),
        Place::Garrison(object) => state.garrison(object).map(|g| g.id),
    };
    if receiver == Some(from) {
        return Err(TransferError::TooFar);
    }
    can_meet(state, giver, to)?;
    let member = giver.army.slots.get(slot).and_then(Option::as_ref).ok_or(TransferError::NoSuchMember)?;
    // what goes, and what stays in the slot
    let (moving, staying) = match (member, count) {
        (Slot::Creatures(s), Some(n)) if n < s.count => {
            if n <= 0 {
                return Err(TransferError::NoSuchMember);
            }
            let part = |count| Slot::Creatures(Stack { creature: s.creature, count });
            (part(n), Some(part(s.count - n)))
        }
        (Slot::Creatures(s), Some(n)) if n > s.count => return Err(TransferError::NoSuchMember),
        (whole, _) => (whole.clone(), None),
    };
    let (left, has) = (giver.movement_left[slot], giver.army.bonuses[slot].clone());
    if giver.garrison_of.is_none() && staying.is_none() {
        let mut others = giver.army.clone();
        others.slots[slot] = None;
        if !others.is_empty() && living(&others).next().is_none() {
            return Err(TransferError::DeadLeftAlone);
        }
    }

    let there = receiver.and_then(|id| state.army(id));
    let (mut army, mut movement) = there.map(|a| (a.army.clone(), a.movement_left)).unwrap_or_default();
    if !add_member(&mut army, &mut movement, moving, left, &has) {
        return Err(TransferError::NoRoom);
    }
    let receiver = match (receiver, to) {
        (Some(id), _) => Some(id),
        (None, Place::Garrison(object)) => state.add_garrison(object, army.clone()),
        (None, Place::Army(_)) => None,
    };
    if let Some(a) = receiver.and_then(|id| state.army_mut(id)) {
        (a.army, a.movement_left) = (army, movement);
    }
    if let Some(a) = state.army_mut(from) {
        if staying.is_none() {
            a.movement_left[slot] = 0.;
            a.growth_remainder[slot] = 0;
            a.army.bonuses[slot] = Bonuses::default();
        }
        a.army.slots[slot] = staying;
        if a.army.is_empty() {
            state.remove_army(from);
        }
    }
    Ok(())
}

/// The garrison marches out and stands at a door as an army of the map.
pub fn march_out(state: &mut GameState, object: ObjectId) -> Result<ArmyId, TransferError> {
    own_object(state, object)?;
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
