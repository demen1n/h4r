//! Places on the map that give heroes their spell points back: wells, pools and springs, and the
//! mana vortex. From the exe, see `decomp/mana.md`. Spell points themselves are in
//! [`crate::magic`].

use h4_state::army::{Army, ArmyId, Hero, Slot, SLOTS};
use h4_state::map::{Content, ObjectId};
use h4_state::GameState;

use crate::magic::most_points;
use crate::objects::VisitEvent;
use crate::teachers::hero_mut;

/// Days between two uses of a vortex, here (`455f0`) and in a town (`49e390`).
pub const VORTEX_REST: u32 = 7;

/// How much each place gives back, in percent of all a hero can have (VA `0x98bc58`).
const WELLS: [(&str, i32); 5] =
    [("magic_well", 35), ("fountain_of_magic", 50), ("magicians_pool", 65), ("scarlet_swan_lake", 80), ("magic_spring", 100)];

/// What an object of the map with this type and subtype is, if it is one of these places.
pub fn content_of(type_name: &str, major: &str) -> Option<Content> {
    if type_name != "mana_recharger" {
        return None;
    }
    if major == "mana_vortex" {
        return Some(Content::ManaVortex { days_left: 0 });
    }
    WELLS.iter().find(|(name, _)| *name == major).map(|&(_, percent)| Content::ManaWell { percent })
}

/// The name of a well in the game's files.
pub fn well_name(percent: i32) -> Option<&'static str> {
    WELLS.iter().find(|(_, p)| *p == percent).map(|(name, _)| *name)
}

/// What a well that gives `percent` has for a hero now (`379900`). All wells of a day count
/// together: after one of 35 percent, one of 50 gives only 15 more.
pub fn from_well(hero: &Hero, percent: i32) -> i32 {
    if hero.dead || hero.recharged >= percent {
        return 0;
    }
    let most = most_points(hero);
    ((percent - hero.recharged) * most / 100).min(most - hero.spell_points).max(0)
}

/// What a vortex has for a hero now: twice the points it can have by itself (`455f0`).
pub fn from_vortex(hero: &Hero) -> i32 {
    if hero.dead { 0 } else { (most_points(hero) * 2 - hero.spell_points).max(0) }
}

/// The slots of the heroes whom a well or a vortex gives something now.
pub fn drinkers(army: &Army, place: &Content) -> Vec<usize> {
    let gains = |slot: &usize| match (&army.slots[*slot], place) {
        (Some(Slot::Hero(hero)), Content::ManaWell { percent }) => from_well(hero, *percent) > 0,
        (Some(Slot::Hero(hero)), Content::ManaVortex { days_left: 0 }) => from_vortex(hero) > 0,
        _ => false,
    };
    (0..SLOTS).filter(gains).collect()
}

/// An army with a living hero has come. A well gives to everybody, a vortex to one of them.
pub(crate) fn visit(state: &mut GameState, army: ArmyId, object: ObjectId) -> VisitEvent {
    let (Some(members), Some(place)) = (state.army(army), state.object(object)) else { return VisitEvent::Nothing };
    let drinkers = drinkers(&members.army, &place.content);
    if drinkers.is_empty() {
        return VisitEvent::NothingMore;
    }
    let Content::ManaWell { percent } = place.content else { return VisitEvent::VortexChoice { object } };
    for &slot in &drinkers {
        let Some(hero) = hero_mut(state, army, slot) else { continue };
        let points = from_well(hero, percent);
        hero.spell_points += points;
        // Only what it really got counts, so a hero who was almost fresh can come back for the
        // rest later. It has some points at all, or there would be nothing to give.
        hero.recharged += points * 100 / most_points(hero);
    }
    VisitEvent::Recharged { heroes: drinkers }
}

/// The hero in a slot steps into the vortex. `false` if it has nothing for it now.
pub fn use_vortex(state: &mut GameState, army: ArmyId, object: ObjectId, slot: usize) -> bool {
    if !matches!(state.object(object).map(|o| &o.content), Some(Content::ManaVortex { days_left: 0 })) {
        return false;
    }
    let Some(hero) = hero_mut(state, army, slot) else { return false };
    let points = from_vortex(hero);
    if points == 0 {
        return false;
    }
    hero.spell_points += points;
    if let Some(Content::ManaVortex { days_left }) = state.object_mut(object).map(|o| &mut o.content) {
        *days_left = VORTEX_REST;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use h4_state::army::HeroBonuses;

    #[test]
    fn wells_of_a_day_count_together() {
        // no skills: only these forty points
        let mut hero = Hero { bonuses: HeroBonuses { spell_points: 40, ..Default::default() }, ..Hero::new(0, true) };
        let most = most_points(&hero);
        assert_eq!(from_well(&hero, 50), most / 2);
        hero.recharged = 35;
        assert_eq!(from_well(&hero, 50), 15 * most / 100);
        assert_eq!(from_well(&hero, 35), 0);
        // never more than there is room for
        hero.spell_points = most - 1;
        assert_eq!(from_well(&hero, 100), 1);
        assert_eq!(from_vortex(&hero), most + 1);
        hero.spell_points = most * 2;
        assert_eq!((from_well(&hero, 100), from_vortex(&hero)), (0, 0));
        hero.spell_points = 0;
        hero.dead = true;
        assert_eq!((from_well(&hero, 100), from_vortex(&hero)), (0, 0));
    }
}
