//! Casting spells in battle (`decomp/combat_magic.md`): who can cast what, what it costs, how
//! strong it is, whom it may be aimed at and what it does.
//!
//! In the exe every group of spells is a class of its own. The ordinary ones differ in little,
//! so here a spell is a line of [`rules_of`]: what it does to one unit ([`Works`]), on whom
//! ([`Aim`]), and for a mass spell which single spell it repeats. Spells that aren't in that
//! list can't be cast yet: [`BattleState::castable`] leaves
//! them out. How spells work on a place is in [`super::area_spells`], how they bring new
//! units or raise the dead in [`super::summoning`], how they guard units and steal in
//! [`super::guarding_spells`], and how they move units and change the
//! ground in [`super::moving_spells`].

use super::after_hit::AfterHit;
use super::area_shot::cell_center;
use super::area_spells::{half, Burst, SpellTarget};
use super::facing;
use super::fire_field::{position_in_sixteenths, BattleFire};
use super::move_command::MoveReport;
use super::path_prepare::angle;
use super::shooting::{footprint_center, trace_line_of_fire, LineOfFire};
use super::state::{BattleState, BattleUnit, CombatEvent, UnitId, UnitKind};
use super::unit_effects::{damage_through, spell, HEALED_AWAY};
use crate::abilities;
use crate::effects::{effect, flag};
use crate::magic::SCHOOL_SKILLS;
use crate::spells::spells_of_creature;

/// The skill that makes the spells of each school stronger (VA `0x989014`).
const POWER_SKILLS: [u8; 5] = [22, 25, 28, 31, 34];
/// Sorcery, which makes damaging spells stronger still.
const SORCERY: u8 = 32;
/// What it adds, percent: without the skill, basic .. grandmaster (VA `0x989110`).
const SORCERY_BONUS: [i32; 6] = [0, 20, 40, 60, 80, 100];

/// Damage for each spell point spent under a spell shackle (`211ec0`).
const SHACKLE_DAMAGE: i32 = 10;

/// Whom a spell is aimed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aim {
    /// One unit of the caster's choice.
    Unit,
    /// Everybody it works on, at once.
    All,
    /// Only the one who casts it.
    Caster,
    /// A cell: everybody whose edge is nearer to its middle than this, in 1/16 of a cell.
    Around { radius: i32 },
    /// Around a unit, which isn't hurt itself, or around a cell.
    Ring,
    /// Everybody ahead of the caster, who first walks up to an enemy as if to strike it.
    Front,
    /// One unit and a direction to push it in.
    Push,
    /// One unit and a place for it.
    Teleport,
    /// One friend that will suffer for another.
    Martyr,
    /// One friend that dies, and another that gets its life.
    Sacrifice,
    /// A stroke over free cells, as many of them as the spell is strong.
    Draw,
}

/// The size of a fireball and of the clouds (`318110`), and of an inferno (`318660`).
const SMALL: Aim = Aim::Around { radius: 0x40 };
const LARGE: Aim = Aim::Around { radius: 0x70 };

/// What a spell does to a unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Works {
    /// Leaves an effect, if it gets past the resistance (`2145c0`).
    Effect,
    /// Damage, less by the resistance (`21ae60`, `21a310`).
    Damage,
    /// Poison and plague: resistance makes them weaker (`21b500`, `38e6b0`).
    Sickness,
    /// Kills outright (`21d1b0`).
    Death,
    /// Heals wounds (`21bd10`).
    Bandage,
    /// Heals wounds and takes sickness off (`21c1d0`).
    Heal,
    /// Takes curses off (`21c5b0`).
    Exorcism,
    /// Damage, half of which goes to the caster (`38eff0`).
    Drain,
    /// Damage that goes on to the next unit, and the next ([`BattleState::chain`]).
    Chain,
    /// Brings the creatures of the spell.
    Summon,
    /// Brings a likeness of a unit.
    Phantom,
    /// Makes undead of the bodies of a stack.
    Raise,
    /// Brings the dead of a stack back to life.
    Resurrect,
    /// Damage to the summoned, whole creatures of them.
    Banish,
    /// Puts a unit elsewhere.
    Carry,
    /// Makes quicksand.
    Sand,
    /// One unit takes the damage of another.
    Martyr,
    /// One stack dies so that the dead of another come back.
    Sacrifice,
    /// Takes curses off, closes wounds and raises dead heroes.
    Intervene,
    /// Takes a blessing from an enemy for a friend.
    Steal,
    /// Takes all of them from everybody.
    StealAll,
}

impl Works {
    /// Whether the spell brings a unit that needs a place on the field.
    fn needs_room(self) -> bool {
        matches!(self, Works::Summon | Works::Phantom | Works::Raise)
    }
}

/// How a spell is cast.
pub(super) struct Rules {
    pub(super) aim: Aim,
    pub(super) works: Works,
    /// The spell whose conditions each unit has to meet and whose effect stays on it: a mass
    /// spell is a single one cast on many (pairs at VA `0x98bf08`).
    pub(super) single: u8,
    /// A magic mirror sends it back. It doesn't if the spell isn't aimed at anybody. Spells
    /// aimed at places have reflections of their own.
    pub(super) mirrored: bool,
}

/// `None` for a spell these rules don't have yet.
pub(super) fn rules_of(id: u8) -> Option<Rules> {
    let on = |aim, works, single| Some(Rules { aim, works, single, mirrored: aim == Aim::Unit });
    let mass = |works, single| Some(Rules { aim: Aim::All, works, single, mirrored: true });
    match id {
        effect::ANTI_MAGIC
        | effect::BERSERK
        | effect::BLESS
        | effect::BLIND
        | effect::BLOODLUST
        | effect::CANCELLATION
        | effect::CONFUSION
        | effect::COWARDICE
        | effect::CURSE
        | effect::DISPEL
        | effect::DRAGON_STRENGTH
        | effect::FEAR
        | effect::FIREBREATHING
        | effect::FIRST_STRIKE
        | effect::FLIGHT
        | effect::FORGETFULNESS
        | effect::FORTUNE
        | effect::GIANT_STRENGTH
        | effect::GUARDIAN_ANGEL
        | effect::HASTE
        | effect::HOLY_ARMOR
        | effect::HOLY_RETRIBUTION
        | effect::HYPNOTIZE
        | effect::MAGIC_LEECH
        | effect::MAGIC_MIRROR
        | effect::MISFORTUNE
        | effect::NATURE_HASTE
        | effect::ORDER_SLOW
        | effect::PAIN_MIRROR
        | effect::BLUR
        | effect::POWER_DRAIN
        | effect::PRECISION
        | effect::PROTECTION_FROM_CHAOS
        | effect::PROTECTION_FROM_DEATH
        | effect::PROTECTION_FROM_NATURE
        | effect::PROTECTION_FROM_ORDER
        | effect::RAY_OF_SUFFERING
        | REFLEXES
        | effect::REGENERATION
        | effect::SLAYER
        | effect::SLOW
        | effect::SNAKE_STRIKE
        | effect::SONG_OF_PEACE
        | effect::SORROW
        | effect::SPELL_SHACKLE
        | effect::SPIRITUAL_FERVOR
        | effect::STONESKIN
        | effect::SUMMON_STINKBUG
        | effect::TERRAIN_WALK
        | effect::TERROR
        | effect::VAMPIRIC_TOUCH
        | effect::WEAKNESS => on(Aim::Unit, Works::Effect, id),
        effect::CELESTIAL_ARMOR => on(Aim::Caster, Works::Effect, id),
        effect::DIVINE_PROTECTION
        | effect::EVIL_HOUR
        | effect::MANA_FLARE
        | effect::PRAYER
        | effect::SACRED_GROUND
        | effect::SANCTUARY => {
            on(Aim::All, Works::Effect, id)
        }
        // disintegrate, fire bolt, holy word, ice bolt, implosion, lightning, magic arrow, magic fist
        0x1a | 0x27 | spell::HOLY_WORD | 0x3f | 0x41 | effect::LIGHTNING | 0x47 | 0x48 => {
            on(Aim::Unit, Works::Damage, id)
        }
        // armageddon: nobody is spared, and nobody aims it
        0x04 => on(Aim::All, Works::Damage, id),
        // fireball, kreegan fire
        0x2b | 0x43 => on(SMALL, Works::Damage, id),
        // inferno
        0x42 => on(LARGE, Works::Damage, id),
        // cloud of confusion
        0x13 => on(SMALL, Works::Effect, effect::CONFUSION),
        effect::DESPAIR | effect::CHOKING_GAS => on(SMALL, Works::Effect, id),
        // fire ring
        0x29 => on(Aim::Ring, Works::Damage, id),
        // burning hands
        0x0e => on(Aim::Front, Works::Damage, id),
        // chain lightning
        0x11 => on(Aim::Unit, Works::Chain, id),
        effect::POISON => on(Aim::Unit, Works::Sickness, id),
        effect::PLAGUE => on(Aim::All, Works::Sickness, id),
        effect::LIFE_DRAIN => on(Aim::All, Works::Drain, id),
        spell::HAND_OF_DEATH => on(Aim::Unit, Works::Death, id),
        spell::BIND_WOUND => on(Aim::Unit, Works::Bandage, id),
        spell::HEAL => on(Aim::Unit, Works::Heal, id),
        spell::EXORCISM => on(Aim::Unit, Works::Exorcism, id),
        effect::CLONE | effect::ILLUSIONARY_ALLY => on(Aim::Unit, Works::Phantom, id),
        effect::ANIMATE_DEAD
        | effect::DEATH_CALL
        | effect::RAISE_GHOST
        | effect::RAISE_SKELETONS
        | effect::RAISE_VAMPIRES => on(Aim::Unit, Works::Raise, id),
        effect::RESURRECTION => on(Aim::Unit, Works::Resurrect, id),
        effect::REBIRTH => on(Aim::Caster, Works::Resurrect, id),
        spell::DISPLACEMENT => on(Aim::Push, Works::Carry, id),
        spell::TELEPORT => on(Aim::Teleport, Works::Carry, id),
        effect::MARTYR => on(Aim::Martyr, Works::Martyr, id),
        effect::SACRIFICE => on(Aim::Sacrifice, Works::Sacrifice, id),
        effect::DIVINE_INTERVENTION => on(Aim::All, Works::Intervene, id),
        effect::STEAL_ENCHANTMENT => on(Aim::Unit, Works::Steal, id),
        effect::STEAL_ALL => on(Aim::All, Works::StealAll, id),
        spell::QUICKSAND => on(Aim::Draw, Works::Sand, id),
        // banish
        0x05 => on(Aim::Unit, Works::Banish, id),
        // `summon elf` .. `summon wolf` and `summon_waspwort`, but the boat is no creature and
        // the stinkbug is a curse
        0x9b..=0x9d | 0x9f..=0xad | 0xaf..=0xb1 | 0xbb => on(Aim::Caster, Works::Summon, id),
        0x50 => mass(Works::Effect, effect::BLESS),
        0x51 => mass(Works::Effect, effect::CANCELLATION),
        0x52 => mass(Works::Effect, effect::CURSE),
        0x53 => mass(Works::Effect, effect::DISPEL),
        0x54 => mass(Works::Exorcism, spell::EXORCISM),
        0x55 => mass(Works::Effect, effect::FIRST_STRIKE),
        0x56 => mass(Works::Effect, effect::FORTUNE),
        0x57 => mass(Works::Effect, effect::NATURE_HASTE),
        0x58 => mass(Works::Heal, spell::HEAL),
        0x59 => mass(Works::Effect, effect::MISFORTUNE),
        0x5a => mass(Works::Effect, effect::PRECISION),
        0x5b => mass(Works::Effect, effect::PROTECTION_FROM_CHAOS),
        0x5c => mass(Works::Effect, effect::PROTECTION_FROM_DEATH),
        0x5d => mass(Works::Effect, effect::PROTECTION_FROM_NATURE),
        0x5e => mass(Works::Effect, effect::PROTECTION_FROM_ORDER),
        0x5f => mass(Works::Effect, effect::SLAYER),
        0x60 => mass(Works::Effect, effect::ORDER_SLOW),
        0x61 => mass(Works::Effect, effect::SNAKE_STRIKE),
        0x62 => mass(Works::Effect, effect::SORROW),
        0x63 => mass(Works::Effect, effect::SPIRITUAL_FERVOR),
        0x64 => mass(Works::Effect, effect::WEAKNESS),
        0x7f => mass(Works::Effect, effect::BLUR),
        // bloodfrenzy, divine aura, divine retribution, greater forgetfulness
        0x0c => mass(Works::Effect, effect::BLOODLUST),
        0x1d => mass(Works::Effect, effect::HOLY_ARMOR),
        0x20 => mass(Works::Damage, spell::HOLY_WORD),
        0x34 => mass(Works::Effect, effect::FORGETFULNESS),
        _ => None,
    }
}

/// `reflexes`: one blow more.
const REFLEXES: u8 = 0x82;

/// Whether these rules can cast the spell at all. A book may have others.
pub fn has_rules(spell: u8) -> bool {
    rules_of(spell).is_some()
}

/// A spell the active unit can cast now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellOption {
    pub spell: u8,
    /// Spell points it takes.
    pub cost: i32,
    /// Its strength: damage, hit points healed, creatures killed. 0 if it has none.
    pub power: i32,
    pub aim: Aim,
    /// Whom it can be aimed at; for [`Aim::All`] everybody it is going to work on. For spells
    /// aimed at a place, the enemies it works on: whether it gets to them is
    /// [`BattleState::aim_spell`]'s to say. For a drawn one, the caster. For a sacrifice, those
    /// who can die; who can get their life is [`BattleState::heirs`]. Never empty.
    pub targets: Vec<UnitId>,
}

/// What came of a spell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastReport {
    pub caster: UnitId,
    pub spell: u8,
    pub cost: i32,
    pub target: SpellTarget,
    /// The way to the enemy, for [`Aim::Front`].
    pub walked: Option<MoveReport>,
    /// Where it burst, if it is aimed at a place, and then where mirrors sent it.
    pub bursts: Vec<Burst>,
    /// What it did, in order.
    pub after: Vec<AfterHit>,
}

impl BattleState {
    /// The spells a unit has for battles, by number (`32dba0`, `256cc0`). A hero also needs
    /// the skill of the school. What books and scrolls add isn't here (#107).
    pub fn known_spells(&self, id: UnitId) -> Vec<u8> {
        let Some(unit) = self.unit(id) else { return Vec::new() };
        let known: Vec<u8> = match &unit.kind {
            UnitKind::Creature { creature, .. } => spells_of_creature(*creature).to_vec(),
            UnitKind::Hero { hero, .. } => {
                let skilled = |spell: &u8| {
                    self.spells().get(*spell).is_some_and(|record| {
                        let skill = record.school.map(|school| SCHOOL_SKILLS as u8 + school);
                        let mastery = skill.and_then(|s| hero.skills.get(&s)).map_or(0, |m| m + 1);
                        record.level <= mastery
                    })
                };
                hero.spells.iter().copied().filter(skilled).collect()
            }
        };
        known.into_iter().filter(|&s| self.spells().get(s).is_some_and(|r| r.in_battle)).collect()
    }

    /// Spell points a unit pays for a spell (`1eb9c0`).
    pub fn spell_cost(&self, caster: UnitId, spell: u8) -> i32 {
        let (Some(unit), Some(record)) = (self.unit(caster), self.spells().get(spell)) else { return 0 };
        let mut cost = record.cost;
        for dearer in [effect::POWER_DRAIN, effect::MAGIC_LEECH] {
            if unit.has_effect(dearer) {
                cost += record.cost;
            }
        }
        if unit.has_effect(effect::MANA_FLARE) {
            cost -= 2;
        }
        cost.max(1)
    }

    /// How strong a spell of this unit is: damage, hit points, creatures (heroes `32db20`,
    /// creatures `23d8c0`).
    pub fn spell_power(&self, caster: UnitId, spell: u8) -> i32 {
        let (Some(unit), Some(record)) = (self.unit(caster), self.spells().get(spell)) else { return 0 };
        let power = match &unit.kind {
            UnitKind::Hero { hero, .. } => {
                // One more than the mastery, 0 without the skill.
                let step = |skill: u8| hero.skills.get(&skill).map_or(0, |&m| usize::from(m) + 1);
                let skill = record.school.and_then(|s| POWER_SKILLS.get(usize::from(s)));
                let mut percent = 100 + 20 * skill.map_or(0, |&s| step(s) as i32);
                if record.flags & flag::DAMAGE != 0 {
                    percent += SORCERY_BONUS[step(SORCERY).min(5)];
                }
                record.power(i32::try_from(hero.level).unwrap_or(i32::MAX), percent)
            }
            // Everybody of the stack is reborn, also the dead.
            UnitKind::Creature { .. } if spell == effect::REBIRTH => {
                record.power(0, unit.body.initial_count.saturating_mul(100))
            }
            // A stack casts as one, and what hurts or brings life grows with its number.
            UnitKind::Creature { stats, .. }
                if spell == effect::RESURRECTION || record.flags & (flag::DAMAGE | flag::SUMMONING) != 0 =>
            {
                record.power(0, stats.spell_power.saturating_mul(unit.body.count))
            }
            UnitKind::Creature { .. } => record.power(0, 100),
        };
        // A spell with a creature of its own brings so many that their experience is that of
        // its strength (`465490`).
        match self.summon_of(spell) {
            Some(summon) => (power / summon.stats.experience.max(1)).max(1),
            None => power,
        }
    }

    /// Whether a living unit has a spell that makes undead of bodies, and the points for it.
    pub fn can_raise_dead(&self, caster: UnitId) -> bool {
        let Some(unit) = self.unit(caster).filter(|u| u.alive()) else { return false };
        let raises = |spell: &u8| rules_of(*spell).is_some_and(|r| r.works == Works::Raise);
        let mut known = self.known_spells(caster).into_iter().filter(raises);
        known.any(|spell| self.spell_cost(caster, spell) <= unit.body.spell_points)
    }

    /// Everything a unit can cast now: what it knows and can pay for, if there is somebody to
    /// cast it on.
    pub fn castable(&self, caster: UnitId) -> Result<Vec<SpellOption>, String> {
        let points = self.unit(caster).ok_or("unknown battle unit")?.body.spell_points;
        let mut options = Vec::new();
        for spell in self.known_spells(caster) {
            let (Some(rules), cost) = (rules_of(spell), self.spell_cost(caster, spell)) else { continue };
            if cost > points {
                continue;
            }
            // The battle has to know the creature.
            if self.spells().get(spell).is_some_and(|r| r.creature.is_some()) && self.summon_of(spell).is_none() {
                continue;
            }
            if spell == effect::SANCTUARY && self.sanctuary_is_too_soon(caster) {
                continue;
            }
            let works_on = |target: UnitId| match rules.aim {
                Aim::Caster if rules.works == Works::Summon => target == caster,
                Aim::Unit | Aim::Push | Aim::Teleport | Aim::Martyr => self.can_aim_spell(caster, spell, target),
                Aim::Sacrifice => !self.heirs(caster, target).is_empty(),
                Aim::Draw => target == caster,
                Aim::All if rules.works == Works::StealAll => self.can_be_robbed(caster, spell, target),
                Aim::All => self.can_be_affected(Some(caster), rules.single, target),
                Aim::Caster => target == caster && self.can_be_affected(Some(caster), spell, caster),
                Aim::Front => self.can_aim_spell(caster, spell, target),
                Aim::Around { .. } | Aim::Ring => {
                    let friends = self.unit(caster).zip(self.unit(target)).is_some_and(|(a, b)| a.has_friend(b));
                    !friends && self.can_be_affected(Some(caster), spell, target)
                }
            };
            let mut targets: Vec<UnitId> = self.units().iter().map(|u| u.id).filter(|&id| works_on(id)).collect();
            if rules.works.needs_room() {
                targets.retain(|&id| self.has_room_for(caster, spell, id));
            }
            // Nobody is a martyr for itself.
            let enough = if rules.aim == Aim::Martyr { 2 } else { 1 };
            if targets.len() >= enough {
                options.push(SpellOption { spell, cost, power: self.spell_power(caster, spell), aim: rules.aim, targets });
            }
        }
        Ok(options)
    }

    /// Whether the caster may choose this target (`1b73d0`): it works there, it isn't a
    /// kindness to an enemy or harm to a friend, and the caster sees the target if the spell
    /// needs that.
    pub(super) fn can_aim_spell(&self, caster: UnitId, spell: u8, target: UnitId) -> bool {
        if !self.can_be_affected(Some(caster), spell, target) {
            return false;
        }
        let (Some(from), Some(to)) = (self.unit(caster), self.unit(target)) else { return false };
        let harms = self.spells().has(spell, flag::CURSE | flag::DAMAGE | flag::SUMMONING);
        let helps = self.spells().has(spell, flag::BLESSING | flag::SUMMONING);
        // Who is neither (berserk, hypnotized) may be both blessed and cursed.
        if (from.has_enemy(to) && !harms) || (from.has_friend(to) && !helps) {
            return false;
        }
        if self.is_cowed_by(caster, target) {
            return false;
        }
        !self.spells().has(spell, flag::LINE_OF_SIGHT) || self.sees(from, to)
    }

    /// Nothing that stops a shot stands between two units, and nobody else either (`170690`).
    pub(super) fn sees(&self, from: &BattleUnit, to: &BattleUnit) -> bool {
        if from.id == to.id {
            return true;
        }
        let (Some(a), Some(b)) = (middle(from), middle(to)) else { return false };
        let effects = |id| self.unit(id).map_or(Vec::new(), |u| u.effect_ids().into_iter().map(u16::from).collect());
        let field = BattleFire { state: self, effects: &effects };
        let (hit, line) = trace_line_of_fire(&field, from.id, a, b, false, Some(to.id));
        line != LineOfFire::Blocked && hit == Some(to.id)
    }

    /// The caster pays for a spell (`211ec0`) and casts it (`214510`, `38d1f0`). Whether it may
    /// do so is [`BattleState::castable`] and [`BattleState::aim_spell`]; the caller has asked,
    /// and has walked to the enemy if the spell needs that.
    pub(super) fn cast(&mut self, caster: UnitId, spell: u8, target: SpellTarget) -> Result<CastReport, String> {
        let rules = rules_of(spell).ok_or("this spell can't be cast yet")?;
        let (cost, power) = (self.spell_cost(caster, spell), self.spell_power(caster, spell));
        let unit = self.unit_mut(caster)?;
        if cost > unit.body.spell_points {
            return Err("not enough spell points".into());
        }
        unit.body.spell_points -= cost;
        let targets = match rules.aim {
            Aim::Unit => vec![target.unit().ok_or("the spell needs a target")?],
            // It looks for them itself.
            Aim::All if rules.works == Works::StealAll => Vec::new(),
            Aim::All => self.units().iter().map(|u| u.id).collect(),
            Aim::Caster => vec![caster],
            // These have a list of their own.
            Aim::Around { .. } | Aim::Ring | Aim::Front => Vec::new(),
            Aim::Push | Aim::Teleport | Aim::Martyr | Aim::Sacrifice | Aim::Draw => Vec::new(),
        };
        self.log(CombatEvent::SpellCast { unit: caster, spell, cost, target: target.clone() });
        self.turn_to_cast(caster, &target)?;
        if spell == effect::SANCTUARY {
            self.sanctuary_was_cast(caster)?;
        }

        let mut after = Vec::new();
        let bursts = match rules.aim {
            Aim::Around { .. } | Aim::Ring | Aim::Front => {
                self.cast_around(caster, spell, &rules, power, &target, &mut after)?
            }
            Aim::Push | Aim::Teleport => {
                self.carry(caster, spell, &target, &mut after)?;
                Vec::new()
            }
            Aim::Martyr => {
                let SpellTarget::Martyr { martyr, ward } = target else { return Err("a martyr needs a ward".into()) };
                self.make_martyr(martyr, ward)?;
                after.push(AfterHit::Effect { unit: ward, effect: spell });
                Vec::new()
            }
            Aim::Sacrifice => {
                let SpellTarget::Sacrifice { victim, heir } = target else { return Err("a sacrifice needs two units".into()) };
                self.sacrifice(victim, heir, &mut after)?;
                Vec::new()
            }
            Aim::Draw => {
                self.lay_sand(&target)?;
                after.push(AfterHit::Quicksand);
                Vec::new()
            }
            Aim::All if rules.works == Works::StealAll => {
                self.steal_all(caster, spell, &mut after)?;
                Vec::new()
            }
            Aim::Unit | Aim::All | Aim::Caster => Vec::new(),
        };
        let mut drained = 0;
        for target in targets {
            if rules.aim == Aim::All && !self.can_be_affected(Some(caster), rules.single, target) {
                continue;
            }
            let worked = self.cast_on(caster, target, &rules, power, &mut after)?;
            if rules.works == Works::Drain {
                drained += worked.unwrap_or(0) / 2;
            }
            if rules.mirrored && worked.is_some() && self.unit(target).is_some_and(|u| u.has_magic_mirror()) {
                self.reflect(caster, target, spell, &rules, power, &mut after)?;
            }
        }
        if drained > 0 {
            self.take_life(caster, drained, &mut after)?;
        }
        self.pay_others(caster, cost, &mut after)?;
        self.settle(&mut after)?;
        Ok(CastReport { caster, spell, cost, target, walked: None, bursts, after })
    }

    /// The caster turns to the target, only in the four straight directions (`174a90`,
    /// `174810`).
    fn turn_to_cast(&mut self, caster: UnitId, target: &SpellTarget) -> Result<(), String> {
        let place = |id: UnitId| self.unit(id).and_then(middle).ok_or("the unit is not on the field");
        let from = place(caster)?;
        let to = match target {
            SpellTarget::Cell(cell) => cell_center(*cell),
            // to where the stroke ends (`3f1f90`)
            SpellTarget::Sand(cells) => cell_center(*cells.last().ok_or("an empty stroke")?),
            _ => match target.unit() {
                Some(unit) if unit != caster => place(unit)?,
                _ => return Ok(()),
            },
        };
        self.turn(caster, facing::quarter(angle((to.0 - from.0, to.1 - from.1))))
    }

    /// The spell works on one unit. `None` if it did nothing, otherwise the damage it did.
    pub(super) fn cast_on(
        &mut self,
        caster: UnitId,
        target: UnitId,
        rules: &Rules,
        power: i32,
        after: &mut Vec<AfterHit>,
    ) -> Result<Option<i32>, String> {
        let id = rules.single;
        let resisted = AfterHit::Resisted { unit: target };
        match rules.works {
            Works::Effect => {
                if !self.gets_through(caster, id, target) {
                    after.push(resisted);
                    return Ok(None);
                }
                self.add_effect(target, id, power)?;
                if id == effect::MAGIC_LEECH {
                    self.unit_mut(target)?.body.leech = Some(caster);
                }
                after.push(AfterHit::Effect { unit: target, effect: id });
            }
            Works::Damage | Works::Drain => return self.hurt(caster, target, id, power, after),
            Works::Chain => self.chain(caster, target, id, power, after)?,
            Works::Sickness => {
                let strength = self.harm(caster, target, id, power);
                if strength == 0 {
                    after.push(resisted);
                    return Ok(None);
                }
                self.add_effect(target, id, strength)?;
                after.push(AfterHit::Effect { unit: target, effect: id });
            }
            Works::Death => {
                if !self.gets_through(caster, id, target) {
                    after.push(resisted);
                    return Ok(None);
                }
                let number = power.min(self.unit(target).map_or(0, |u| u.body.count));
                let losses = self.kill(target, number)?;
                after.push(AfterHit::Damage { unit: target, effect: id, losses });
            }
            Works::Bandage | Works::Heal => {
                let (revived, healed) = self.heal(target, power, false)?;
                if rules.works == Works::Heal {
                    HEALED_AWAY.into_iter().try_for_each(|sickness| self.remove_effect(target, sickness))?;
                }
                after.push(AfterHit::Effect { unit: target, effect: id });
                after.push(AfterHit::Healed { unit: target, revived, healed });
            }
            Works::Summon | Works::Phantom | Works::Raise | Works::Resurrect => {
                self.cast_life(caster, target, rules.works, id, power, after)?;
            }
            Works::Banish => {
                let hit_points = self.unit(target).map_or(1, |u| u.hit_points());
                let damage = self.harm(caster, target, id, power) / hit_points * hit_points;
                return self.lose(target, id, damage, after);
            }
            Works::Intervene => self.intervene(target, id, power, after)?,
            Works::Steal => {
                if !self.steal(caster, target, after)? {
                    return Ok(None);
                }
            }
            // These don't work on one unit at a time.
            Works::Carry | Works::Sand | Works::Martyr | Works::Sacrifice | Works::StealAll => {
                return Err("this spell doesn't work on a unit by itself".into())
            }
            Works::Exorcism => {
                let curses = self.unit(target).map_or(Vec::new(), |u| self.curses_to_lift(u));
                curses.into_iter().try_for_each(|curse| self.remove_effect(target, curse))?;
                after.push(AfterHit::Effect { unit: target, effect: id });
            }
        }
        Ok(Some(0))
    }

    /// A spell takes hit points from a unit. `None` if it resisted all of it or is dead
    /// already, otherwise what it really lost.
    pub(super) fn hurt(
        &mut self,
        caster: UnitId,
        target: UnitId,
        spell: u8,
        power: i32,
        after: &mut Vec<AfterHit>,
    ) -> Result<Option<i32>, String> {
        if !self.unit(target).is_some_and(|u| u.alive()) {
            return Ok(None);
        }
        self.lose(target, spell, self.harm(caster, target, spell, power), after)
    }

    /// Damage from a spell, less what was resisted.
    fn lose(&mut self, target: UnitId, spell: u8, damage: i32, after: &mut Vec<AfterHit>) -> Result<Option<i32>, String> {
        if damage == 0 {
            after.push(AfterHit::Resisted { unit: target });
            return Ok(None);
        }
        let accepted = self.add_damage(target, damage, false)?;
        let losses = self.apply_damage(target)?;
        after.push(AfterHit::Damage { unit: target, effect: spell, losses });
        self.settle(after)?;
        Ok(Some(accepted))
    }

    /// Damage of a spell after the target's resistance (`ce00`).
    pub(super) fn harm(&self, caster: UnitId, target: UnitId, spell: u8, damage: i32) -> i32 {
        let (Some(from), Some(to)) = (self.unit(caster), self.unit(target)) else { return 0 };
        let resistance = if from.abilities().contains(&abilities::IGNORE_MAGIC_RESISTANCE) {
            0
        } else if from.abilities().contains(&abilities::IGNORE_WARDS) {
            to.resistance(None)
        } else {
            to.resistance(self.spells().get(spell).and_then(|r| r.school))
        };
        damage_through(to, resistance, damage)
    }

    /// A magic mirror sends a curse or damage back with half the strength (`2146f0`, `365780`,
    /// `2148e0`), as if its owner had cast the spell: the caster may resist it like anybody.
    /// The owner has to survive the spell first.
    fn reflect(
        &mut self,
        caster: UnitId,
        mirror: UnitId,
        spell: u8,
        rules: &Rules,
        power: i32,
        after: &mut Vec<AfterHit>,
    ) -> Result<(), String> {
        if self.spells().has(spell, flag::CURSE | flag::DAMAGE) && self.mirror_answers(caster, mirror, rules.single) {
            self.cast_on(mirror, caster, rules, half(power), after)?;
        }
        Ok(())
    }

    /// Whether a mirror's owner sends a curse back to the caster: both live, on different
    /// sides, and the spell can work on the caster.
    pub(super) fn mirror_answers(&self, caster: UnitId, mirror: UnitId, single: u8) -> bool {
        let (Some(from), Some(to)) = (self.unit(caster), self.unit(mirror)) else { return false };
        from.controller() != to.controller()
            && from.alive()
            && to.alive()
            && !from.has_effect(single)
            && self.can_be_affected(None, single, caster)
    }

    /// The life drained from others closes the caster's wounds; the rest protects it for a
    /// while (`38f2f0`).
    fn take_life(&mut self, caster: UnitId, amount: i32, after: &mut Vec<AfterHit>) -> Result<(), String> {
        let (revived, healed) = self.heal(caster, amount, false)?;
        if healed > 0 {
            after.push(AfterHit::Healed { unit: caster, revived, healed });
        }
        if amount > healed {
            self.add_effect(caster, effect::LIFE_DRAIN, amount - healed)?;
            after.push(AfterHit::Effect { unit: caster, effect: effect::LIFE_DRAIN });
        }
        Ok(())
    }

    /// What the enemy has made of the caster's spell points: a leech gets half of them, a
    /// shackle hurts for each.
    fn pay_others(&mut self, caster: UnitId, cost: i32, after: &mut Vec<AfterHit>) -> Result<(), String> {
        // The curses can be gone by now only if the caster is dead.
        let Some(unit) = self.unit(caster).filter(|u| u.alive()) else { return Ok(()) };
        let shackled = unit.has_effect(effect::SPELL_SHACKLE);
        let leech = unit.body.leech.filter(|_| unit.has_effect(effect::MAGIC_LEECH) && cost > 1);
        if let Some(leech) = leech.filter(|&id| self.unit(id).is_some_and(|u| u.alive())) {
            let points = cost / 2;
            self.unit_mut(leech)?.body.spell_points += points;
            self.log(CombatEvent::SpellPointsTaken { unit: leech, points });
        }
        if shackled {
            let damage = self.harm(caster, caster, effect::SPELL_SHACKLE, cost * SHACKLE_DAMAGE);
            if damage > 0 {
                self.add_damage(caster, damage, false)?;
                let losses = self.apply_damage(caster)?;
                after.push(AfterHit::Damage { unit: caster, effect: effect::SPELL_SHACKLE, losses });
            }
        }
        Ok(())
    }
}

/// The middle of a unit, in 1/16 of a cell.
pub(super) fn middle(unit: &BattleUnit) -> Option<(i32, i32)> {
    let position = unit.position?;
    Some(footprint_center(position_in_sixteenths(position), i32::from(position.size)))
}
