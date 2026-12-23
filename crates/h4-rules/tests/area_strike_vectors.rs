//! Who a spreading melee blow hits, against lists built by the original code
//! (`tools/testbench/area_strike.py`, `decomp/area_strike.md`).

use h4_rules::abilities;
use h4_rules::battle::area_strike::{others_hit, spread, Stander};
use h4_rules::battle::Side;

const VECTORS: &str = include_str!("area_strike_vectors.tsv");

fn numbers(text: &str) -> Vec<i32> {
    text.split(':').map(|n| n.parse().unwrap()).collect()
}

/// A creature and its abilities, from `x:y:size:side:alive:sanctuary:abilities`.
fn creature(text: &str) -> (Stander, Vec<u8>) {
    let (body, own) = text.rsplit_once(':').unwrap();
    let own: Vec<u8> = own.split(',').filter(|a| !a.is_empty()).map(|a| u8::from_str_radix(a, 16).unwrap()).collect();
    let n = numbers(body);
    let stander = Stander {
        at: (n[0], n[1]),
        size: n[2] as u8,
        side: if n[3] == 0 { Side::Attacker } else { Side::Defender },
        alive: n[4] != 0,
        sanctuary: n[5] != 0,
        fire_resistance: own.contains(&abilities::FIRE_RESISTANCE),
    };
    (stander, own)
}

#[test]
fn the_same_creatures_are_hit_as_in_the_original() {
    let mut checked = 0;
    for line in VECTORS.lines().filter(|l| !l.starts_with('#')) {
        let (input, expected) = line.split_once(" -> ").unwrap();
        let fields: Vec<&str> = input.split(' ').collect();
        let rows: Vec<Vec<i32>> = fields[1].split(';').map(numbers).collect();
        let (standers, own): (Vec<_>, Vec<_>) = fields[2].split(';').map(creature).unzip();
        let on_field = |(x, y): (i32, i32)| {
            usize::try_from(x).ok().and_then(|x| rows.get(x)).is_some_and(|r| r[0] <= y && y < r[1])
        };
        let long_weapon = own[0].contains(&abilities::LONG_WEAPON);
        let hit = others_hit(&standers, 0, 1, spread(&own[0]).unwrap(), long_weapon, on_field);
        let expected: Vec<usize> = expected.split(',').filter_map(|i| i.parse().ok()).collect();
        assert_eq!(hit, expected, "{line}");
        checked += 1;
    }
    assert_eq!(checked, 400);
}
