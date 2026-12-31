//! What the special buildings of towns do (`decomp/special_buildings.md`): those that make a
//! visiting hero better for good, those that help all who come for a while, the mana vortex, the treasury, and those that work from
//! afar for all their owner has.

use h4_state::army::{ArmyId, BonusSource, MapArmy, Slot};
use h4_state::map::{Content, ObjectId};
use h4_state::town::Town;
use h4_state::{Color, GameState};

use crate::battle::outcome::raise_level;
use crate::bonuses;
use crate::magic;
use crate::tables::Tables;
use crate::towns::building::{
    ABBEY, ACADEMY, ARENA, GRAIL, GROVE, MAGIC_DAMPENER, MANA_VORTEX, NECROMANCY_AMPLIFIER, RAINBOW, STABLES, TRAINING_GROUNDS, TREASURY,
};
use crate::towns::{own_town, TownError};

/// Buildings that a hero gains from once in each town, in the order of the game (`496360`).
pub const TEACHERS: [usize; 4] = [GROVE, ARENA, ACADEMY, TRAINING_GROUNDS];

/// Buildings that give everybody who comes a bonus for a while, in the order of the game
/// (`495b30`).
pub const HELPERS: [(usize, BonusSource); 3] =
    [(STABLES, BonusSource::Stables), (ABBEY, BonusSource::Abbey), (RAINBOW, BonusSource::Rainbow)];

/// Days between two uses of a mana vortex (`49e390`).
const VORTEX_REST: u32 = 7;

/// What heroes got by coming to a town.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gift {
    /// These spells of its mage guild.
    Spells(Vec<u8>),
    /// The work of one of the [`TEACHERS`].
    Building(usize),
    /// A bonus for a while, from one of the [`HELPERS`]. It is for the whole army; the slot
    /// told with it is just the first that got it.
    Bonus(BonusSource),
}

/// Somebody has come to a town, or something new stands there: the heroes of these armies
/// learn in its guild and get what its [`TEACHERS`] give, and everybody gets the bonuses of
/// its [`HELPERS`] (`496360`, `4950b0`). Tells who got what: army, slot, gift.
pub fn welcome(state: &mut GameState, id: ObjectId, armies: &[ArmyId], tables: &Tables) -> Vec<(ArmyId, usize, Gift)> {
    let learned = magic::teach(state, id, armies, &tables.spells);
    let mut gifts: Vec<_> = learned.into_iter().map(|(army, slot, spells)| (army, slot, Gift::Spells(spells))).collect();
    let Some(Content::Town(town)) = state.object(id).map(|o| &o.content) else { return gifts };
    let built = town.built;
    for building in TEACHERS.into_iter().filter(|&b| built.contains(b)) {
        for &army in armies {
            let Some(members) = state.army_mut(army) else { continue };
            for (slot, member) in members.army.slots.iter_mut().enumerate() {
                let Some(Slot::Hero(hero)) = member else { continue };
                // `insert` says whether it is the first time
                if hero.dead || !hero.taught_in.insert((id, building)) {
                    continue;
                }
                match building {
                    GROVE => magic::raise_most_points(hero, 3),
                    ARENA => hero.bonuses.defense += 3,
                    TRAINING_GROUNDS => hero.bonuses.attack += 3,
                    _ => {
                        hero.experience = hero.experience.saturating_add(1000);
                        raise_level(hero);
                    }
                }
                gifts.push((army, slot, Gift::Building(building)));
            }
        }
    }
    for (_, source) in HELPERS.into_iter().filter(|&(b, _)| built.contains(b)) {
        for &army in armies {
            let slot = state.army_mut(army).and_then(|a| bonuses::from_town(a, source));
            gifts.extend(slot.map(|slot| (army, slot, Gift::Bonus(source))));
        }
    }
    gifts
}

/// The mana vortex gives a hero of the garrison or at the door twice the spell points it can
/// have by itself, then rests for a week (`4ba0c0`).
pub fn use_vortex(state: &mut GameState, id: ObjectId, army: ArmyId, slot: usize) -> Result<(), TownError> {
    let (town, color) = own_town(state, id)?;
    if !town.built.contains(MANA_VORTEX) {
        return Err(TownError::NoVortex);
    }
    if town.days_to_vortex > 0 {
        return Err(TownError::VortexRests);
    }
    if !guests(state, id, color).contains(&army) {
        return Err(TownError::NoSuchHero);
    }
    let member = state.army_mut(army).and_then(|a| a.army.slots.get_mut(slot));
    let Some(Some(Slot::Hero(hero))) = member else { return Err(TownError::NoSuchHero) };
    let points = magic::most_points(hero) * 2;
    if hero.dead || hero.spell_points >= points {
        return Err(TownError::NoSuchHero);
    }
    hero.spell_points = points;
    if let Some(Content::Town(town)) = state.object_mut(id).map(|o| &mut o.content) {
        town.days_to_vortex = VORTEX_REST;
    }
    Ok(())
}

/// The garrison of a town and the armies of `color` at its door.
pub fn guests(state: &GameState, id: ObjectId, color: Color) -> Vec<ArmyId> {
    let Some(object) = state.object(id) else { return Vec::new() };
    let here = |a: &&MapArmy| match a.garrison_of {
        Some(of) => of == id,
        None => a.owner == Some(color) && object.doors.iter().any(|d| d.outside == a.at),
    };
    let mut guests: Vec<&MapArmy> = state.armies.iter().filter(here).collect();
    guests.sort_by_key(|a| a.garrison_of.is_none()); // the garrison first
    guests.into_iter().map(|a| a.id).collect()
}

fn towns_of(state: &GameState, color: Color) -> impl Iterator<Item = &Town> {
    state.objects.iter().filter(move |o| o.owner == Some(color)).filter_map(|o| match &o.content {
        Content::Town(town) => Some(town),
        _ => None,
    })
}

fn count(state: &GameState, color: Color, building: usize) -> usize {
    towns_of(state, color).filter(|t| t.built.contains(building)).count()
}

/// Whether the player has the grail in a town of this type.
pub fn has_grail(state: &GameState, color: Color, town_type: usize) -> bool {
    towns_of(state, color).any(|t| t.town_type == town_type && t.built.contains(GRAIL))
}

/// What the player's towns add to necromancy, percent (`3e3070`).
pub fn necromancy_bonus(state: &GameState, color: Color) -> i32 {
    count(state, color, NECROMANCY_AMPLIFIER) as i32 * 10
}

/// The magic resistance that magic dampeners give the heroes of an army, percent: each stops
/// a tenth of what the others let through (`3e3020`). The garrison of a town that belongs to
/// nobody has only that town's own (`15ec0`).
pub fn dampening(state: &GameState, army: &MapArmy) -> i32 {
    let dampeners = match (army.owner, army.garrison_of.and_then(|id| state.object(id)).map(|o| &o.content)) {
        (Some(color), _) => count(state, color, MAGIC_DAMPENER),
        (None, Some(Content::Town(town))) => town.built.contains(MAGIC_DAMPENER).into(),
        _ => 0,
    };
    (0..dampeners).fold(0, |stopped, _| stopped + (100 - stopped) / 10)
}

/// What treasuries bring a day: together ten percent of the gold in a week, so a day's part
/// is the seventh root of 1.1 (`499b20`). The rest smaller than one gold, in 1/256, is kept
/// for the next day (`3e4160`).
pub fn pay_interest(state: &mut GameState) {
    let part = 1.1f64.powf(1. / 7.) - 1.;
    for i in 0..state.players.len() {
        let treasuries = count(state, state.players[i].color, TREASURY);
        let player = &mut state.players[i];
        let interest = ((f64::from(player.resources[0]) * 256. + f64::from(player.gold_fraction)) * part + 0.5) as i64;
        // Every treasury counts from the gold of the evening before.
        let fraction = i64::from(player.gold_fraction) + interest * treasuries as i64;
        let gold = i64::from(player.resources[0]) + fraction / 256;
        player.resources[0] = i32::try_from(gold).unwrap_or(i32::MAX);
        player.gold_fraction = (fraction % 256) as i32;
    }
}
