//! Armies, creature stacks, heroes and artifacts as stored in `.h4c` maps.
//!
//! An army (`t_creature_array`, read at rva `640830`) is a u16 version (0) and seven slots.
//! Each slot starts with a byte saying what is in it (rva `640680`): 0xff nothing,
//! 0 a creature stack, 1 a hero. Heroes are big: they carry their own name, skills,
//! spells, artifacts and events.

use crate::map_script::{read_owned_events, text, zero_version, OwnedEvents};
use crate::reader::{bad, Reader};
use crate::Result;

/// Artifact types are below this (checked by the reader at rva `664410`).
const ARTIFACT_COUNT: u16 = 249;
/// These two artifact types (scroll and potion, judging by their behaviour) carry a spell.
const ARTIFACTS_WITH_SPELL: [u16; 2] = [0x7c, 0xa6];

/// `t_artifact` (rva `664410`): u16 type, plus u16 spell for scrolls/potions.
/// Returns the artifact type; the spell is checked but dropped.
pub(crate) fn read_artifact(r: &mut Reader) -> Result<u16> {
    let at = r.pos;
    let kind = r.u16()?;
    if kind >= ARTIFACT_COUNT {
        return bad(format!("artifact type {kind} at {at:#x}"));
    }
    if ARTIFACTS_WITH_SPELL.contains(&kind) {
        r.u16()?;
    }
    Ok(kind)
}

/// One slot of an army.
#[derive(Debug, Clone)]
pub enum Stack {
    Empty,
    Creatures { kind: i16, count: i16, artifacts: Vec<u16> },
    Hero(Box<Hero>),
}

/// Seven slots.
#[derive(Debug, Clone)]
pub struct Army {
    pub stacks: Vec<Stack>,
}

/// `t_creature_array::read` (rva `640830`).
pub(crate) fn read_army(r: &mut Reader) -> Result<Army> {
    zero_version(r, "army")?;
    let mut stacks = Vec::with_capacity(7);
    for _ in 0..7 {
        stacks.push(read_stack(r)?);
    }
    Ok(Army { stacks })
}

fn read_stack(r: &mut Reader) -> Result<Stack> {
    let at = r.pos;
    match r.u8()? {
        0xff => Ok(Stack::Empty),
        0 => {
            // t_creature::read (rva 63dc20): version 0/1, type (-1 = random?), count,
            // since version 1 artifacts carried by the stack (rva 653390)
            let version = r.u16()?;
            if version > 1 {
                return bad(format!("creature stack: unknown version {version} at {at:#x}"));
            }
            let kind = r.u16()? as i16;
            let count = r.u16()? as i16;
            let artifacts = if version >= 1 { read_artifact_list(r)? } else { Vec::new() };
            Ok(Stack::Creatures { kind, count, artifacts })
        }
        1 => Ok(Stack::Hero(Box::new(read_hero(r)?))),
        other => bad(format!("army slot kind {other} at {at:#x}")),
    }
}

/// u16 count + artifacts (rva `653390`).
fn read_artifact_list(r: &mut Reader) -> Result<Vec<u16>> {
    let n = r.u16()?;
    (0..n).map(|_| read_artifact(r)).collect()
}

/// How many skills the game has, primary and secondary together.
pub const SKILL_COUNT: usize = 36;

/// A hero placed on the map or inside an army.
#[derive(Debug, Clone)]
pub struct Hero {
    /// Portrait / hero id; -1 = random.
    pub portrait: i16,
    /// Class (0..=10 a base class: knight, priest, lord, mage, death knight, necromancer,
    /// thief, sorcerer, archer, druid, barbarian) and gender (1 male, 0 female); -1 = random.
    /// Meanings from the exe's class table and hero model code, see `h4_rules::heroes`.
    pub class: i8,
    pub gender: i8,
    /// Level; 0 = the least level that explains the skills (rva `331560`).
    pub level: i8,
    /// Permanent bonuses the hero comes with, added to `t_hero +0x18, +0x20, +0x28, +0x2c`:
    /// attack, defense, speed and spell points.
    pub attack_bonus: u16,
    pub defense_bonus: u16,
    pub speed_bonus: u8,
    pub spell_points_bonus: u8,
    /// Custom name and biography (empty = the default for the portrait).
    pub name: String,
    pub biography: String,
    /// Mastery of each skill in the order of the game's skill enum
    /// (`h4_rules::hero_stats::SKILLS`): -1 none, 0 basic .. 4 grandmaster. `None` if the
    /// map stores no skills; the game then gives the starting skills of the class.
    pub skills: Option<[i8; SKILL_COUNT]>,
    /// The spells the hero knows besides those its skills bring.
    pub spells: SpellSet,
    /// Artifacts in the 14 equipment slots.
    pub equipped: Vec<Option<u16>>,
    pub backpack: Vec<u16>,
    pub events: OwnedEvents,
}

/// The map reader of `t_hero` (rva `72f470`), versions 8..10.
pub(crate) fn read_hero(r: &mut Reader) -> Result<Hero> {
    let at = r.pos;
    let version = r.u16()?;
    if !(8..=10).contains(&version) {
        return bad(format!("hero: unknown version {version} at {at:#x}"));
    }
    let portrait = r.u16()? as i16;
    let class = r.u8()? as i8;
    let gender = r.u8()? as i8;
    let level = r.u8()? as i8;
    let (attack_bonus, defense_bonus) = if version < 10 {
        (r.u16()?, r.u16()?)
    } else {
        (u16::from(r.u8()?), u16::from(r.u8()?))
    };
    let speed_bonus = r.u8()?;
    let spell_points_bonus = r.u8()?;
    let name = text(r)?;
    let biography = text(r)?;
    let skills = if r.u8()? != 0 {
        let mut skills = [-1i8; SKILL_COUNT];
        for (skill, &byte) in skills.iter_mut().zip(r.take(SKILL_COUNT)?) {
            *skill = byte as i8;
            // the game refuses the map too
            if !(-1..=4).contains(skill) {
                return bad(format!("hero: skill mastery {skill} at {at:#x}"));
            }
        }
        Some(skills)
    } else {
        None
    };
    let spells = read_spell_set(r)?;
    // rva 72f8d0: 14 equipment slots, each a presence byte and an artifact
    let mut equipped = Vec::with_capacity(14);
    for _ in 0..14 {
        equipped.push(if r.u8()? != 0 { Some(read_artifact(r)?) } else { None });
    }
    let backpack = read_artifact_list(r)?;
    let events = read_owned_events(r, 3)?;
    if version >= 9 {
        r.u8()?;
    }
    Ok(Hero {
        portrait,
        class,
        gender,
        level,
        attack_bonus,
        defense_bonus,
        speed_bonus,
        spell_points_bonus,
        name,
        biography,
        skills,
        spells,
        equipped,
        backpack,
        events,
    })
}

/// A set of spells (rva `865e40` -> `865bf0`): u8 version, then a bit set.
/// Version 0 has 184 bits (23 bytes); versions 1 and 2 have 24 bytes.
pub(crate) fn read_spell_set(r: &mut Reader) -> Result<SpellSet> {
    let at = r.pos;
    let bytes = match r.u8()? {
        0 => 23,
        1 | 2 => 24,
        v => return bad(format!("spell set: unknown version {v} at {at:#x}")),
    };
    Ok(SpellSet(r.take(bytes)?.to_vec()))
}

/// A set of spells as maps store it: bit i of the bytes, the lowest first, is spell i of the
/// game's enum (`h4_rules::spells::KEYWORDS`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpellSet(pub Vec<u8>);

impl SpellSet {
    pub fn contains(&self, spell: usize) -> bool {
        self.0.get(spell / 8).is_some_and(|byte| byte >> (spell % 8) & 1 == 1)
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.0.len() * 8).filter(|&spell| self.contains(spell))
    }
}

/// A set of skills (rva `858150`): u8 version 0, then 5 bytes (36 bits). Bit i = skill i.
pub(crate) fn read_skill_set(r: &mut Reader) -> Result<u64> {
    let at = r.pos;
    let version = r.u8()?;
    if version != 0 {
        return bad(format!("skill set: unknown version {version} at {at:#x}"));
    }
    // the first byte has the lowest skills
    Ok(r.take(5)?.iter().rev().fold(0, |bits, &b| bits << 8 | u64::from(b)))
}
