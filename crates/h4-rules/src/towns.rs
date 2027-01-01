//! Towns: what can be built, what it costs and needs, what a town earns, and hiring the
//! creatures that live in it. From the exe, see `decomp/economy.md`.
//!
//! Not modelled: sieges (the garrison fights in the open field), caravans, taverns, mage
//! guilds' spells and what the special buildings do.

use h4_formats::map_body::TownBuildings;
use h4_formats::table::Table;
use h4_state::army::{Army, ArmyId, Bonuses, MapArmy, Slot, Stack, SLOTS};
use h4_state::map::{Content, MapObject, ObjectId};
use h4_state::town::{BuildingSet, Town, DWELLINGS};
use h4_state::{Color, GameState, Resources};

use crate::armies::add_member;
use crate::artifact_effects::{self, Does};
use crate::magic;
use crate::movement::raw_movement;
use crate::random::GlobalRandom;
use crate::special_buildings;
use crate::tables::Tables;

/// Numbers of the game's enum of buildings (keywords at VA `0x97dcf8`) the rules ask about.
pub mod building {
    pub const VILLAGE_HALL: usize = 0;
    pub const TOWN_HALL: usize = 1;
    pub const CITY_HALL: usize = 2;
    pub const FORT: usize = 3;
    pub const CITADEL: usize = 4;
    pub const CASTLE: usize = 5;
    /// For heroes taken prisoner. Nobody builds it.
    pub const PRISON: usize = 8;
    pub const TAVERN: usize = 9;
    pub const GRAIL: usize = 11;
    /// The first of the eight dwellings, two for each creature level.
    pub const DWELLING: usize = 12;
    pub const MAGE_GUILD_1: usize = 20;
    /// They teach the spells of the two schools next to the town's own.
    pub const LIBRARIES: [usize; 2] = [25, 26];
    pub const STABLES: usize = 28;
    pub const ABBEY: usize = 29;
    pub const TREASURY: usize = 31;
    pub const NECROMANCY_AMPLIFIER: usize = 33;
    pub const ACADEMY: usize = 34;
    pub const TRAINING_GROUNDS: usize = 35;
    pub const MANA_VORTEX: usize = 36;
    pub const RAINBOW: usize = 38;
    pub const GROVE: usize = 39;
    pub const BREEDING_PIT: usize = 40;
    pub const MAGIC_DAMPENER: usize = 41;
    pub const ARENA: usize = 42;
}
use building::*;

/// Town types ([`crate::creatures::TOWN_TYPES`]) the rules treat specially.
const STRONGHOLD: usize = 5;

/// One building a town type may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Building {
    pub number: usize,
    /// Its name in `table.buildings`.
    pub keyword: &'static str,
    /// Every group must be satisfied, by any building of it.
    pub needs: &'static [&'static [usize]],
    /// Of two dwellings of one level only one can be built, from level 2 up.
    pub excludes: Option<usize>,
}

const fn b(number: usize, keyword: &'static str, needs: &'static [&'static [usize]], excludes: Option<usize>) -> Building {
    Building { number, keyword, needs, excludes }
}

/// What every town may build.
#[rustfmt::skip]
const COMMON: &[Building] = &[
    b(0, "village hall", &[], None),
    b(1, "town hall", &[&[0]], None),
    b(2, "city hall", &[&[1]], None),
    b(3, "fort", &[&[0]], None),
    b(4, "citadel", &[&[3]], None),
    b(5, "castle", &[&[4]], None),
    b(6, "shipyard", &[&[3]], None),
    b(7, "caravan", &[&[3]], None),
    b(9, "tavern", &[&[0]], None),
    b(10, "blacksmith", &[&[0]], None),
];

/// What each town type may build besides, in the order of `creatures::TOWN_TYPES`.
#[rustfmt::skip]
const OWN: [&[Building]; 6] = [
    &[ // haven
        b(12, "squire guild", &[&[3]], None),
        b(13, "archery range", &[&[3]], None),
        b(14, "guardhouse", &[&[3], &[9], &[12, 13]], Some(15)),
        b(15, "ballista works", &[&[3], &[13]], Some(14)),
        b(16, "barracks", &[&[3], &[10], &[14, 15]], Some(17)),
        b(17, "monastary", &[&[3], &[29], &[14, 15]], Some(16)),
        b(18, "knight chapter", &[&[3], &[28], &[10], &[16, 17]], Some(19)),
        b(19, "altar of light", &[&[3], &[27], &[16, 17]], Some(18)),
        b(20, "mage guild 1", &[&[0]], None),
        b(21, "mage guild 2", &[&[20]], None),
        b(22, "mage guild 3", &[&[21]], None),
        b(23, "mage guild 4", &[&[22]], None),
        b(24, "mage guild 5", &[&[23]], None),
        b(25, "nature library", &[&[20]], None),
        b(26, "order library", &[&[20]], None),
        b(27, "seminary", &[&[29]], None),
        b(28, "stables", &[&[0]], None),
        b(29, "abbey", &[&[3]], None),
    ],
    &[ // academy
        b(12, "dwarven mines", &[&[3]], None),
        b(13, "halfling burrow", &[&[3]], None),
        b(14, "golem factory", &[&[3], &[20], &[12, 13]], Some(15)),
        b(15, "mage tower", &[&[3], &[20], &[12, 13]], Some(14)),
        b(16, "golden pavilion", &[&[3], &[31], &[14, 15]], Some(17)),
        b(17, "altar of wishes", &[&[3], &[25], &[14, 15]], Some(16)),
        b(18, "dragon factory", &[&[3], &[10], &[30], &[16, 17]], Some(19)),
        b(19, "cloud castle", &[&[5], &[16, 17]], Some(18)),
        b(20, "mage guild 1", &[&[0]], None),
        b(21, "mage guild 2", &[&[20]], None),
        b(22, "mage guild 3", &[&[21]], None),
        b(23, "mage guild 4", &[&[22]], None),
        b(24, "mage guild 5", &[&[23]], None),
        b(25, "life library", &[&[20]], None),
        b(26, "death library", &[&[20]], None),
        b(30, "university", &[&[3]], None),
        b(31, "treasury", &[&[1], &[3]], None),
    ],
    &[ // necropolis
        b(12, "cemetery", &[&[3]], None),
        b(13, "torture chamber", &[&[3]], None),
        b(14, "barrow mound", &[&[3], &[32], &[12, 13]], Some(15)),
        b(15, "kennels", &[&[3], &[13]], Some(14)),
        b(16, "mansion", &[&[3], &[9], &[14, 15]], Some(17)),
        b(17, "spawn pit", &[&[3], &[20], &[14, 15]], Some(16)),
        b(18, "dragon graveyard", &[&[3], &[33], &[16, 17]], Some(19)),
        b(19, "temple of the damned", &[&[3], &[26], &[16, 17]], Some(18)),
        b(20, "mage guild 1", &[&[0]], None),
        b(21, "mage guild 2", &[&[20]], None),
        b(22, "mage guild 3", &[&[21]], None),
        b(23, "mage guild 4", &[&[22]], None),
        b(24, "mage guild 5", &[&[23]], None),
        b(25, "order library", &[&[20]], None),
        b(26, "chaos library", &[&[20]], None),
        b(32, "skeleton transformer", &[&[12]], None),
        b(33, "necromancy amplifier", &[&[3], &[20]], None),
    ],
    &[ // asylum
        b(12, "bandit gen", &[&[3]], None),
        b(13, "orc camp", &[&[3]], None),
        b(14, "statuary garden", &[&[3], &[20], &[12, 13]], Some(15)),
        b(15, "labyrinth", &[&[3], &[35], &[12, 13]], Some(14)),
        b(16, "nightmare", &[&[3], &[7], &[14, 15]], Some(17)),
        b(17, "lava tube", &[&[3], &[10], &[14, 15]], Some(16)),
        b(18, "hydra pond", &[&[3], &[26], &[16, 17]], Some(19)),
        b(19, "dragon cave", &[&[3], &[25], &[16, 17]], Some(18)),
        b(20, "mage guild 1", &[&[0]], None),
        b(21, "mage guild 2", &[&[20]], None),
        b(22, "mage guild 3", &[&[21]], None),
        b(23, "mage guild 4", &[&[22]], None),
        b(24, "mage guild 5", &[&[23]], None),
        b(25, "death library", &[&[20]], None),
        b(26, "nature library", &[&[20]], None),
        b(34, "academy", &[&[3]], None),
        b(35, "training grounds", &[&[3]], None),
        b(36, "mana vortex", &[&[21]], None),
    ],
    &[ // preserve
        b(12, "wolf den", &[&[3]], None),
        b(13, "fae trees", &[&[3]], None),
        b(14, "tiger den", &[&[3], &[39], &[12, 13]], Some(15)),
        b(15, "homestead", &[&[3], &[10], &[12, 13]], Some(14)),
        b(16, "griffin cliffs", &[&[3], &[4], &[14, 15]], Some(17)),
        b(17, "unicorn glade", &[&[3], &[38], &[14, 15]], Some(16)),
        b(18, "funeral pyre", &[&[3], &[37], &[16, 17]], Some(19)),
        b(19, "magic forest", &[&[3], &[25], &[16, 17]], Some(18)),
        b(20, "mage guild 1", &[&[0]], None),
        b(21, "mage guild 2", &[&[20]], None),
        b(22, "mage guild 3", &[&[21]], None),
        b(23, "mage guild 4", &[&[22]], None),
        b(24, "mage guild 5", &[&[23]], None),
        b(25, "chaos library", &[&[20]], None),
        b(26, "life library", &[&[20]], None),
        b(37, "creature portal", &[&[20], &[16, 17]], None),
        b(38, "rainbow", &[&[0]], None),
        b(39, "grove", &[&[0]], None),
    ],
    &[ // stronghold
        b(12, "berserker", &[&[3]], None),
        b(13, "centaur stables", &[&[3]], None),
        b(14, "nomad camp", &[&[3], &[7], &[12, 13]], Some(15)),
        b(15, "harpy nest", &[&[3], &[4], &[12, 13]], Some(14)),
        b(16, "ogre fort", &[&[3], &[9], &[14, 15]], Some(17)),
        b(17, "cyclops cave", &[&[3], &[35], &[14, 15]], Some(16)),
        b(18, "cliff nest", &[&[5], &[16, 17]], Some(19)),
        b(19, "behemoth crag", &[&[3], &[42], &[10], &[16, 17]], Some(18)),
        b(35, "training grounds", &[&[0]], None),
        b(40, "breeding pit", &[&[16, 17]], None),
        b(41, "magic dampener", &[&[3]], None),
        b(42, "arena", &[&[3]], None),
    ],
];

/// Who lives in dwellings 12..=19 of each town type (VA `0x9853d0`).
#[rustfmt::skip]
const RESIDENTS: [[usize; DWELLINGS]; 6] = [
    [54, 11, 49, 2, 12, 40, 10, 1],  // squire, crossbowman, pikeman, ballista, crusader, monk, champion, archangel
    [17, 29, 27, 35, 42, 24, 16, 57], // dwarf, halfling, gold golem, mage, naga, genie, dragon golem, titan
    [53, 33, 25, 9, 61, 14, 7, 15],  // skeleton, imp, ghost, cerberus, vampire, venom spawn, bone dragon, devil
    [3, 46, 37, 39, 43, 19, 31, 6],  // bandit, orc, medusa, minotaur, nightmare, efreet, hydra, black dragon
    [64, 55, 63, 20, 28, 60, 48, 21], // wolf, sprite, tiger, elf, griffin, unicorn, phoenix, faerie dragon
    [26, 8, 44, 30, 45, 13, 56, 4],  // berserker, centaur, nomad, harpy, ogre mage, cyclops, thunderbird, behemoth
];

/// A creature is this many units of [`Town::population`], so that a day's share of a weekly
/// growth, with bonuses in percent, is a whole number.
pub const POPULATION_UNIT: i32 = 700;

/// The buildings a town of this type may have.
pub fn buildings(town_type: usize) -> impl Iterator<Item = &'static Building> {
    COMMON.iter().chain(OWN.get(town_type).copied().unwrap_or_default())
}

pub fn building(town_type: usize, number: usize) -> Option<&'static Building> {
    buildings(town_type).find(|b| b.number == number)
}

/// Who can be hired from dwelling `index` (0..8).
pub fn resident(town_type: usize, index: usize) -> Option<usize> {
    RESIDENTS.get(town_type)?.get(index).copied()
}

/// Prices and names from `table.buildings`.
#[derive(Debug, Clone, Default)]
pub struct BuildingTable {
    /// By town type, by building number.
    rows: Vec<Vec<Option<BuildingInfo>>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildingInfo {
    pub name: String,
    pub help: String,
    pub cost: Resources,
}

impl BuildingTable {
    /// The table has a section for each town type, with its name alone in the second column.
    pub fn from_table(table: &Table) -> Result<BuildingTable, String> {
        const SECTIONS: [&str; 6] = ["life town", "order", "death", "chaos", "nature", "might"];
        let numbers = crate::tables::PriceColumns::of(table, "table.buildings")?;
        let column = |title: &str| table.column(title).ok_or(format!("table.buildings has no column {title:?}"));
        let (name, help) = (column("Building Name")?, column("Help Text")?);
        let mut rows = vec![vec![None; 43]; SECTIONS.len()];
        let mut town = None;
        for row in &table.rows {
            let cell = |c: usize| row.get(c).map_or("", |s| s.trim());
            if cell(0).is_empty() {
                let title = cell(name).to_lowercase();
                town = SECTIONS.iter().position(|s| *s == title).or(town);
                continue;
            }
            let Some(town) = town else { continue };
            let keyword = cell(0);
            let number = match keyword {
                // these two nobody builds, but they stand in towns and have a name
                "prison" => PRISON,
                "grail" => GRAIL,
                _ => match buildings(town).find(|b| b.keyword.eq_ignore_ascii_case(keyword)) {
                    Some(b) => b.number,
                    None => continue,
                },
            };
            rows[town][number] =
                Some(BuildingInfo { name: cell(name).to_string(), help: cell(help).to_string(), cost: numbers.read(row)? });
        }
        for (town, known) in rows.iter().enumerate() {
            if let Some(missing) = buildings(town).find(|b| known[b.number].is_none()) {
                return Err(format!("table.buildings has no {:?} for {}", missing.keyword, SECTIONS[town]));
            }
        }
        Ok(BuildingTable { rows })
    }

    pub fn info(&self, town_type: usize, number: usize) -> Option<&BuildingInfo> {
        self.rows.get(town_type)?.get(number)?.as_ref()
    }
}

/// A town as the map describes it, on day 1, and the garrison it gets if the map leaves its
/// buildings to the game (`49a670`, `49a710`).
pub fn new_town(
    name: String,
    town_type: usize,
    stored: Option<TownBuildings>,
    owned: bool,
    tables: &Tables,
    rng: &mut GlobalRandom,
) -> (Town, Army) {
    let mut town = Town {
        name,
        town_type,
        built: BuildingSet::of(&[VILLAGE_HALL]),
        forbidden: BuildingSet::default(),
        built_today: false,
        days_to_hero: 0,
        days_to_vortex: 0,
        population: [0; DWELLINGS],
        guild: Vec::new(),
    };
    let mut garrison = Army::default();
    match stored {
        Some(TownBuildings::Listed { built, allowed }) => {
            // the lists don't mention the village hall, which every town has
            town.built = BuildingSet(built | 1 << VILLAGE_HALL);
            town.forbidden = BuildingSet(!(allowed | built | 1 << VILLAGE_HALL) & ((1 << 43) - 1));
        }
        Some(TownBuildings::Default { fort }) => default_town(&mut town, &mut garrison, fort, owned, tables, rng),
        None => default_town(&mut town, &mut garrison, true, owned, tables, rng),
    }
    for index in 0..DWELLINGS {
        if town.built.contains(DWELLING + index) {
            town.population[index] = weekly_growth(town_type, index, tables) * POPULATION_UNIT;
        }
    }
    (town, garrison)
}

fn default_town(town: &mut Town, garrison: &mut Army, fort: bool, owned: bool, tables: &Tables, rng: &mut GlobalRandom) {
    if fort {
        town.built.insert(FORT);
        town.built.insert(DWELLING);
        town.built.insert(DWELLING + 1);
        if owned && town.town_type != STRONGHOLD {
            town.built.insert(MAGE_GUILD_1);
        }
    } else {
        town.built.insert(DWELLING + (rng.next() & 1) as usize);
    }
    if owned {
        town.built.insert(TAVERN);
    }
    // the garrison: a week's growth of some of the first dwellings, built or not
    let either = |rng: &mut GlobalRandom| (rng.next() & 1) as usize;
    let dwellings = match (fort, owned) {
        (false, true) => vec![either(rng)],
        (false, false) | (true, true) => vec![0, 1],
        (true, false) => vec![2 + either(rng), 0, 1],
    };
    for index in dwellings {
        if let Some(creature) = resident(town.town_type, index) {
            recruit(garrison, creature, weekly_growth(town.town_type, index, tables));
        }
    }
}

fn weekly_growth(town_type: usize, index: usize, tables: &Tables) -> i32 {
    resident(town_type, index).and_then(|c| tables.creatures.get(c)).map_or(0, |c| c.weekly_growth)
}

/// Gold a town brings its owner every day (`49a470`).
pub fn income(town: &Town) -> i32 {
    let hall = if town.built.contains(CITY_HALL) {
        1000
    } else if town.built.contains(TOWN_HALL) {
        750
    } else {
        500
    };
    hall + if town.built.contains(GRAIL) { 3000 } else { 0 }
}

/// By how many percent more creatures come to the dwellings of a town (`4984d0`). The bonus
/// of a hero with Nobility isn't there yet.
fn growth_bonus(state: &GameState, id: ObjectId) -> i32 {
    let Some(object) = state.object(id) else { return 0 };
    let Content::Town(town) = &object.content else { return 0 };
    let pit = if town.built.contains(BREEDING_PIT) { 50 } else { 0 };
    // the grail of Might helps the other towns of its owner too
    let might_grail = || object.owner.is_some_and(|color| special_buildings::has_grail(state, color, STRONGHOLD));
    if town.town_type == STRONGHOLD && town.built.contains(GRAIL) {
        pit + 100
    } else if might_grail() {
        pit + 25
    } else {
        pit
    }
}

/// How many creatures a week come to a dwelling of a town, to tell the player.
pub fn recruits_a_week(state: &GameState, id: ObjectId, index: usize, tables: &Tables) -> i32 {
    let Some(Content::Town(town)) = state.object(id).map(|o| &o.content) else { return 0 };
    // rounded as the game does for its text (`4b7b70`)
    ((100 + growth_bonus(state, id)) * weekly_growth(town.town_type, index, tables) + 50) / 100
}

/// A new day in a town with an owner (`499b20`): something may be built again, and the
/// dwellings fill up. In a town of nobody (`499c10`) part of the people join the garrison.
pub fn new_day(state: &mut GameState, id: ObjectId, tables: &Tables) {
    let garrison = state.garrison(id).map(|a| a.id);
    let owned = state.object(id).is_some_and(|o| o.owner.is_some());
    let bonus = growth_bonus(state, id);
    let Some(object) = state.object_mut(id) else { return };
    let Content::Town(town) = &mut object.content else { return };
    town.built_today = false;
    town.days_to_hero = town.days_to_hero.saturating_sub(1);
    town.days_to_vortex = town.days_to_vortex.saturating_sub(1);
    for index in 0..DWELLINGS {
        if town.built.contains(DWELLING + index) {
            let growth = weekly_growth(town.town_type, index, tables);
            town.population[index] += (100 + bonus) * growth * (POPULATION_UNIT / 100) / 7;
        }
    }
    if owned {
        return;
    }
    let mut town = town.clone();
    let mut army = garrison.and_then(|g| state.army(g)).map(|a| a.army.clone()).unwrap_or_default();
    for index in 0..DWELLINGS {
        let Some(creature) = resident(town.town_type, index) else { continue };
        let there: i32 = army.stacks().filter(|s| s.creature == creature).map(|s| s.count).sum();
        let available = town.population[index] / POPULATION_UNIT;
        let joining = ((available * 2 - there) / 3).clamp(0, available);
        if joining > 0 && recruit(&mut army, creature, joining) {
            town.population[index] -= joining * POPULATION_UNIT;
        }
    }
    if let Some(Content::Town(t)) = state.object_mut(id).map(|o| &mut o.content) {
        *t = town;
    }
    set_garrison(state, id, army);
}

/// Every new day a town heals the heroes of its garrison and of the friendly armies that stand
/// next to its entrance, and brings the dead ones back, for nothing (`499f10`, `49a380`). With a
/// mage guild they get their spell points back too.
/// Tells who came back: the army and the slot.
pub fn heal_heroes(state: &mut GameState, id: ObjectId) -> Vec<(ArmyId, usize)> {
    let Some(object) = state.object(id) else { return Vec::new() };
    if !matches!(object.content, Content::Town(_)) {
        return Vec::new();
    }
    let team = |color: Option<Color>| color.and_then(|c| state.player(c)).map(|p| p.team);
    let friends = team(object.owner);
    let next_to_it = |army: &MapArmy| {
        object.doors.iter().any(|d| {
            let (rows, cols) = (army.at.row - d.inside.row, army.at.col - d.inside.col);
            army.at.level == d.inside.level && rows.abs() <= 1 && cols.abs() <= 1
        })
    };
    let healed: Vec<ArmyId> = state
        .armies
        .iter()
        .filter(|a| match a.garrison_of {
            Some(of) => of == id,
            None => friends.is_some() && team(a.owner) == friends && next_to_it(a),
        })
        .map(|a| a.id)
        .collect();
    let Content::Town(town) = object.content.clone() else { return Vec::new() };
    let order_grail = magic::has_order_grail(state, id);
    let mut back = Vec::new();
    for army in healed {
        let slots = state.army_mut(army).map(|a| a.army.slots.iter_mut().enumerate());
        for (slot, member) in slots.into_iter().flatten() {
            let Some(Slot::Hero(hero)) = member else { continue };
            hero.wounds = 0;
            magic::night_in_town(&town, order_grail, hero);
            if hero.dead {
                hero.dead = false;
                back.push((army, slot));
            }
        }
    }
    back
}

/// Creatures that join an army whose movement doesn't matter now.
fn recruit(army: &mut Army, creature: usize, count: i32) -> bool {
    add_member(army, &mut [0.; SLOTS], Slot::Creatures(Stack { creature, count }), 0., &Bonuses::default())
}

/// Put `army` into the object as its garrison, in place of the one it has.
pub fn set_garrison(state: &mut GameState, id: ObjectId, army: Army) {
    match state.garrison(id).map(|a| a.id) {
        Some(old) if army.is_empty() => {
            state.remove_army(old);
        }
        Some(old) => {
            if let Some(a) = state.army_mut(old) {
                a.army = army;
            }
        }
        None if army.is_empty() => {}
        None => {
            state.add_garrison(id, army);
        }
    }
}

/// Why an order to a town can't be carried out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TownError {
    /// The object isn't a town of the player whose turn it is.
    NotYourTown,
    /// Not a building of this town type, or the map forbids it.
    NotAllowed,
    AlreadyBuilt,
    /// Something was built here today.
    BuiltToday,
    /// Buildings are missing, or the other dwelling of the level stands.
    Requirements,
    TooExpensive,
    /// Fewer creatures live there.
    NotEnoughCreatures,
    /// The garrison has no slot left.
    NoRoom,
    NoTavern,
    NoVortex,
    /// The mana vortex was used less than a week ago.
    VortexRests,
    /// A hero was hired here less than a week ago.
    HeroNotYet,
    /// Heroes of this class don't come to this town, there is no such one, or the vortex can't
    /// help this one.
    NoSuchHero,
}

impl std::fmt::Display for TownError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            TownError::NotYourTown => "not your town",
            TownError::NotAllowed => "it can't be built here",
            TownError::AlreadyBuilt => "already built",
            TownError::BuiltToday => "something was already built today",
            TownError::Requirements => "other buildings are needed first",
            TownError::TooExpensive => "not enough resources",
            TownError::NotEnoughCreatures => "not so many creatures to hire",
            TownError::NoRoom => "no room in the garrison",
            TownError::NoTavern => "there is no tavern",
            TownError::NoVortex => "there is no mana vortex",
            TownError::VortexRests => "the mana vortex needs a week to recover",
            TownError::HeroNotYet => "no new hero has come to the tavern yet",
            TownError::NoSuchHero => "no such hero here",
        })
    }
}

/// The town of the player whose turn it is, and their color.
pub(crate) fn own_town(state: &GameState, id: ObjectId) -> Result<(&Town, Color), TownError> {
    let color = state.players.get(state.current_player).map(|p| p.color);
    match state.object(id) {
        Some(MapObject { owner: Some(owner), content: Content::Town(town), .. }) if Some(*owner) == color => {
            Ok((town, *owner))
        }
        _ => Err(TownError::NotYourTown),
    }
}

/// Whether the buildings that stand allow `number` (the requirement objects of `493670`).
pub fn requirements_met(town: &Town, number: usize) -> bool {
    building(town.town_type, number).is_some_and(|b| {
        b.needs.iter().all(|any| any.iter().any(|&n| town.built.contains(n)))
            && !b.excludes.is_some_and(|n| town.built.contains(n))
    })
}

/// What keeps a town from building `number` now (`494250`), prices aside.
pub fn can_build(town: &Town, number: usize) -> Result<(), TownError> {
    if town.built.contains(number) {
        Err(TownError::AlreadyBuilt)
    } else if building(town.town_type, number).is_none() || town.forbidden.contains(number) {
        Err(TownError::NotAllowed)
    } else if !requirements_met(town, number) {
        Err(TownError::Requirements)
    } else if town.built_today {
        Err(TownError::BuiltToday)
    } else {
        Ok(())
    }
}

/// Build something in a town of the current player and pay for it.
pub fn build(state: &mut GameState, id: ObjectId, number: usize, tables: &Tables) -> Result<(), TownError> {
    let (town, color) = own_town(state, id)?;
    can_build(town, number)?;
    let town_type = town.town_type;
    let cost = tables.buildings.info(town_type, number).ok_or(TownError::NotAllowed)?.cost;
    pay(state, color, &cost)?;
    if let Some(Content::Town(town)) = state.object_mut(id).map(|o| &mut o.content) {
        town.built.insert(number);
        town.built_today = true;
        if (DWELLING..DWELLING + DWELLINGS).contains(&number) {
            // half a week's creatures move in at once (`494430`)
            let index = number - DWELLING;
            town.population[index] = (weekly_growth(town_type, index, tables) + 1) * POPULATION_UNIT / 2;
        }
    }
    // whatever is new, the heroes of the garrison try it at once
    let garrison: Vec<ArmyId> = state.garrison(id).map(|a| a.id).into_iter().collect();
    special_buildings::welcome(state, id, &garrison, tables);
    Ok(())
}

/// How many creatures can be hired from a dwelling of the town.
pub fn available(town: &Town, index: usize) -> i32 {
    if town.built.contains(DWELLING + index) {
        town.population.get(index).map_or(0, |p| p / POPULATION_UNIT)
    } else {
        0
    }
}

/// What a creature costs in a town or dwelling. An artifact of a hero in the garrison or at
/// the door makes it cheaper: only the gold, and only the best one counts (`2417f0`, `865f0`).
pub fn hire_price(state: &GameState, id: ObjectId, creature: usize, tables: &Tables) -> Resources {
    let mut price = tables.creature_cost(creature);
    let Some(object) = state.object(id) else { return price };
    let here = |army: &&MapArmy| match army.garrison_of {
        Some(of) => of == id,
        None => army.owner == object.owner && object.doors.iter().any(|d| d.outside == army.at),
    };
    let discounts = state.armies.iter().filter(here).flat_map(|a| a.army.heroes()).map(|hero| {
        artifact_effects::sum(hero, |does| match does {
            Does::Discount(percent) => Some(percent),
            _ => None,
        })
    });
    let percent = discounts.max().unwrap_or(0).clamp(0, 100);
    price[0] = ((100 - percent) * price[0] + 50) / 100;
    price
}

/// Hire `count` creatures from a dwelling into the garrison (`494630`).
pub fn hire(state: &mut GameState, id: ObjectId, index: usize, count: i32, tables: &Tables) -> Result<(), TownError> {
    let (town, color) = own_town(state, id)?;
    if count <= 0 || count > available(town, index) {
        return Err(TownError::NotEnoughCreatures);
    }
    let creature = resident(town.town_type, index).ok_or(TownError::NotEnoughCreatures)?;
    let garrison = state.garrison(id);
    let (mut army, mut movement) = garrison.map(|a| (a.army.clone(), a.movement_left)).unwrap_or_default();
    if !add_hired(&mut army, &mut movement, creature, count, tables) {
        return Err(TownError::NoRoom);
    }
    let cost = hire_price(state, id, creature, tables).map(|c| c * count);
    pay(state, color, &cost)?;
    set_garrison(state, id, army);
    if let Some(garrison) = state.garrison(id).map(|a| a.id).and_then(|id| state.army_mut(id)) {
        garrison.movement_left = movement;
    }
    if let Some(Content::Town(town)) = state.object_mut(id).map(|o| &mut o.content) {
        town.population[index] -= count * POPULATION_UNIT;
    }
    Ok(())
}

/// Whether hired creatures would find a place in an army or a garrison (`4b12e0`). `None`:
/// nobody is there yet.
pub fn has_room(army: Option<&MapArmy>, creature: usize, tables: &Tables) -> bool {
    let (mut members, mut movement) = army.map(|a| (a.army.clone(), a.movement_left)).unwrap_or_default();
    add_hired(&mut members, &mut movement, creature, 1, tables)
}

/// Hire all that the garrison has room for and the money is enough for, from the best dwelling
/// to the simplest (`1c6910`). Tells how many came from each dwelling, or why nobody did.
pub fn hire_most(state: &mut GameState, id: ObjectId, tables: &Tables) -> Result<[i32; DWELLINGS], TownError> {
    let mut hired = [0; DWELLINGS];
    let mut reason = TownError::NotEnoughCreatures;
    for index in (0..DWELLINGS).rev() {
        let (town, color) = own_town(state, id)?;
        let there = available(town, index);
        let Some(creature) = resident(town.town_type, index).filter(|_| there > 0) else { continue };
        if !has_room(state.garrison(id), creature, tables) {
            if reason == TownError::NotEnoughCreatures {
                reason = TownError::NoRoom;
            }
            continue;
        }
        let funds = state.player(color).map_or([0; 7], |p| p.resources);
        let count = affordable(&funds, &hire_price(state, id, creature, tables), there);
        if count > 0 {
            hire(state, id, index, count, tables)?;
            hired[index] = count;
        } else {
            reason = TownError::TooExpensive;
        }
    }
    if hired == [0; DWELLINGS] { Err(reason) } else { Ok(hired) }
}

/// Hired creatures are rested: they can walk the same day (the exe gives them the start of a
/// day, `494827`).
pub(crate) fn add_hired(army: &mut Army, movement: &mut [f32; SLOTS], creature: usize, count: i32, tables: &Tables) -> bool {
    let hired = Slot::Creatures(Stack { creature, count });
    let full = raw_movement(&hired, &tables.creatures) as f32;
    add_member(army, movement, hired, full, &Bonuses::default())
}

/// How many of `count` things at `cost` each the player can pay for.
pub fn affordable(funds: &Resources, cost: &Resources, count: i32) -> i32 {
    funds.iter().zip(cost).filter(|(_, &c)| c > 0).map(|(&f, &c)| f / c).fold(count, i32::min).max(0)
}

/// Take `cost` from a player, or nothing if they don't have it all.
pub fn pay(state: &mut GameState, color: Color, cost: &Resources) -> Result<(), TownError> {
    let player = state.player_mut(color).ok_or(TownError::NotYourTown)?;
    if affordable(&player.resources, cost, 1) < 1 {
        return Err(TownError::TooExpensive);
    }
    player.resources.iter_mut().zip(cost).for_each(|(have, c)| *have -= c);
    Ok(())
}
