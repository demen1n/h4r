//! Who keeps a shooter from shooting: its threat list (`decomp/threats.md`).
//!
//! The battlefield keeps a cache (`bf+0xe8`, lookup `10d200`) with one record per
//! creature: the creatures that threaten it where it stands. "Can shoot" (`170780`), the
//! shot's checks (`170800`) and the shot back read only the record's count: anything but
//! 0 means "an enemy is too close, no shooting". The record is built by `1f64c0`, which
//! asks `1f6130` about every creature of the field (the shooter itself included).
//!
//! Only a shooter gets a list: for anyone without `ranged` or shots it stays empty. The
//! cache is cleared when the acting creature changes (`167d10`) and after strikes
//! (`16ea60`, `177f60`), so computing it afresh, as here, gives the same answers.
//!
//! Executed whole in Unicorn on 3000 fields (`tools/testbench/threats.py`,
//! `tests/threat_vectors.rs`).

use super::attack_angles::{angle_difference, rounded_length};
use super::path_prepare::angle;
use super::state::{BattleState, UnitId, UnitKind};
use super::Side;

/// Ability numbers (the game's keywords) the test looks at.
pub mod abilities {
    /// Reach 6 instead of 2.
    pub const LONG_WEAPON: u8 = 0x25;
    /// Threatens all around, not only in front.
    pub const HYDRA_STRIKE: u8 = 0x1d;
    pub const RANGED: u8 = 0x33;
}

/// Effects (`t_spell` numbers) the test looks at.
pub mod effects {
    /// A creature of the shooter's own side with this effect threatens it too (the line
    /// of fire also stops treating such a creature as a friend).
    pub const TURNED: u16 = 0x06;
    /// "Can't act" (`155ea0`): a creature with any of these threatens nobody.
    pub const CANNOT_ACT: [u16; 3] = [0x0b, 0xba, 0x9a];
}

/// One creature as the test sees it.
#[derive(Debug, Clone, Default)]
pub struct ThreatStack<'a> {
    /// Virtual `+0x74`: which side it fights for.
    pub side: bool,
    /// Number above 0 (slot `+0x34` of `+0x9b4`).
    pub alive: bool,
    pub effects: &'a [u16],
    pub abilities: &'a [u8],
    pub shots: i32,
    /// The creature byte `+0x9bc`; with it, the creature has no threat list. Its meaning
    /// is not known (#174).
    pub flag_9bc: bool,
    /// Footprint side in cells.
    pub size: i32,
    /// Corner of the footprint in 16ths of a cell.
    pub position: (i32, i32),
    /// Direction index 0..8 it faces (`+0x6c`).
    pub facing: u8,
}

impl ThreatStack<'_> {
    fn can_be_threatened(&self) -> bool {
        !self.flag_9bc && self.alive && self.abilities.contains(&abilities::RANGED) && self.shots > 0
    }
}

/// Does `other` threaten `shooter`, which stands on cell `at` (`1f6130`)?
///
/// - `other` can act: alive, none of the effects 0x0b, 0xba, 0x9a;
/// - the shooter has no `+0x9bc` byte; `other` is of the other side, or has effect 6;
/// - the shooter is alive, has `ranged` and shots;
/// - the two footprint centers are at most `8·shooter + 8·(other + 2·reach + 2)` apart in
///   16ths (rounded straight line), reach 6 with `long_weapon`, else 2 — that is, at most
///   `reach + 1` cells between the edges;
/// - the shooter lies within 100° to either side of where `other` faces (all around with
///   `hydra_strike`).
pub fn threatens(other: &ThreatStack, shooter: &ThreatStack, at: (i32, i32)) -> bool {
    let can_act = other.alive && !other.effects.iter().any(|e| effects::CANNOT_ACT.contains(e));
    if !can_act || shooter.flag_9bc {
        return false;
    }
    if other.side == shooter.side && !other.effects.contains(&effects::TURNED) {
        return false;
    }
    if !shooter.can_be_threatened() {
        return false;
    }
    // The shooter's center on its cell (`f100`): cell · 16 + size · 8.
    let center = (at.0.wrapping_mul(16).wrapping_add(shooter.size * 8), at.1.wrapping_mul(16).wrapping_add(shooter.size * 8));
    // Its own center: position + size · 8 (computed by the caller, `1f64c0`).
    let other_center = (other.position.0.wrapping_add(other.size * 8), other.position.1.wrapping_add(other.size * 8));
    let distance = rounded_length((center.0.wrapping_sub(other_center.0), center.1.wrapping_sub(other_center.1)));
    let reach = if other.abilities.contains(&abilities::LONG_WEAPON) { 6 } else { 2 };
    if distance > shooter.size * 8 + (other.size + 2 * reach + 2) * 8 {
        return false;
    }
    // The angle from `other` to the shooter (`11ee50`) against where `other` faces.
    let toward = angle((center.0.wrapping_sub(other_center.0), center.1.wrapping_sub(other_center.1)));
    let arc = if other.abilities.contains(&abilities::HYDRA_STRIKE) { 360 } else { 200 };
    2 * angle_difference(i32::from(other.facing) * 45, toward) <= arc
}

/// The threat list of `stacks[shooter]` standing on cell `at` (`1f64c0`): the indices of
/// the creatures that threaten it, in the field's order. `stacks` is every creature of the
/// field, the shooter too. Empty for a creature that has no shots to lose.
pub fn threat_list(stacks: &[ThreatStack], shooter: usize, at: (i32, i32)) -> Vec<usize> {
    let Some(me) = stacks.get(shooter) else {
        return Vec::new();
    };
    if !me.can_be_threatened() {
        return Vec::new();
    }
    (0..stacks.len()).filter(|&i| threatens(&stacks[i], me, at)).collect()
}

impl BattleState {
    /// The units that threaten `id` where it stands ([`threat_list`]), in unit order.
    /// Abilities and effects of every unit come from the caller (the state doesn't keep
    /// them yet). Units not on the field take no part. Heroes have no shots, so nothing
    /// threatens them; as threats they count like creatures.
    pub fn threats_against(
        &self,
        id: UnitId,
        abilities: &dyn Fn(UnitId) -> Vec<u8>,
        effects: &dyn Fn(UnitId) -> Vec<u16>,
    ) -> Result<Vec<UnitId>, String> {
        let me = self.unit(id).ok_or("unknown battle unit")?;
        let at = me.position.ok_or("the unit is not on the field")?.at;
        // Collect the lists first: the stacks borrow them.
        let placed: Vec<_> = self.units().iter().filter(|u| u.position.is_some()).collect();
        let lists: Vec<(Vec<u8>, Vec<u16>)> = placed.iter().map(|u| (abilities(u.id), effects(u.id))).collect();
        let stacks: Vec<ThreatStack> = placed
            .iter()
            .zip(&lists)
            .map(|(u, (abilities, effects))| {
                let position = u.position.expect("filtered to placed units");
                ThreatStack {
                    side: u.side == Side::Defender,
                    alive: u.alive(),
                    effects,
                    abilities,
                    shots: match &u.kind {
                        UnitKind::Creature { shots, .. } => *shots,
                        UnitKind::Hero(_) => 0,
                    },
                    // Not known yet (#174); in a battle without it nothing changes.
                    flag_9bc: false,
                    size: i32::from(position.size),
                    position: (position.at.0 * 16, position.at.1 * 16),
                    facing: u.facing,
                }
            })
            .collect();
        let shooter = placed.iter().position(|u| u.id == id).expect("the unit is placed");
        Ok(threat_list(&stacks, shooter, at).into_iter().map(|i| placed[i].id).collect())
    }
}
