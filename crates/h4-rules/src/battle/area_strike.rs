//! Who else a melee blow hits besides its target (`decomp/area_strike.md`; the lists are
//! checked against the executed original, `tests/area_strike_vectors.tsv`).
//!
//! - `hydra_strike` and `3_headed_attack`: every enemy near the striker, all around for the
//!   hydra, in an arc of 135° toward the target for three heads (`16cf50`);
//! - `arc_breath_attack`: the same arc, 7 cells longer, friends too (`16cc40`);
//! - `breath_attack`: everybody on the line through the target and beyond, friends too
//!   (`16d4c0`).
//!
//! Fire resistance protects from both breaths, except the target itself: whoever was struck
//! takes the blow anyway.

use crate::abilities;
use crate::battle::facing;
use crate::battle::state::{BattleState, UnitId};
use crate::battle::zone_of_control::ThreatFootprint;
use crate::battlefield::CombatFootprint;
use crate::effects::effect;

/// How a blow spreads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spread {
    /// Degrees of the arc, centered on the target: 360, 135 or 90.
    Arc { degrees: i32, breath: bool },
    /// Straight on through the target.
    Line,
}

/// How the blows of a creature with these abilities spread (`16e520`: the arcs are asked
/// for first; the width of the arc is `1efcd0`). `None`: only the target is hit.
pub fn spread(own: &[u8]) -> Option<Spread> {
    let has = |ability| own.contains(&ability);
    let arc_breath = has(abilities::ARC_BREATH_ATTACK);
    if arc_breath || has(abilities::HYDRA_STRIKE) || has(abilities::THREE_HEADED_ATTACK) {
        let degrees = if has(abilities::HYDRA_STRIKE) { 360 } else { 135 };
        return Some(Spread::Arc { degrees, breath: arc_breath });
    }
    has(abilities::BREATH_ATTACK).then_some(Spread::Line)
}

/// Somebody standing on the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stander {
    /// The striker's friend: a blow spares it, a breath doesn't.
    pub friend: bool,
    /// Footprint corner and size in cells.
    pub at: (i32, i32),
    pub size: u8,
    pub alive: bool,
    pub fire_resistance: bool,
    /// Effect 0x89: nothing hits it.
    pub sanctuary: bool,
}

impl Stander {
    fn covers(&self, cell: (i32, i32)) -> bool {
        CombatFootprint { size: self.size }.contains(cell.0 - self.at.0, cell.1 - self.at.1)
    }

    /// The footprint's center in 1/16 of a cell.
    fn center(&self) -> (i32, i32) {
        let half = i32::from(self.size) * 8;
        (self.at.0 * 16 + half, self.at.1 * 16 + half)
    }
}

/// Who is hit besides `victim` when `striker` strikes it, as indices into `standers`, in the
/// order the game rolls their damage. `long_weapon` is the striker's.
pub fn others_hit(
    standers: &[Stander],
    striker: usize,
    victim: usize,
    spread: Spread,
    long_weapon: bool,
    on_field: impl Fn((i32, i32)) -> bool,
) -> Vec<usize> {
    let reach = if long_weapon { 6 } else { 2 };
    match spread {
        Spread::Arc { degrees, breath } => arc(standers, striker, victim, degrees, breath, reach),
        Spread::Line => line(standers, striker, victim, reach, on_field),
    }
}

/// The living unit on a cell.
fn on_cell(standers: &[Stander], cell: (i32, i32)) -> Option<usize> {
    standers.iter().position(|s| s.alive && s.covers(cell))
}

/// `16cc40`: go through the cells of the arc, row by row.
fn arc(standers: &[Stander], striker: usize, victim: usize, degrees: i32, breath: bool, reach: i32) -> Vec<usize> {
    let me = &standers[striker];
    // An ordinary blow reaches 2 cells here, 6 with a long weapon, and 2 more; a breath 9 more.
    let radius = if breath { reach + 9 } else { reach + 2 };
    let toward = facing::straight(me.center(), standers[victim].center());
    let width = i32::from(me.size) + 2 * radius;
    let area = ThreatFootprint::new(width, toward.into(), degrees);
    let mut hit = Vec::new();
    for i in 0..width {
        for j in 0..width {
            if !area.contains(i, j) {
                continue;
            }
            let Some(who) = on_cell(standers, (me.at.0 - radius + i, me.at.1 - radius + j)) else { continue };
            let other = &standers[who];
            let spared = if breath { other.fire_resistance } else { other.friend };
            if who != striker && who != victim && !spared && !other.sanctuary && !hit.contains(&who) {
                hit.push(who);
            }
        }
    }
    hit
}

/// `16d4c0`: go from the striker's center through the target's, a cell at a time.
fn line(
    standers: &[Stander],
    striker: usize,
    victim: usize,
    reach: i32,
    on_field: impl Fn((i32, i32)) -> bool,
) -> Vec<usize> {
    let from = standers[striker].center();
    let to = standers[victim].center();
    let way = (to.0 - from.0, to.1 - from.1);
    let steps = way.0.abs().max(way.1.abs());
    let mut hit = Vec::new();
    if steps == 0 {
        return hit;
    }
    // From the center: half the body, the usual reach and 9 cells more.
    let limit = (i32::from(standers[striker].size) + 18 + 2 * reach) * 8;
    let mut seen = vec![striker, victim];
    let mut at = from;
    // What the divisions left over goes into the next step.
    let mut rest = (0, 0);
    loop {
        rest.0 += way.0.abs() * 16;
        rest.1 += way.1.abs() * 16;
        at.0 += way.0.signum() * rest.0 / steps;
        at.1 += way.1.signum() * rest.1 / steps;
        rest = (rest.0 % steps, rest.1 % steps);
        let (dx, dy) = (at.0 - from.0, at.1 - from.1);
        let distance = f64::from(dx * dx + dy * dy).sqrt() as i32;
        let cell = (at.0 >> 4, at.1 >> 4);
        if distance > limit || !on_field(cell) {
            return hit;
        }
        let Some(who) = on_cell(standers, cell).filter(|who| !seen.contains(who)) else { continue };
        seen.push(who);
        // The game keeps the fire-resistant on its list, to say they are immune.
        if !standers[who].sanctuary && !standers[who].fire_resistance {
            hit.push(who);
        }
    }
}

/// Who else the blow of `striker` at `victim` hits now, in the order of the damage rolls.
pub fn others_struck(battle: &BattleState, striker: UnitId, victim: UnitId, own: &[u8]) -> Vec<UnitId> {
    let Some(spread) = spread(own) else { return Vec::new() };
    let Some(me) = battle.unit(striker) else { return Vec::new() };
    let mut ids = Vec::new();
    let mut standers = Vec::new();
    for unit in battle.units() {
        let Some(position) = unit.position else { continue };
        ids.push(unit.id);
        standers.push(Stander {
            friend: me.has_friend(unit),
            at: position.at,
            size: position.size,
            alive: unit.alive(),
            fire_resistance: unit.abilities().contains(&abilities::FIRE_RESISTANCE),
            sanctuary: unit.has_effect(effect::SANCTUARY),
        });
    }
    let index = |id| ids.iter().position(|&i| i == id);
    let (Some(a), Some(t)) = (index(striker), index(victim)) else { return Vec::new() };
    let on_field = |(x, y): (i32, i32)| {
        battle.field().row_bounds(x).is_some_and(|(s, e)| (s..e).contains(&y))
    };
    let long_weapon = own.contains(&abilities::LONG_WEAPON);
    others_hit(&standers, a, t, spread, long_weapon, on_field).into_iter().map(|i| ids[i]).collect()
}
