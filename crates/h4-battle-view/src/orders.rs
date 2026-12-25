//! Between a person and the rules: a click on the field as an [`Action`], and what an
//! action did, in words. No drawing here.

use h4_rules::battle::after_hit::AfterHit;
use h4_rules::battle::action::{Action, ActionReport, Options, StrikeOption};
use h4_rules::battle::area_shot::cell_center;
use h4_rules::battle::melee::Striker;
use h4_rules::battle::melee_command::StrikeReport;
use h4_rules::battle::move_command::AttackOrder;
use h4_rules::battle::path::flags;
use h4_rules::battle::state::{BattleState, CombatEvent, UnitId, UnitKind};
use h4_rules::battlefield::CombatFootprint;
use h4_rules::heroes::BASE_CLASSES;
use h4_rules::spells::KEYWORDS as SPELLS;

/// The living unit whose footprint covers a cell.
pub fn unit_at(battle: &BattleState, cell: (i32, i32)) -> Option<UnitId> {
    battle.units().iter().find_map(|u| {
        let p = u.position?;
        (u.alive() && CombatFootprint { size: p.size }.contains(cell.0 - p.at.0, cell.1 - p.at.1)).then_some(u.id)
    })
}

/// A click on the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Click {
    pub cell: (i32, i32),
    /// Strike the enemy there, even if the unit could shoot it (Shift is held).
    pub melee: bool,
}

impl Click {
    /// A click written as `x,y` or `x,y,melee`, for scripted orders.
    pub fn parse(text: &str) -> Option<Click> {
        let mut parts = text.split(',').map(str::trim);
        let cell = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        let melee = match parts.next() {
            None => false,
            Some("melee") => true,
            Some(_) => return None,
        };
        parts.next().is_none().then_some(Click { cell, melee })
    }
}

/// The place to strike `target` from when the mouse is on `cell` of it: the one whose
/// direction from the target's middle is closest to the mouse's, so pointing at a side of the
/// target chooses that side. By direction and not by distance, as the places of one target
/// are not equally far from it. Places that can be reached this turn come first; in the very
/// middle the cheapest one wins. This rule is ours, how the game reads the mouse wasn't
/// looked up.
fn strike_place<'a>(
    battle: &BattleState,
    options: &'a Options,
    target: UnitId,
    cell: (i32, i32),
) -> Option<&'a StrikeOption> {
    let middle = |corner: (i32, i32), size: u8| {
        let half = (f32::from(size) - 1.) / 2.;
        (corner.0 as f32 + half, corner.1 as f32 + half)
    };
    let size = battle.unit(options.unit)?.position?.size;
    let struck = battle.unit(target)?.position?;
    let center = middle(struck.at, struck.size);
    let mouse = (cell.0 as f32 - center.0, cell.1 as f32 - center.1);
    // How far the place is turned from the mouse: the cosine of the angle between them,
    // times the mouse's distance, which is the same for every place.
    let toward_mouse = |place: &StrikeOption| {
        let at = middle(place.stand_at, size);
        let (x, y) = (at.0 - center.0, at.1 - center.1);
        (x * mouse.0 + y * mouse.1) / x.hypot(y).max(1.)
    };
    let places = options.strikes.iter().filter(|s| s.target == target);
    places.min_by(|a, b| {
        let nearer_turn = b.now.cmp(&a.now);
        nearer_turn.then(toward_mouse(b).total_cmp(&toward_mouse(a))).then(a.cost.cmp(&b.cost))
    })
}

/// What a click of the active unit means: shoot or strike an enemy there, otherwise walk.
/// Shots that hit areas can be aimed at any cell with an enemy near it, and the game thinks
/// of them first (`226b30`). `options` must come from this same battle.
pub fn action_at(battle: &BattleState, options: &Options, click: Click) -> Result<Action, String> {
    let cell = click.cell;
    let active = battle.unit(options.unit).ok_or("no active unit")?;
    if options.shoots_areas && !click.melee {
        if let Some(at) = battle.aim_area(active.id, cell) {
            return Ok(Action::ShootArea { at });
        }
    }
    let under = unit_at(battle, cell);
    if under == Some(active.id) {
        return Err("this is where the unit stands (W waits, D defends)".into());
    }
    let target = under.filter(|&t| battle.unit(t).is_some_and(|u| u.controller() != active.controller()));
    match target {
        Some(target) if !click.melee && options.shots.iter().any(|s| s.target == target) => Ok(Action::Shoot { target }),
        Some(target) => {
            let place = strike_place(battle, options, target, cell).ok_or("no place to strike from")?;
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
    /// Whom it would hit.
    pub targets: Vec<UnitId>,
    pub text: String,
}

/// What a click of the active unit would do. `None` if nothing.
pub fn preview(battle: &BattleState, options: &Options, click: Click) -> Option<Preview> {
    let size = battle.unit(options.unit)?.position?.size;
    let too_far = |cost: u32| i64::from(cost) > i64::from(options.movement);
    match action_at(battle, options, click).ok()? {
        Action::MoveTo { at } => {
            let reached = options.paths.map.cell(at)?;
            if reached.flags & flags::REACHED == 0 || reached.flags & flags::OCCUPIED != 0 {
                return None;
            }
            let text = if too_far(reached.cost) { "walk toward this place" } else { "walk here" };
            Some(Preview { place: Some((at, size)), targets: Vec::new(), text: text.into() })
        }
        Action::Strike { target, stand_at } => {
            let place = options.strikes.iter().find(|s| s.target == target && s.stand_at == stand_at)?;
            let verb = if place.now { "strike" } else { "come closer to" };
            let text = format!("{verb} {}", name(battle, target));
            Some(Preview { place: Some((stand_at, size)), targets: vec![target], text })
        }
        Action::ShootArea { at } => {
            let hit = battle.caught_in(battle.blast(options.unit)?, cell_center(at));
            let own = battle.unit(options.unit)?.controller();
            let friends = hit.iter().filter(|&&id| battle.unit(id).is_some_and(|u| u.controller() == own)).count();
            let whom = match hit[..] {
                [only] => name(battle, only),
                _ => format!("{} units", hit.len()),
            };
            let careful = if friends > 0 { format!(", {friends} of ours") } else { String::new() };
            // The place shown is the cell the shot falls on.
            Some(Preview { place: Some((at, 1)), targets: hit, text: format!("shoot here: {whom}{careful}") })
        }
        Action::Shoot { target } => {
            let shot = options.shots.iter().find(|s| s.target == target)?;
            let penalty = if shot.penalty > 1 { format!(", damage / {}", shot.penalty) } else { String::new() };
            let text = format!("shoot {}{penalty}", name(battle, target));
            Some(Preview { place: None, targets: vec![target], text })
        }
        Action::Wait | Action::Defend => None,
    }
}

/// A unit and how much of it is left: "orc x30", "archer level 5 (40/60 hp)".
pub fn name(battle: &BattleState, id: UnitId) -> String {
    let Some(unit) = battle.unit(id) else { return format!("unit {}", id.0) };
    match &unit.kind {
        UnitKind::Creature { stats, .. } => format!("{} x{}", stats.keyword, unit.body.count),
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
    let others = match s.others.len() {
        0 => String::new(),
        1 => format!(", and one more: {} killed", s.others[0].losses.killed),
        n => format!(", and {n} more: {} killed", s.others.iter().map(|o| o.losses.killed).sum::<i32>()),
    };
    let after: String = s.after.iter().map(|a| format!(", {}", after_hit(s, a))).collect();
    let done = if s.blocked {
        "blocked".to_string()
    } else {
        format!("{} damage, {} killed", s.damage, s.losses.killed)
    };
    format!("{who}{verb}{answer}: {done}{others}{after}")
}

fn spell_name(id: u8) -> &'static str {
    SPELLS.get(usize::from(id)).copied().unwrap_or("unknown effect")
}

fn after_hit(s: &StrikeReport, after: &AfterHit) -> String {
    // The victim is who one expects; anybody else gets a word.
    let whom = |unit: UnitId| if unit == s.striker { " on the striker" } else { "" };
    match after {
        AfterHit::Effect { unit, effect } => format!("{}{}", spell_name(*effect), whom(*unit)),
        AfterHit::Damage { unit, effect, losses } => {
            format!("{}{}: {} damage, {} killed", spell_name(*effect), whom(*unit), losses.damage, losses.killed)
        }
        AfterHit::Killed { by_stone: true, losses, .. } => format!("{} turned to stone", losses.killed),
        AfterHit::Killed { losses, .. } => format!("{} devoured", losses.killed),
        AfterHit::Healed { revived, healed, .. } => format!("drinks: {revived} back, {healed} hit points healed"),
    }
}

/// What happened by itself while the next turn began: poison, lost turns. `events` are
/// those the start of the turn has added ([`BattleState::events`]).
pub fn turn_news(battle: &BattleState, events: &[CombatEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            CombatEvent::DamageApplied { unit, damage, killed, count, .. } => {
                let end = if *count == 0 { ", nobody is left" } else { "" };
                Some(format!("{}: poison, {damage} damage, {killed} killed{end}", name(battle, *unit)))
            }
            CombatEvent::TurnSkipped { unit, effect } => {
                Some(format!("{} can't act: {}", name(battle, *unit), spell_name(*effect)))
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use h4_rules::battle::action::{next_turn, options};
    use h4_rules::battle::ground::BattleGround;
    use h4_rules::battle::start::{start, BattleFiles};
    use h4_rules::creatures::{CreatureStats, KEYWORDS};
    use h4_state::army::{Army, ArmyId, MapArmy, Stack, SLOTS};
    use h4_state::Pos;

    /// Two equal stacks that can cross the whole field, on an empty one.
    fn duel(creature: &str) -> BattleState {
        let stats = vec![
            CreatureStats {
                keyword: "fixture".into(),
                name: "Fixture creature".into(),
                level: 1,
                hit_points: 10,
                damage_low: 2,
                damage_high: 4,
                attack: 4,
                defense: 4,
                speed: 6,
                movement: 200,
                shots: 8,
                weekly_growth: 10,
                alignment: 0,
                experience: 7,
            };
            KEYWORDS.len()
        ];
        let army = |id, keyword: &str| MapArmy {
            id: ArmyId(id),
            owner: Some(id as u8),
            at: Pos { level: 0, row: 0, col: 0 },
            army: Army::of(&[Stack { creature: KEYWORDS.iter().position(|k| *k == keyword).unwrap(), count: 10 }]),
            movement_left: [0.; SLOTS],
            growth_remainder: [0; SLOTS], garrison_of: None,
        };
        let files = BattleFiles { scenery: None, spells: None, footprint: &|_| Ok(4) };
        let (a, d) = (army(1, creature), army(2, creature));
        let mut battle = start(&a, &d, &stats, &BattleGround::plain(1), 1, &files).unwrap().0;
        next_turn(&mut battle).unwrap();
        battle
    }

    /// The enemy of the active unit and its corner.
    fn enemy(battle: &BattleState, options: &Options) -> (UnitId, (i32, i32)) {
        let unit = battle.units().iter().find(|u| u.id != options.unit).unwrap();
        (unit.id, unit.position.unwrap().at)
    }

    #[test]
    fn the_mouse_chooses_the_side_to_strike_from() {
        let battle = duel("pikeman");
        let options = options(&battle).unwrap();
        let (target, corner) = enemy(&battle, &options);
        // The cells in the middle of the target's four sides.
        for (dx, dy) in [(0, 1), (3, 2), (1, 0), (2, 3)] {
            let click = Click { cell: (corner.0 + dx, corner.1 + dy), melee: false };
            let Action::Strike { target: struck, stand_at } = action_at(&battle, &options, click).unwrap() else {
                panic!("not a strike");
            };
            assert_eq!(struck, target);
            // The unit stands on the side that was pointed at.
            let side = (stand_at.0 - corner.0, stand_at.1 - corner.1);
            match (dx, dy) {
                (0, _) => assert!(side.0 < 0 && side.0 < -side.1.abs(), "{side:?}"),
                (3, _) => assert!(side.0 > side.1.abs(), "{side:?}"),
                (_, 0) => assert!(side.1 < 0 && side.1 < -side.0.abs(), "{side:?}"),
                _ => assert!(side.1 > side.0.abs(), "{side:?}"),
            }
            // And the preview shows that place.
            assert_eq!(preview(&battle, &options, click).unwrap().place, Some((stand_at, 4)));
        }
    }

    #[test]
    fn a_shooter_strikes_only_when_told_to() {
        let battle = duel("crossbowman");
        let options = options(&battle).unwrap();
        let (target, cell) = enemy(&battle, &options);
        let cell = (cell.0 + 1, cell.1 + 1);
        assert_eq!(action_at(&battle, &options, Click { cell, melee: false }), Ok(Action::Shoot { target }));
        let strike = action_at(&battle, &options, Click { cell, melee: true });
        assert!(matches!(strike, Ok(Action::Strike { target: t, .. }) if t == target), "{strike:?}");
    }

    #[test]
    fn clicks_are_read_from_text() {
        assert_eq!(Click::parse("50, 40"), Some(Click { cell: (50, 40), melee: false }));
        assert_eq!(Click::parse("50,40,melee"), Some(Click { cell: (50, 40), melee: true }));
        for wrong in ["w", "50", "50,x", "50,40,shoot", "50,40,melee,1"] {
            assert_eq!(Click::parse(wrong), None, "{wrong}");
        }
    }
}
