//! A hero's numbers in battle compared with answers recorded from the original exe
//! (`tools/testbench/hero_stats.py`). Runs without the game.
use std::collections::BTreeMap;

use h4_rules::hero_stats::{hero_stats, ArtifactBonuses};
use h4_state::army::{Hero, HeroBonuses};

fn ints(field: &str) -> Vec<i32> {
    field.split(',').map(|n| n.parse().unwrap()).collect()
}

fn ability_list(field: &str) -> Vec<u8> {
    field.split(',').filter(|a| *a != "-").map(|a| u8::from_str_radix(a, 16).unwrap()).collect()
}

#[test]
fn hero_stats_match_the_original() {
    let mut cases = 0;
    for line in include_str!("hero_stats_vectors.tsv").lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let (input, answer) = line.split_once(" -> ").unwrap();
        let f: Vec<&str> = input.split(' ').collect();
        let own = ints(f[1]);
        let skills: BTreeMap<u8, u8> = f[2]
            .split(',')
            .filter(|s| *s != "-")
            .map(|s| s.split_once(':').unwrap())
            .map(|(skill, mastery)| (skill.parse().unwrap(), mastery.parse().unwrap()))
            .collect();
        let hero = Hero {
            level: f[0].parse().unwrap(),
            skills,
            bonuses: HeroBonuses { attack: own[0], defense: own[1], speed: own[2], spell_points: own[3] },
            ..Hero::new(0, true)
        };
        let (sums, values) = (ints(f[3]), ints(f[4]));
        let artifacts = ArtifactBonuses {
            hit_points_percent: sums[0],
            spell_points: sums[1],
            speed: sums[2],
            attack_melee: values[0],
            attack_ranged: values[1],
            defense_melee: values[2],
            defense_ranged: values[3],
            abilities: ability_list(f[5]),
        };
        let stats = hero_stats(&hero, &artifacts).unwrap();

        let parts: Vec<&str> = answer.split(" | ").collect();
        let numbers: Vec<i32> = parts[0].split(' ').map(|n| n.parse().unwrap()).collect();
        let ours = [stats.hit_points, stats.damage_low, stats.damage_high, stats.speed, stats.shots, stats.spell_points];
        assert_eq!(numbers, ours, "{line}");
        // Bit for bit: the ratio of these floats decides the damage.
        let floats: Vec<u32> = parts[1].split(' ').map(|n| u32::from_str_radix(n, 16).unwrap()).collect();
        let ours = [stats.attack, stats.defense, stats.defense_reduction]
            .iter()
            .flat_map(|v| [v.melee.to_bits(), v.ranged.to_bits()])
            .collect::<Vec<_>>();
        assert_eq!(floats, ours, "{line}");
        assert_eq!(ability_list(parts[2]), stats.abilities, "{line}");
        cases += 1;
    }
    assert_eq!(cases, 600);
}
