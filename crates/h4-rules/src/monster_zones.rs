//! The zones of armies on the adventure map: the tiles around an army where it stops whoever
//! it is at war with. The rules are the game's, see `decomp/monster_zones.md`.
//!
//! A zone is the square of 5 by 5 tiles around the army, as far as it can walk there: woods,
//! water and other armies cut it off. Every tile of it knows the step that leads back to the
//! army ([`Mark::toward`]). An army that hides better than the other one scouts has nothing to
//! fear from it.
//!
//! What zones do to a walk is in [`crate::movement`].

use std::collections::HashSet;

use h4_state::army::{ArmyId, MapArmy};
use h4_state::map::AdventureMap;
use h4_state::{GameState, Pos};

use crate::creatures::CreatureStats;
use crate::movement::{hostile, is_at_sea, living, step, DIRECTIONS};
use crate::vision::{army_scouting, army_stealth};

/// How many tiles a zone reaches from its army.
const REACH: i32 = 2;
/// The side of the square, and how many tiles it has.
const SIDE: i32 = 2 * REACH + 1;
const TILES: usize = (SIDE * SIDE) as usize;
/// What the steps of a zone cost. Only used to find the shortest way back to the army.
const STRAIGHT: i32 = 2;
const DIAGONAL: i32 = 3;

/// A tile in a zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    /// The first step of the way to the army whose zone it is, an index into
    /// [`DIRECTIONS`].
    pub toward: usize,
    /// How long that way is; 0 is the army's own tile.
    pub distance: i32,
}

/// The zones on one level of the map that matter to one army.
pub struct Zones {
    size: i32,
    level: u8,
    marks: Vec<Option<Mark>>,
}

/// What stands on the map, gathered once for all zones.
struct Ground<'a> {
    map: &'a AdventureMap,
    /// Doors of objects: from where, and into which tile.
    doors: HashSet<(Pos, Pos)>,
    armies: HashSet<Pos>,
}

impl<'a> Ground<'a> {
    fn of(state: &'a GameState) -> Ground<'a> {
        Ground {
            map: &state.map,
            doors: state.objects.iter().flat_map(|o| &o.doors).map(|d| (d.outside, d.inside)).collect(),
            armies: state.armies.iter().filter(|a| a.garrison_of.is_none()).map(|a| a.at).collect(),
        }
    }
}

impl Zones {
    fn empty(size: i32, level: u8) -> Zones {
        Zones { size, level, marks: vec![None; (size * size) as usize] }
    }

    /// The zones of all enemies of `walker` for which `counts` is true (`98600`). Garrisons
    /// have none: they stay inside.
    pub fn around(
        state: &GameState,
        walker: &MapArmy,
        creatures: &[CreatureStats],
        counts: impl Fn(&MapArmy) -> bool,
    ) -> Zones {
        let mut zones = Zones::empty(state.map.size, walker.at.level);
        // The zones of armies on land end at the water, and those at sea at the shore. Those at
        // sea have none here yet, so there nobody is stopped.
        if is_at_sea(state, walker) {
            return zones;
        }
        // goes through all objects of the map: only if there is a zone to draw
        let mut ground = None;
        let stealth = army_stealth(&walker.army);
        for army in &state.armies {
            let enemy = army.garrison_of.is_none()
                && !is_at_sea(state, army)
                && army.at.level == walker.at.level
                && hostile(state, walker.owner, army.owner)
                && living(&army.army).next().is_some();
            if enemy && counts(army) {
                zones.add(ground.get_or_insert_with(|| Ground::of(state)), army.at, army_scouting(&army.army, creatures), stealth);
            }
        }
        zones
    }

    /// The zone a tile is in. Where several meet, the army with the shortest way there has it.
    pub fn at(&self, at: Pos) -> Option<Mark> {
        let inside = at.level == self.level && (0..self.size).contains(&at.row) && (0..self.size).contains(&at.col);
        inside.then(|| self.marks[self.index(at)])?
    }

    /// Whose zone a tile is in: the marks lead there (`fe380`).
    pub fn holder(&self, state: &GameState, at: Pos) -> Option<ArmyId> {
        let mut here = at;
        // the distance gets smaller with every step, so the way ends
        while let Some(mark) = self.at(here) {
            if mark.distance == 0 {
                return state.army_at(here).map(|a| a.id);
            }
            here = step(here, mark.toward);
        }
        None
    }

    fn index(&self, at: Pos) -> usize {
        (at.row * self.size + at.col) as usize
    }

    /// Add the zone of one army (`97b90`; 300 maps compared with the exe).
    ///
    /// Not done: edges of tiles that can't be crossed, which our maps don't have, and the sea.
    fn add(&mut self, ground: &Ground, army: Pos, scouting: i32, stealth: i32) {
        let index = self.index(army);
        self.marks[index] = Some(Mark { toward: 0, distance: 0 });
        // so near an army notices the hidden a level better
        if scouting + 1 < stealth {
            return;
        }
        // The square around the army: the length of the shortest way to each tile so far.
        let mut best = [None; TILES];
        best[TILES / 2] = Some(0);
        // Tiles to go on from, the nearest first and among equals the first one found.
        let mut open = vec![(0, army)];
        while let Some(next) = (0..open.len()).min_by_key(|&i| open[i].0) {
            let (length, here) = open.remove(next);
            for toward_next in 0..DIRECTIONS.len() {
                let to = step(here, toward_next);
                let Some(tile) = ground.map.tile(to).filter(|t| t.inside) else { continue };
                // An army or a door is part of the zone, but the zone doesn't go on behind it.
                // (Nor do trees: the game marks them too if they are across a corner, which
                // makes no difference to anybody.)
                let enters = ground.doors.contains(&(here, to)) || ground.armies.contains(&to);
                let taken = tile.blocked || enters;
                let diagonal = toward_next % 2 == 1;
                if taken && !enters && !diagonal {
                    continue;
                }
                let (rows, cols) = (to.row - army.row, to.col - army.col);
                if rows.abs() > REACH || cols.abs() > REACH || apart(to, army) < apart(here, army) {
                    continue;
                }
                let distance = length + if diagonal { DIAGONAL } else { STRAIGHT };
                let shortest = &mut best[((rows + REACH) * SIDE + cols + REACH) as usize];
                if shortest.is_some_and(|known| known <= distance) || tile.is_open_water() {
                    continue;
                }
                let index = self.index(to);
                // the army that was first keeps a tile as near to it as to this one
                if self.marks[index].is_some_and(|other| other.distance <= distance) {
                    continue;
                }
                *shortest = Some(distance);
                self.marks[index] = Some(Mark { toward: (toward_next + 4) % 8, distance });
                if !taken {
                    open.push((distance, to));
                }
            }
        }
    }
}

/// Rows and columns between two tiles together.
fn apart(a: Pos, b: Pos) -> i32 {
    (a.row - b.row).abs() + (a.col - b.col).abs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use h4_state::map::{terrain, Tile};

    /// The marks the game itself makes (`tools/testbench/monster_zones.py`).
    #[test]
    fn as_in_the_exe() {
        let vectors = include_str!("../tests/monster_zones_vectors.tsv");
        let numbers = |s: &str| s.split_whitespace().map(|n| n.parse().unwrap()).collect::<Vec<i32>>();
        let mut compared = 0;
        for line in vectors.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
            let (given, expected) = line.split_once(" -> ").unwrap();
            let [stealth, armies, rows]: [&str; 3] = given.split(" | ").collect::<Vec<_>>().try_into().unwrap();
            let rows: Vec<&str> = rows.split(' ').collect();
            let size = rows.len() as i32;
            let mut map = AdventureMap::new(size, 1);
            let (mut doors, mut standing) = (HashSet::new(), HashSet::new());
            for (row, line) in (0..).zip(&rows) {
                for (col, letter) in (0..).zip(line.chars()) {
                    let at = Pos { level: 0, row, col };
                    let blocked = matches!(letter, '#' | 'o');
                    let terrain = if letter == '~' { terrain::WATER } else { 1 };
                    *map.tile_mut(at).unwrap() = Tile { blocked, terrain, ..Tile::EMPTY };
                    match letter {
                        'o' => drop(doors.insert((Pos { row: row + 1, ..at }, at))),
                        'A' => drop(standing.insert(at)),
                        _ => {}
                    }
                }
            }
            let ground = Ground { map: &map, doors, armies: standing };
            let mut zones = Zones::empty(size, 0);
            for army in armies.split("; ").map(numbers) {
                let at = Pos { level: 0, row: army[0], col: army[1] };
                zones.add(&ground, at, army[2], stealth.parse().unwrap());
            }
            let mut marks = Vec::new();
            for row in 0..size {
                for col in 0..size {
                    if let Some(mark) = zones.at(Pos { level: 0, row, col }) {
                        marks.push(vec![row, col, mark.toward as i32, mark.distance, 1]);
                    }
                }
            }
            assert_eq!(marks, expected.split("; ").map(numbers).collect::<Vec<_>>(), "{given}");
            compared += 1;
        }
        assert_eq!(compared, 300);
    }
}
