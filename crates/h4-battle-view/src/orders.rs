//! Between a person and the rules: a click on the field as an [`Action`], and what an
//! action did, in words. No drawing here.

use h4_rules::battle::action::{Action, ActionReport, Options};
use h4_rules::battle::melee::Striker;
use h4_rules::battle::melee_command::StrikeReport;
use h4_rules::battle::move_command::AttackOrder;
use h4_rules::battle::path::flags;
use h4_rules::battle::state::{BattleState, UnitId, UnitKind};
use h4_rules::battlefield::CombatFootprint;
use h4_rules::heroes::BASE_CLASSES;

/// The living unit whose footprint covers a cell.
pub fn unit_at(battle: &BattleState, cell: (i32, i32)) -> Option<UnitId> {
    battle.units().iter().find_map(|u| {
        let p = u.position?;
        (u.alive() && CombatFootprint { size: p.size }.contains(cell.0 - p.at.0, cell.1 - p.at.1)).then_some(u.id)
    })
}

/// What a click of the active unit on `cell` means: shoot or strike an enemy there,
/// otherwise walk. `options` must come from this same battle.
pub fn action_at(battle: &BattleState, options: &Options, cell: (i32, i32)) -> Result<Action, String> {
    let active = battle.unit(options.unit).ok_or("no active unit")?;
    let under = unit_at(battle, cell);
    if under == Some(active.id) {
        return Err("this is where the unit stands (W waits, D defends)".into());
    }
    let target = under.filter(|&t| battle.unit(t).is_some_and(|u| u.side != active.side));
    match target {
        Some(target) if options.shots.iter().any(|s| s.target == target) => Ok(Action::Shoot { target }),
        Some(target) => {
            // The cheapest place to strike from; the interface would follow the mouse.
            let places = options.strikes.iter().filter(|s| s.target == target);
            let place = places.min_by_key(|s| s.cost).ok_or("no place to strike from")?;
            Ok(Action::Strike { target, stand_at: place.stand_at })
        }
        None => {
            // The click is the center the unit should stand on: its corner is half a size back.
            let half = i32::from(active.position.ok_or("not on the field")?.size) / 2;
            Ok(Action::MoveTo { at: (cell.0 - half, cell.1 - half) })
        }
    }
}

/// What a click would do, to show before it is made.
pub struct Preview {
    /// Where the unit would stand: footprint corner and size.
    pub place: Option<((i32, i32), u8)>,
    pub text: String,
}

/// What a click of the active unit on `cell` would do. `None` if nothing.
pub fn preview(battle: &BattleState, options: &Options, cell: (i32, i32)) -> Option<Preview> {
    let size = battle.unit(options.unit)?.position?.size;
    let too_far = |cost: u32| i64::from(cost) > i64::from(options.movement);
    match action_at(battle, options, cell).ok()? {
        Action::MoveTo { at } => {
            let reached = options.paths.map.cell(at)?;
            if reached.flags & flags::REACHED == 0 || reached.flags & flags::OCCUPIED != 0 {
                return None;
            }
            let text = if too_far(reached.cost) { "walk toward this place" } else { "walk here" };
            Some(Preview { place: Some((at, size)), text: text.into() })
        }
        Action::Strike { target, stand_at } => {
            let place = options.strikes.iter().find(|s| s.target == target && s.stand_at == stand_at)?;
            let verb = if place.now { "strike" } else { "come closer to" };
            Some(Preview { place: Some((stand_at, size)), text: format!("{verb} {}", name(battle, target)) })
        }
        Action::Shoot { target } => {
            let shot = options.shots.iter().find(|s| s.target == target)?;
            let penalty = if shot.penalty > 1 { format!(", damage / {}", shot.penalty) } else { String::new() };
            Some(Preview { place: None, text: format!("shoot {}{penalty}", name(battle, target)) })
        }
        Action::Wait | Action::Defend => None,
    }
}

/// A unit and how much of it is left: "orc ×30", "archer level 5 (40/60 hp)".
pub fn name(battle: &BattleState, id: UnitId) -> String {
    let Some(unit) = battle.unit(id) else { return format!("unit {}", id.0) };
    match &unit.kind {
        UnitKind::Creature { stats, .. } => format!("{} ×{}", stats.keyword, unit.body.count),
        UnitKind::Hero { hero, stats } => {
            let class = BASE_CLASSES.get(hero.class).map_or("hero", |c| c.keyword);
            format!("{class} level {} ({}/{} hp)", hero.level, unit.top_hit_points(), stats.hit_points)
        }
    }
}

/// An action's result in words, to follow the acting unit's name.
pub fn describe(report: &ActionReport) -> String {
    match report {
        ActionReport::Waited => "waits".into(),
        ActionReport::Defended => "defends".into(),
        ActionReport::Moved(report) => format!("moves to {:?}, cost {}", report.to, report.cost),
        ActionReport::Struck(AttackOrder::Approached(report)) => format!("comes closer, to {:?}", report.to),
        ActionReport::Struck(AttackOrder::Attacked { melee, .. }) => {
            melee.strikes.iter().map(|s| strike(s, "strikes")).collect::<Vec<_>>().join("; ")
        }
        ActionReport::Shot(report) => {
            report.shots.iter().map(|s| strike(&s.strike, "shoots")).collect::<Vec<_>>().join("; ")
        }
    }
}

fn strike(s: &StrikeReport, verb: &str) -> String {
    // The sentence is about the attacker, so only the other side has to be named.
    let who = match s.by {
        Striker::Attacker => "",
        Striker::Defender => "the target ",
    };
    let answer = if s.retaliation { " back" } else { "" };
    format!("{who}{verb}{answer}: {} damage, {} killed", s.damage, s.losses.killed)
}
