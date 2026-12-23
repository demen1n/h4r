//! What an action looks like: its report played as walks, blows, flinches and deaths.
//!
//! The rules carry out an action at once, so by the time it is shown the battle is
//! already past it. [`Playback`] remembers how the units look *on screen* and catches up
//! with the battle step by step. It only counts time and frames, no drawing here: the
//! frame counts come from a [`Clips`], which the view answers from the loaded animations.
//!
//! The timing is the game's (`decomp/combat_animation.md`): how long a frame lasts, how a
//! walk is divided into setting off, whole strides and stopping, and the frame at which a
//! blow lands. Read from the exe, not compared with the running game. Missing: missiles (a
//! shot hits as it is released), the arc of a flight over obstacles, the look of a
//! teleport (the unit is simply there), blocking.

use std::collections::{BTreeMap, VecDeque};

use h4_rules::abilities;
use h4_rules::battle::action::ActionReport;
use h4_rules::battle::facing;
use h4_rules::battle::melee_command::StrikeReport;
use h4_rules::battle::move_command::{AttackOrder, MoveReport};
use h4_rules::battle::state::{BattleState, BattleUnit, UnitId, UnitKind};

/// The combat speed setting in percent: the game's default (VA `0xa75d9c`).
const SPEED: u32 = 150;

/// What has to be known about an animation to play it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clip {
    pub frames: usize,
    pub fps: u32,
    /// The frame at which a blow lands or a missile leaves.
    pub key_frame: usize,
}

impl Clip {
    /// Seconds a frame lasts: whole milliseconds, as in the game.
    fn frame_seconds(self) -> f32 {
        (100_000 / (self.fps.max(1) * SPEED)) as f32 / 1000.
    }
}

/// Lengths of the parts of a walk, in 1/16 of a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalkLengths {
    pub prewalk: u32,
    pub walk: u32,
    pub postwalk: u32,
}

/// Where the playback learns about the units' animations.
pub trait Clips {
    /// `None` if the unit's model has no such animation; it is skipped then.
    fn clip(&mut self, unit: &BattleUnit, action: &'static str, facing: u8) -> Option<Clip>;
    fn walk_lengths(&mut self, unit: &BattleUnit) -> Option<WalkLengths>;
}

/// How a unit looks now.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    /// Footprint corner in cells; between cells while walking.
    pub corner: (f32, f32),
    pub facing: u8,
    /// The number under the unit: creatures in a stack, hit points of a hero.
    pub number: i32,
    /// The animation and its frame. `None` while standing idle.
    pub action: Option<(&'static str, usize)>,
    pub alive: bool,
}

/// One frame of a walk.
#[derive(Debug, Clone, Copy, PartialEq)]
struct WalkFrame {
    action: &'static str,
    frame: usize,
    /// Distance covered so far, in 1/16 of a cell.
    along: f32,
    seconds: f32,
}

/// The consequence of a blow, kept until it lands.
#[derive(Debug, Clone, Copy)]
struct Hit {
    victim: UnitId,
    /// The victim's number after it.
    number: i32,
    died: bool,
}

/// Something that takes time. The steps of an action follow one another.
#[derive(Debug)]
enum Step {
    Walk(MoveReport),
    /// One blow, or two that fall together.
    Blows(Vec<StrikeReport>, &'static str),
}

/// One animation being played on the spot.
#[derive(Debug)]
struct Act {
    unit: UnitId,
    action: &'static str,
    clip: Clip,
    clock: f32,
    hit: Option<Hit>,
}

#[derive(Debug)]
enum Running {
    Walk { unit: UnitId, points: Vec<(i32, i32)>, frames: Vec<WalkFrame>, clock: f32 },
    Acts { acts: Vec<Act>, die_later: Vec<UnitId> },
}

#[derive(Default)]
pub struct Playback {
    shown: BTreeMap<UnitId, Shown>,
    steps: VecDeque<Step>,
    running: Option<Running>,
}

impl Playback {
    pub fn new(battle: &BattleState) -> Playback {
        let mut playback = Playback::default();
        playback.skip(battle);
        playback
    }

    pub fn is_playing(&self) -> bool {
        self.running.is_some() || !self.steps.is_empty()
    }

    /// How a unit looks now. `None` if it isn't on the field.
    pub fn shown(&self, unit: UnitId) -> Option<&Shown> {
        self.shown.get(&unit)
    }

    /// Show the battle as it is, dropping whatever was still to be played.
    pub fn skip(&mut self, battle: &BattleState) {
        self.steps.clear();
        self.running = None;
        self.shown = battle.units().iter().filter_map(|u| Some((u.id, standing(u)?))).collect();
    }

    /// Play what an action did.
    pub fn play(&mut self, report: &ActionReport) {
        match report {
            ActionReport::Waited | ActionReport::Defended => {}
            ActionReport::Moved(walk) | ActionReport::Struck(AttackOrder::Approached(walk)) => {
                self.steps.push_back(Step::Walk(walk.clone()));
            }
            ActionReport::Struck(AttackOrder::Attacked { walked, melee }) => {
                self.steps.extend(walked.clone().map(Step::Walk));
                self.push_blows(melee.strikes.iter(), "melee");
            }
            ActionReport::Shot(report) => self.push_blows(report.shots.iter().map(|s| &s.strike), "ranged"),
        }
    }

    fn push_blows<'a>(&mut self, strikes: impl Iterator<Item = &'a StrikeReport>, action: &'static str) {
        for strike in strikes {
            match self.steps.back_mut() {
                Some(Step::Blows(blows, _)) if strike.simultaneous => blows.push(strike.clone()),
                _ => self.steps.push_back(Step::Blows(vec![strike.clone()], action)),
            }
        }
    }

    /// Go on by `dt` seconds. `battle` is the battle after the action.
    pub fn update(&mut self, battle: &BattleState, clips: &mut dyn Clips, dt: f32) {
        if !self.is_playing() {
            return;
        }
        if self.running.is_none() {
            self.running = self.steps.pop_front().map(|step| self.start(battle, clips, step));
        }
        let finished = match self.running.take() {
            Some(Running::Walk { unit, points, frames, clock }) => {
                let clock = clock + dt;
                let goes_on = self.show_walk(unit, &points, &frames, clock);
                if goes_on {
                    self.running = Some(Running::Walk { unit, points, frames, clock });
                }
                !goes_on
            }
            Some(Running::Acts { mut acts, mut die_later }) => {
                self.update_acts(battle, clips, &mut acts, &mut die_later, dt);
                let finished = acts.is_empty();
                if !finished {
                    self.running = Some(Running::Acts { acts, die_later });
                }
                finished
            }
            None => true,
        };
        if finished && self.steps.is_empty() {
            // Whatever the steps don't tell is caught up with here.
            self.skip(battle);
        }
    }

    fn start(&mut self, battle: &BattleState, clips: &mut dyn Clips, step: Step) -> Running {
        match step {
            Step::Walk(report) => {
                let mover = battle.unit(report.unit);
                let has = |ability| mover.is_some_and(|u| u.abilities().contains(&ability));
                let (teleports, flies) = (has(abilities::TELEPORT), has(abilities::FLYING));
                let mut points = vec![report.from];
                if flies || teleports {
                    points.push(report.to);
                } else {
                    points.extend(&report.path);
                }
                let frames = match mover {
                    Some(mover) if !teleports => walk_frames(clips, mover, &points, flies),
                    _ => Vec::new(),
                };
                Running::Walk { unit: report.unit, points, frames, clock: 0. }
            }
            Step::Blows(blows, action) => {
                let mut acts = Vec::new();
                for blow in blows {
                    if let (Some(shown), Ok(facing)) =
                        (self.shown.get_mut(&blow.striker), battle.facing_toward(blow.striker, blow.victim))
                    {
                        shown.facing = facing;
                    }
                    let number = match battle.unit(blow.victim).map(|u| &u.kind) {
                        // A hero's number is its hit points, a stack's its creatures.
                        Some(UnitKind::Hero { .. }) => {
                            self.shown.get(&blow.victim).map_or(0, |s| (s.number - blow.losses.damage).max(0))
                        }
                        _ => blow.losses.count,
                    };
                    let hit = Hit { victim: blow.victim, number, died: blow.losses.died };
                    acts.push(self.act(battle, clips, blow.striker, action, Some(hit)));
                }
                Running::Acts { acts, die_later: Vec::new() }
            }
        }
    }

    fn act(
        &self,
        battle: &BattleState,
        clips: &mut dyn Clips,
        unit: UnitId,
        action: &'static str,
        hit: Option<Hit>,
    ) -> Act {
        let facing = self.shown.get(&unit).map_or(0, |s| s.facing);
        let clip = battle.unit(unit).and_then(|u| clips.clip(u, action, facing));
        // Without an animation the act is over at once, its consequences still happen.
        let clip = clip.unwrap_or(Clip { frames: 0, fps: 10, key_frame: 0 });
        Act { unit, action, clip, clock: 0., hit }
    }

    /// Put the walker where it is at `clock`. Returns whether the walk goes on.
    fn show_walk(&mut self, unit: UnitId, points: &[(i32, i32)], frames: &[WalkFrame], clock: f32) -> bool {
        let Some(shown) = self.shown.get_mut(&unit) else { return false };
        let mut until = 0.;
        let now = frames.iter().find(|f| {
            until += f.seconds;
            clock < until
        });
        let along = now.map_or(f32::INFINITY, |f| f.along);
        (shown.corner, shown.facing) = place_on_path(points, along, shown.facing);
        shown.action = now.map(|f| (f.action, f.frame));
        now.is_some()
    }

    fn update_acts(
        &mut self,
        battle: &BattleState,
        clips: &mut dyn Clips,
        acts: &mut Vec<Act>,
        die_later: &mut Vec<UnitId>,
        dt: f32,
    ) {
        let mut landed = Vec::new();
        for act in acts.iter_mut() {
            act.clock += dt;
            let frame = (act.clock / act.clip.frame_seconds()) as usize;
            let last = act.clip.frames.saturating_sub(1);
            // The blow lands on its frame, on the last one at the latest.
            if frame >= act.clip.key_frame.min(last) {
                landed.extend(act.hit.take());
            }
            if let Some(shown) = self.shown.get_mut(&act.unit) {
                shown.action = Some((act.action, frame.min(last)));
                // A body stays as it fell; everybody else goes back to standing.
                if frame >= act.clip.frames && act.action != "die" {
                    shown.action = None;
                }
            }
        }
        acts.retain(|act| ((act.clock / act.clip.frame_seconds()) as usize) < act.clip.frames);
        for hit in landed {
            if let Some(victim) = self.shown.get_mut(&hit.victim) {
                victim.number = hit.number;
            }
            // Two that strike each other both finish their blows: no flinching in between,
            // and whoever is killed falls afterwards.
            let busy = acts.iter().any(|a| a.unit == hit.victim);
            match (busy, hit.died) {
                (true, true) => die_later.push(hit.victim),
                (true, false) => {}
                (false, true) => acts.push(self.fall(battle, clips, hit.victim)),
                (false, false) => acts.push(self.act(battle, clips, hit.victim, "flinch", None)),
            }
        }
        let (ready, waiting) = die_later.iter().partition(|&&unit| !acts.iter().any(|a| a.unit == unit));
        *die_later = waiting;
        let ready: Vec<UnitId> = ready;
        acts.extend(ready.into_iter().map(|unit| self.fall(battle, clips, unit)));
    }

    fn fall(&mut self, battle: &BattleState, clips: &mut dyn Clips, unit: UnitId) -> Act {
        if let Some(shown) = self.shown.get_mut(&unit) {
            shown.alive = false;
        }
        self.act(battle, clips, unit, "die", None)
    }
}

/// A unit standing where the battle has it; a dead one lies there.
fn standing(unit: &BattleUnit) -> Option<Shown> {
    let at = unit.position?.at;
    Some(Shown {
        corner: (at.0 as f32, at.1 as f32),
        facing: unit.facing,
        number: match unit.kind {
            UnitKind::Creature { .. } => unit.body.count,
            UnitKind::Hero { .. } => unit.top_hit_points(),
        },
        // More frames than any animation has: the view shows the last one.
        action: (!unit.alive()).then_some(("die", usize::MAX)),
        alive: unit.alive(),
    })
}

/// Length of a straight piece of a path, in 1/16 of a cell. A walker's diagonal step
/// counts as one and a half; a flight goes straight.
fn piece_length(a: (i32, i32), b: (i32, i32)) -> f32 {
    let (dx, dy) = ((b.0 - a.0) as f32, (b.1 - a.1) as f32);
    if dx.abs() == 1. && dy.abs() == 1. {
        24.
    } else {
        dx.hypot(dy) * 16.
    }
}

/// Where a unit is after `along` (1/16 of a cell) of its path, and where it looks.
fn place_on_path(points: &[(i32, i32)], along: f32, facing: u8) -> ((f32, f32), u8) {
    let mut left = along;
    let mut looks = facing;
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let length = piece_length(a, b);
        if a != b {
            looks = facing::straight((a.0 * 16, a.1 * 16), (b.0 * 16, b.1 * 16));
        }
        if left < length {
            let t = left / length;
            let between = |a: i32, b: i32| a as f32 + (b - a) as f32 * t;
            return ((between(a.0, b.0), between(a.1, b.1)), looks);
        }
        left -= length;
    }
    let end = points.last().copied().unwrap_or_default();
    ((end.0 as f32, end.1 as f32), looks)
}

/// All frames of a walk along `points`: setting off, as many whole strides as fit, and
/// stopping (`3def70`, `3df0c0`; a flight `3de590`). The strides are then stretched or
/// shrunk so that together they cover the path exactly.
fn walk_frames(clips: &mut dyn Clips, unit: &BattleUnit, points: &[(i32, i32)], flies: bool) -> Vec<WalkFrame> {
    let Some(lengths) = clips.walk_lengths(unit) else { return Vec::new() };
    let total: f32 = points.windows(2).map(|p| piece_length(p[0], p[1])).sum();
    if total <= 0. {
        return Vec::new();
    }
    let strides = strides(total as i32, lengths, flies);
    let nominal = (lengths.prewalk + strides * lengths.walk + lengths.postwalk).max(1) as f32;
    let scale = total / nominal;

    let mut frames = Vec::new();
    let mut covered = 0.;
    let parts = [("prewalk", 1, lengths.prewalk), ("walk", strides, lengths.walk), ("postwalk", 1, lengths.postwalk)];
    for (action, times, length) in parts {
        let length = length as f32 * scale;
        for _ in 0..times {
            // The number of frames is the same in every direction; the turns only change
            // the pictures.
            let (_, facing) = place_on_path(points, covered, unit.facing);
            if let Some(clip) = clips.clip(unit, action, facing) {
                for frame in 0..clip.frames {
                    // A walker takes the first part of the way as it sets off and the last
                    // as it stops, one share more than there are frames.
                    let share = match action {
                        "prewalk" if !flies => (frame + 1) as f32 / (clip.frames + 1) as f32,
                        "postwalk" if !flies => frame as f32 / (clip.frames + 1) as f32,
                        _ => frame as f32 / clip.frames as f32,
                    };
                    let along = covered + length * share;
                    frames.push(WalkFrame { action, frame, along, seconds: clip.frame_seconds() });
                }
            }
            covered += length;
        }
    }
    frames
}

/// How many times the `walk` animation plays on the way.
fn strides(total: i32, lengths: WalkLengths, flies: bool) -> u32 {
    let walk = (lengths.walk as i32).max(1);
    let ends = (lengths.prewalk + lengths.postwalk) as i32;
    let strides = if flies {
        let rest = total - ends;
        let whole = (rest / walk).max(0);
        // What is left over is stretched among the others, unless it's long.
        if rest - whole * walk > 2 * ends { whole + 1 } else { whole }
    } else {
        ((total - ends + walk / 2) / walk).max(0)
    };
    strides as u32
}

#[cfg(test)]
#[path = "playback_tests.rs"]
mod tests;
