//! What a won battle brings: experience and its split among the heroes, creatures raised
//! by necromancy, own losses brought back by the resurrection skill.
//!
//! Every function here is compared with the original code in
//! `tests/battle_rewards_vectors.rs`; notes are in `decomp/battle_outcome.md`.

use h4_state::army::SLOTS;

/// Skill numbers (`hero_stats::SKILLS`).
pub const SKILL_RESURRECTION: u8 = 23;
pub const SKILL_NECROMANCY: u8 = 29;

/// The game has no experience table past this level.
/// Nobody gets higher.
pub const LAST_LEVEL: u32 = 70;

/// Percent of the own losses that come back, by mastery (VA `0x989234`).
const RESURRECTION_PERCENT: [i32; 5] = [20, 30, 40, 45, 50];
/// Percent of the killed experience that rises, by mastery (VA `0x989204`).
const NECROMANCY_PERCENT: [i64; 5] = [10, 15, 20, 25, 30];
/// The most experience worth of undead a hero of level 1 raises (VA `0x99039c`).
const NECROMANCY_LIMIT: [i64; 5] = [40, 80, 120, 160, 200];
/// What necromancy raises: creature ids of the skeleton, the ghost and the vampire.
pub const RAISED: [usize; 3] = [53, 25, 61];
/// The best of `RAISED` each mastery can raise (list at VA `0xa7937c`).
const BEST_RAISED: [usize; 5] = [0, 0, 1, 1, 2];

/// Experience a hero needs for `level` (`32b470`): 0, 1000, 2000, then each step is a
/// fifth longer than the one before, in whole hundreds.
pub fn experience_for_level(level: u32) -> u32 {
    let (mut before, mut here) = (0u32, 1000u32);
    if level < 2 {
        return before;
    }
    // The table starts with three fixed numbers, so the first two steps are equal.
    let mut step = 1000u32;
    for reached in 2..level.min(LAST_LEVEL) {
        if reached > 2 {
            // The exe multiplies by 0.012, drops the fraction and multiplies by 100.
            step = (f64::from(here - before) * 0.012) as u32 * 100;
        }
        before = here;
        here += step;
    }
    here
}

/// The highest level this much experience is enough for.
pub fn level_for_experience(experience: u32) -> u32 {
    (2..=LAST_LEVEL).take_while(|&level| experience_for_level(level) <= experience).last().unwrap_or(1)
}

/// What killing a hero is worth (`330820`). A creature is worth its table experience.
pub fn hero_experience_value(level: u32) -> i64 {
    (i64::from(level) + 1) * 100
}

/// Split experience among an army's heroes (`240e40`). `levels` has the level of every
/// living hero by slot. A hero's share is proportional to level + 2, and every point is
/// given away. The player's level limit is not modelled: our state has none.
pub fn share_experience(amount: i32, levels: [Option<u32>; SLOTS]) -> [i32; SLOTS] {
    let mut shares = [0; SLOTS];
    let weight = |level: u32| i64::from(level) + 2;
    let mut weights_left: i64 = levels.iter().flatten().map(|&l| weight(l)).sum();
    let mut left = amount.max(0);
    for (share, level) in shares.iter_mut().zip(levels) {
        let Some(level) = level else { continue };
        // Of what the heroes before this one have left, so that rounding loses nothing.
        *share = ((weight(level) * i64::from(left)) as f64 / weights_left as f64 + 0.5) as i32;
        left -= *share;
        weights_left -= weight(level);
    }
    shares
}

/// Creatures of one kind killed in the battle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Killed {
    pub count: i32,
    /// Experience of one creature.
    pub experience: i32,
    /// Undead, mechanical and elemental creatures leave nothing to raise.
    pub raisable: bool,
}

/// The hero who raises the dead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Necromancer {
    /// 0 basic .. 4 grandmaster.
    pub mastery: u8,
    pub level: u32,
    /// What artifacts add to the skill, percent (`3320d0`).
    pub artifacts_percent: i32,
    /// 10 for each town of the player with the building that helps necromancy.
    pub towns_percent: i32,
    /// The player holds the death grail.
    pub death_grail: bool,
}

/// Creatures necromancy raises from the killed (`3fbae0`): index into [`RAISED`] and the
/// number. `experience` is what one skeleton, ghost and vampire is worth.
pub fn necromancy(hero: &Necromancer, killed: &[Killed], experience: [i32; 3]) -> Option<(usize, i32)> {
    let mastery = usize::from(hero.mastery.min(4));
    let mut limit = NECROMANCY_LIMIT[mastery];
    limit += (i64::from(hero.level) - 1) * limit / 10;
    let mut percent = NECROMANCY_PERCENT[mastery] + i64::from(hero.artifacts_percent) + i64::from(hero.towns_percent);
    if hero.death_grail {
        limit += limit / 2;
        percent += 10;
    }
    let percent = percent.min(100);

    let (mut worth, mut bodies) = (0i64, 0i64);
    for k in killed.iter().filter(|k| k.raisable) {
        let raised = i64::from(k.count) * i64::from(k.experience) * percent / 100;
        if raised > 0 {
            worth += raised;
            bodies += i64::from(k.count);
        }
    }
    let worth = worth.min(limit);
    // The best creature the experience is enough for.
    let kind = (0..=BEST_RAISED[mastery]).rev().find(|&k| i64::from(experience[k]) <= worth)?;
    let each = i64::from(experience[kind]).max(1);
    // Rounded to the nearest number, but no more than one from each body.
    let number = ((worth + each / 2) / each).min(bodies);
    (worth > 0 && number > 0).then(|| (kind, i32::try_from(number).unwrap_or(i32::MAX)))
}

/// How many of `lost` creatures the skill brings back after a won battle (`3fb9f6`). Not
/// for undead, mechanical and elemental ones; the caller leaves those out. `percent` is
/// [`resurrection_percent`].
pub fn resurrected(percent: i32, lost: i32) -> i32 {
    i32::try_from(i64::from(lost) * i64::from(percent) / 100).unwrap_or(i32::MAX)
}

/// The power of the skill resurrection (`3320d0`), percent of the fallen; artifacts add to it.
pub fn resurrection_percent(mastery: u8, artifacts_percent: i32) -> i32 {
    RESURRECTION_PERCENT[usize::from(mastery.min(4))] + artifacts_percent
}

/// The power of the skill necromancy without what towns add.
pub fn necromancy_percent(mastery: u8, artifacts_percent: i32) -> i32 {
    NECROMANCY_PERCENT[usize::from(mastery.min(4))] as i32 + artifacts_percent
}
