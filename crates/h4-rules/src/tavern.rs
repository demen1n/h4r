//! The tavern of a town: a new hero for the garrison, one in seven days (`decomp/tavern.md`).

use h4_state::army::{Bonuses, Hero, Slot};
use h4_state::map::{Content, ObjectId};
use h4_state::town::Town;
use h4_state::{GameState, Resources};

use crate::armies::add_member;
use crate::creatures::TOWN_TYPES;
use crate::hero_stats::starting_skills;
use crate::heroes::BASE_CLASSES;
use crate::magic;
use crate::movement::raw_movement;
use crate::random::GlobalRandom;
use crate::skills::prepare_map_hero;
use crate::special_buildings;
use crate::standard_heroes::{ChosenHero, Roster};
use crate::tables::Tables;
use crate::towns::{building::TAVERN, own_town, pay, set_garrison, TownError};

/// Days until the next hero after one was hired.
const DAYS_BETWEEN_HEROES: u32 = 7;

const STRONGHOLD: usize = TOWN_TYPES.len() - 1;

/// What a hero of a base class costs in gold in a town, or `None` if the class doesn't come
/// there (`337170`): heroes of the town's own alignment, and dearer ones of the two next to
/// it. To a stronghold all warriors come, but no spellcasters.
pub fn price(town_type: usize, class: usize) -> Option<i32> {
    let class = BASE_CLASSES.get(class)?;
    if town_type == class.alignment {
        return Some(1500);
    }
    if town_type == STRONGHOLD {
        return (!class.spellcaster).then_some(2500);
    }
    if class.alignment == STRONGHOLD {
        return None;
    }
    let distance = (town_type + STRONGHOLD - class.alignment) % STRONGHOLD;
    matches!(distance, 1 | 4).then_some(2000)
}

/// Who of a class and gender can be hired now: those who came to the map the least.
pub fn candidates(state: &GameState, class: usize, male: bool, tables: &Tables) -> Vec<ChosenHero> {
    Roster::resume(&tables.heroes, state.heroes_used.clone()).candidates(class, male)
}

/// Whether the tavern has a hero today, prices aside.
pub fn is_open(town: &Town) -> Result<(), TownError> {
    if !town.built.contains(TAVERN) {
        Err(TownError::NoTavern)
    } else if town.days_to_hero > 0 {
        Err(TownError::HeroNotYet)
    } else {
        Ok(())
    }
}

/// Hire one of the [`candidates`] into the garrison of a town of the current player
/// (`4b5920`). The hero has the starting skills of its class, can walk the same day and
/// learns what the town's mage guild teaches. Tells its slot in the garrison.
pub fn hire(
    state: &mut GameState,
    id: ObjectId,
    (class, male, index): (usize, bool, usize),
    tables: &Tables,
    rng: &mut GlobalRandom,
) -> Result<usize, TownError> {
    let (town, color) = own_town(state, id)?;
    is_open(town)?;
    let gold = price(town.town_type, class).ok_or(TownError::NoSuchHero)?;
    let garrison = state.garrison(id);
    let (mut army, mut movement) = garrison.map(|a| (a.army.clone(), a.movement_left)).unwrap_or_default();
    let slot = army.slots.iter().position(Option::is_none).ok_or(TownError::NoRoom)?;
    let mut roster = Roster::resume(&tables.heroes, state.heroes_used.clone());
    let chosen = roster.choose(class, male, index).ok_or(TownError::NoSuchHero)?;

    let mut cost = Resources::default();
    cost[0] = gold;
    pay(state, color, &cost)?;
    state.heroes_used = roster.into_used();
    let mut hero = Hero {
        name: chosen.name,
        portrait: chosen.portrait.and_then(|p| p.try_into().ok()).unwrap_or(-1),
        skills: starting_skills(class),
        ..Hero::new(class, male)
    };
    prepare_map_hero(&mut hero, state.allowed_skills, &tables.skills, rng);
    let hero = Slot::Hero(hero);
    let rested = raw_movement(&hero, &tables.creatures) as f32;
    add_member(&mut army, &mut movement, hero, rested, &Bonuses::default());
    set_garrison(state, id, army);
    let garrison = state.garrison(id).map(|a| a.id);
    if let Some(garrison) = garrison.and_then(|id| state.army_mut(id)) {
        garrison.movement_left = movement;
    }
    if let Some(Content::Town(town)) = state.object_mut(id).map(|o| &mut o.content) {
        town.days_to_hero = DAYS_BETWEEN_HEROES;
    }
    let pupils = magic::pupils(state, id, None);
    special_buildings::welcome(state, id, &pupils, tables);
    Ok(slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_comes_to_which_town() {
        let prices = |town: usize| -> Vec<i32> { (0..BASE_CLASSES.len()).map(|c| price(town, c).unwrap_or(0)).collect() };
        // knight, priest, lord, mage, death knight, necromancer, thief, sorcerer, archer, druid, barbarian
        assert_eq!(prices(0), [1500, 1500, 2000, 2000, 0, 0, 0, 0, 2000, 2000, 0], "haven");
        assert_eq!(prices(3), [0, 0, 0, 0, 2000, 2000, 1500, 1500, 2000, 2000, 0], "asylum");
        assert_eq!(prices(5), [2500, 0, 2500, 0, 2500, 0, 2500, 0, 2500, 0, 1500], "stronghold");
    }
}
