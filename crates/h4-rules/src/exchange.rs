//! Rearranging armies: the rules behind the game's army window (`decomp/army_exchange.md`).
//!
//! An [`Exchange`] is two rows of seven slots: two armies side by side, a garrison and the army
//! at its door, or an army and the free tile beside it. Members are moved to a slot of one's own
//! choice, change places, join their own kind or are divided. Whoever goes to a free tile begins
//! a new army there, and an army that nobody is left in disappears.
//!
//! Going over to the other army is a step on the map and costs movement. As long as the window
//! is open (that is, the same [`Exchange`] is used), going back gives the cost back.

use h4_state::army::{Army, ArmyId, Bonuses, Hero, MapArmy, Slot, Stack, SLOTS};
use h4_state::map::ObjectId;
use h4_state::ship::{Aboard, EmptyShip};
use h4_state::{GameState, Pos};

use crate::armies::{self, free_door, own_army, own_object, TransferError};
use crate::artifacts::ArtifactInfo;
use crate::creatures::CreatureStats;
use crate::movement::{living, raw_movement, terrain_cost};
use crate::{bonuses, equipment, passages, ships};

/// Where a row of members is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// The army on this tile; nobody is there as long as the tile is free.
    Tile(Pos),
    /// The garrison of an object, perhaps an empty one.
    Garrison(ObjectId),
    /// Those who have come over and have no place anywhere ([`GameState::homeless`]).
    Homeless,
}

/// A slot: the row, 0 or 1, and the number in it.
pub type Place = (usize, usize);

/// What of a row goes over with one click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moved {
    pub members: usize,
    /// Somebody stayed who was too tired, found no room or may not leave.
    pub stayed: usize,
}

/// An artifact of a hero: its place on the body ([`crate::artifacts::SLOTS`]) or its number in
/// the backpack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Thing {
    Worn(usize),
    Carried(usize),
}

/// Two rows whose members can change places.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Exchange {
    /// The second row is missing if an army is alone and no new one can begin beside it.
    rows: [Option<Row>; 2],
    /// What it costs to come into each row from the other one.
    costs: [f32; 2],
    /// What the member in each slot has already paid to be in its row.
    paid: [[f32; SLOTS]; 2],
    /// More creatures have come over than the army in the second row had room for
    /// ([`Exchange::full_army`]).
    full: bool,
}

/// A member with everything that belongs to it.
#[derive(Debug, Clone, PartialEq)]
struct Member {
    slot: Slot,
    movement: f32,
    growth_remainder: i32,
    bonuses: Bonuses,
    paid: f32,
}

type Members = [Option<Member>; SLOTS];

impl Member {
    fn is_dead(&self) -> bool {
        matches!(&self.slot, Slot::Hero(hero) if hero.dead)
    }

    fn stack(&self) -> Option<Stack> {
        match &self.slot {
            Slot::Creatures(stack) => Some(*stack),
            Slot::Hero(_) => None,
        }
    }

    fn is_same_kind(&self, other: &Member) -> bool {
        matches!((self.stack(), other.stack()), (Some(a), Some(b)) if a.creature == b.creature)
    }

    /// Go over to a row that costs so much. A member that has paid to be where it is goes back
    /// home and gets that again. The dead are carried. (`2468b0`, `245ef0`)
    fn walk(&mut self, cost: f32) -> Result<(), TransferError> {
        if self.is_dead() {
            return Ok(());
        }
        if self.paid > 0. {
            self.movement += self.paid;
            self.paid = 0.;
            return Ok(());
        }
        if self.movement < cost {
            return Err(TransferError::Tired);
        }
        self.movement -= cost;
        self.paid = cost;
        Ok(())
    }

    /// `other`, creatures of the same kind, join. All are then as tired as the more tired part
    /// and have only the bonuses that both parts had (`23f5d0`, `23ce30`).
    fn join(&mut self, other: Member) {
        let (Slot::Creatures(stack), Some(new)) = (&mut self.slot, other.stack()) else { return };
        stack.count = stack.count.saturating_add(new.count);
        // going back must not make anybody fresher than it was before coming
        let before = (self.movement + self.paid).min(other.movement + other.paid);
        self.movement = self.movement.min(other.movement);
        self.paid = before - self.movement;
        bonuses::merge(&mut self.bonuses, &other.bonuses);
    }
}

impl Exchange {
    fn new(rows: [Option<Row>; 2], costs: [f32; 2]) -> Exchange {
        Exchange { rows, costs, paid: Default::default(), full: false }
    }

    /// Two rows of the current player that lie side by side.
    pub fn between(state: &GameState, first: Row, second: Row) -> Result<Exchange, TransferError> {
        for row in [first, second] {
            check_row(state, row)?;
        }
        if !are_near(state, first, second) {
            return Err(TransferError::TooFar);
        }
        Ok(Exchange::new([Some(first), Some(second)], costs(state, first, second)))
    }

    /// An army of the map alone. The second row is a free tile beside it where a new army can
    /// begin, if there is one and the player doesn't have too many armies (`128bc0`).
    pub fn of_army(state: &GameState, army: ArmyId) -> Result<Exchange, TransferError> {
        let army = own_army(state, army)?;
        if army.garrison_of.is_some() {
            return Err(TransferError::TooFar);
        }
        let first = Row::Tile(army.at);
        match armies::place_beside(state, army).map(Row::Tile) {
            Some(second) => Ok(Exchange::new([Some(first), Some(second)], costs(state, first, second))),
            None => Ok(Exchange::new([Some(first), None], [0.; 2])),
        }
    }

    /// The garrison of an object, and below it an army at the door, or else a free place at a
    /// door (`2b7220`).
    pub fn of_object(state: &GameState, object: ObjectId, army: Option<ArmyId>) -> Result<Exchange, TransferError> {
        own_object(state, object)?;
        let garrison = Row::Garrison(object);
        let outside = match army.and_then(|id| state.army(id)) {
            Some(army) => Some(army.at),
            None if armies::can_have_another(state) => state.object(object).and_then(|o| free_door(state, o)),
            None => None,
        };
        match outside {
            Some(at) => Exchange::between(state, garrison, Row::Tile(at)),
            None => Ok(Exchange::new([Some(garrison), None], [0.; 2])),
        }
    }

    /// Creatures have joined an army, or have been raised for it, that has no room for all of
    /// them (`2b5bd0`): the player chooses who stays. Above are those without room, below the
    /// army, which may belong to any player. If they could stand beside as `new_army`, whoever is above in the end is that
    /// army; otherwise whoever is above is lost: [`leave_homeless`] has to be called then.
    /// Changing places costs nothing.
    pub fn full_army(state: &mut GameState, army: ArmyId, new_army: Option<ArmyId>, lost: &[Stack], creatures: &[CreatureStats]) -> Result<Exchange, TransferError> {
        let (owner, at, garrison_of) = state.army(army).map(|a| (a.owner, a.at, a.garrison_of)).ok_or(TransferError::NotYours)?;
        let above = match new_army.and_then(|id| state.army(id)) {
            Some(new) => Row::Tile(new.at),
            None if lost.is_empty() => return Err(TransferError::NoSuchMember),
            None => {
                let army = Army::of(lost);
                let movement_left = std::array::from_fn(|slot| {
                    army.slots[slot].as_ref().map_or(0., |member| raw_movement(member, creatures) as f32)
                });
                // it is not on the map, so no army has its id
                let id = ArmyId(0);
                state.homeless = Some(MapArmy { id, owner, at, army, movement_left, growth_remainder: [0; SLOTS], garrison_of: None, goal: None, ship: None });
                Row::Homeless
            }
        };
        Ok(Exchange { full: true, ..Exchange::new([Some(above), Some(garrison_of.map_or(Row::Tile(at), Row::Garrison))], [0.; 2]) })
    }

    /// Made by [`Self::full_army`].
    pub fn is_full_army(&self) -> bool {
        self.full
    }

    pub fn row(&self, row: usize) -> Option<Row> {
        self.rows.get(row).copied().flatten()
    }

    /// Who is in a row now. `None` for a missing row too.
    pub fn army<'a>(&self, state: &'a GameState, row: usize) -> Option<&'a MapArmy> {
        army_in(state, self.row(row)?)
    }

    pub fn member<'a>(&self, state: &'a GameState, (row, slot): Place) -> Option<&'a Slot> {
        self.army(state, row)?.army.slots.get(slot)?.as_ref()
    }

    /// Somebody can go from one row to the other.
    pub fn has_two_rows(&self) -> bool {
        self.rows.iter().all(Option::is_some)
    }

    /// The least and the most creatures that can be at `to` after dividing the stack at `from`,
    /// and how many there are together (`473110`, `2b8580`). `None` if it can't be divided or
    /// not in that way: heroes, a slot taken by others.
    pub fn division(&self, state: &GameState, from: Place, to: Place) -> Option<Division> {
        let Slot::Creatures(source) = self.member(state, from)? else { return None };
        let there = match self.member(state, to) {
            None => 0,
            Some(Slot::Creatures(s)) if s.creature == source.creature => s.count,
            Some(_) => return None,
        };
        self.row(to.0)?;
        if from == to || to.1 >= SLOTS {
            return None;
        }
        let total = source.count.checked_add(there)?;
        // nobody may leave those who have sworn to stay
        let sworn = |row: usize| from.0 != to.0 && self.row(row).is_some_and(|r| has_sworn(state, r));
        let least = if sworn(to.0) { there.max(1) } else { 1 };
        let stay = if sworn(from.0) { source.count.max(1) } else { 1 };
        let most = total - stay;
        (least <= most).then_some(Division { least, most, there, total })
    }

    /// Put a member into a slot (`2468b0`). It takes an empty slot, joins its own kind, or
    /// changes places with whoever is there. With `count`, so many creatures of the stack go and
    /// the rest stays (`246360`); they can't change places with anybody.
    ///
    /// Either everything is done or, with an error, nothing.
    pub fn move_member(&mut self, state: &mut GameState, from: Place, to: Place, count: Option<i32>) -> Result<(), TransferError> {
        let mut members = self.members(state);
        self.move_one(state, &mut members, from, to, count)?;
        self.put_back(state, members)
    }

    /// Everybody of a row who can goes over to the other one (`246df0`): into the same slot if
    /// there is room, otherwise into the first one. Nobody changes places.
    pub fn move_all(&mut self, state: &mut GameState, from: usize) -> Result<Moved, TransferError> {
        let to = 1 - from.min(1);
        let mut members = self.members(state);
        let mut moved = Moved { members: 0, stayed: 0 };
        for slot in 0..SLOTS {
            let Some(member) = &members[from][slot] else { continue };
            let fits = |target: &Option<Member>| target.as_ref().is_none_or(|t| t.is_same_kind(member));
            let order = std::iter::once(slot).chain(0..SLOTS);
            let target = order.into_iter().find(|&t| fits(&members[to][t]));
            let gone = target.map(|t| self.move_one(state, &mut members, (from, slot), (to, t), None));
            if gone == Some(Ok(())) { moved.members += 1 } else { moved.stayed += 1 }
        }
        if moved.members == 0 {
            return Err(if moved.stayed == 0 { TransferError::NoSuchMember } else { TransferError::NobodyCan });
        }
        self.put_back(state, members)?;
        Ok(moved)
    }

    /// The rows change places, slot by slot; those who can't stay (`2471d0`).
    pub fn swap_rows(&mut self, state: &mut GameState) -> Result<(), TransferError> {
        let mut members = self.members(state);
        let mut anybody = false;
        for slot in 0..SLOTS {
            let (from, to) = if members[0][slot].is_some() { (0, 1) } else { (1, 0) };
            anybody |= self.move_one(state, &mut members, (from, slot), (to, slot), None).is_ok();
        }
        if !anybody {
            return Err(TransferError::NobodyCan);
        }
        self.put_back(state, members)
    }

    /// Send a member away for good (`138210`). In the game its artifacts stay on the map in a
    /// pile; ours have to be given to somebody before.
    pub fn dismiss(&mut self, state: &mut GameState, (row, slot): Place) -> Result<(), TransferError> {
        let mut members = self.members(state);
        let place = members.get_mut(row).and_then(|r| r.get_mut(slot)).ok_or(TransferError::NoSuchMember)?;
        let member = place.take().ok_or(TransferError::NoSuchMember)?;
        if self.row(row).is_some_and(|r| has_sworn(state, r)) {
            return Err(TransferError::Sworn);
        }
        if let Slot::Hero(hero) = &member.slot {
            if !hero.backpack.is_empty() || hero.equipped.iter().any(Option::is_some) {
                return Err(TransferError::CarriesThings);
            }
        }
        self.put_back(state, members)
    }

    /// A hero hands an artifact to another one of the two rows, who puts it on if its place is
    /// free (`242ac0`). It costs nothing. (In the game creatures can carry artifacts too.)
    pub fn hand_over(&self, state: &mut GameState, from: Place, thing: Thing, to: Place, artifacts: &[ArtifactInfo]) -> Result<(), TransferError> {
        let is_hero = |place| matches!(self.member(state, place), Some(Slot::Hero(_)));
        if from == to || !is_hero(from) || !is_hero(to) {
            return Err(TransferError::NoSuchMember);
        }
        let giver = self.hero_mut(state, from).ok_or(TransferError::NoSuchMember)?;
        let artifact = match thing {
            Thing::Worn(place) => giver.equipped.get_mut(place).and_then(Option::take),
            Thing::Carried(index) => (index < giver.backpack.len()).then(|| giver.backpack.remove(index)),
        };
        let artifact = artifact.ok_or(TransferError::NoSuchMember)?;
        let receiver = self.hero_mut(state, to).ok_or(TransferError::NoSuchMember)?;
        equipment::give(receiver, artifact, artifacts);
        Ok(())
    }

    fn hero_mut<'a>(&self, state: &'a mut GameState, (row, slot): Place) -> Option<&'a mut Hero> {
        let id = self.army(state, row)?.id;
        match state.army_mut(id)?.army.slots.get_mut(slot)? {
            Some(Slot::Hero(hero)) => Some(hero),
            _ => None,
        }
    }

    /// The rules of [`Self::move_member`] on members that are not in the state yet.
    fn move_one(&self, state: &GameState, members: &mut [Members; 2], from: Place, to: Place, count: Option<i32>) -> Result<(), TransferError> {
        let (Some(source_row), Some(target_row)) = (self.row(from.0), self.row(to.0)) else { return Err(TransferError::NoSuchMember) };
        if from.1 >= SLOTS || to.1 >= SLOTS {
            return Err(TransferError::NoSuchMember);
        }
        let mut coming = members[from.0][from.1].clone().ok_or(TransferError::NoSuchMember)?;
        if from == to {
            return Ok(());
        }
        let mut staying = None;
        if let Some(count) = count {
            let stack = coming.stack().filter(|s| (1..=s.count).contains(&count)).ok_or(TransferError::NoSuchMember)?;
            let part = |count| Slot::Creatures(Stack { count, ..stack });
            if count < stack.count {
                staying = Some(Member { slot: part(stack.count - count), ..coming.clone() });
                coming.slot = part(count);
            }
        }
        let displaced = members[to.0][to.1].clone();
        let joins = displaced.as_ref().is_some_and(|d| d.is_same_kind(&coming));
        let changes_row = from.0 != to.0;
        // no hero goes where everybody is lost (`2b5450`)
        let is_hero = |member: &Member| member.stack().is_none();
        if target_row == Row::Homeless && is_hero(&coming) || source_row == Row::Homeless && displaced.as_ref().is_some_and(is_hero) {
            return Err(TransferError::HeroLost);
        }
        if changes_row {
            // who has sworn to hold a place doesn't leave it, and heroes don't swear (`2b84a0`)
            let displaces = displaced.is_some() && !joins;
            if has_sworn(state, source_row) || has_sworn(state, target_row) && (coming.stack().is_none() || displaces) {
                return Err(TransferError::Sworn);
            }
            coming.walk(self.cost_for(state, &coming, to.0))?;
        }
        match displaced {
            None => {
                members[to.0][to.1] = Some(coming);
                members[from.0][from.1] = staying;
            }
            Some(mut there) if joins => {
                there.join(coming);
                members[to.0][to.1] = Some(there);
                members[from.0][from.1] = staying;
            }
            Some(mut there) => {
                if staying.is_some() {
                    return Err(TransferError::NoRoom);
                }
                if changes_row {
                    there.walk(self.cost_for(state, &there, from.0))?;
                }
                members[to.0][to.1] = Some(coming);
                members[from.0][from.1] = Some(there);
            }
        }
        Ok(())
    }

    /// What it costs a member to come into a row. Between a ship and the shore it takes all the
    /// movement that is left, and at least a step (`2469d4`). Whoever goes back gets it again.
    fn cost_for(&self, state: &GameState, member: &Member, to: usize) -> f32 {
        let at_sea = |row: usize| match self.row(row) {
            Some(Row::Tile(at)) => army_in(state, Row::Tile(at)).is_some_and(|a| a.ship.is_some()) || state.ship_at(at).is_some(),
            _ => false,
        };
        if at_sea(0) != at_sea(1) { self.costs[to].max(member.movement) } else { self.costs[to] }
    }

    /// Everybody in both rows.
    fn members(&self, state: &GameState) -> [Members; 2] {
        [0, 1].map(|row| {
            let army = self.army(state, row);
            std::array::from_fn(|slot| {
                let army = army?;
                Some(Member {
                    slot: army.army.slots[slot].clone()?,
                    movement: army.movement_left[slot],
                    growth_remainder: army.growth_remainder[slot],
                    bonuses: army.army.bonuses[slot].clone(),
                    paid: self.paid[row][slot],
                })
            })
        })
    }

    /// Write both rows back: armies begin and disappear. An army of dead heroes alone could
    /// neither fight nor walk, so none may be left on the map. (The game leaves a tombstone.)
    fn put_back(&mut self, state: &mut GameState, members: [Members; 2]) -> Result<(), TransferError> {
        for (row, members) in members.iter().enumerate() {
            let on_map = matches!(self.row(row), Some(Row::Tile(_)));
            let lives = |army: &MapArmy| living(&army.army).next().is_some();
            // one that was so before may stay so
            let was_so = self.army(state, row).is_some_and(|a| !lives(a));
            let mut somebody = members.iter().flatten().peekable();
            if on_map && !was_so && somebody.peek().is_some() && somebody.all(Member::is_dead) {
                return Err(TransferError::DeadLeftAlone);
            }
        }
        // the army itself has to stay: it may be about to fight
        if self.full && members[1].iter().flatten().all(Member::is_dead) {
            return Err(TransferError::LeftEmpty);
        }
        // the rows are of one player, who need not be the one whose turn it is
        let owner = (0..2).find_map(|row| self.army(state, row)).map(|army| army.owner);
        let owner = owner.unwrap_or_else(|| state.players.get(state.current_player).map(|p| p.color));
        for (row, members) in members.into_iter().enumerate() {
            let Some(place) = self.row(row) else { continue };
            if place == Row::Homeless {
                // it stays there while the window is open, perhaps with nobody in it
                if let Some(army) = &mut state.homeless {
                    self.paid[row] = write(army, members);
                }
                continue;
            }
            let id = army_in(state, place).map(|a| a.id);
            if members.iter().all(Option::is_none) {
                self.paid[row] = [0.; SLOTS];
                // a ship whose whole army went ashore stays
                let left = id.and_then(|id| state.remove_army(id));
                if let Some((army, ship)) = left.and_then(|army| army.ship.map(|ship| (army, ship))) {
                    state.ships.push(EmptyShip { at: army.at, owner: army.owner, hull: ship.hull });
                }
                continue;
            }
            let id = match (id, place) {
                (Some(id), _) => id,
                (None, Row::Tile(at)) => {
                    let ship = state.take_ship(at);
                    let id = state.add_army(owner, at, Army::default());
                    if let Some(army) = state.army_mut(id) {
                        army.ship = ship.map(|ship| Aboard { hull: ship.hull, lighthouse: false });
                    }
                    ships::look_for_lights(state);
                    id
                }
                // the object was there when the exchange began
                (None, Row::Garrison(object)) => state.add_garrison(object, Army::default()).ok_or(TransferError::NotYours)?,
                (None, Row::Homeless) => continue, // done above
            };
            let Some(army) = state.army_mut(id) else { continue };
            self.paid[row] = write(army, members);
        }
        Ok(())
    }
}

/// Put these members into an army instead of its own. Returns what each has paid.
fn write(army: &mut MapArmy, members: Members) -> [f32; SLOTS] {
    let mut all_paid = [0.; SLOTS];
    for (slot, member) in members.into_iter().enumerate() {
        // an empty slot keeps nothing of who was there
        let (paid, movement, remainder, bonuses, member) = match member {
            Some(m) => (m.paid, m.movement, m.growth_remainder, m.bonuses, Some(m.slot)),
            None => (0., 0., 0, Bonuses::default(), None),
        };
        all_paid[slot] = paid;
        army.movement_left[slot] = movement;
        army.growth_remainder[slot] = remainder;
        army.army.bonuses[slot] = bonuses;
        army.army.slots[slot] = member;
    }
    all_paid
}

/// The player has chosen who stays ([`Exchange::full_army`]): those who still have no room are
/// gone. Returns them.
pub fn leave_homeless(state: &mut GameState) -> Vec<Stack> {
    state.homeless.take().map_or(Vec::new(), |army| army.army.stacks().copied().collect())
}

/// How a stack can be divided: [`Exchange::division`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Division {
    /// How many creatures can be at the new place in the end.
    pub least: i32,
    pub most: i32,
    /// How many are there already.
    pub there: i32,
    pub total: i32,
}

impl Division {
    /// Where the game begins to choose.
    pub fn first(&self) -> i32 {
        self.there.clamp(self.least, self.most)
    }

    /// The order that leaves `wanted` creatures at the new place: who goes, and how many. The
    /// other way round if there are more than that already. `None` if nothing changes.
    pub fn order(&self, from: Place, to: Place, wanted: i32) -> Option<(Place, Place, i32)> {
        let wanted = wanted.clamp(self.least, self.most);
        match wanted - self.there {
            0 => None,
            more if more > 0 => Some((from, to, more)),
            less => Some((to, from, -less)),
        }
    }
}

fn army_in(state: &GameState, row: Row) -> Option<&MapArmy> {
    match row {
        Row::Tile(at) => state.army_at(at),
        Row::Garrison(object) => state.garrison(object),
        Row::Homeless => state.homeless.as_ref().filter(|a| !a.army.is_empty()),
    }
}

/// The row is the current player's, or a free tile.
fn check_row(state: &GameState, row: Row) -> Result<(), TransferError> {
    match row {
        Row::Garrison(object) => own_object(state, object),
        // only `full_army` makes such a row
        Row::Homeless => Err(TransferError::NotYours),
        Row::Tile(at) => match state.army_at(at) {
            Some(army) => own_army(state, army.id).map(|_| ()),
            // nobody can begin an army in the water
            None if state.map.tile(at).is_some_and(|t| t.is_open_water()) && state.ship_at(at).is_none() => Err(TransferError::NoRoom),
            None => Ok(()),
        },
    }
}

fn are_near(state: &GameState, first: Row, second: Row) -> bool {
    match (first, second) {
        (Row::Tile(a), Row::Tile(b)) => armies::beside(a, b) || passages::join(state, a, b),
        (Row::Garrison(object), Row::Tile(at)) | (Row::Tile(at), Row::Garrison(object)) => armies::at_door(state, object, at),
        (Row::Garrison(_), Row::Garrison(_)) | (Row::Homeless, _) | (_, Row::Homeless) => false,
    }
}

/// Those in this row have sworn to stay.
fn has_sworn(state: &GameState, row: Row) -> bool {
    matches!(row, Row::Garrison(object) if state.object(object).is_some_and(|o| o.sworn))
}

/// What it costs to come into each of the rows: between two tiles as much as a step costs on the
/// bare ground of the one that is entered, without roads and native ground; into an object and
/// out of it nothing (`128db0`, `12cdb0`).
fn costs(state: &GameState, first: Row, second: Row) -> [f32; 2] {
    let (Row::Tile(a), Row::Tile(b)) = (first, second) else { return [0.; 2] };
    [a, b].map(|at| {
        let cost = state.map.tile(at).map_or(0, |tile| terrain_cost(tile.terrain));
        let diagonal = a.row != b.row && a.col != b.col;
        (if diagonal { cost + cost / 2 } else { cost }) as f32
    })
}
