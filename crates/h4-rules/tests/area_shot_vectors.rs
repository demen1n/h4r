//! Area shots against the original code: where a shot at a cell falls, its distance penalty
//! and whom it hits (`tools/testbench/area_shot.py`, `decomp/area_shot.md`).

use std::collections::BTreeMap;

use h4_rules::abilities;
use h4_rules::battle::area_shot::{aim, blast_of, cell_center, distance_to_edge};
use h4_rules::battle::shooting::{footprint_center, FireCell, FireField, FireStack};
use h4_rules::battlefield::CombatFootprint;

const VECTORS: &str = include_str!("area_shot_vectors.tsv");

fn numbers(text: &str) -> Vec<i32> {
    text.split(':').map(|n| n.parse().unwrap()).collect()
}

struct Creature {
    at: (i32, i32),
    size: i32,
    side: i32,
    alive: bool,
    sanctuary: bool,
    abilities: Vec<u8>,
}

impl Creature {
    fn parse(text: &str) -> Creature {
        let (body, own) = text.rsplit_once(':').unwrap();
        let n = numbers(body);
        let own = own.split(',').filter(|a| !a.is_empty()).map(|a| u8::from_str_radix(a, 16).unwrap()).collect();
        Creature { at: (n[0], n[1]), size: n[2], side: n[3], alive: n[4] != 0, sanctuary: n[5] != 0, abilities: own }
    }

    fn center(&self) -> (i32, i32) {
        footprint_center((self.at.0 * 16, self.at.1 * 16), self.size)
    }
}

struct Field {
    rows: Vec<Vec<i32>>,
    creatures: Vec<Creature>,
    cells: BTreeMap<(i32, i32), usize>,
}

impl FireField for Field {
    type Ref = usize;

    fn rows(&self) -> i32 {
        self.rows.len() as i32
    }

    fn row_bounds(&self, x: i32) -> (i32, i32) {
        (self.rows[x as usize][0], self.rows[x as usize][1])
    }

    fn cell(&self, x: i32, y: i32) -> FireCell<usize> {
        FireCell { creature: self.cells.get(&(x, y)).copied(), ..Default::default() }
    }

    fn stack(&self, i: usize) -> FireStack {
        let c = &self.creatures[i];
        FireStack {
            side: c.side != 0,
            effects: if c.sanctuary { vec![0x89] } else { Vec::new() },
            center: c.center(),
            ..Default::default()
        }
    }

    fn gate_open(&self) -> Option<bool> {
        None
    }
}

#[test]
fn shots_fall_and_hit_as_in_the_original() {
    let (mut checked, mut moved) = (0, 0);
    for line in VECTORS.lines().filter(|l| !l.starts_with('#')) {
        let (input, expected) = line.split_once(" -> ").unwrap();
        let fields: Vec<&str> = input.split(' ').collect();
        let creatures: Vec<Creature> = fields[2].split(';').map(Creature::parse).collect();
        let mut cells = BTreeMap::new();
        for (i, c) in creatures.iter().enumerate().filter(|(_, c)| c.alive) {
            let mask = CombatFootprint { size: c.size as u8 };
            for x in 0..c.size {
                for y in (0..c.size).filter(|&y| mask.contains(x, y)) {
                    cells.insert((c.at.0 + x, c.at.1 + y), i);
                }
            }
        }
        let field = Field { rows: fields[1].split(';').map(numbers).collect(), creatures, cells };
        let cell = numbers(fields[3]);
        let cell = (cell[0], cell[1]);
        let blast = blast_of(usize::try_from(fields[0].parse::<i32>().unwrap()).ok());

        let hit = |cell| -> Vec<usize> {
            let caught = |(i, c): (usize, &Creature)| {
                let distance = distance_to_edge(c.center(), c.size, cell_center(cell));
                let spared = blast.fiery && distance > 0 && c.abilities.contains(&abilities::FIRE_RESISTANCE);
                (c.alive && !c.sanctuary && !spared && distance < blast.radius).then_some(i)
            };
            field.creatures.iter().enumerate().filter_map(caught).collect()
        };
        let me = &field.creatures[0];
        let falls = aim(&field, 0, cell, field.cells.get(&cell).copied())
            .filter(|&at| hit(at).iter().any(|&i| field.creatures[i].side != me.side));
        // The exe asks for the distance penalty here too, but divides the distance by 16
        // twice, so it always comes out as 1.
        let penalty = u8::from(falls.is_some());
        let falls_text = falls.map_or("-".into(), |at| format!("{}:{}", at.0, at.1));
        let hit: Vec<String> = hit(cell).iter().map(usize::to_string).collect();
        let hit = if hit.is_empty() { "-".into() } else { hit.join(",") };
        assert_eq!(format!("{falls_text} {penalty} {hit}"), expected, "{line}");
        moved += usize::from(falls.is_some_and(|at| at != cell));
        checked += 1;
    }
    assert_eq!(checked, 600);
    assert!(moved > 30, "the near side is tried only {moved} times");
}
