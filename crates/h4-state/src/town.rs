//! A town: what is built in it and who can be hired there.

use serde::{Deserialize, Serialize};

/// Dwellings in a town, building numbers 12..=19: two of each creature level.
pub const DWELLINGS: usize = 8;

/// A set of buildings, one bit for each number of the game's enum
/// (`h4_rules::towns::building`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildingSet(pub u64);

impl BuildingSet {
    pub fn of(buildings: &[usize]) -> BuildingSet {
        let mut set = BuildingSet::default();
        buildings.iter().for_each(|&b| set.insert(b));
        set
    }

    pub fn contains(self, building: usize) -> bool {
        building < 64 && self.0 >> building & 1 == 1
    }

    pub fn insert(&mut self, building: usize) {
        assert!(building < 64, "the game has 43 buildings, not {building}");
        self.0 |= 1 << building;
    }

    pub fn iter(self) -> impl Iterator<Item = usize> {
        (0..64).filter(move |&b| self.contains(b))
    }
}

/// The owner is in `MapObject::owner`; the garrison is an army of the state
/// (`MapArmy::garrison_of`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Town {
    pub name: String,
    /// Index into `h4_rules::creatures::TOWN_TYPES`.
    pub town_type: usize,
    pub built: BuildingSet,
    /// Buildings the map forbids here.
    pub forbidden: BuildingSet,
    /// Only one building a day.
    pub built_today: bool,
    /// Days until the tavern has another hero; 0: one is there.
    pub days_to_hero: u32,
    /// Days until the mana vortex can be used again.
    pub days_to_vortex: u32,
    /// Creatures for hire, by dwelling (building number minus 12), in 1/700 of a creature.
    pub population: [i32; DWELLINGS],
    /// All spells the mage guild and the libraries can ever teach, chosen when the game
    /// starts (`h4_rules::spells::KEYWORDS`). What is built decides which of them are open.
    pub guild: Vec<u8>,
}
