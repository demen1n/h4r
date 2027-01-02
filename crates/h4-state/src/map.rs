//! The ground of the adventure map and the objects standing on it.

use serde::{Deserialize, Serialize};

use crate::army::BonusSource;
use crate::town::Town;
use crate::{Color, Pos, Resources};

/// Terrain ids of the game's enum (`h4_formats::map::TERRAIN_NAMES`) that the rules need
/// to tell apart. The others are only looked at by the drawing code.
pub mod terrain {
    pub const WATER: u8 = 0;
    pub const RIVER: u8 = 9;

    /// Water and rivers, which armies on foot don't cross. Lava and ice carry them.
    pub fn is_sea(terrain: u8) -> bool {
        matches!(terrain, WATER | RIVER)
    }

    /// Water, a river, lava or ice: what a cartographer counts as the sea.
    pub fn is_liquid(terrain: u8) -> bool {
        matches!(terrain, WATER | RIVER | 10 | 11)
    }
}

/// One tile. Only what the rules need is here; the picture (subtypes, transitions) is
/// drawn straight from the map file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tile {
    /// Terrain id, see [`terrain`].
    pub terrain: u8,
    /// 0 = no road, else 1 gravel, 2 dirt, 3 cobblestone.
    pub road: u8,
    /// An object stands here that nobody can walk through (a tree, a mountain, the body of
    /// a building).
    pub blocked: bool,
    /// Water that counts as land, because the land beside it reaches across the tile
    /// (`h4_rules::water`).
    pub dry: bool,
    /// A bridge covers the tile: it can be crossed although it is water.
    pub bridge: bool,
    /// Part of the map. A map is a diamond inside a square (`h4_formats::map::row_ranges`),
    /// the corners outside the diamond don't exist in the game.
    pub inside: bool,
}

impl Tile {
    /// Plain grass, nothing on it.
    pub const EMPTY: Tile = Tile { terrain: 1, road: 0, blocked: false, dry: false, bridge: false, inside: true };

    /// Water that no bridge crosses here.
    pub fn is_open_water(&self) -> bool {
        self.is_water() && !self.bridge
    }

    /// Water under the bridge too, if there is one: a ship passes below it.
    pub fn is_water(&self) -> bool {
        terrain::is_sea(self.terrain) && !self.dry
    }

    /// Whether a ship can be here.
    pub fn is_navigable(&self) -> bool {
        self.inside && !self.blocked && self.is_water()
    }

    /// Whether an army on foot can stand here.
    pub fn is_walkable(&self) -> bool {
        self.inside && !self.blocked && !self.is_open_water()
    }
}

/// All levels of the map, `size` × `size` tiles each.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdventureMap {
    pub size: i32,
    pub levels: u8,
    /// Level by level, then row by row.
    tiles: Vec<Tile>,
}

impl AdventureMap {
    /// A map of empty grass with no corners cut off, for tests and generated maps.
    pub fn new(size: i32, levels: u8) -> AdventureMap {
        let n = (size * size) as usize * levels as usize;
        AdventureMap { size, levels, tiles: vec![Tile::EMPTY; n] }
    }

    /// Whether `at` is on the square of the map (it may still be outside the diamond).
    pub fn contains(&self, at: Pos) -> bool {
        at.level < self.levels && (0..self.size).contains(&at.row) && (0..self.size).contains(&at.col)
    }

    pub(crate) fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    /// The tile at `at`, or `None` off the square.
    pub fn tile(&self, at: Pos) -> Option<&Tile> {
        self.index(at).map(|i| &self.tiles[i])
    }

    pub fn tile_mut(&mut self, at: Pos) -> Option<&mut Tile> {
        self.index(at).map(move |i| &mut self.tiles[i])
    }

    fn index(&self, at: Pos) -> Option<usize> {
        if !self.contains(at) {
            return None;
        }
        let per_level = (self.size * self.size) as usize;
        Some(at.level as usize * per_level + (at.row * self.size + at.col) as usize)
    }
}

/// Identifies an object for the whole game: objects can disappear (a chest is taken), and
/// ids are never given again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ObjectId(pub u32);

/// A place where an army can enter an object: by stepping from `outside` onto `inside`.
/// `inside` belongs to the object and is usually blocked, so the army stays outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Door {
    pub outside: Pos,
    pub inside: Pos,
}

/// An object that stays where it was put: a town, a mine, a chest, a tree...
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapObject {
    pub id: ObjectId,
    /// Model name, the resource is `adv_object.<model>`. For a random object, the model
    /// of what it became.
    pub model: String,
    /// Object type as the map stores it (`town`, `mine`, `decorative`...).
    pub type_name: String,
    /// The tile of the footprint's first cell.
    pub at: Pos,
    /// How many rows and columns the footprint covers.
    pub size: (i32, i32),
    pub owner: Option<Color>,
    /// Index of the object in the map file, to find what else the file says about it
    /// (scripts) until those are part of the state.
    pub map_index: Option<usize>,
    /// The tiles it blocks, to free them when it is taken away.
    pub blocks: Vec<Pos>,
    /// Where armies can enter it. Empty: nobody can.
    pub doors: Vec<Door>,
    /// The garrison the map put here has sworn to stay: it neither retreats nor surrenders.
    /// Only mines and gates have such, until somebody takes them.
    pub sworn: bool,
    pub content: Content,
}

/// What an object is to the rules, with everything about it that changes in a game.
/// Materials are indices into [`crate::Resources`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Content {
    /// Nothing the rules know about (yet).
    Plain,
    Town(Town),
    /// Gives its owner some of a material every day.
    Mine { material: usize },
    /// Gives its owner `amount` of `material` every week, the first time when it is taken.
    /// `source` is the material it is about (it may give gold instead); `None` is a windmill,
    /// which gives something else every time.
    Weekly { source: Option<usize>, material: usize, amount: i32, days_left: u32 },
    /// Creatures for hire. `stock` counts them in 1/14 of a creature, as the game does.
    Dwelling { creature: usize, stock: i32 },
    /// Things to take once. The object is gone then.
    Pile { material: usize, amount: i32 },
    Campfire { gold: i32, material: usize, amount: i32 },
    /// Gold that a hero may turn into experience.
    Chest { gold: i32 },
    /// An artifact (`h4_rules::artifacts::KEYWORDS`), lying on the ground or in a bag.
    Artifact { artifact: usize },
    /// Something that floats in the sea. It is gone when a ship has come to it.
    SeaFind(SeaFind),
    /// Potions in an abandoned wagon.
    Wagon { potions: Vec<usize> },
    /// A gem that makes one hero better for good.
    Gem(Gem),
    /// An altar that teaches one hero this primary skill or the next step of what belongs to
    /// it, and is gone then.
    Teacher { skill: u8 },
    /// Teaches this spell to every hero who has the skill for it.
    Shrine { spell: u8 },
    /// A library or a veterans' guild: for gold, one of the skills a hero has gets better.
    /// Bit i = skill i; `otherwise` is for a hero whom `first` can't help.
    School { first: u64, otherwise: u64 },
    /// Teaches heroes skills that they don't have yet.
    Academy(Academy),
    /// Every hero can gain a level here once, for gems or for gold.
    KnowledgeTree { wants_gems: bool },
    /// Gives every hero back so many percent of all its spell points a day.
    ManaWell { percent: i32 },
    /// Gives one hero twice its spell points, and then rests for so many days.
    ManaVortex { days_left: u32 },
    /// Everybody who comes gets a bonus for a while: luck, morale or movement.
    Bonus(BonusSource),
    /// A fountain that puts these spells on every hero for the next battle.
    HeroFountain { spells: Vec<u8> },
    /// Creatures sit on a treasure; they are the garrison of the object.
    Bank(Bank),
    /// Shows a part of the map to everybody who comes.
    Lookout(Lookout),
    /// An eye that the huts of its color look through (`color` as in [`Lookout::Hut`]).
    /// Nobody can enter it.
    Eye { color: usize },
    /// Carries an army on foot to another place. `name` is what the map calls this end of the
    /// way, usually nothing.
    Passage { passage: Passage, name: String },
    /// Sells ships to everybody of its owner's team.
    Shipyard,
    /// Lets the ships of its owner's team sail farther.
    Lighthouse,
}

/// What floats in the sea, and what whoever comes gets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SeaFind {
    /// The remains of a ship.
    Flotsam { gold: i32, wood: i32 },
    /// A sea chest has gold or an artifact in it.
    GoldChest { gold: i32 },
    ArtifactChest { artifact: usize },
    /// Somebody from a sunken ship, who gives an artifact to those who save him.
    Survivor { artifact: usize },
    /// A bottle with a message from the map maker, who may have left it empty.
    Bottle { text: String },
}

/// The ways between far places. A `group` is a number 0..6: only passages of the same group
/// belong together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Passage {
    /// Leads to every other gateway of its group.
    Gateway { group: u8 },
    /// Leads to every exit of its group, and nothing leads back.
    Entrance { group: u8 },
    /// The other end of an [`Passage::Entrance`]. It leads nowhere.
    Exit { group: u8 },
    /// Between the surface and the underground: there is one other end, or none if the map
    /// has too few of them.
    Tunnel { to: Option<ObjectId> },
    /// Over the water without a ship, to every other ferry of the map.
    Ferry,
}

/// Places that show the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lookout {
    /// A tower, a redwood tree or an ice spire: what is around it.
    Tower,
    /// A cartographer: a wide circle, over water wider still.
    Cartographer,
    /// A hut of the magi: what is around every eye of the same color
    /// (`h4_rules::vision::MAGI_COLORS`, not a player's color).
    Hut { color: usize },
}

/// A place that teaches new skills.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Academy {
    pub kind: AcademyKind,
    /// It is a witch's hut, a school of magic or a magic university, and not the one for warriors.
    pub magic: bool,
    /// The skills that fell to it when the game began (`h4_rules::hero_stats::SKILLS`).
    pub skills: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AcademyKind {
    /// The hut of a witch or a beastmaster: one skill, for nothing.
    Hut,
    /// A hero learns one of two skills, once in each school.
    School,
    /// Four skills, as many as a hero can pay for.
    University,
}

/// A creature bank.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Bank {
    /// Row of the game's table (`h4_rules::banks`).
    pub kind: usize,
    /// What has grown of each kind of creature but isn't a whole one yet, in 1/256.
    pub growth: Vec<i32>,
    /// What all the guards that have ever come make the treasure worth.
    pub value: i32,
    /// The treasure.
    pub materials: Resources,
    pub artifacts: Vec<usize>,
    /// Days until guards come to a beaten bank again.
    pub days_to_rest: u32,
}

/// The four gems, in the game's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gem {
    Opal,
    Sapphire,
    Ruby,
    Emerald,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_by_position() {
        let mut map = AdventureMap::new(4, 2);
        let under = Pos { level: 1, row: 3, col: 2 };
        map.tile_mut(under).expect("on the map").blocked = true;
        assert!(map.tile(under).expect("on the map").blocked);
        // the same tile on the surface is a different one
        assert!(!map.tile(Pos { level: 0, ..under }).expect("on the map").blocked);
        assert!(map.tile(Pos { level: 2, row: 0, col: 0 }).is_none());
        assert!(map.tile(Pos { level: 0, row: 4, col: 0 }).is_none());
        assert!(map.tile(Pos { level: 0, row: 0, col: -1 }).is_none());
    }
}
