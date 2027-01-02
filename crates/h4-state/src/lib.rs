//! The state of one game of Heroes IV: everything that changes while it is played.
//!
//! This crate is only data: no rules, no drawing, no file reading. `h4-rules` builds a
//! state from a map and changes it in response to actions; `h4-game` draws it. Keeping
//! the data apart lets both sides (and tests) share it without depending on each other.
//!
//! - [`map`]: the ground (terrain, roads, what blocks movement) and the objects on it.
//! - [`fog`]: what each team has seen of the map.
//! - [`town`]: what is inside a town.
//! - [`army`]: creature stacks, heroes and armies walking on the map.
//! - [`ship`]: ships, with an army on board and without.
//!
//! What's here is the minimum for a first end-to-end scenario (a hero walks, fights a
//! monster, the result is written back). Fields get added as rules need them.

pub mod army;
pub mod fog;
pub mod map;
pub mod ship;
pub mod town;

use army::{Army, ArmyId, MapArmy, Patrol};
use fog::Sight;
use map::{AdventureMap, Content, MapObject, ObjectId};
use ship::EmptyShip;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Version of the state layout. Saved games will store it, so an old save can be told
/// apart from a new one; raise it whenever a field changes meaning or is added.
pub const VERSION: u32 = 22;

/// Player color as in the game and its maps: 0..=5. Objects with no owner have `None`
/// in our state (the maps store 6 for "nobody").
pub type Color = u8;

/// A place on the map. `row` and `col` are the tile, `level` 0 is the surface and 1 the
/// underground. Column grows towards the screen's lower right, row towards the lower left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Pos {
    pub level: u8,
    pub row: i32,
    pub col: i32,
}

/// Gold and the six rare resources, in the game's order (gold, wood, ore, crystal,
/// sulfur, mercury, gems).
pub type Resources = [i32; 7];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Player {
    pub color: Color,
    /// Players of one team win and lose together.
    pub team: u8,
    /// Whether a person may play this color (the map's "playable" flag). Who actually
    /// plays it is chosen when the game starts; for now a playable color is human.
    pub human: bool,
    pub resources: Resources,
    /// Gold a treasury has earned that isn't worth a whole coin yet, in 1/256 of one.
    pub gold_fraction: i32,
    /// Still in the game: false once the player has lost.
    pub alive: bool,
}

/// How the game stands between its players.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Standing {
    #[default]
    Open,
    /// Only this team has towns. If that is still so in `days_left` days, it wins.
    Winning { team: u8, days_left: u32 },
    /// The game is over.
    Won { team: u8 },
    /// The game is over and nobody has won: the last ones left fell together.
    NobodyLeft,
}

impl Standing {
    /// Whether the game has ended, with a winner or without.
    pub fn is_over(self) -> bool {
        matches!(self, Standing::Won { .. } | Standing::NobodyLeft)
    }
}

/// The whole game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameState {
    /// [`VERSION`] at the time the state was made.
    pub version: u32,
    /// Day of the game, starting at 1. A week is 7 days, a month 4 weeks.
    pub day: u32,
    /// Chosen when the game starts: 0 novice, 1 intermediate, 2 advanced, 3 expert,
    /// 4 champion.
    pub difficulty: usize,
    /// Index into `players` of whose turn it is.
    pub current_player: usize,
    pub players: Vec<Player>,
    pub map: AdventureMap,
    /// Objects standing on the map that don't walk (towns, mines, trees, chests...), in the
    /// order of their ids: [`GameState::object`] relies on it. Add and remove them only with
    /// [`GameState::add_object`] and [`GameState::remove_object`].
    pub objects: Vec<MapObject>,
    /// Everything that walks: heroes with their troops and wandering monsters.
    pub armies: Vec<MapArmy>,
    /// Ships with nobody on board, never two on a tile. One with an army is part of the army
    /// ([`MapArmy::ship`]).
    pub ships: Vec<EmptyShip>,
    /// Creatures that have come over to an army, found no room there and are lost unless the
    /// player makes some in the window that is open now (`h4_rules::exchange`). Nothing can be
    /// saved before that is decided, so files don't know it.
    #[serde(skip)]
    pub homeless: Option<MapArmy>,
    /// What the neutral armies of the map do in their turn. Whoever isn't here has no place of
    /// its own and wanders.
    pub patrols: BTreeMap<ArmyId, Patrol>,
    /// The id the next new army gets. Ids are never reused, so an id kept in a log or
    /// in an event still means the same army after others are removed.
    pub next_army_id: u32,
    /// The same for objects.
    pub next_object_id: u32,
    pub standing: Standing,
    /// Whether a team wins by being the only one with towns for some days. Off on maps with
    /// a victory of their own.
    pub standard_victory: bool,
    /// Chosen when the game starts: neutral armies that guard a place never leave it to attack.
    pub guards_stay: bool,
    /// Skills heroes may learn in this game, bit i = skill i of the game's enum.
    pub allowed_skills: u64,
    /// Which of the game's own heroes have come to the map.
    pub heroes_used: HeroesUsed,
    pub artifacts_used: ArtifactsUsed,
    /// What each team has seen of the map. Filled by `h4_rules::vision`.
    pub sight: BTreeMap<u8, Sight>,
    /// What the map gives to players or tells them on certain days, in the map's order.
    pub timed_events: Vec<TimedEvent>,
}

/// Something the map maker has planned for a day: a message, and resources given or taken.
/// Who gets it and when is for `h4_rules::timed_events` to say.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimedEvent {
    /// Empty: nothing is told.
    pub message: String,
    /// Negative amounts are taken away.
    pub resources: Resources,
    pub first_day: u32,
    /// Again every so many days; 0: only once.
    pub repeat: u32,
    /// For which colors: bit i = color i.
    pub colors: u8,
    /// Whether it is for people, and whether for the computer.
    pub for_people: bool,
    pub for_computer: bool,
}

/// Which of the game's own heroes (`h4_rules::standard_heroes`) have come to the map, so that
/// the next one is somebody else.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeroesUsed {
    /// By portrait: whether the map lets it be chosen. `None`: the game's table decides.
    pub allowed: Option<Vec<bool>>,
    /// By row of the table: how many heroes have its portrait, and how many its name.
    pub portraits: Vec<u32>,
    pub names: Vec<u32>,
}

/// Which artifacts the map has given out, so that the next random one is another
/// (`h4_rules::artifacts::ArtifactPool`). Both lists go by artifact.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactsUsed {
    pub allowed: Vec<bool>,
    pub used: Vec<bool>,
    /// Which edition the map is for: 0 the first game, then its expansions.
    pub expansion: u16,
}

impl GameState {
    /// An empty game on `map` with these players, day 1, the first player to move.
    pub fn new(map: AdventureMap, players: Vec<Player>) -> GameState {
        GameState {
            version: VERSION,
            day: 1,
            difficulty: 1,
            current_player: 0,
            players,
            map,
            objects: Vec::new(),
            armies: Vec::new(),
            ships: Vec::new(),
            homeless: None,
            patrols: BTreeMap::new(),
            next_army_id: 1,
            next_object_id: 1,
            standing: Standing::Open,
            standard_victory: true,
            guards_stay: false,
            allowed_skills: u64::MAX,
            heroes_used: HeroesUsed::default(),
            artifacts_used: ArtifactsUsed::default(),
            sight: BTreeMap::new(),
            timed_events: Vec::new(),
        }
    }

    /// Whether the parts fit together, for a state read from a file: anything wrong here would
    /// make the rules read past the end of something.
    pub fn check(&self) -> Result<(), String> {
        if self.version != VERSION {
            return Err(format!("version {} of the state, not {VERSION}", self.version));
        }
        let size = usize::try_from(self.map.size).map_err(|_| "negative map size")?;
        if size > 1024 || self.map.tile_count() != size * size * usize::from(self.map.levels) {
            return Err(format!("{} tiles don't make a map of size {size}", self.map.tile_count()));
        }
        if let Some((team, _)) = self.sight.iter().find(|(_, sight)| !sight.fits(&self.map)) {
            return Err(format!("what team {team} has seen is not of this map"));
        }
        if self.day == 0 {
            return Err("day 0".into());
        }
        if self.current_player >= self.players.len().max(1) {
            return Err(format!("it is the turn of player {}, there are {}", self.current_player, self.players.len()));
        }
        if self.armies.iter().any(|a| a.id.0 >= self.next_army_id) || self.objects.iter().any(|o| o.id.0 >= self.next_object_id) {
            return Err("an id that wasn't given yet".into());
        }
        // before anything looks an object up
        if !self.objects.is_sorted_by(|a, b| a.id < b.id) {
            return Err("the objects are not in the order of their ids".into());
        }
        if let Some(a) = self.armies.iter().find(|a| a.garrison_of.is_some_and(|o| self.object(o).is_none())) {
            return Err(format!("army {} guards an object that isn't there", a.id.0));
        }
        let hulls = self.armies.iter().filter_map(|a| a.ship.map(|s| s.hull)).chain(self.ships.iter().map(|s| s.hull));
        if let Some(hull) = hulls.into_iter().find(|&hull| hull >= ship::HULLS) {
            return Err(format!("no ship looks like {hull}"));
        }
        if let Some(s) = self.ships.iter().find(|s| !self.map.contains(s.at)) {
            return Err(format!("a ship off the map at {:?}", s.at));
        }
        let materials = Resources::default().len();
        let odd = self.objects.iter().find(|o| match &o.content {
            Content::Mine { material } | Content::Pile { material, .. } | Content::Campfire { material, .. } => *material >= materials,
            Content::Weekly { source, material, .. } => source.unwrap_or(0).max(*material) >= materials,
            _ => false,
        });
        match odd {
            Some(o) => Err(format!("object {} has an unknown material", o.id.0)),
            None => Ok(()),
        }
    }

    /// Week of the month, 1..=4.
    pub fn week(&self) -> u32 {
        (self.day - 1) / 7 % 4 + 1
    }

    /// Month of the game, starting at 1.
    pub fn month(&self) -> u32 {
        (self.day - 1) / 28 + 1
    }

    /// Put a new army on the map and return its id.
    pub fn add_army(&mut self, owner: Option<Color>, at: Pos, army: Army) -> ArmyId {
        let id = ArmyId(self.next_army_id);
        self.next_army_id += 1;
        let (movement_left, growth_remainder) = ([0.0; army::SLOTS], [0; army::SLOTS]);
        self.armies.push(MapArmy { id, owner, at, army, movement_left, growth_remainder, garrison_of: None, goal: None, ship: None });
        id
    }

    /// Put an army inside an object, as its garrison. `None` if there is no such object.
    pub fn add_garrison(&mut self, object: ObjectId, army: Army) -> Option<ArmyId> {
        let (owner, at) = self.object(object).map(|o| (o.owner, o.at))?;
        let id = self.add_army(owner, at, army);
        self.army_mut(id)?.garrison_of = Some(object);
        Some(id)
    }

    /// The army guarding an object from inside.
    pub fn garrison(&self, object: ObjectId) -> Option<&MapArmy> {
        self.armies.iter().find(|a| a.garrison_of == Some(object))
    }

    /// Put an object on the map: its id is given here, its tiles become blocked.
    pub fn add_object(&mut self, mut object: MapObject) -> ObjectId {
        object.id = ObjectId(self.next_object_id);
        self.next_object_id += 1;
        for &at in &object.blocks {
            if let Some(tile) = self.map.tile_mut(at) {
                tile.blocked = true;
            }
        }
        let id = object.id;
        self.objects.push(object);
        id
    }

    /// Where in `objects` one is. The largest maps have over ten thousand objects, and the
    /// screen asks for hundreds of them in every frame, so going through all of them each time
    /// is too slow. New ids are always larger than the old ones, so the list is sorted by them
    /// and halving it finds any in a few steps.
    fn object_index(&self, id: ObjectId) -> Option<usize> {
        self.objects.binary_search_by_key(&id.0, |o| o.id.0).ok()
    }

    pub fn object(&self, id: ObjectId) -> Option<&MapObject> {
        self.objects.get(self.object_index(id)?)
    }

    pub fn object_mut(&mut self, id: ObjectId) -> Option<&mut MapObject> {
        let i = self.object_index(id)?;
        self.objects.get_mut(i)
    }

    /// Take an object off the map (a chest was opened). Its tiles can be walked on again,
    /// unless another object covers them too.
    pub fn remove_object(&mut self, id: ObjectId) -> Option<MapObject> {
        let i = self.object_index(id)?;
        let gone = self.objects.remove(i);
        for &at in &gone.blocks {
            let still = self.objects.iter().any(|o| o.blocks.contains(&at));
            if let Some(tile) = self.map.tile_mut(at) {
                tile.blocked = still;
            }
        }
        Some(gone)
    }

    /// The object an army enters by stepping from one tile onto the next.
    pub fn door_between(&self, outside: Pos, inside: Pos) -> Option<&MapObject> {
        self.objects.iter().find(|o| o.doors.contains(&map::Door { outside, inside }))
    }

    pub fn player(&self, color: Color) -> Option<&Player> {
        self.players.iter().find(|p| p.color == color)
    }

    /// The team of a color, `None` for nobody's things.
    pub fn team_of(&self, owner: Option<Color>) -> Option<u8> {
        owner.and_then(|color| self.player(color)).map(|p| p.team)
    }

    pub fn player_mut(&mut self, color: Color) -> Option<&mut Player> {
        self.players.iter_mut().find(|p| p.color == color)
    }

    pub fn army(&self, id: ArmyId) -> Option<&MapArmy> {
        self.armies.iter().find(|a| a.id == id)
    }

    pub fn army_mut(&mut self, id: ArmyId) -> Option<&mut MapArmy> {
        self.armies.iter_mut().find(|a| a.id == id)
    }

    /// The army standing on `at`, if any. Only one army fits on a tile. Garrisons stand
    /// inside their objects, not on tiles.
    pub fn army_at(&self, at: Pos) -> Option<&MapArmy> {
        self.armies.iter().find(|a| a.at == at && a.garrison_of.is_none())
    }

    /// The ship with nobody on board on this tile.
    pub fn ship_at(&self, at: Pos) -> Option<&EmptyShip> {
        self.ships.iter().find(|s| s.at == at)
    }

    /// Take the ship with nobody on board away from this tile.
    pub fn take_ship(&mut self, at: Pos) -> Option<EmptyShip> {
        let i = self.ships.iter().position(|s| s.at == at)?;
        Some(self.ships.remove(i))
    }

    /// Take an army off the map (it was defeated, or joined another). Returns it, or
    /// `None` if there was no army with this id. Its ship is gone with it.
    pub fn remove_army(&mut self, id: ArmyId) -> Option<MapArmy> {
        let i = self.armies.iter().position(|a| a.id == id)?;
        self.patrols.remove(&id);
        Some(self.armies.remove(i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use army::Stack;

    fn empty_game() -> GameState {
        GameState::new(AdventureMap::new(8, 1), Vec::new())
    }

    fn chest(at: Pos) -> map::MapObject {
        let outside = Pos { col: at.col + 1, ..at };
        map::MapObject {
            id: ObjectId(0),
            model: String::new(),
            type_name: "treasure".into(),
            at,
            size: (1, 1),
            owner: None,
            map_index: None,
            blocks: vec![at],
            doors: vec![map::Door { outside, inside: at }],
            sworn: false,
            content: map::Content::Chest { gold: 1000 },
        }
    }

    #[test]
    fn calendar() {
        let mut g = empty_game();
        assert_eq!((g.day, g.week(), g.month()), (1, 1, 1));
        g.day = 7;
        assert_eq!((g.week(), g.month()), (1, 1));
        g.day = 8;
        assert_eq!((g.week(), g.month()), (2, 1));
        g.day = 29;
        assert_eq!((g.week(), g.month()), (1, 2));
    }

    #[test]
    fn army_ids_are_not_reused() {
        let mut g = empty_game();
        let at = Pos { level: 0, row: 1, col: 1 };
        let a = g.add_army(None, at, Army::of(&[Stack { creature: 0, count: 5 }]));
        assert_eq!(g.army_at(at).map(|x| x.id), Some(a));
        assert!(g.remove_army(a).is_some());
        assert!(g.army(a).is_none());
        let b = g.add_army(None, at, Army::default());
        assert_ne!(a, b);
    }

    #[test]
    fn objects_come_and_go() {
        let mut g = empty_game();
        let at = Pos { level: 0, row: 2, col: 2 };
        let outside = Pos { col: 3, ..at };
        let chest = chest(at);
        let (first, second) = (g.add_object(chest.clone()), g.add_object(chest));
        assert_eq!(g.door_between(outside, at).map(|o| o.id), Some(first));
        assert!(g.door_between(at, outside).is_none());
        // a garrison is not on the tile
        let guard = g.add_garrison(first, Army::default()).expect("the object is there");
        assert!(g.army_at(at).is_none());
        assert_eq!(g.garrison(first).map(|a| a.id), Some(guard));
        // the tile is free only when both are gone
        assert!(g.remove_object(first).is_some());
        assert!(g.map.tile(at).expect("on the map").blocked);
        assert!(g.remove_object(second).is_some());
        assert!(!g.map.tile(at).expect("on the map").blocked);
        assert!(g.remove_object(second).is_none());
    }

    #[test]
    fn objects_are_found_by_id_after_others_are_gone() {
        let mut g = empty_game();
        let at = Pos { level: 0, row: 2, col: 2 };
        let ids: Vec<ObjectId> = (0..10).map(|_| g.add_object(chest(at))).collect();
        for &gone in &[ids[0], ids[4], ids[9]] {
            assert!(g.remove_object(gone).is_some());
        }
        let late = g.add_object(chest(at));
        for id in ids.into_iter().chain([late]) {
            let there = g.objects.iter().any(|o| o.id == id);
            assert_eq!(g.object(id).map(|o| o.id), there.then_some(id));
            assert_eq!(g.object_mut(id).map(|o| o.id), there.then_some(id));
        }
        assert_eq!(g.check(), Ok(()));
        // a file with the objects in another order is refused: they wouldn't be found
        g.objects.swap(0, 1);
        assert!(g.check().is_err());
    }
}
