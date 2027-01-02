//! Between a person and the rules: a click on the field as an [`Action`], and what an
//! action did, in words. No drawing here.

use h4_rules::battle::after_hit::AfterHit;
use h4_rules::battle::action::{
    place_covering, teleport_paths, Action, ActionReport, GateOption, Options, Performed, StrikeOption,
};
use h4_rules::battle::area_shot::cell_center;
use h4_rules::battle::area_spells::SpellTarget;
use h4_rules::battle::casting::{Aim, CastReport, SpellOption};
use h4_rules::battle::attack_angles::angle_difference;
use h4_rules::battle::melee::Striker;
use h4_rules::battle::melee_command::StrikeReport;
use h4_rules::battle::move_command::AttackOrder;
use h4_rules::battle::moving_spells::push_direction;
use h4_rules::battle::path::PathSearch;
use h4_rules::battle::siege::{GateLook, GateReport};
use h4_rules::battle::state::{BattleState, BattleUnit, CombatEvent, UnitId, UnitKind, UnitPosition};
use h4_rules::battlefield::CombatFootprint;
use h4_rules::effects::effect;
use h4_rules::heroes::BASE_CLASSES;
use h4_rules::spells::KEYWORDS as SPELLS;

/// The living unit whose footprint covers a cell.
pub fn unit_at(battle: &BattleState, cell: (i32, i32)) -> Option<UnitId> {
    battle.units().iter().find_map(|u| {
        let p = u.position?;
        // Somebody in a tower takes all of it.
        let (at, size) = battle.tower_of(u.id).map_or((p.at, p.size), |tower| (tower.at, tower.size));
        (u.alive() && CombatFootprint { size }.contains(cell.0 - at.0, cell.1 - at.1)).then_some(u.id)
    })
}

/// Of these units, the one a click on a cell means: the living one there, otherwise the body
/// that lies on top.
fn target_at(battle: &BattleState, cell: (i32, i32), targets: &[UnitId]) -> Option<UnitId> {
    let living = unit_at(battle, cell).filter(|id| targets.contains(id));
    let body_there = |u: &&BattleUnit| {
        let covers = |p: UnitPosition| CombatFootprint { size: p.size }.contains(cell.0 - p.at.0, cell.1 - p.at.1);
        !u.alive() && targets.contains(&u.id) && u.position.is_some_and(covers)
    };
    // The later ones are drawn over the earlier.
    living.or_else(|| battle.units().iter().rev().find(body_there).map(|u| u.id))
}

/// A click on the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Click {
    pub cell: (i32, i32),
    /// How far right of and below the middle of the unit there the mouse is, in pixels of the
    /// field's picture. `None` in scripted orders.
    pub from_middle: Option<(i32, i32)>,
    /// Strike the enemy there, even if the unit could shoot it (Shift is held).
    pub melee: bool,
}

impl Click {
    /// A click on the middle of a cell.
    pub fn on(cell: (i32, i32)) -> Click {
        Click { cell, from_middle: None, melee: false }
    }

    /// A click written as `x,y` or `x,y,melee`, for scripted orders.
    pub fn parse(text: &str) -> Option<Click> {
        let mut parts = text.split(',').map(str::trim);
        let cell = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        let melee = match parts.next() {
            None => false,
            Some("melee") => true,
            Some(_) => return None,
        };
        parts.next().is_none().then_some(Click { melee, ..Click::on(cell) })
    }
}

/// The place to strike `target` from (`16f4a0`): the one whose blow is nearest to the
/// direction from the mouse to the target's middle, so pointing at a side of the target
/// chooses that side.
fn strike_place<'a>(battle: &BattleState, options: &'a Options, target: UnitId, click: Click) -> Option<&'a StrikeOption> {
    let wanted = pointed_angle(from_middle(battle, target, click)?);
    let places = options.strikes.iter().filter(|s| s.target == target);
    // the first of equals, as in the game
    places.min_by_key(|place| angle_difference(wanted, place.angle))
}

/// The place to strike the gate from: of those a blow at the cell under the mouse comes from,
/// as nearly as one can get, the cheapest.
fn gate_place<'a>(battle: &BattleState, options: &'a Options, click: Click) -> Option<&'a GateOption> {
    let size = i32::from(battle.unit(options.unit)?.position?.size);
    // Twice the distance from the middle of the unit to that of the cell, squared.
    let distance = |place: &GateOption| {
        let (x, y) = place.stand_at;
        (2 * x + size - 2 * click.cell.0 - 1).pow(2) + (2 * y + size - 2 * click.cell.1 - 1).pow(2)
    };
    options.gate.iter().min_by_key(|place| (distance(place), place.cost))
}

/// How far right of and below the middle of a unit a click is.
fn from_middle(battle: &BattleState, unit: UnitId, click: Click) -> Option<(i32, i32)> {
    if click.from_middle.is_some() {
        return click.from_middle;
    }
    // A scripted click has only the cell: take its middle, on flat ground.
    let p = battle.unit(unit)?.position?;
    let half = (i32::from(p.size) - 1) as f32 / 2.;
    let (x, y) = ((click.cell.0 - p.at.0) as f32 - half, (click.cell.1 - p.at.1) as f32 - half);
    Some(((16. * (y - x)) as i32, (8. * (x + y)) as i32))
}

/// The angle of the blow for a mouse this far right of and below the target's middle. The
/// game halves the height, although the field is drawn half as high as it is wide and
/// doubling would undo that: so blows from the left and right take more of the target.
fn pointed_angle(from_middle: (i32, i32)) -> i32 {
    let (right, down) = (-from_middle.0, -from_middle.1 / 2);
    45 + f64::from(down).atan2(f64::from(right)).to_degrees() as i32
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
    let target = under.filter(|&t| battle.unit(t).is_some_and(|u| !active.has_friend(u)));
    match target {
        Some(target) if !click.melee && options.shots.iter().any(|s| s.target == target) => Ok(Action::Shoot { target }),
        Some(target) => {
            let place = strike_place(battle, options, target, click).ok_or("no place to strike from")?;
            Ok(Action::Strike { target, stand_at: place.stand_at })
        }
        None if !options.gate.is_empty() && battle.closed_gate().is_some_and(|gate| gate.covers(cell)) => {
            let place = gate_place(battle, options, click).ok_or("no place to strike from")?;
            Ok(Action::StrikeGate { stand_at: place.stand_at })
        }
        None => {
            let at = options.place_covering(cell).ok_or("the unit can't get there")?;
            Ok(Action::MoveTo { at })
        }
    }
}

/// What the mouse looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pointer {
    /// Nothing to do here.
    Normal,
    /// Only a unit to look at.
    Info,
    Walk { turns: i32 },
    Fly { turns: i32 },
    /// The damage is divided by this.
    Shoot { penalty: i32 },
    /// The chosen spell can be aimed here, or not.
    Cast,
    NoCast,
    /// A unit is going to be pushed: the angle at which the mouse points at it.
    Push { angle: i32 },
    /// The place for a teleported unit.
    Teleport,
    /// Quicksand is being drawn.
    Sand,
    /// Who is sacrificed, and then who gets its life.
    Victim,
    Heir,
    /// The direction of the blow in degrees, and in how many turns it can fall.
    Strike { angle: i32, turns: i32 },
}

/// The mouse where a click does nothing.
pub fn idle_pointer(battle: &BattleState, cell: (i32, i32)) -> Pointer {
    if unit_at(battle, cell).is_some() { Pointer::Info } else { Pointer::Normal }
}

/// What a click would do, to show before it is made.
pub struct Preview {
    /// Where the unit would stand: footprint corner and size.
    pub place: Option<((i32, i32), u8)>,
    /// Whom it would hit.
    pub targets: Vec<UnitId>,
    /// The cells drawn for the spell so far.
    pub stroke: Vec<(i32, i32)>,
    pub pointer: Pointer,
    pub text: String,
}

/// What a click of the active unit would do. `None` if nothing.
pub fn preview(battle: &BattleState, options: &Options, click: Click) -> Option<Preview> {
    let size = battle.unit(options.unit)?.position?.size;
    match action_at(battle, options, click).ok()? {
        Action::MoveTo { at } => {
            let turns = options.turns_to(battle, at);
            let pointer = if options.flies() { Pointer::Fly { turns } } else { Pointer::Walk { turns } };
            let text = if turns > 1 { "walk toward this place" } else { "walk here" };
            Some(Preview { place: Some((at, size)), targets: Vec::new(), stroke: Vec::new(), pointer, text: text.into() })
        }
        Action::Strike { target, stand_at } => {
            let place = options.strikes.iter().find(|s| s.target == target && s.stand_at == stand_at)?;
            let verb = if place.now { "strike" } else { "come closer to" };
            let text = format!("{verb} {}", name(battle, target));
            let pointer = Pointer::Strike { angle: place.angle, turns: options.turns_to(battle, stand_at) };
            Some(Preview { place: Some((stand_at, size)), targets: vec![target], stroke: Vec::new(), pointer, text })
        }
        Action::StrikeGate { stand_at } => {
            let place = options.gate.iter().find(|place| place.stand_at == stand_at)?;
            let gate = battle.closed_gate()?;
            let verb = if place.now { "strike" } else { "come closer to" };
            let text = format!("{verb} the gate ({}/{})", gate.hits - gate.lost, gate.hits);
            let pointer = Pointer::Strike { angle: place.angle, turns: options.turns_to(battle, stand_at) };
            Some(Preview { place: Some((stand_at, size)), targets: Vec::new(), stroke: Vec::new(), pointer, text })
        }
        Action::ShootArea { at } => {
            let hit = battle.caught_in(battle.blast(options.unit)?, cell_center(at));
            let text = format!("shoot here: {}", whom(battle, options.unit, &hit));
            // The place shown is the cell the shot falls on.
            let pointer = Pointer::Shoot { penalty: battle.aim_penalty(options.unit, at)? };
            Some(Preview { place: Some((at, 1)), targets: hit, stroke: Vec::new(), pointer, text })
        }
        Action::Shoot { target } => {
            let shot = options.shots.iter().find(|s| s.target == target)?;
            let penalty = if shot.penalty > 1 { format!(", damage / {}", shot.penalty) } else { String::new() };
            let text = format!("shoot {}{penalty}", name(battle, target));
            let pointer = Pointer::Shoot { penalty: shot.penalty };
            Some(Preview { place: None, targets: vec![target], stroke: Vec::new(), pointer, text })
        }
        // A click never means these.
        Action::Wait | Action::Defend | Action::Cast { .. } => None,
    }
}

/// A spell the player has chosen and what they have pointed at for it so far. Most spells
/// need one click; a teleport needs the unit and then the place, a martyr and a sacrifice need
/// somebody to suffer for, and quicksand is drawn.
pub struct Aimed {
    pub option: SpellOption,
    /// Who is going to be teleported, and the places it fits in.
    traveller: Option<(UnitId, PathSearch)>,
    /// The first of two units: who is going to take the damage of another, or to die for it.
    first: Option<UnitId>,
    stroke: Vec<(i32, i32)>,
}

impl Aimed {
    pub fn new(option: SpellOption) -> Aimed {
        Aimed { option, traveller: None, first: None, stroke: Vec::new() }
    }

    /// Whether the mouse draws now, without further clicks.
    pub fn is_drawing(&self) -> bool {
        !self.stroke.is_empty()
    }

    /// A click on the field. `None` if the spell needs more to be pointed at.
    pub fn click(&mut self, battle: &BattleState, options: &Options, click: Click) -> Result<Option<Action>, String> {
        match self.option.aim {
            Aim::Teleport => {
                if let Some((unit, paths)) = &self.traveller {
                    let to = place_covering(paths, click.cell).ok_or("there is no room for the unit")?;
                    return Ok(Some(self.cast(SpellTarget::Teleport { unit: *unit, to })));
                }
                let unit = target_at(battle, click.cell, &self.option.targets).ok_or("nobody to teleport here")?;
                self.traveller = Some((unit, teleport_paths(battle, unit)?));
                Ok(None)
            }
            Aim::Martyr | Aim::Sacrifice => {
                let unit = self.one_of_two(battle, options, click).ok_or("nobody to choose here")?;
                match self.first {
                    Some(martyr) if self.option.aim == Aim::Martyr => {
                        Ok(Some(self.cast(SpellTarget::Martyr { martyr, ward: unit })))
                    }
                    Some(victim) => Ok(Some(self.cast(SpellTarget::Sacrifice { victim, heir: unit }))),
                    None => {
                        self.first = Some(unit);
                        Ok(None)
                    }
                }
            }
            Aim::Draw => {
                let action = self.draw(battle, click);
                if self.stroke.is_empty() {
                    return Err("quicksand can't be here".into());
                }
                Ok(action)
            }
            _ => cast_at(battle, options, &self.option, click).map(Some),
        }
    }

    /// The mouse has gone to a cell: a stroke of quicksand goes after it. Returns the action
    /// when all the sand is used up.
    pub fn draw(&mut self, battle: &BattleState, click: Click) -> Option<Action> {
        battle.field().cell(click.cell.0, click.cell.1)?;
        let is_whole = battle.draw_sand(&mut self.stroke, click.cell, self.option.power);
        is_whole.then(|| self.cast(SpellTarget::Sand(self.stroke.clone())))
    }

    /// The martyr or the victim under the mouse, or once there is one, whom it suffers for.
    fn one_of_two(&self, battle: &BattleState, options: &Options, click: Click) -> Option<UnitId> {
        match (self.option.aim, self.first) {
            (Aim::Sacrifice, Some(victim)) => target_at(battle, click.cell, &battle.heirs(options.unit, victim)),
            _ => target_at(battle, click.cell, &self.option.targets).filter(|&id| self.first != Some(id)),
        }
    }

    fn cast(&self, target: SpellTarget) -> Action {
        Action::Cast { spell: self.option.spell, target }
    }

    /// What a click would do.
    pub fn preview(&self, battle: &BattleState, options: &Options, click: Click) -> Preview {
        let show = |place, targets, pointer, text: String| Preview {
            place,
            targets,
            stroke: self.stroke.clone(),
            pointer,
            text: format!("cast {}: {text}", spell_name(self.option.spell)),
        };
        match (self.option.aim, &self.traveller) {
            (Aim::Teleport, Some((unit, paths))) => {
                let size = battle.unit(*unit).and_then(|u| u.position).map_or(1, |p| p.size);
                let place = place_covering(paths, click.cell).map(|at| (at, size));
                let pointer = if place.is_some() { Pointer::Teleport } else { Pointer::NoCast };
                show(place, vec![*unit], pointer, format!("choose a place for {}", name(battle, *unit)))
            }
            (Aim::Teleport, None) => match target_at(battle, click.cell, &self.option.targets) {
                Some(unit) => show(None, vec![unit], Pointer::Cast, name(battle, unit)),
                None => show(None, Vec::new(), Pointer::NoCast, "choose a target".into()),
            },
            (Aim::Martyr | Aim::Sacrifice, _) => {
                let unit = self.one_of_two(battle, options, click);
                let whom = |id: Option<UnitId>| id.map_or("...".into(), |id| name(battle, id));
                let text = match (self.option.aim, self.first) {
                    (Aim::Martyr, None) => format!("{} takes the damage of another", whom(unit)),
                    (Aim::Martyr, martyr) => format!("{} takes the damage of {}", whom(martyr), whom(unit)),
                    (_, None) => format!("{} dies for another", whom(unit)),
                    (_, victim) => format!("{} dies for {}", whom(victim), whom(unit)),
                };
                let pointer = match (self.option.aim, self.first) {
                    _ if unit.is_none() => Pointer::NoCast,
                    (Aim::Martyr, _) => Pointer::Cast,
                    (_, None) => Pointer::Victim,
                    (_, Some(_)) => Pointer::Heir,
                };
                show(None, self.first.into_iter().chain(unit).collect(), pointer, text)
            }
            (Aim::Draw, _) => {
                let can_begin = self.is_drawing() || battle.takes_sand(click.cell);
                let pointer = if can_begin { Pointer::Sand } else { Pointer::NoCast };
                show(None, Vec::new(), pointer, format!("{} of {} cells", self.stroke.len(), self.option.power))
            }
            _ => cast_preview(battle, options, &self.option, click),
        }
    }
}

/// What the chosen spell is aimed at when a cell is clicked. `None` also for spells that take
/// more than a click ([`Aimed`]).
fn spell_target(battle: &BattleState, options: &Options, option: &SpellOption, click: Click) -> Option<SpellTarget> {
    let on_unit = || target_at(battle, click.cell, &option.targets);
    match option.aim {
        Aim::Unit => on_unit().map(SpellTarget::Unit),
        Aim::All | Aim::Caster => Some(SpellTarget::Nobody),
        Aim::Push => {
            let unit = on_unit()?;
            let direction = push_direction(pointed_angle(from_middle(battle, unit, click)?));
            battle.push_place(unit, direction).map(|_| SpellTarget::Push { unit, direction })
        }
        Aim::Teleport | Aim::Martyr | Aim::Sacrifice | Aim::Draw => None,
        Aim::Around { .. } | Aim::Ring => battle.aim_spell(options.unit, option.spell, click.cell),
        Aim::Front => {
            let target = on_unit()?;
            // The mouse chooses the side as for a blow, but the place has to be near enough.
            let place = strike_place(battle, options, target, click).filter(|place| place.now)?;
            Some(SpellTarget::Near { target, stand_at: place.stand_at })
        }
    }
}

/// Casting the chosen spell where the click is.
pub fn cast_at(battle: &BattleState, options: &Options, option: &SpellOption, click: Click) -> Result<Action, String> {
    let target = spell_target(battle, options, option, click);
    let target = target.ok_or_else(|| format!("{} can't be cast here", spell_name(option.spell)))?;
    Ok(Action::Cast { spell: option.spell, target })
}

/// What a click would do with a chosen spell.
pub fn cast_preview(battle: &BattleState, options: &Options, option: &SpellOption, click: Click) -> Preview {
    let target = spell_target(battle, options, option, click);
    let size = battle.unit(options.unit).and_then(|u| u.position).map_or(1, |p| p.size);
    let (targets, place) = match &target {
        None | Some(SpellTarget::Nobody) => (Vec::new(), None),
        Some(SpellTarget::Push { unit, direction }) => {
            let size = battle.unit(*unit).and_then(|u| u.position).map_or(1, |p| p.size);
            (vec![*unit], battle.push_place(*unit, *direction).map(|at| (at, size)))
        }
        Some(SpellTarget::Unit(id)) if option.aim == Aim::Unit => (vec![*id], None),
        Some(target) => {
            let place = match *target {
                SpellTarget::Cell(at) => Some((at, 1)),
                SpellTarget::Near { stand_at, .. } => Some((stand_at, size)),
                _ => None,
            };
            (battle.spell_catches(options.unit, option.spell, target), place)
        }
    };
    let whom = if target.is_some() { whom(battle, options.unit, &targets) } else { "choose a target".into() };
    let pointer = match target {
        None => Pointer::NoCast,
        Some(SpellTarget::Push { unit, .. }) => {
            Pointer::Push { angle: from_middle(battle, unit, click).map_or(0, pointed_angle) }
        }
        Some(_) => Pointer::Cast,
    };
    Preview {
        place,
        targets,
        stroke: Vec::new(),
        pointer,
        text: format!("cast {}: {whom}", spell_name(option.spell)),
    }
}

/// Whom something is going to hit, with a warning if some of them are ours.
fn whom(battle: &BattleState, who: UnitId, hit: &[UnitId]) -> String {
    let side = |id| battle.unit(id).map(|u| u.controller());
    let friends = hit.iter().filter(|&&id| side(id) == side(who)).count();
    match hit {
        [only] => name(battle, *only),
        _ if friends > 0 => format!("{} units, {friends} of ours", hit.len()),
        _ => format!("{} units", hit.len()),
    }
}

/// A unit and how much of it is left: "orc x30", "dead orc x30" for those who can be raised,
/// "archer level 5 (40/60 hp)".
pub fn name(battle: &BattleState, id: UnitId) -> String {
    let Some(unit) = battle.unit(id) else { return format!("unit {}", id.0) };
    match &unit.kind {
        UnitKind::Creature { stats, .. } if !unit.alive() => format!("dead {} x{}", stats.keyword, unit.fallen()),
        UnitKind::Creature { stats, .. } => format!("{} x{}", stats.keyword, unit.body.count),
        UnitKind::Hero { hero, stats } => {
            let class = BASE_CLASSES.get(hero.class).map_or("hero", |c| c.keyword);
            format!("{class} level {} ({}/{} hp)", hero.level, unit.top_hit_points(), stats.hit_points)
        }
    }
}

/// What a unit is, without how much of it is left: that has changed since.
fn kind(battle: &BattleState, id: UnitId) -> &str {
    match battle.unit(id).map(|u| &u.kind) {
        Some(UnitKind::Creature { stats, .. }) => &stats.keyword,
        Some(UnitKind::Hero { hero, .. }) => BASE_CLASSES.get(hero.class).map_or("hero", |c| c.keyword),
        None => "a unit",
    }
}

/// How somebody came back from the dead.
fn risen(report: &CastReport) -> &'static str {
    if report.spell == effect::GUARDIAN_ANGEL { "saved by a guardian angel" } else { "reborn" }
}

/// An action's result in words, to follow the acting unit's name.
pub fn describe(battle: &BattleState, done: &Performed) -> String {
    let reborn: String = done.reborn.iter().map(|r| format!("; {} is {}", name(battle, r.caster), risen(r))).collect();
    what_happened(battle, &done.report) + &reborn
}

fn what_happened(battle: &BattleState, report: &ActionReport) -> String {
    match report {
        ActionReport::Waited => "waits".into(),
        ActionReport::Defended => "defends".into(),
        ActionReport::Moved(report) => format!("moves to {:?}, cost {}", report.to, report.cost),
        ActionReport::Struck(AttackOrder::Approached(report)) => format!("comes closer, to {:?}", report.to),
        ActionReport::Struck(AttackOrder::Attacked { melee, .. }) => {
            melee.strikes.iter().map(|s| strike(s, "strikes")).collect::<Vec<_>>().join("; ")
        }
        ActionReport::Gate(GateReport { blows, walked, .. }) if blows.is_empty() => {
            let to = walked.as_ref().map(|walk| walk.to);
            format!("comes closer to the gate{}", to.map_or(String::new(), |to| format!(", to {to:?}")))
        }
        ActionReport::Gate(report) => {
            let damage: i32 = report.blows.iter().map(|blow| blow.damage).sum();
            let broken = report.blows.last().is_some_and(|blow| blow.look == GateLook::Destroyed);
            format!("strikes the gate for {damage}{}", if broken { " and breaks it" } else { "" })
        }
        ActionReport::Cast(report) => {
            let what: Vec<_> = report.after.iter().map(|a| spell_result(battle, a)).collect();
            let comes = if report.walked.is_some() { "comes closer and " } else { "" };
            format!("{comes}casts {}: {}", spell_name(report.spell), what.join(", "))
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

pub fn spell_name(id: u8) -> &'static str {
    SPELLS.get(usize::from(id)).copied().unwrap_or("unknown effect")
}

/// What a spell did to one unit.
fn spell_result(battle: &BattleState, after: &AfterHit) -> String {
    match after {
        AfterHit::Effect { unit, effect } => format!("{} on {}", spell_name(*effect), name(battle, *unit)),
        AfterHit::Damage { unit, losses, .. } | AfterHit::Killed { unit, losses, .. } => {
            format!("{} loses {} hit points, {} killed", kind(battle, *unit), losses.damage, losses.killed)
        }
        AfterHit::Healed { unit, revived, healed } => {
            format!("{}: {revived} back, {healed} hit points healed", name(battle, *unit))
        }
        AfterHit::Saved { unit, revived } => format!("a guardian angel saves {revived} of {}", name(battle, *unit)),
        AfterHit::Resisted { unit } => format!("{} resists", name(battle, *unit)),
        AfterHit::Appeared { unit, .. } => format!("{} appears", name(battle, *unit)),
        AfterHit::Vanished { .. } => "no bodies are left".into(),
        AfterHit::Carried { unit, to, .. } => format!("{} is now at {to:?}", name(battle, *unit)),
        AfterHit::Quicksand => "the ground gives way".into(),
    }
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
        AfterHit::Saved { revived, .. } => format!("a guardian angel saves {revived}"),
        AfterHit::Resisted { .. } => "resisted".into(),
        AfterHit::Killed { losses, .. } => format!("{} devoured", losses.killed),
        AfterHit::Healed { revived, healed, .. } => format!("drinks: {revived} back, {healed} hit points healed"),
        // no blow does these
        AfterHit::Appeared { .. } | AfterHit::Vanished { .. } => String::new(),
        AfterHit::Carried { .. } | AfterHit::Quicksand => String::new(),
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
                Some(format!("{}: poison, {damage} damage, {killed} killed{end}", kind(battle, *unit)))
            }
            CombatEvent::Rose { unit } => Some(format!("{} is reborn", name(battle, *unit))),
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
                spell_points: 0,
                spell_power: 0,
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
            growth_remainder: [0; SLOTS], garrison_of: None, goal: None, ship: None,
        };
        let files = BattleFiles { scenery: None, spells: None, footprint: &|_| Ok(4), castle: None };
        let (a, d) = (army(1, creature), army(2, creature));
        let mut battle = start(&a, &d, &stats, &mut BattleGround::plain(1), None, 1, &files).unwrap().0;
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
            let click = Click::on((corner.0 + dx, corner.1 + dy));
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
    fn the_mouse_picks_the_direction_of_the_blow() {
        // from the left the blow goes east, from the right west
        assert_eq!(pointed_angle((-40, 0)), 45);
        assert_eq!(pointed_angle((40, 0)), 225);
        // from above south, from below north
        assert_eq!(pointed_angle((0, -40)), 135);
        assert_eq!(pointed_angle((0, 40)), -45);
        // the height counts for half
        assert_eq!(pointed_angle((-20, -40)), 90);
    }

    #[test]
    fn the_unit_goes_where_it_covers_the_cell_pointed_at() {
        let battle = duel("pikeman");
        let options = options(&battle).unwrap();
        let from = battle.unit(options.unit).unwrap().position.unwrap().at;
        // its own cells are no place to go
        assert!(action_at(&battle, &options, Click::on(from)).is_err());
        let cell = (from.0 + 10, from.1);
        let shown = preview(&battle, &options, Click::on(cell)).unwrap();
        let (at, size) = shown.place.unwrap();
        assert!(CombatFootprint { size }.contains(cell.0 - at.0, cell.1 - at.1));
        assert_eq!(shown.pointer, Pointer::Walk { turns: 1 });
    }

    #[test]
    fn a_shooter_strikes_only_when_told_to() {
        let battle = duel("crossbowman");
        let options = options(&battle).unwrap();
        let (target, cell) = enemy(&battle, &options);
        let cell = (cell.0 + 1, cell.1 + 1);
        assert_eq!(action_at(&battle, &options, Click::on(cell)), Ok(Action::Shoot { target }));
        let strike = action_at(&battle, &options, Click { melee: true, ..Click::on(cell) });
        assert!(matches!(strike, Ok(Action::Strike { target: t, .. }) if t == target), "{strike:?}");
    }

    #[test]
    fn a_spell_is_aimed_by_its_kind() {
        let battle = duel("pikeman");
        let options = options(&battle).unwrap();
        let (target, corner) = enemy(&battle, &options);
        let on_enemy = Click::on((corner.0 + 1, corner.1 + 1));
        let option = |aim| SpellOption { spell: 0x47, cost: 2, power: 30, aim, targets: vec![target] };
        let cast = |aim, click| match cast_at(&battle, &options, &option(aim), click) {
            Ok(Action::Cast { target, .. }) => Some(target),
            _ => None,
        };
        assert_eq!(cast(Aim::Unit, on_enemy), Some(SpellTarget::Unit(target)));
        assert_eq!(cast(Aim::Unit, Click::on((50, 50))), None);
        // One that needs an enemy next to the caster chooses the place like a blow.
        let blow = action_at(&battle, &options, on_enemy).unwrap();
        let Action::Strike { stand_at, .. } = blow else { panic!("not a strike") };
        let near = options.strikes.iter().any(|s| s.stand_at == stand_at && s.now);
        assert_eq!(cast(Aim::Front, on_enemy), near.then_some(SpellTarget::Near { target, stand_at }));
        let shown = cast_preview(&battle, &options, &option(Aim::Unit), Click::on((50, 50)));
        assert_eq!(shown.pointer, Pointer::NoCast);
    }

    #[test]
    fn a_spell_that_needs_more_than_a_click_waits_for_it() {
        let battle = duel("pikeman");
        let options = options(&battle).unwrap();
        let (target, corner) = enemy(&battle, &options);
        let on_enemy = Click::on((corner.0 + 1, corner.1 + 1));
        let aim = |aim, power| Aimed::new(SpellOption { spell: 0x47, cost: 2, power, aim, targets: vec![target] });
        let target_of = |action| match action {
            Some(Action::Cast { target, .. }) => target,
            other => panic!("not a spell: {other:?}"),
        };

        // A martyr is chosen first, then somebody else to suffer for.
        let both = vec![options.unit, target];
        let mut martyr = Aimed::new(SpellOption { spell: 0x4f, cost: 3, power: 0, aim: Aim::Martyr, targets: both });
        assert_eq!(martyr.click(&battle, &options, on_enemy).unwrap(), None);
        assert_eq!(martyr.preview(&battle, &options, on_enemy).pointer, Pointer::NoCast);
        assert!(martyr.click(&battle, &options, on_enemy).is_err());
        let own = battle.unit(options.unit).unwrap().position.unwrap().at;
        let done = martyr.click(&battle, &options, Click::on((own.0 + 1, own.1 + 1))).unwrap();
        assert_eq!(target_of(done), SpellTarget::Martyr { martyr: target, ward: options.unit });

        // A push goes away from the side that was pointed at.
        let above = Click { from_middle: Some((0, -40)), ..on_enemy };
        let push = aim(Aim::Push, 0).click(&battle, &options, above).unwrap();
        assert_eq!(target_of(push), SpellTarget::Push { unit: target, direction: (7, 7) });
        assert_eq!(aim(Aim::Push, 0).preview(&battle, &options, above).pointer, Pointer::Push { angle: 135 });

        // First the unit, then its place.
        let mut teleport = aim(Aim::Teleport, 0);
        assert!(teleport.click(&battle, &options, Click::on((50, 50))).is_err());
        assert_eq!(teleport.click(&battle, &options, on_enemy), Ok(None));
        let shown = teleport.preview(&battle, &options, Click::on((50, 50)));
        let place = shown.place.unwrap().0;
        let gone = teleport.click(&battle, &options, Click::on((50, 50))).unwrap();
        assert_eq!(target_of(gone), SpellTarget::Teleport { unit: target, to: place });

        // Quicksand follows the mouse after one click, but not off the field.
        let mut sand = aim(Aim::Draw, 6);
        assert!(sand.click(&battle, &options, on_enemy).is_err() && !sand.is_drawing());
        assert_eq!(sand.click(&battle, &options, Click::on((50, 50))), Ok(None));
        assert!(sand.is_drawing() && sand.draw(&battle, Click::on((0, 0))).is_none());
        assert!(sand.draw(&battle, Click::on((50, 52))).is_none());
        assert_eq!(sand.preview(&battle, &options, Click::on((50, 52))).stroke, [(50, 50), (50, 51), (50, 52)]);
        let SpellTarget::Sand(cells) = target_of(sand.draw(&battle, Click::on((58, 52)))) else { panic!("not sand") };
        assert_eq!((cells.len(), cells[5]), (6, (53, 52)));
    }

    #[test]
    fn clicks_are_read_from_text() {
        assert_eq!(Click::parse("50, 40"), Some(Click::on((50, 40))));
        assert_eq!(Click::parse("50,40,melee"), Some(Click { melee: true, ..Click::on((50, 40)) }));
        for wrong in ["w", "50", "50,x", "50,40,shoot", "50,40,melee,1"] {
            assert_eq!(Click::parse(wrong), None, "{wrong}");
        }
    }
}
