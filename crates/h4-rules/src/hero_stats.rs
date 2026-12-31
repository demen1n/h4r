//! What a hero is worth in battle: hit points, damage, attack, defense, shots and
//! abilities from its level, skills, permanent bonuses and artifacts.
//!
//! In the exe `t_hero` and `t_creature` answer the same virtual questions (the part at
//! `+8`, vftables VA `0x989298` and `0x984624`), so a battle treats a hero as a stack of
//! one. A creature answers from its table row, a hero by the formulas below. They are
//! checked against the original code in `tests/hero_stats_vectors.rs`; notes are in
//! `decomp/hero_stats.md`.

use std::collections::BTreeMap;

use h4_state::army::Hero;
use serde::{Deserialize, Serialize};

use crate::abilities;
use crate::artifact_effects::{worn_effects, Does, Whom};
use crate::heroes::{BASE_CLASSES, CLASSES};

/// Skill names in the order of the game's skill enum (keyword table at VA `0x994504`).
/// The first nine are the primary skills.
pub const SKILLS: [&str; 36] = [
    "tactics", "toughness", "scouting", "nobility", "life", "order", "death", "chaos", "nature",
    "offense", "defense", "leadership", "combat", "archery", "resistance", "pathfinding",
    "seamanship", "stealth", "estates", "mining", "diplomacy", "healing", "spirit",
    "resurrection", "enchantment", "mind", "charm", "black", "demonology", "necromancy",
    "conjuration", "pyromancy", "sorcery", "herbalism", "meditation", "summoning",
];

/// Numbers of the skills this module asks for. Mind the names: the interface calls
/// `COMBAT` "melee", and `TOUGHNESS` is the primary skill "combat".
pub mod skill {
    pub const TACTICS: u8 = 0;
    pub const TOUGHNESS: u8 = 1;
    pub const SCOUTING: u8 = 2;
    pub const OFFENSE: u8 = 9;
    pub const DEFENSE: u8 = 10;
    pub const LEADERSHIP: u8 = 11;
    pub const COMBAT: u8 = 12;
    pub const ARCHERY: u8 = 13;
    pub const RESISTANCE: u8 = 14;
    pub const PATHFINDING: u8 = 15;
    pub const SEAMANSHIP: u8 = 16;
    pub const STEALTH: u8 = 17;
    pub const ESTATES: u8 = 18;
    pub const MINING: u8 = 19;
    pub const DIPLOMACY: u8 = 20;
    pub const RESURRECTION: u8 = 23;
    pub const CHARM: u8 = 26;
    pub const NECROMANCY: u8 = 29;
    pub const SUMMONING: u8 = 35;
}

/// The secondary skills that add spell points (VA `0x989000`).
pub(crate) const SPELL_POINT_SKILLS: [u8; 5] = [21, 24, 27, 30, 33];

// Each table starts with the value without the skill, then basic .. grandmaster.
/// Defense by `TOUGHNESS` (VA `0x989170`).
const DEFENSE: [f32; 6] = [1.0, 1.5, 2.0, 3.0, 4.0, 6.0];
/// What an attack divides the target's defense bonus by: `COMBAT` (VA `0x989188`) in
/// melee, `ARCHERY` (VA `0x9891a0`) when shooting.
const REDUCTION_MELEE: [f32; 6] = [1.0, 1.5, 2.0, 3.0, 4.0, 6.0];
const REDUCTION_RANGED: [f32; 6] = [1.0, 1.0, 1.5, 2.0, 2.0, 2.0];
/// Attack by the same two skills (VA `0x9891b8` and `0x9891d0`).
const ATTACK_MELEE: [f32; 6] = [1.0, 1.5, 2.0, 3.0, 4.0, 4.0];
const ATTACK_RANGED: [f32; 6] = [0.7, 1.0, 1.5, 2.0, 3.0, 3.0];

/// A value the game asks for separately in melee and for shots.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ByAttack<T> {
    pub melee: T,
    pub ranged: T,
}

impl<T: Copy> ByAttack<T> {
    pub fn of(&self, ranged: bool) -> T {
        if ranged {
            self.ranged
        } else {
            self.melee
        }
    }
}

/// What the hero's artifacts add. The game walks the equipment for each of these
/// (`331bb0`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArtifactBonuses {
    pub hit_points_percent: i32,
    /// In hundredths of the attack or defense value: 10 is one point of the tables.
    pub attack_melee: i32,
    pub attack_ranged: i32,
    pub defense_melee: i32,
    pub defense_ranged: i32,
    pub speed: i32,
    pub spell_points: i32,
    pub abilities: Vec<u8>,
}

impl ArtifactBonuses {
    /// Of everything the hero wears.
    pub fn of(hero: &Hero) -> ArtifactBonuses {
        let mut sums = ArtifactBonuses::default();
        for (whom, does) in worn_effects(hero) {
            if !matches!(whom, Whom::Wearer | Whom::Everybody) {
                continue;
            }
            let add = |number: &mut i32, counts: bool, more: i32| *number += if counts { more } else { 0 };
            match does {
                Does::HitPoints(n) => sums.hit_points_percent += n,
                Does::Attack(n, attacks) => {
                    add(&mut sums.attack_melee, attacks.melee, n);
                    add(&mut sums.attack_ranged, attacks.ranged, n);
                }
                Does::Defense(n, attacks) => {
                    add(&mut sums.defense_melee, attacks.melee, n);
                    add(&mut sums.defense_ranged, attacks.ranged, n);
                }
                Does::Speed(n) => sums.speed += n,
                Does::SpellPoints(n) => sums.spell_points += n,
                Does::Ability(ability) => sums.abilities.push(ability),
                _ => {}
            }
        }
        sums
    }
}

/// A hero's numbers for one battle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeroStats {
    pub hit_points: i32,
    pub damage_low: i32,
    pub damage_high: i32,
    /// Attack and defense in the exe's units: a tenth of the creature table's numbers.
    pub attack: ByAttack<f32>,
    pub defense: ByAttack<f32>,
    pub defense_reduction: ByAttack<f32>,
    pub speed: i32,
    pub shots: i32,
    pub spell_points: i32,
    /// Numbers of the creature ability enum, ascending.
    pub abilities: Vec<u8>,
    /// Index into [`crate::creatures::TOWN_TYPES`].
    pub alignment: usize,
}

/// Skills the class starts with, all basic (records at VA `0x989440`). The game gives
/// them to a hero that has no skill at all when it is placed on the map (`331560`).
pub fn starting_skills(class: usize) -> BTreeMap<u8, u8> {
    let skills = BASE_CLASSES.get(class).map_or(&[][..], |_| CLASSES[class].skills);
    skills.iter().map(|&s| (s, 0)).collect()
}

/// A hero's battle numbers with everything it wears, before any spell on it.
pub fn stats_of_hero(hero: &Hero) -> Result<HeroStats, String> {
    hero_stats(hero, &ArtifactBonuses::of(hero))
}

/// The same with the artifacts given apart, as the reference vectors have them.
pub fn hero_stats(hero: &Hero, artifacts: &ArtifactBonuses) -> Result<HeroStats, String> {
    let class = BASE_CLASSES.get(hero.class).ok_or_else(|| format!("unknown hero class {}", hero.class))?;
    if let Some((skill, mastery)) = hero.skills.iter().find(|(&s, &m)| usize::from(s) >= SKILLS.len() || m > 4) {
        return Err(format!("hero skill {skill} with mastery {mastery} does not exist"));
    }
    // Levels past this are impossible in the game and would overflow the formulas.
    let level = i32::try_from(hero.level).ok().filter(|l| (1..=10_000).contains(l)).ok_or("impossible hero level")?;
    // Row of a table above: 0 without the skill, 1 basic .. 5 grandmaster.
    let row = |skill: u8| hero.skills.get(&skill).map_or(0, |&mastery| usize::from(mastery) + 1);
    let (toughness, combat, archery) = (row(skill::TOUGHNESS), row(skill::COMBAT), row(skill::ARCHERY));

    // `32a180`: 100, ten more for each level after the first.
    let hit_points = (artifacts.hit_points_percent + 100) * ((level * 100 - 100) / 10 + 100) / 100;

    // `329f80`: ten, and ten per mastery step of each magic skill that gives points.
    let from_skills: i32 = SPELL_POINT_SKILLS.iter().map(|&s| row(s) as i32 * 10).sum();
    let spell_points = (10 + from_skills + artifacts.spell_points + hero.bonuses.spell_points).max(0);

    // `32a280`. An artifact can make a shooter of a hero without the skill.
    let is_shooter = archery > 0 || artifacts.abilities.contains(&abilities::RANGED);
    let shots = match (is_shooter, archery) {
        (false, _) => 0,
        (true, 5) => 24,
        (true, _) => 12,
    };

    Ok(HeroStats {
        hit_points,
        // `32a020`, `32a0c0`: 16-24, growing by a tenth of that each level
        damage_low: (level * 16 - 16) / 10 + 16,
        damage_high: (level * 24 - 24) / 10 + 24,
        attack: ByAttack {
            // `332020`: a permanent attack point is worth less when shooting
            melee: attack(ATTACK_MELEE[combat], artifacts.attack_melee, hero.bonuses.attack, 0.1),
            ranged: attack(ATTACK_RANGED[archery], artifacts.attack_ranged, hero.bonuses.attack, 0.07),
        },
        defense: ByAttack {
            melee: defense(DEFENSE[toughness], artifacts.defense_melee, hero.bonuses.defense),
            ranged: defense(DEFENSE[toughness], artifacts.defense_ranged, hero.bonuses.defense),
        },
        defense_reduction: ByAttack { melee: REDUCTION_MELEE[combat], ranged: REDUCTION_RANGED[archery] },
        // `32a200`
        speed: (artifacts.speed + hero.bonuses.speed + 6).max(1),
        shots,
        spell_points,
        abilities: hero_abilities(combat, archery, &artifacts.abilities),
        alignment: class.alignment,
    })
}

/// `332020`. The exe adds in 53-bit x87 registers and stores a float at the end.
fn attack(from_skill: f32, artifacts: i32, bonus: i32, per_point: f64) -> f32 {
    let sum = f64::from(artifacts) * f64::from(0.01f32) + f64::from(from_skill) + f64::from(bonus) * per_point;
    at_least_half(sum)
}

/// `331f80`. Unlike the attack, skill and bonus are rounded to a float first.
fn defense(from_skill: f32, artifacts: i32, bonus: i32) -> f32 {
    let own = (f64::from(bonus) * 0.1 + f64::from(from_skill)) as f32;
    at_least_half(f64::from(artifacts) * f64::from(0.01f32) + f64::from(own))
}

fn at_least_half(value: f64) -> f32 {
    value.max(0.5) as f32
}

/// `330d50`: what the artifacts give, and what the masteries of melee and archery do.
/// The arguments are table rows: 0 without the skill, 5 grandmaster.
fn hero_abilities(combat: usize, archery: usize, from_artifacts: &[u8]) -> Vec<u8> {
    let own = [
        (abilities::FIRST_STRIKE, combat >= 3),
        (abilities::STRIKES_TWICE, combat >= 5),
        (abilities::NORMAL_MELEE, true),
        (abilities::RANGED, archery >= 1),
        // the enum calls it a siege machine: shots pass over obstacles
        (abilities::SIEGE_MACHINE, archery >= 2),
        (abilities::LONG_RANGE, archery >= 3),
        (abilities::RANGED_FIRST_STRIKE, archery >= 4),
        (abilities::SHOOTS_TWICE, archery >= 5),
    ];
    let mut all: Vec<u8> = own.iter().filter(|(_, has)| *has).map(|(a, _)| *a).collect();
    all.extend_from_slice(from_artifacts);
    all.sort_unstable();
    all.dedup();
    all
}

/// Change a hero so that it keeps the same share of its health, in whole percent. A hero with
/// impossible numbers (they are refused when a battle starts) keeps its wounds.
///
/// A hero with less than one percent of its health would be left with nothing: the exe
/// computes just that (`32bc30`), and what it makes of a living hero with no health isn't
/// known. Ours keeps one hit point.
pub fn keep_health_share(hero: &mut Hero, change: impl FnOnce(&mut Hero)) {
    let health = |hero: &Hero| stats_of_hero(hero).map(|s| s.hit_points);
    let old = health(hero);
    change(hero);
    if let (Ok(old @ 1..), Ok(new)) = (old, health(hero)) {
        let left = new * ((old - hero.wounds) * 100 / old) / 100;
        let least = i32::from(hero.wounds < old).min(new);
        hero.wounds = new - left.max(least);
    }
}

/// Change what a hero wears: its wounds stay the same number (`78d70`, `32a2c0` don't touch
/// them), whatever its health becomes.
///
/// Without a ring of health a hero can have more wounds than health. In the game it is then
/// out of action until it is healed overnight (`331870`), which our state can't tell yet.
/// Ours keeps one hit point (#356).
pub fn keep_wounds(hero: &mut Hero, change: impl FnOnce(&mut Hero)) {
    change(hero);
    if let Ok(stats) = stats_of_hero(hero) {
        let most = if hero.dead { stats.hit_points } else { stats.hit_points - 1 };
        hero.wounds = hero.wounds.min(most);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hero_at_deaths_door_survives_a_new_level() {
        let mut hero = Hero::new(10, true);
        hero.level = 14;
        hero.wounds = 229; // of 230: less than one percent is left
        keep_health_share(&mut hero, |hero| hero.level += 1);
        assert_eq!(hero.wounds, 239);
    }

    #[test]
    fn a_fresh_barbarian() {
        let mut hero = Hero::new(10, true);
        hero.skills = starting_skills(10);
        let stats = hero_stats(&hero, &ArtifactBonuses::default()).unwrap();
        assert_eq!((stats.hit_points, stats.damage_low, stats.damage_high, stats.speed), (100, 16, 24, 6));
        assert_eq!((stats.attack.melee, stats.defense.melee, stats.shots), (1.5, 1.5, 0));
    }

    #[test]
    fn impossible_heroes_are_errors() {
        let check = |change: fn(&mut Hero)| {
            let mut hero = Hero::new(0, true);
            change(&mut hero);
            hero_stats(&hero, &ArtifactBonuses::default()).is_err()
        };
        assert!(check(|h| h.class = 11));
        assert!(check(|h| h.level = 0));
        assert!(check(|h| { h.skills.insert(36, 0); }));
        assert!(check(|h| { h.skills.insert(1, 5); }));
    }
}
