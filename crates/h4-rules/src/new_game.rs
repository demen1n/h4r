//! Starting a game: the state of a `.h4c` map on day 1.
//!
//! The map file is read by `h4_formats::map`, what its random objects become is decided by
//! [`crate::placement`]; here both are put together into a [`GameState`]: the ground with
//! what blocks it, the objects, the armies and the players.

use std::collections::BTreeMap;

use h4_formats::adv_object::{ObjectModel, TriggerEdges};
use h4_formats::map::MapFile;
use h4_formats::map_army::{self, Stack as MapStack};
use h4_formats::map_body::{ObjectKind, Placed};
use h4_state::army::{Army, BonusSource, Errand, Hero, HeroBonuses, Patrol, Slot, Stack, SLOTS};
use h4_state::map::{terrain, AdventureMap, Content, Door, Gem, MapObject, ObjectId, Tile};
use h4_state::ship::{Aboard, EmptyShip, HULLS};
use h4_state::{Color, GameState, Player, Pos, Resources};

use crate::academies;
use crate::banks;
use crate::battle::rewards::experience_for_level;
use crate::bonuses;
use crate::creatures::{KEYWORDS, TOWN_TYPES};
use crate::objects::STOCK_UNIT;
use crate::magic::GuildDraw;
use crate::mana;
use crate::passages;
use crate::placement::{ArmyPlacement, Placement, Placements, MERMAID, SEA_MONSTER};
use crate::random::GlobalRandom;
use crate::skills;
use crate::spells::SCHOOLS;
use crate::ships;
use crate::tables::Tables;
use crate::teachers;
use crate::timed_events;
use crate::towns;
use crate::vision;
use crate::water::is_water;

/// Which cells of an object model can't be walked through, as `ObjectModel` stores them
/// (`h4_formats::adv_object`): `width` × `height` flags, index `y * width + x`.
#[derive(Debug, Clone)]
pub struct Footprint {
    pub width: i32,
    pub height: i32,
    pub impassable: Vec<bool>,
    pub trigger_edges: TriggerEdges,
}

impl Footprint {
    pub fn of(model: &ObjectModel) -> Footprint {
        Footprint {
            width: i32::from(model.width),
            height: i32::from(model.height),
            impassable: model.impassable.clone(),
            trigger_edges: model.trigger_edges.clone(),
        }
    }

    /// The doors of an object whose first cell is at `at`: a step across a marked edge into a
    /// cell of the object. A diagonal step into the cell counts if it passes a corner of such
    /// an edge (our reading; the exe's rule for diagonals isn't found).
    pub fn doors(&self, at: Pos) -> Vec<Door> {
        let (w, h) = (self.width, self.height);
        let marked = |edges: &[bool], i: i32| edges.get(i as usize).copied().unwrap_or(false);
        let mut doors = Vec::new();
        for (inside, x, y) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| (self.tile(at, x, y), x, y)) {
            let edges = &self.trigger_edges;
            // the four sides of the cell, as steps from it to the outside
            let sides = [
                ((0, -1), marked(&edges.across_y, x + w * y)),
                ((0, 1), marked(&edges.across_y, x + w * (y + 1))),
                ((-1, 0), marked(&edges.across_x, y + h * x)),
                ((1, 0), marked(&edges.across_x, y + h * (x + 1))),
            ];
            let open = |dx: i32, dy: i32| sides.iter().any(|&(side, marked)| marked && side == (dx, dy));
            for (dx, dy) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (dx, dy))) {
                if (dx, dy) != (0, 0) && (open(dx, 0) || open(0, dy)) {
                    doors.push(Door { outside: self.tile(at, x + dx, y + dy), inside });
                }
            }
        }
        doors
    }

    fn tile(&self, at: Pos, x: i32, y: i32) -> Pos {
        Pos { level: at.level, row: at.row + x, col: at.col + y }
    }

    /// The tiles covered when the first cell is at `at`, each with whether it blocks.
    /// The model's x runs along our rows and y along our columns (checked against the
    /// art in `h4-game`, `H4_FOOTPRINTS=1`).
    pub fn cells(&self, at: Pos) -> impl Iterator<Item = (Pos, bool)> + '_ {
        (0..self.height).flat_map(move |y| {
            (0..self.width).map(move |x| {
                let blocked = self.impassable.get((y * self.width + x) as usize).copied().unwrap_or(false);
                (self.tile(at, x, y), blocked)
            })
        })
    }
}

/// Maps store 6 for "no owner".
fn owner(color: u8) -> Option<Color> {
    (color < 6).then_some(color)
}

/// Why a map can't be played.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewGameError {
    /// The events and objects of the file couldn't be read. Its ground may still be there to
    /// look at, but a world without towns and armies is not the map's game.
    UnreadObjects(String),
}

impl std::fmt::Display for NewGameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NewGameError::UnreadObjects(why) => write!(f, "the objects of the map could not be read: {why}"),
        }
    }
}

impl std::error::Error for NewGameError {}

/// The state at the start of `map`.
///
/// - `placements`: what [`crate::placement::place_random_objects`] chose; its lists have one entry per
///   map object (an empty list leaves random objects as they are and drops random
///   monsters).
/// - `setup`: what is chosen before a game.
/// - `rng`: towns the map leaves to the game roll their first buildings and garrison.
/// - `footprint`: the footprint of an object model by name, `None` if the model can't be
///   loaded. It is a function so the rules don't need to open the game archives
///   themselves: the caller reads `adv_object.<model>` however it likes.
///
/// Objects whose model has no footprint are kept but block nothing.
pub fn from_map(
    map: &MapFile,
    placements: &Placements,
    setup: &GameSetup,
    tables: &Tables,
    rng: &mut GlobalRandom,
    mut footprint: impl FnMut(&str) -> Option<Footprint>,
) -> Result<GameState, NewGameError> {
    let body = map.body.as_ref().map_err(|e| NewGameError::UnreadObjects(e.clone()))?;
    let players = map
        .header
        .players
        .iter()
        .map(|p| {
            let human = setup.humans.map_or(p.playable, |colors| colors.contains(&p.color));
            let team = map.header.teams.iter().position(|mask| mask >> p.color & 1 == 1);
            // a color in no team plays for itself: numbers after those of the map's teams
            let team = team.map_or(map.header.teams.len() as u8 + p.color, |t| t as u8);
            Player { color: p.color, team, human, resources: starting_resources(human, setup.difficulty), gold_fraction: 0, alive: true }
        })
        .collect();
    let mut state = GameState::new(ground(map), players);
    state.difficulty = setup.difficulty;
    state.guards_stay = setup.guards_stay;
    state.allowed_skills = body.allowed_skills.unwrap_or(u64::MAX);
    state.heroes_used = placements.heroes_used.clone();
    state.artifacts_used = placements.artifacts_used.clone();

    state.timed_events = body.events.timed.iter().filter_map(timed_events::from_map).collect();

    let mut guilds = GuildDraw::new(&tables.spells, body.allowed_spells.as_ref());
    for (i, o) in body.objects.iter().enumerate() {
        let at = Pos { level: o.level.clamp(0, u8::MAX as i32) as u8, row: o.x, col: o.y };
        let placement = placements.objects.get(i).and_then(Option::as_ref);
        let members = placements.armies.get(&i);
        match &o.kind {
            ObjectKind::Army { owner: color, army, patrol, ship, .. } => {
                let army = army_of(army, members);
                let (owner, hull) = (owner(*color), ship.map(usize::from));
                if !army.is_empty() {
                    let id = state.add_army(owner, at, army);
                    if let Some(army) = state.army_mut(id) {
                        army.ship = hull.map(|hull| Aboard { hull, lighthouse: false });
                    }
                    if owner.is_none() {
                        state.patrols.insert(id, patrol_of(*patrol, at));
                    }
                } else if let Some(hull) = hull {
                    state.ships.push(EmptyShip { at, owner, hull });
                }
            }
            ObjectKind::Placed(p) if matches!(p.type_name.as_str(), "random_monster" | "random_random_monster") => {
                // a random monster becomes a wandering army, or nothing if no creature fitted
                if let Some(Placement::Monster { stacks }) = placement {
                    let stacks: Vec<Stack> = stacks.iter().map(|&(creature, count)| Stack { creature, count }).collect();
                    let id = state.add_army(None, at, Army::of(&stacks));
                    state.patrols.insert(id, patrol_of(p.patrol, at));
                    // pirates have a ship, the creatures of the sea swim (`3f3a83`)
                    let at_sea = state.map.tile(at).is_some_and(Tile::is_water);
                    let first = stacks.first().map(|s| s.creature).filter(|&c| at_sea && c != MERMAID && c != SEA_MONSTER);
                    let hull = first.and_then(|c| tables.creatures.get(c)).map(|c| c.alignment.min(HULLS - 1));
                    if let Some(army) = state.army_mut(id) {
                        army.ship = hull.map(|hull| Aboard { hull, lighthouse: false });
                    }
                }
            }
            ObjectKind::Placed(p) => {
                let model = placement.and_then(Placement::model).unwrap_or(&p.model);
                let owner = p.owner.and_then(owner);
                let (mut content, garrison) = content_of(p, placement, members, owner.is_some(), tables, rng);
                if let Content::Town(town) = &mut content {
                    town.guild = guilds.draw(town.town_type, p.guild.as_ref(), rng);
                }
                if let Some(academy) = academies::draw(&p.type_name, &p.major, p.school_skills, state.allowed_skills, rng) {
                    content = academy;
                }
                if let Some((school, level)) = shrine_of(p, placement) {
                    let spell = guilds.draw_shrine(school, level, p.shrine_spells.as_ref(), rng);
                    content = spell.map_or(Content::Plain, |spell| Content::Shrine { spell });
                }
                let (mut blocks, mut doors, mut size) = (Vec::new(), Vec::new(), (1, 1));
                if let Some(f) = footprint(model) {
                    size = (f.width, f.height);
                    let bridge = p.type_name == "bridge";
                    for (cell, blocked) in f.cells(at) {
                        // a bridge's cells are its deck: walkable, and over water too
                        if bridge {
                            if let Some(tile) = state.map.tile_mut(cell) {
                                tile.bridge = true;
                            }
                        } else if blocked {
                            blocks.push(cell);
                        }
                    }
                    if !matches!(content, Content::Plain | Content::Eye { .. }) {
                        doors = f.doors(at);
                    }
                }
                let id = state.add_object(MapObject {
                    id: ObjectId(0), // given by the state
                    model: model.to_string(),
                    type_name: p.type_name.clone(),
                    at,
                    size,
                    owner,
                    map_index: Some(i),
                    blocks,
                    doors,
                    sworn: p.sworn,
                    content,
                });
                towns::set_garrison(&mut state, id, garrison);
                banks::fill(&mut state, id, tables, rng);
            }
        }
    }
    passages::join_tunnels(&mut state);
    forbid_inland_shipyards(&mut state);
    ships::look_for_lights(&mut state);
    prepare_heroes(&mut state, tables, rng);
    state.standard_victory = standard_victory(map, &state);
    Ok(state)
}

/// A town that has no place for ships can't build a shipyard (`49aef0`).
fn forbid_inland_shipyards(state: &mut GameState) {
    let towns = state.objects.iter().filter(|o| matches!(o.content, Content::Town(_)));
    let inland: Vec<ObjectId> = towns.filter(|o| !ships::is_by_the_sea(state, o)).map(|o| o.id).collect();
    for id in inland {
        if let Some(Content::Town(town)) = state.object_mut(id).map(|o| &mut o.content) {
            town.forbidden.insert(ships::SHIPYARD);
        }
    }
}

/// How a neutral army patrols (`123a10`, a random monster `3f36a0`): it guards its place if the
/// map says nothing. For guards the radius of the file doesn't count, they all have the same.
fn patrol_of(told: Option<h4_formats::map_body::Patrol>, home: Pos) -> Patrol {
    let errand = match told {
        Some(p) if p.radius < 0 => Errand::Wander { radius: None },
        Some(p) if p.kind != 0 => Errand::Wander { radius: Some(p.radius.into()) },
        _ => Errand::Guard,
    };
    Patrol { errand, ..Patrol::at(home) }
}

/// Whether the only team with towns wins on this map (`d15c0`). The map maker can turn that
/// off; the game does so itself if at the start a person's team is the only one with towns, or
/// if no color open to people has any: such a map has to be won some other way.
fn standard_victory(map: &MapFile, state: &GameState) -> bool {
    let has_town = |color| state.objects.iter().any(|o| o.owner == Some(color) && matches!(o.content, Content::Town(_)));
    let owners: Vec<&Player> = state.players.iter().filter(|p| has_town(p.color)).collect();
    let one_team = owners.iter().all(|p| p.team == owners[0].team);
    let already_alone = one_team && owners.iter().any(|p| p.human);
    let open_to_people = |p: &&Player| map.header.players.iter().any(|slot| slot.color == p.color && slot.playable);
    map.header.standard_victory && !already_alone && owners.iter().any(open_to_people)
}

/// The school (life, order, death, chaos, nature) and the spell level (1..=5) of a shrine.
fn shrine_of(p: &Placed, placement: Option<&Placement>) -> Option<(usize, usize)> {
    if let Some(&Placement::Shrine { school, level, .. }) = placement {
        return Some((school, level as usize));
    }
    if p.type_name != "shrine" {
        return None;
    }
    let school = SCHOOLS.iter().position(|s| *s == p.minor)?;
    Some((school, p.major.strip_prefix("level_")?.parse().ok()?))
}

/// Levels, missing skills and classes of the map's heroes. When exactly the game rolls for
/// them among the other rolls of the start isn't known (#286).
fn prepare_heroes(state: &mut GameState, tables: &Tables, rng: &mut GlobalRandom) {
    for army in &mut state.armies {
        for slot in &mut army.army.slots {
            let Some(Slot::Hero(hero)) = slot else { continue };
            skills::prepare_map_hero(hero, state.allowed_skills, &tables.skills, rng);
            hero.experience = experience_for_level(hero.level);
        }
    }
}

/// What is chosen before a game starts.
#[derive(Debug, Clone, Copy, Default)]
pub struct GameSetup<'a> {
    /// 0..=4, see `GameState::difficulty`.
    pub difficulty: usize,
    /// The colors people play; `None`: all that the map lets them.
    pub humans: Option<&'a [Color]>,
    /// See `GameState::guards_stay`; the game's usual choice is `false`.
    pub guards_stay: bool,
}

/// What players begin with, by difficulty (`3e1320`, VA `0x98e9e8`): the harder the game,
/// the less for people and the more for the computer.
fn starting_resources(human: bool, difficulty: usize) -> Resources {
    const FUNDS: [Resources; 5] = [
        [20000, 20, 20, 10, 10, 10, 10],
        [15000, 15, 15, 7, 7, 7, 7],
        [10000, 10, 10, 5, 5, 5, 5],
        [5000, 10, 10, 5, 5, 5, 5],
        [0, 10, 10, 5, 5, 5, 5],
    ];
    let level = difficulty.min(FUNDS.len() - 1);
    FUNDS[if human { level } else { FUNDS.len() - 1 - level }]
}

/// What an object is to the rules, and who guards it.
fn content_of(
    p: &Placed,
    placement: Option<&Placement>,
    members: Option<&ArmyPlacement>,
    owned: bool,
    tables: &Tables,
    rng: &mut GlobalRandom,
) -> (Content, Army) {
    let guards = p.garrison.as_ref().map(|g| army_of(g, members)).unwrap_or_default();
    let town = |town_type, rng: &mut GlobalRandom| {
        let name = p.name.clone().unwrap_or_default();
        let (town, usual) = towns::new_town(name, town_type, p.buildings, owned, tables, rng);
        (Content::Town(town), if p.garrison.is_some() { guards.clone() } else { usual })
    };
    let dwelling = |creature: usize| {
        let Some(stats) = tables.creatures.get(creature) else { return (Content::Plain, Army::default()) };
        // guards of a dwelling nobody owns, worth this much experience by level (`3c520`)
        const GUARDS: [i32; 5] = [0, 0, 166, 750, 2000];
        let worth = GUARDS.get(stats.level as usize).copied().unwrap_or(0);
        let count = if owned || stats.experience <= 0 { 0 } else { (stats.experience / 2 + worth) / stats.experience };
        let guards = if count > 0 { Army::of(&[Stack { creature, count }]) } else { Army::default() };
        (Content::Dwelling { creature, stock: stats.weekly_growth * STOCK_UNIT }, guards)
    };
    let alone = |content| (content, Army::default());
    match placement {
        Some(Placement::Town { town_type, .. }) => return town(*town_type, rng),
        Some(&Placement::Dwelling { creature, .. }) => return dwelling(creature),
        Some(&Placement::MaterialPile { material, amount, .. }) => return alone(Content::Pile { material, amount }),
        Some(&Placement::Campfire { gold, material, amount, .. }) => return alone(Content::Campfire { gold, material, amount }),
        Some(&Placement::Chest { gold, .. }) => return alone(Content::Chest { gold }),
        Some(&Placement::Artifact { artifact, .. }) => return alone(Content::Artifact { artifact }),
        Some(Placement::SeaFind { find, .. }) => return alone(Content::SeaFind(find.clone())),
        Some(Placement::Wagon { potions, .. }) => return alone(Content::Wagon { potions: potions.clone() }),
        Some(&Placement::WeeklyGenerator { source, material, amount, .. }) => {
            return alone(Content::Weekly { source, material, amount, days_left: 0 })
        }
        // there are nine primary skills
        Some(&Placement::Teacher { skill, .. }) => return alone(Content::Teacher { skill: skill as u8 }),
        Some(&Placement::Temple { alignment, .. }) => {
            return alone(Content::Bonus(BonusSource::Temple { alignment: alignment as u8 }))
        }
        _ => {}
    }
    match p.type_name.as_str() {
        "town" => match crate::placement::town_type_of_model(&p.model) {
            Some(t) if t < TOWN_TYPES.len() => town(t, rng),
            _ => alone(Content::Plain),
        },
        "mine" => {
            const MINES: [&str; 7] =
                ["gold_mine", "sawmill", "ore_pit", "crystal_mine", "sulfur_mine", "alchemists_lab", "gem_mine"];
            match MINES.iter().position(|m| *m == p.major) {
                Some(material) => (Content::Mine { material }, guards),
                None => alone(Content::Plain),
            }
        }
        "magic_gem" => alone(match p.major.as_str() {
            "opal_of_magic" => Content::Gem(Gem::Opal),
            "sapphire_of_health" => Content::Gem(Gem::Sapphire),
            "ruby_of_offense" => Content::Gem(Gem::Ruby),
            "emerald_of_speed" => Content::Gem(Gem::Emerald),
            _ => Content::Plain,
        }),
        "teacher" => {
            // by primary skill
            const TEACHERS: [&str; 9] =
                ["tactician", "trainer", "scout", "noble", "priest", "scholar", "lich", "sorcerer", "druid"];
            let skill = (0u8..).zip(TEACHERS).find(|(_, t)| *t == p.major);
            alone(skill.map_or(Content::Plain, |(skill, _)| Content::Teacher { skill }))
        }
        "shipyard" => alone(Content::Shipyard),
        "lighthouse" => alone(Content::Lighthouse),
        "creature_bank" => alone(banks::new_bank(&p.major, tables).map_or(Content::Plain, Content::Bank)),
        "school" => alone(teachers::school(&p.major, p.school_skills).unwrap_or(Content::Plain)),
        "creature_dwelling" => {
            let name = p.major.trim_end_matches("_dwelling").replace('_', " ");
            // three are named differently here than in the creature table
            let keyword = match name.as_str() {
                "angel" => "archangel",
                "devil" => "archdevil",
                "saytr" => "satyr",
                other => other,
            };
            KEYWORDS.iter().position(|k| *k == keyword).map_or_else(|| alone(Content::Plain), dwelling)
        }
        "artifact" => {
            let found = crate::artifacts::KEYWORDS.iter().position(|k| k.eq_ignore_ascii_case(&p.major));
            found.map_or_else(|| alone(Content::Plain), |artifact| alone(Content::Artifact { artifact }))
        }
        other => {
            let known = bonuses::content_of(other, &p.major).or_else(|| vision::content_of(other, &p.major));
            let known = known.or_else(|| passages::content_of(other, &p.major, p.name.as_deref()));
            let known = known.or_else(|| mana::content_of(other, &p.major));
            alone(known.unwrap_or(Content::Plain))
        }
    }
}

/// Terrain and roads of all levels. Tiles outside the map's diamond are marked as such.
fn ground(map: &MapFile) -> AdventureMap {
    let size = map.header.size as i32;
    let mut ground = AdventureMap::new(size, map.header.levels);
    for level in 0..map.header.levels {
        for row in 0..size {
            for col in 0..size {
                let pos = Pos { level, row, col };
                let stored = map.tile(level as usize, row as usize, col as usize);
                let tile = match stored {
                    Some(t) => Tile { terrain: t.terrain, road: t.road, dry: terrain::is_sea(t.terrain) && !is_water(t), ..Tile::EMPTY },
                    None => Tile { inside: false, ..Tile::EMPTY },
                };
                *ground.tile_mut(pos).expect("pos is within size × size × levels") = tile;
            }
        }
    }
    ground
}

/// An army as the map stores it, with what [`ArmyPlacement`] decided for it: classes
/// of random heroes and sizes of stacks left at 0.
fn army_of(stored: &map_army::Army, members: Option<&ArmyPlacement>) -> Army {
    // Without a placement there is nothing chosen: two empty lists (`Default` of a slice).
    let (chosen_heroes, counts) = members.map(|m| (m.heroes.as_slice(), m.counts.as_slice())).unwrap_or_default();
    let mut heroes = chosen_heroes.iter();
    let mut army = Army::default();
    for (slot, s) in stored.stacks.iter().enumerate().take(SLOTS) {
        army.slots[slot] = match s {
            MapStack::Empty => None,
            MapStack::Creatures { kind, count, .. } => {
                let count = match counts.iter().find(|(i, _)| *i == slot) {
                    Some(&(_, n)) => n,
                    None => *count as i32,
                };
                // a negative kind would be a random creature; no installed map has one
                match usize::try_from(*kind) {
                    Ok(creature) if count > 0 => Some(Slot::Creatures(Stack { creature, count })),
                    _ => None,
                }
            }
            MapStack::Hero(h) => {
                // the placement has one entry per hero, in this same order
                let chosen = heroes.next().cloned().flatten();
                // Without one there is only what the map says. A hero with nothing at all
                // still goes in, as a knight, so the army isn't lost.
                let class = chosen.as_ref().map(|c| c.class).or(usize::try_from(h.class).ok()).unwrap_or(0);
                let male = chosen.as_ref().map_or(h.gender != 0, |c| c.male);
                let portrait = chosen.as_ref().and_then(|c| c.portrait?.try_into().ok()).unwrap_or(h.portrait);
                let name = if h.name.is_empty() { chosen.map(|c| c.name).unwrap_or_default() } else { h.name.clone() };
                // 0 if the map leaves it to the skills: `prepare_heroes` works it out.
                let level = u32::try_from(h.level).unwrap_or(0);
                Some(Slot::Hero(Hero {
                    portrait,
                    name,
                    class,
                    male,
                    level,
                    skills: hero_skills(h.skills.as_ref(), class),
                    bonuses: HeroBonuses {
                        attack: i32::from(h.attack_bonus),
                        defense: i32::from(h.defense_bonus),
                        speed: i32::from(h.speed_bonus),
                        spell_points: i32::from(h.spell_points_bonus),
                    },
                    spells: h.spells.iter().filter_map(|s| s.try_into().ok()).collect(),
                    equipped: std::array::from_fn(|place| h.equipped.get(place).copied().flatten().map(usize::from)),
                    backpack: h.backpack.iter().map(|&a| usize::from(a)).collect(),
                    ..Hero::new(class, male)
                }))
            }
        };
    }
    army
}

/// The skills a map gives a hero, or its class's starting ones if the hero has none.
fn hero_skills(stored: Option<&[i8; map_army::SKILL_COUNT]>, class: usize) -> BTreeMap<u8, u8> {
    let known: BTreeMap<u8, u8> = (0u8..)
        .zip(stored.into_iter().flatten())
        // -1: the hero doesn't have the skill
        .filter_map(|(skill, &mastery)| Some((skill, u8::try_from(mastery).ok()?)))
        .collect();
    if known.is_empty() {
        crate::hero_stats::starting_skills(class)
    } else {
        known
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::standard_heroes::ChosenHero;

    #[test]
    fn footprint_axes() {
        // 2 wide (rows), 3 high (columns), only the last cell blocks
        let f = Footprint { width: 2, height: 3, impassable: vec![false, false, false, false, false, true], trigger_edges: TriggerEdges::default() };
        let cells: Vec<(Pos, bool)> = f.cells(Pos { level: 0, row: 10, col: 20 }).collect();
        assert_eq!(cells.len(), 6);
        assert_eq!(cells[1], (Pos { level: 0, row: 11, col: 20 }, false));
        assert_eq!(cells[5], (Pos { level: 0, row: 11, col: 22 }, true));
    }

    #[test]
    fn doors_are_marked_edges() {
        // the gold mine: 1 row, 2 columns, both blocked, a door on the side of the next row
        let edges = TriggerEdges { across_y: vec![false; 3], across_x: vec![false, false, true, false] };
        let mine = Footprint { width: 1, height: 2, impassable: vec![true; 2], trigger_edges: edges };
        let at = Pos { level: 0, row: 10, col: 20 };
        let doors = mine.doors(at);
        assert!(doors.iter().all(|d| d.inside == at));
        let outside: Vec<(i32, i32)> = doors.iter().map(|d| (d.outside.row, d.outside.col)).collect();
        assert_eq!(outside, [(11, 19), (11, 20), (11, 21)]);
    }

    #[test]
    fn random_heroes_and_counts_fill_the_army() {
        let hero = |class: i8, gender: i8| {
            MapStack::Hero(Box::new(map_army::Hero {
                portrait: -1,
                class,
                gender,
                level: 3,
                attack_bonus: 2,
                defense_bonus: 0,
                speed_bonus: 0,
                spell_points_bonus: 0,
                name: String::new(),
                biography: String::new(),
                skills: None,
                spells: Default::default(),
                equipped: Vec::new(),
                backpack: Vec::new(),
                events: Default::default(),
            }))
        };
        let stored = map_army::Army {
            stacks: vec![
                hero(3, 0),
                MapStack::Creatures { kind: 5, count: 0, artifacts: Vec::new() },
                MapStack::Empty,
                hero(-1, -1),
                MapStack::Creatures { kind: 7, count: 12, artifacts: Vec::new() },
                MapStack::Empty,
                MapStack::Empty,
            ],
        };
        let chosen = |class, male, name: &str| Some(ChosenHero { class, male, name: name.into(), portrait: Some(5) });
        let members = ArmyPlacement { heroes: vec![chosen(3, false, "Astral"), chosen(9, true, "Coronius")], counts: vec![(1, 40)] };
        let army = army_of(&stored, Some(&members));
        let heroes: Vec<(usize, bool)> = army.heroes().map(|h| (h.class, h.male)).collect();
        assert_eq!(heroes, [(3, false), (9, true)]);
        let mage = army.heroes().next().unwrap();
        assert_eq!((mage.level, mage.bonuses.attack), (3, 2));
        assert_eq!((mage.name.as_str(), mage.portrait), ("Astral", 5));
        // no skills in the map: a mage starts with order magic and enchantment
        assert_eq!(mage.skills, BTreeMap::from([(5, 0), (24, 0)]));
        let stacks: Vec<(usize, i32)> = army.stacks().map(|s| (s.creature, s.count)).collect();
        assert_eq!(stacks, [(5, 40), (7, 12)]);
        assert!(army.slots[2].is_none());
    }
}
