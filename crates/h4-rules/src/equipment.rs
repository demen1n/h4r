//! Putting artifacts on and taking them off, and who gets the ones that are found
//! (`decomp/artifacts.md`).
//!
//! A hero has fourteen places ([`crate::artifacts::SLOTS`], the first [`EQUIPMENT`]). What
//! goes where is the artifact's slot in `table.Artifacts`; besides the places it can be one
//! of the words after them: a ring has two places, a miscellaneous thing four, a weapon for
//! both hands needs both. Potions and scrolls aren't worn at all.

use h4_state::army::{Army, Hero, Slot, EQUIPMENT};

use crate::artifacts::ArtifactInfo;
use crate::hero_stats::keep_wounds;

const LEFT_RING: usize = 3;
const FIRST_MISC: usize = 4;
const LAST_MISC: usize = 7;
const RIGHT_RING: usize = 9;
const LEFT_HAND: usize = 10;
const RIGHT_HAND: usize = 13;
/// The slots of the table that aren't places.
const BOTH_HANDS: usize = 15;
const MISCELLANEOUS: usize = 18;
const RING: usize = 19;

/// Where an artifact can go, the place the game tries first in front. Empty for things that
/// aren't worn and for unknown artifacts.
pub fn places(artifact: usize, artifacts: &[ArtifactInfo]) -> Vec<usize> {
    match artifacts.get(artifact).map(|a| a.slot) {
        Some(place) if place < EQUIPMENT => vec![place],
        Some(BOTH_HANDS) => vec![RIGHT_HAND],
        Some(RING) => vec![RIGHT_RING, LEFT_RING],
        Some(MISCELLANEOUS) => (FIRST_MISC..=LAST_MISC).collect(),
        _ => Vec::new(),
    }
}

fn takes_both_hands(artifact: Option<usize>, artifacts: &[ArtifactInfo]) -> bool {
    artifact.and_then(|a| artifacts.get(a)).is_some_and(|a| a.slot == BOTH_HANDS)
}

/// Other places that have to be empty for `artifact` to be worn at `place`.
fn also_empty(hero: &Hero, artifact: usize, place: usize, artifacts: &[ArtifactInfo]) -> Option<usize> {
    if takes_both_hands(Some(artifact), artifacts) {
        Some(LEFT_HAND)
    } else if place == LEFT_HAND && takes_both_hands(hero.equipped[RIGHT_HAND], artifacts) {
        Some(RIGHT_HAND)
    } else {
        None
    }
}

/// The first free place for an artifact (`32a480`).
fn free_place(hero: &Hero, artifact: usize, artifacts: &[ArtifactInfo]) -> Option<usize> {
    let empty = |place: usize| hero.equipped[place].is_none();
    places(artifact, artifacts)
        .into_iter()
        .find(|&place| empty(place) && also_empty(hero, artifact, place, artifacts).is_none_or(empty))
}

/// A hero gets an artifact (`32a680`): it is worn at once if its place is free, otherwise it
/// goes into the backpack.
pub fn give(hero: &mut Hero, artifact: usize, artifacts: &[ArtifactInfo]) {
    match free_place(hero, artifact, artifacts) {
        Some(place) => keep_wounds(hero, |hero| hero.equipped[place] = Some(artifact)),
        None => hero.backpack.push(artifact),
    }
}

/// Put on the thing at `index` of the backpack. If there is no free place for it, it takes
/// the first one, and what was in its way goes into the backpack; that is our own rule, in
/// the game the player drags things with the mouse. False if it can't be worn.
pub fn put_on(hero: &mut Hero, index: usize, artifacts: &[ArtifactInfo]) -> bool {
    let Some(&artifact) = hero.backpack.get(index) else { return false };
    let place = free_place(hero, artifact, artifacts).or(places(artifact, artifacts).first().copied());
    let Some(place) = place else { return false };
    let other = also_empty(hero, artifact, place, artifacts);
    keep_wounds(hero, |hero| {
        hero.backpack.remove(index);
        let in_the_way = [Some(place), other].into_iter().flatten().filter_map(|p| hero.equipped[p].take());
        let in_the_way: Vec<usize> = in_the_way.collect();
        hero.backpack.extend(in_the_way);
        hero.equipped[place] = Some(artifact);
    });
    true
}

/// Take off what is worn at `place`, into the backpack. False if nothing is there.
pub fn take_off(hero: &mut Hero, place: usize) -> bool {
    let Some(artifact) = hero.equipped.get(place).copied().flatten() else { return false };
    keep_wounds(hero, |hero| {
        hero.equipped[place] = None;
        hero.backpack.push(artifact);
    });
    true
}

/// Everything a hero has, taken away from it.
pub fn strip(hero: &mut Hero) -> Vec<usize> {
    let mut things = std::mem::take(&mut hero.backpack);
    things.extend(hero.equipped.iter_mut().filter_map(Option::take));
    things
}

/// Everything that beaten heroes had (`3fd4c0`, `3fb4f0`) goes to the first living hero of the
/// winner, else to a dead one. Returns what that was. In the game the player picks from a window;
/// an army of creatures alone carries the things itself, ours leaves them where they are.
pub fn plunder(winner: &mut Army, beaten: &mut [Hero], artifacts: &[ArtifactInfo]) -> Vec<usize> {
    let heroes = || winner.slots.iter().enumerate().filter_map(|(i, s)| match s {
        Some(Slot::Hero(h)) => Some((i, h)),
        _ => None,
    });
    let taker = heroes().find(|(_, h)| !h.dead).or(heroes().next()).map(|(i, _)| i);
    let mut loot = Vec::new();
    if let Some(Some(Slot::Hero(taker))) = taker.map(|i| &mut winner.slots[i]) {
        for artifact in beaten.iter_mut().flat_map(strip) {
            give(taker, artifact, artifacts);
            loot.push(artifact);
        }
    }
    loot
}

/// The slot of the hero who picks up what an army finds (`23fa30`): the living one with the
/// most experience, the first of equals.
///
/// In the game creatures without a hero carry things too; ours leave them where they are.
pub fn finder(army: &Army) -> Option<usize> {
    let mut best: Option<(usize, u32)> = None;
    for (i, slot) in army.slots.iter().enumerate() {
        let Some(Slot::Hero(hero)) = slot else { continue };
        if !hero.dead && best.is_none_or(|(_, experience)| hero.experience > experience) {
            best = Some((i, hero.experience));
        }
    }
    best.map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Artifact n of the fixture has slot `SLOTS[n]`.
    fn table() -> Vec<ArtifactInfo> {
        (0..20).map(|slot| ArtifactInfo { level: 0, slot, allowed_by_default: true }).collect()
    }

    fn hero_with(things: &[usize]) -> Hero {
        let mut hero = Hero::new(0, true);
        for &thing in things {
            give(&mut hero, thing, &table());
        }
        hero
    }

    #[test]
    fn found_things_are_worn_if_there_is_room() {
        let hero = hero_with(&[RING, RING, RING, 1, 1, 17]);
        assert_eq!((hero.equipped[RIGHT_RING], hero.equipped[LEFT_RING], hero.equipped[1]), (Some(RING), Some(RING), Some(1)));
        // a third ring, other boots, and a potion
        assert_eq!(hero.backpack, [RING, 1, 17]);
    }

    #[test]
    fn a_big_weapon_needs_both_hands() {
        let hero = hero_with(&[LEFT_HAND, BOTH_HANDS]);
        assert_eq!((hero.equipped[LEFT_HAND], hero.equipped[RIGHT_HAND]), (Some(LEFT_HAND), None));
        let mut hero = hero_with(&[BOTH_HANDS, LEFT_HAND]);
        assert_eq!((hero.equipped[LEFT_HAND], hero.equipped[RIGHT_HAND]), (None, Some(BOTH_HANDS)));
        // putting the shield on takes the weapon off, and the other way round
        assert!(put_on(&mut hero, 0, &table()));
        assert_eq!((hero.equipped[LEFT_HAND], hero.equipped[RIGHT_HAND]), (Some(LEFT_HAND), None));
        assert!(put_on(&mut hero, 0, &table()));
        assert_eq!((hero.equipped[LEFT_HAND], hero.equipped[RIGHT_HAND]), (None, Some(BOTH_HANDS)));
        assert_eq!(hero.backpack, [LEFT_HAND]);
    }

    /// The exe's answers for the helm of power and the ring of health, `decomp/artifacts.md`.
    #[test]
    fn wounds_stay_when_things_change() {
        const HELM: usize = 85;
        const RING_OF_HEALTH: usize = 151;
        let mut table = vec![ArtifactInfo { level: 0, slot: RING, allowed_by_default: true }; RING_OF_HEALTH + 1];
        table[HELM].slot = 0;
        let full = |hero: &Hero| crate::hero_stats::stats_of_hero(hero).unwrap().hit_points;
        for (thing, place, with, without) in [(HELM, 0, 110, 110), (RING_OF_HEALTH, RIGHT_RING, 165, 110)] {
            for wounds in [1, 37, 109] {
                let mut hero = Hero::new(0, true);
                hero.level = 2;
                give(&mut hero, thing, &table);
                hero.wounds = wounds;
                assert_eq!(full(&hero), with);
                assert!(take_off(&mut hero, place));
                assert_eq!((full(&hero), hero.wounds), (without, wounds), "{thing} off");
                assert!(put_on(&mut hero, 0, &table));
                assert_eq!((full(&hero), hero.wounds), (with, wounds), "{thing} on");
            }
        }
        // more wounds than health without the ring: our own rule, one hit point is left
        let mut hero = Hero::new(0, true);
        hero.level = 2;
        give(&mut hero, RING_OF_HEALTH, &table);
        hero.wounds = 140;
        assert!(take_off(&mut hero, RIGHT_RING));
        assert_eq!(hero.wounds, 109);
    }

    #[test]
    fn a_new_thing_pushes_the_old_one_out() {
        let mut hero = hero_with(&[1, 1, 17]);
        assert!(put_on(&mut hero, 0, &table()));
        assert_eq!((hero.equipped[1], hero.backpack.clone()), (Some(1), vec![17, 1]));
        assert!(!put_on(&mut hero, 0, &table()), "a potion");
        assert!(take_off(&mut hero, 1));
        assert!(!take_off(&mut hero, 1));
        assert_eq!(strip(&mut hero), [17, 1, 1]);
    }
}
