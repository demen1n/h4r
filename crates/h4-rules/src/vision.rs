//! What each team sees of the map: the fog of war (`decomp/fog.md`).
//!
//! Every army and every building with an owner sees a circle around itself; hills and woods
//! don't hide anything. What a team has seen once stays known, but armies there show only
//! while somebody looks. Allies share it all.
//!
//! The rules that change who stands where ([`crate::movement::move_army`],
//! [`crate::objects::visit`], [`crate::map_battle::MapBattle::finish`], [`crate::turns`]) look
//! around by themselves. After anything else that moves people about - a hire, an exchange of
//! artifacts - call [`refresh`].

use h4_state::army::{Army, Hero, MapArmy, Slot};
use h4_state::fog::{Sight, NO_SCOUTING};
use h4_state::map::{terrain, Content, Lookout, MapObject, ObjectId};
use h4_state::{GameState, Pos};

use crate::artifact_effects::{self, Does};
use crate::creatures::CreatureStats;
use crate::hero_stats::skill;
use crate::map_magic;

/// How far creatures see (`1232b0`).
const CREATURE_SIGHT: i32 = 9;
/// How far a hero without scouting sees (`32a240`).
const HERO_SIGHT: i32 = 10;
/// How far a town sees, also without a garrison (`18540`).
const TOWN_SIGHT: i32 = 15;
/// So near to itself an army notices hidden ones a level better (`356b0`).
const ARMY_NEAR: i32 = 2;
/// The spell makes a hero notice others like a master of scouting, but sees no farther
/// (`333d60`).
const SCOUTING_WITH_VISIONS: i32 = 3;
/// What a tower or a redwood tree shows (`443860`), and a cartographer of the land (`4425c0`).
const TOWER_SIGHT: i32 = 24;
/// What a cartographer shows of the sea.
const CARTOGRAPHER_AT_SEA: i32 = 36;
/// What is shown around every eye of the magi (`4430f0`).
const EYE_SIGHT: i32 = 9;

/// The colors of the huts and eyes of the magi, as the map files name them.
pub const MAGI_COLORS: [&str; 6] = ["blue", "green", "orange", "purple", "red", "teal"];

/// What an object of the map with this type and subtype is, if it is about seeing the map.
pub fn content_of(type_name: &str, major: &str) -> Option<Content> {
    let color = || MAGI_COLORS.iter().position(|c| *c == major);
    match type_name {
        "tower" => Some(Content::Lookout(Lookout::Tower)),
        "cartographer" => Some(Content::Lookout(Lookout::Cartographer)),
        "hut_of_the_magi" => color().map(|color| Content::Lookout(Lookout::Hut { color })),
        "eye_of_the_magi" => color().map(|color| Content::Eye { color }),
        _ => None,
    }
}

/// Somebody who looks around.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Looker {
    /// The first tile of the footprint, and how many rows and columns it covers.
    pub at: Pos,
    pub size: (i32, i32),
    pub radius: i32,
    /// How well hidden armies are noticed: [`NO_SCOUTING`]..=4.
    pub scouting: i32,
    /// Within a square this many tiles around, they are noticed a level better.
    pub near: i32,
}

impl Looker {
    /// Add what this one sees to `sight` (`fabb0`; 300 sets of lookers compared with the exe).
    pub fn look(&self, sight: &mut Sight) {
        if self.radius <= 0 {
            return;
        }
        for at in circle(self.at, self.size, self.radius) {
            sight.see(at, self.scouting);
        }
        if self.near > 0 {
            for row in self.at.row - self.near..self.at.row + self.size.0 + self.near {
                for col in self.at.col - self.near..self.at.col + self.size.1 + self.near {
                    sight.see(Pos { row, col, ..self.at }, self.scouting + 1);
                }
            }
        }
    }
}

/// The tiles whose middle is no farther than `radius` from the middle of a footprint. Some may
/// be off the map.
pub fn circle(at: Pos, size: (i32, i32), radius: i32) -> impl Iterator<Item = Pos> {
    // Everything is counted in half tiles, so that the middle of a footprint is a whole number.
    let middle = (2 * at.row + size.0, 2 * at.col + size.1);
    let far = 2 * radius;
    let around = move |middle: i32| (middle - far).div_euclid(2)..=(middle + far).div_euclid(2);
    around(middle.0).flat_map(move |row| {
        around(middle.1).map(move |col| Pos { row, col, ..at }).filter(move |tile| {
            let (dr, dc) = (2 * tile.row + 1 - middle.0, 2 * tile.col + 1 - middle.1);
            dr * dr + dc * dc <= far * far
        })
    })
}

/// A mastery of a hero as these rules count it: -1 without the skill, 4 a grandmaster.
fn mastery(hero: &Hero, skill: u8) -> i32 {
    hero.skills.get(&skill).map_or(NO_SCOUTING, |&m| i32::from(m))
}

/// How far a hero sees: scouting and some artifacts help. A dead one sees nothing.
pub fn hero_radius(hero: &Hero) -> i32 {
    if hero.dead {
        return 0;
    }
    let artifacts = artifact_effects::sum(hero, |does| match does {
        Does::Scouting(more) => Some(more),
        _ => None,
    });
    HERO_SIGHT + mastery(hero, skill::SCOUTING) + artifacts
}

/// How far an army sees: as far as its best member.
pub fn army_radius(army: &Army) -> i32 {
    let far = army.slots.iter().flatten().map(|slot| match slot {
        Slot::Creatures(_) => CREATURE_SIGHT,
        Slot::Hero(hero) => hero_radius(hero),
    });
    far.max().unwrap_or(0)
}

/// How well an army notices hidden ones (`242390`): heroes by their skill, creatures by their
/// level.
pub fn army_scouting(army: &Army, creatures: &[CreatureStats]) -> i32 {
    let members = army.slots.iter().zip(&army.bonuses);
    let best = members.filter_map(|(slot, bonuses)| match slot.as_ref()? {
        Slot::Creatures(stack) => creatures.get(stack.creature).map(|c| c.level - 2),
        Slot::Hero(hero) if hero.dead => None,
        Slot::Hero(hero) if bonuses.spells.contains(&map_magic::VISIONS) => {
            Some(mastery(hero, skill::SCOUTING).max(SCOUTING_WITH_VISIONS))
        }
        Slot::Hero(hero) => Some(mastery(hero, skill::SCOUTING)),
    });
    best.max().unwrap_or(NO_SCOUTING).max(NO_SCOUTING)
}

/// How well an army hides (`2423d0`): as well as its clumsiest member. -1 isn't hidden at all.
pub fn army_stealth(army: &Army) -> i32 {
    let worst = army.slots.iter().flatten().filter_map(|slot| match slot {
        Slot::Creatures(stack) => {
            let hides = crate::abilities::of_creature(stack.creature).contains(&crate::abilities::STEALTH);
            Some(if hides { 1 } else { -1 })
        }
        Slot::Hero(hero) => (!hero.dead).then(|| mastery(hero, skill::STEALTH)),
    });
    worst.min().unwrap_or(-1)
}

fn army_looks(army: &MapArmy, at: Pos, creatures: &[CreatureStats]) -> Looker {
    let (radius, scouting) = (army_radius(&army.army), army_scouting(&army.army, creatures));
    Looker { at, size: (1, 1), radius, scouting, near: ARMY_NEAR }
}

/// What a building shows its owner. Who sits inside looks out as well.
fn building_looks(state: &GameState, object: &MapObject, creatures: &[CreatureStats]) -> Looker {
    let garrison = state.garrison(object.id).filter(|g| g.owner == object.owner).map(|g| &g.army);
    // half the longer side: the building sees 3 tiles beyond its walls (`3d70f0`)
    let own = object.size.0.max(object.size.1) / 2 + 3;
    let inside = garrison.map_or(0, army_radius);
    let radius = match object.content {
        Content::Town(_) => inside.max(TOWN_SIGHT),
        Content::Mine { .. } => inside.max(own),
        _ if ["garrison", "sanctuary", "sea_sanctuary"].contains(&object.type_name.as_str()) => inside.max(own),
        // guards of a dwelling don't look out of it
        _ => own,
    };
    let scouting = garrison.map_or(NO_SCOUTING, |army| army_scouting(army, creatures));
    Looker { at: object.at, size: object.size, radius, scouting, near: 0 }
}

/// Everybody who looks out for a team. `moved`: an army to look from another place than it
/// stands on (a figure on the screen lags behind the rules).
fn lookers<'a>(
    state: &'a GameState,
    team: u8,
    creatures: &'a [CreatureStats],
    moved: Option<(h4_state::army::ArmyId, Pos)>,
) -> impl Iterator<Item = Looker> + 'a {
    let armies = state.armies.iter().filter(move |a| a.garrison_of.is_none() && state.team_of(a.owner) == Some(team));
    let armies = armies.map(move |a| {
        let at = moved.filter(|(id, _)| *id == a.id).map_or(a.at, |(_, at)| at);
        army_looks(a, at, creatures)
    });
    let buildings = state.objects.iter().filter(move |o| o.owner.is_some() && state.team_of(o.owner) == Some(team));
    armies.chain(buildings.map(move |o| building_looks(state, o, creatures)))
}

/// Every team looks around anew: it sees what its armies and buildings see now, and what it
/// saw before stays known.
pub fn refresh(state: &mut GameState, creatures: &[CreatureStats]) {
    let mut teams: Vec<u8> = state.players.iter().map(|p| p.team).collect();
    teams.sort_unstable();
    teams.dedup();
    for team in teams {
        let mut sight = state.sight.remove(&team).unwrap_or_else(|| Sight::new(&state.map));
        look_around(state, team, creatures, None, &mut sight);
        state.sight.insert(team, sight);
    }
}

/// The same for one team and a copy of what it knows, with an army looking from another place
/// than the one it stands on.
pub fn look_around(
    state: &GameState,
    team: u8,
    creatures: &[CreatureStats],
    moved: Option<(h4_state::army::ArmyId, Pos)>,
    sight: &mut Sight,
) {
    sight.look_away();
    for looker in lookers(state, team, creatures, moved) {
        looker.look(sight);
    }
}

/// An army passes `at`: its team gets to know what can be seen from there. Whoever moved it
/// calls [`refresh`] at the end of the way.
pub(crate) fn pass_by(state: &mut GameState, army: h4_state::army::ArmyId, at: Pos) {
    let Some((team, radius)) = state.army(army).and_then(|a| Some((state.team_of(a.owner)?, army_radius(&a.army)))) else { return };
    if radius > 0 {
        explore(state, team, circle(at, (1, 1), radius));
    }
}

fn explore(state: &mut GameState, team: u8, tiles: impl Iterator<Item = Pos>) {
    if let Some(sight) = state.sight.get_mut(&team) {
        for at in tiles {
            sight.explore(at);
        }
    }
}

/// Somebody has come to a place that shows the map. The land becomes known; armies there still
/// can't be seen.
pub(crate) fn look_out(state: &mut GameState, team: u8, object: ObjectId, lookout: Lookout) {
    let Some(o) = state.object(object) else { return };
    let (at, size) = (o.at, o.size);
    match lookout {
        Lookout::Tower => explore(state, team, circle(at, size, TOWER_SIGHT)),
        Lookout::Cartographer => {
            let map = &state.map;
            let at_sea = |tile: &Pos| map.tile(*tile).is_some_and(|t| terrain::is_liquid(t.terrain));
            let sea = circle(at, size, CARTOGRAPHER_AT_SEA).filter(at_sea);
            let land = circle(at, size, TOWER_SIGHT).filter(|tile| !at_sea(tile));
            let tiles: Vec<Pos> = sea.chain(land).collect();
            explore(state, team, tiles.into_iter());
        }
        Lookout::Hut { color } => {
            let eyes = state.objects.iter().filter(|o| o.content == Content::Eye { color });
            let eyes: Vec<_> = eyes.map(|o| (o.at, o.size)).collect();
            for (at, size) in eyes {
                explore(state, team, circle(at, size, EYE_SIGHT));
            }
        }
    }
}

/// Whether a team sees an army now. Its own it always does; others have to stand where it
/// looks, and not hide better than it scouts there (`1260f0`).
pub fn sees_army(state: &GameState, team: u8, army: &MapArmy) -> bool {
    state.team_of(army.owner) == Some(team) || state.sight.get(&team).is_some_and(|sight| notices(sight, army.at, &army.army))
}

/// Whether an army of others would be noticed at `at`.
pub fn notices(sight: &Sight, at: Pos, army: &Army) -> bool {
    sight.scouting(at).is_some_and(|scouting| scouting >= army_stealth(army))
}
