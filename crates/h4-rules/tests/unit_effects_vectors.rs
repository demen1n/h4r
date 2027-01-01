//! The numbers that effects change on a battle unit, against the exe's own getters
//! (`tools/testbench/unit_effects.py`).

use h4_rules::battle::unit_effects::{
    attack_with_effects, damage_with_effects, defense_with_effects, luck_with_effects, resistance, speed_with_effects,
    Surroundings,
};
use h4_rules::battle::influence::Footing;

#[test]
fn effects_change_a_unit_as_in_the_exe() {
    let mut cases = 0;
    for line in include_str!("unit_effects_vectors.tsv").lines().filter(|l| !l.starts_with('#')) {
        let (input, answer) = line.split_once(" -> ").unwrap();
        let input: Vec<&str> = input.split(' ').collect();
        let n: Vec<i32> = input[..16].iter().map(|f| f.parse().unwrap()).collect();
        let ids = |field: &str| -> Vec<u8> {
            field.split(',').filter(|id| *id != "-").map(|id| u8::from_str_radix(id, 16).unwrap()).collect()
        };
        let (abilities, effects) = (ids(input[16]), ids(input[17]));
        let tenth = |n: i32| (f64::from(n) * 0.1) as f32;

        let around = Surroundings {
            attack: n[8],
            defense: n[9],
            footing: Footing { cover: n[12] == 1, mired: n[13] == 1 },
            in_tower: n[15] == 1,
            at_sea: n[14] == 1,
        };
        let at_sea_speed = if n[14] == 1 { 2 } else { 0 };
        let attack = |ranged| attack_with_effects(tenth(n[0]), ranged, &around, &effects).to_bits();
        let defense = |ranged| defense_with_effects(tenth(n[1]), ranged, n[7] == 1, &around, &effects).to_bits();
        let (low, high) = damage_with_effects(n[2], n[3], &effects);
        let ours = format!(
            "{:08x} {:08x} {:08x} {:08x} {low} {high} {} {} {}",
            attack(false),
            attack(true),
            defense(false),
            defense(true),
            speed_with_effects(n[4] + n[10] + at_sea_speed, &effects),
            luck_with_effects(n[11], &effects),
            resistance(n[5], u8::try_from(n[6]).ok(), &abilities, &effects),
        );
        assert_eq!(ours, answer, "{line}");
        cases += 1;
    }
    assert_eq!(cases, 532);
}
