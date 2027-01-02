//! What an action looks like: its report played as walks, blows, flinches and deaths.
//!
//! The rules carry out an action at once, so by the time it is shown the battle is
//! already past it. [`Playback`] remembers how the units look *on screen* and catches up
//! with the battle step by step. It only counts time and frames, no drawing here: the
//! frame counts come from a [`Clips`], which the view answers from the loaded animations.
//!
//! The timing is the game's (`decomp/combat_animation.md`): how long a frame lasts, how a
//! walk is divided into setting off, whole strides and stopping, and the frame at which a
//! blow lands. A shot hits when its missile arrives (`decomp/missiles.md`). Read from the
//! exe, not compared with the running game. Effects are shown by the pictures of their
//! spells (`decomp/spell_animation.md`). Missing: the arc of a flight over obstacles, the
//! look of a teleport (the unit is simply there), units turning to ice and stone.
//! How newcomers appear and how the dead stand up (their fall played backwards) is our
//! guess.

use std::collections::{BTreeMap, VecDeque};
use std::f32::consts::TAU;

use h4_rules::abilities;
use h4_rules::battle::action::ActionReport;
use h4_rules::battle::area_shot::cell_center;
use h4_rules::battle::area_spells::SpellTarget;
use h4_rules::battle::after_hit::AfterHit;
use h4_rules::battle::casting::CastReport;
use h4_rules::battle::facing;
use h4_rules::battle::luck::TargetLuck;
use h4_rules::battle::melee_command::StrikeReport;
use h4_rules::battle::move_command::{AttackOrder, MoveReport};
use h4_rules::battle::path::DIRECTIONS;
use h4_rules::battle::siege::{GateBlow, GateLook};
use h4_rules::battle::state::{BattleState, BattleUnit, CombatEvent, Losses, UnitId, UnitKind, UnitPosition};
use h4_rules::effects::effect;
use h4_rules::missiles::{self, Missile};

/// The combat speed setting in percent: the game's default (VA `0xa75d9c`).
/// Whoever wants another one passes time faster or slower.
pub const SPEED: u32 = 150;

/// Seconds between two moves of a missile (`3a3bc0`): 5 s / speed in percent, whole ms.
const MISSILE_TICK: f32 = (5000 / SPEED) as f32 / 1000.;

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

/// What has to be known about the picture of a spell to play it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpellClip {
    pub steps: usize,
    /// How long a step lasts at normal speed.
    pub milliseconds: u32,
}

impl SpellClip {
    /// Whole milliseconds here too (`11ef30`).
    fn step_seconds(self) -> f32 {
        (self.milliseconds * 100 / SPEED).max(1) as f32 / 1000.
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
    /// The picture of a spell or an effect, by its number (`h4_rules::spells::KEYWORDS`).
    fn spell_clip(&mut self, spell: u8) -> Option<SpellClip>;
    /// The animation of something that is not a unit: a missile, dust. `model` is the full
    /// name after `combat_actor.`.
    fn effect_clip(&mut self, model: &str, action: &'static str, facing: u8) -> Option<Clip>;
    /// How long the gate of the castle takes to open.
    fn gate_seconds(&self) -> f32 {
        0.
    }
    /// How far a missile flies in one move, in 1/16 of a cell.
    fn missile_stride(&mut self, model: &str) -> Option<u32>;
    /// Where a missile leaves the unit: from its footprint corner in 1/16 of a cell, and up
    /// in pixels.
    fn muzzle(&mut self, unit: &BattleUnit, facing: u8) -> Option<(i32, i32, i32)>;
    /// The unit's height in pixels.
    fn height(&mut self, unit: &BattleUnit) -> i32;

    /// How far the ground is raised at a point in cells, in pixels.
    fn ground(&self, _at: (f32, f32)) -> f32 {
        0.
    }
}

/// A missile or its impact as it looks now.
#[derive(Debug, Clone, PartialEq)]
pub struct Effect {
    /// The full name after `combat_actor.`.
    pub model: String,
    pub action: &'static str,
    pub facing: u8,
    pub frame: usize,
    /// Its middle on the field, in cells.
    pub at: (f32, f32),
    /// Pixels above the ground.
    pub height: f32,
}

/// The picture of a spell on a unit as it looks now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpellShown {
    pub unit: UnitId,
    pub spell: u8,
    pub step: usize,
}

/// A change of a unit's own colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tint {
    /// Light blue: the unit is frozen.
    Ice,
    /// Grey: some of it turns to stone.
    Stone,
}

/// The colours change in this many moves, then stay so for four moves' time (`479140`,
/// `4794a0`).
const FADE_MOVES: f32 = 16.;
const FADE_HOLD: f32 = 4.;
/// Seconds a move of a fade lasts.
const FADE_TICK: f32 = (10_000 / SPEED) as f32 / 1000.;

/// How a unit looks now.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    /// Footprint corner in cells; between cells while walking.
    pub corner: (f32, f32),
    /// Footprint diameter.
    pub size: u8,
    pub facing: u8,
    /// The number over the unit: creatures in a stack, hit points of a hero.
    pub number: i32,
    /// The animation and its frame. `None` while standing idle.
    pub action: Option<(&'static str, usize)>,
    pub alive: bool,
    /// The sign over a unit that isn't its own master: the number of its picture.
    pub sign: Option<u8>,
    /// The change of its colours and how far it has gone, up to 1.
    pub tint: Option<(Tint, f32)>,
}

/// The picture beside a number that jumps up over a unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Damage,
    /// Damage made smaller by the victim's luck, and made larger by the lack of it.
    LuckyDamage,
    UnluckyDamage,
    Deaths,
    Healing,
    Stoned,
}

/// What a unit has just lost or got, told by numbers over it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub unit: UnitId,
    pub lines: Vec<(Icon, i32)>,
}

/// Something to be heard now. What it sounds like is up to [`crate::sounds`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    /// A unit begins this action.
    Action(UnitId, &'static str),
    /// A spell or an effect, by its number.
    Spell(u8),
    /// A unit walks or flies until [`Cue::WalkEnds`].
    WalkBegins(UnitId),
    WalkEnds,
    /// The gate of the castle begins to open or to close.
    GateMoves,
    /// A blow has landed on the gate; `true` if it is broken now.
    GateStruck(bool),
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
    blocked: bool,
    /// What to tell over the victim.
    damage: i32,
    killed: i32,
    luck: TargetLuck,
}

/// Something that takes time. The steps of an action follow one another.
#[derive(Debug)]
enum Step {
    Walk(MoveReport),
    /// One blow, or two that fall together.
    Blows(Vec<StrikeReport>, &'static str),
    /// A unit casts a spell, and what comes of it.
    Cast { caster: UnitId, spell: u8, after: Vec<AfterHit>, impacts: Vec<FieldPicture> },
    /// The picture of a spell on a unit; if it takes something from the unit, that is seen
    /// at the end.
    Spell { unit: UnitId, spell: u8, losses: Option<Losses> },
    /// The gate lets the next one through: nobody walks before it is open.
    GateOpens,
    /// A blow on the gate of a castle.
    GateBlow(UnitId, GateBlow),
    /// A dead unit comes back to life by itself.
    Rebirth { unit: UnitId, spell: u8, revived: i32, healed: i32 },
}

/// One animation being played on the spot.
#[derive(Debug)]
struct Act {
    unit: UnitId,
    action: &'static str,
    /// From the last frame to the first: a unit stands up as it fell.
    backwards: bool,
    clip: Clip,
    clock: f32,
    /// Whom it hits, until it lands: several with a breath or many heads.
    hits: Vec<Hit>,
    /// The point an area shot falls on: one missile brings all the hits there.
    fell_on: Option<(i32, i32)>,
    /// What carries the hit to the victim. `None` for a blow.
    missile: Option<Missile>,
    /// What a spell does, until it is cast.
    magic: Vec<AfterHit>,
    /// What is seen on the field when it is cast, and where, in 1/16 of a cell.
    bursts: Vec<FieldPicture>,
    /// Its sound has been called for.
    heard: bool,
}

/// A missile on its way. Points are x and y in 1/16 of a cell and the height in pixels.
#[derive(Debug)]
struct Flight {
    missile: Missile,
    facing: u8,
    from: (i32, i32, i32),
    to: (i32, i32, i32),
    /// The whole way, and what one move covers of it.
    length: i32,
    stride: i32,
    clip: Clip,
    clock: f32,
    hits: Vec<Hit>,
}

impl Flight {
    fn moves(&self) -> i32 {
        (self.length + self.stride - 1) / self.stride
    }

    /// Moves made so far. The missile hits on the move after its last one.
    fn made(&self) -> i32 {
        (self.clock / MISSILE_TICK) as i32
    }

    fn arrived(&self) -> bool {
        self.made() > self.moves()
    }

    fn effect(&self) -> Effect {
        let made = self.made().min(self.moves());
        let share = (made * self.stride).min(self.length) as f32 / self.length.max(1) as f32;
        let between = |a: i32, b: i32| a as f32 + (b - a) as f32 * share;
        // The game adds 2·moves − 2 pixels on the first move and 4 less on each next one.
        let arc = if self.missile.lobbed { 2 * made * (self.moves() - made) } else { 0 };
        Effect {
            model: format!("missile.{}", self.missile.name),
            action: "walk",
            facing: self.facing,
            // Unlike the flight, the picture changes at its own pace, whatever the speed.
            frame: (self.clock * self.clip.fps as f32) as usize % self.clip.frames.max(1),
            at: (between(self.from.0, self.to.0) / 16., between(self.from.1, self.to.1) / 16.),
            height: between(self.from.2, self.to.2) + arc as f32,
        }
    }
}

/// What is left to see where a missile hit.
#[derive(Debug)]
struct Impact {
    effect: Effect,
    clip: Clip,
    clock: f32,
    /// What to play after it.
    rest: VecDeque<(&'static str, Clip)>,
}

/// Something that is going to be seen on the field.
#[derive(Debug, Clone, Copy)]
struct FieldPicture {
    picture: missiles::Impact,
    /// In 1/16 of a cell.
    at: (i32, i32),
    facing: u8,
}

/// A unit that is pushed along the ground.
#[derive(Debug)]
struct Slide {
    unit: UnitId,
    from: (i32, i32),
    to: (i32, i32),
    clock: f32,
}

/// How long a push takes, in seconds: our guess.
const SLIDE_SECONDS: f32 = 0.6;

/// The picture of a spell being played on a unit.
#[derive(Debug)]
struct Flash {
    unit: UnitId,
    spell: u8,
    clip: SpellClip,
    clock: f32,
    /// What it does to the unit when it's over.
    hit: Option<Hit>,
    /// Its sound has been called for.
    heard: bool,
}

impl Flash {
    fn step(&self) -> usize {
        (self.clock / self.clip.step_seconds()) as usize
    }
}

/// A unit changing its colours.
#[derive(Debug)]
struct Fade {
    unit: UnitId,
    tint: Tint,
    clock: f32,
}

/// Animations played at the same time, the missiles between them, and who falls after them.
#[derive(Debug, Default)]
struct Scene {
    acts: Vec<Act>,
    flights: Vec<Flight>,
    impacts: Vec<Impact>,
    flashes: Vec<Flash>,
    fades: Vec<Fade>,
    slides: Vec<Slide>,
    /// What the blows do besides, until all of them have landed.
    after: Vec<AfterHit>,
    die_later: Vec<UnitId>,
    /// Who comes back to life.
    rising: Vec<UnitId>,
    /// The spell being cast, until it works, if it has a sound even without a picture over
    /// a unit.
    spell: Option<u8>,
    /// How the gate looks after the blow, until it lands.
    gate: Option<GateLook>,
}

impl Scene {
    fn is_over(&self) -> bool {
        self.acts.is_empty()
            && self.flights.is_empty()
            && self.impacts.is_empty()
            && self.flashes.is_empty()
            && self.fades.is_empty()
            && self.slides.is_empty()
            && self.after.is_empty()
    }
}

#[derive(Debug)]
enum Running {
    /// The gate is opening for this many seconds more.
    Waits(f32),
    Walk { unit: UnitId, points: Vec<(i32, i32)>, frames: Vec<WalkFrame>, clock: f32 },
    Acts(Scene),
}

#[derive(Default)]
pub struct Playback {
    shown: BTreeMap<UnitId, Shown>,
    steps: VecDeque<Step>,
    running: Option<Running>,
    /// Cells with quicksand that is already there to be seen.
    sand: Vec<(i32, i32)>,
    /// The gate of the castle: how it looks and whether it stands open.
    gate: Option<(GateLook, bool)>,
    /// Not yet taken by the view.
    messages: Vec<Message>,
    cues: Vec<Cue>,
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

    /// Missiles in the air and their impacts.
    pub fn effects(&self) -> Vec<Effect> {
        match &self.running {
            Some(Running::Acts(scene)) => {
                let flights = scene.flights.iter().map(Flight::effect);
                flights.chain(scene.impacts.iter().map(|i| i.effect.clone())).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Quicksand on the field, without what is still appearing.
    pub fn sand(&self) -> &[(i32, i32)] {
        &self.sand
    }

    /// The gate of the castle as it looks now, and whether it stands open.
    pub fn gate(&self) -> Option<(GateLook, bool)> {
        self.gate
    }

    /// What there is to tell since the last call.
    pub fn take_messages(&mut self) -> Vec<Message> {
        std::mem::take(&mut self.messages)
    }

    /// What there is to hear since the last call.
    pub fn take_cues(&mut self) -> Vec<Cue> {
        std::mem::take(&mut self.cues)
    }

    /// Pictures of spells being played on units.
    pub fn spells(&self) -> Vec<SpellShown> {
        match &self.running {
            Some(Running::Acts(scene)) => {
                let shown = |f: &Flash| SpellShown { unit: f.unit, spell: f.spell, step: f.step() };
                scene.flashes.iter().map(shown).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Show the battle as it is, dropping whatever was still to be played.
    pub fn skip(&mut self, battle: &BattleState) {
        self.steps.clear();
        if let Some(Running::Walk { .. }) = self.running.take() {
            self.cues.push(Cue::WalkEnds);
        }
        self.shown = battle.units().iter().filter_map(|u| Some((u.id, standing(u)?))).collect();
        self.sand = battle.quicksand();
        let gate = battle.siege().and_then(|s| s.gate.as_ref()).map(|gate| (gate.look(), gate.open));
        // It closes behind whoever went through. What is broken doesn't.
        let closes = |was: Option<(GateLook, bool)>| {
            was.is_some_and(|gate| gate.1) && gate.is_some_and(|(look, open)| !open && look != GateLook::Destroyed)
        };
        if closes(self.gate) {
            self.cues.push(Cue::GateMoves);
        }
        self.gate = gate;
    }

    fn push_walk(&mut self, walk: &MoveReport) {
        if walk.opened_gate {
            self.steps.push_back(Step::GateOpens);
        }
        self.steps.push_back(Step::Walk(walk.clone()));
    }

    /// Play what an action did.
    pub fn play(&mut self, report: &ActionReport) {
        match report {
            ActionReport::Waited | ActionReport::Defended => {}
            ActionReport::Moved(walk) | ActionReport::Struck(AttackOrder::Approached(walk)) => {
                self.push_walk(walk);
            }
            ActionReport::Struck(AttackOrder::Attacked { walked, melee }) => {
                walked.iter().for_each(|walk| self.push_walk(walk));
                self.push_blows(melee.strikes.iter(), "melee");
            }
            ActionReport::Gate(report) => {
                report.walked.iter().for_each(|walk| self.push_walk(walk));
                self.steps.extend(report.blows.iter().map(|&blow| Step::GateBlow(report.unit, blow)));
            }
            ActionReport::Cast(report) => {
                // The price of a shackle comes when the spell is over.
                let price = |after: &AfterHit| matches!(after, AfterHit::Damage { effect: effect::SPELL_SHACKLE, .. });
                let (prices, after) = report.after.iter().copied().partition(price);
                self.steps.extend(report.walked.clone().map(Step::Walk));
                self.steps.push_back(Step::Cast {
                    caster: report.caster,
                    spell: report.spell,
                    after,
                    impacts: self.impacts_of(report),
                });
                let prices: Vec<_> = prices;
                self.steps.extend(prices.into_iter().filter_map(|price| match price {
                    AfterHit::Damage { unit, effect, losses } => Some(Step::Spell { unit, spell: effect, losses: Some(losses) }),
                    _ => None,
                }));
            }
            ActionReport::Shot(report) => self.push_blows(report.shots.iter().map(|s| &s.strike), "ranged"),
        }
    }

    /// Play what happened by itself as a turn began: poison, a lost turn. `events` are those
    /// the start of the turn has added ([`BattleState::events`]).
    pub fn play_turn_start(&mut self, events: &[CombatEvent]) {
        let mut reborn = None;
        for event in events {
            match *event {
                CombatEvent::SpellCast { unit, spell, .. } if [effect::REBIRTH, effect::GUARDIAN_ANGEL].contains(&spell) => {
                    reborn = Some((unit, spell));
                }
                CombatEvent::Healed { unit, revived, healed } => {
                    // Healing without such a spell is only a troll's.
                    if let Some((_, spell)) = reborn.filter(|&(who, _)| who == unit) {
                        self.steps.push_back(Step::Rebirth { unit, spell, revived, healed });
                    }
                }
                CombatEvent::DamageApplied { unit, damage, killed, count, .. } => {
                    let losses = Losses { damage, killed, count, died: killed > 0 && count == 0 };
                    self.steps.push_back(Step::Spell { unit, spell: effect::POISON, losses: Some(losses) });
                }
                // The game shows nothing for a frozen unit.
                CombatEvent::TurnSkipped { unit, effect } if effect != effect::FROZEN => {
                    self.steps.push_back(Step::Spell { unit, spell: effect, losses: None });
                }
                _ => {}
            }
        }
    }

    /// Play how those who died of an action came back to life by themselves.
    pub fn play_rebirths(&mut self, reborn: &[CastReport]) {
        let after = reborn.iter().flat_map(|report| report.after.iter().map(|after| (report.spell, after)));
        self.steps.extend(after.filter_map(|(spell, after)| match *after {
            AfterHit::Healed { unit, revived, healed } => Some(Step::Rebirth { unit, spell, revived, healed }),
            AfterHit::Saved { unit, revived } => Some(Step::Rebirth { unit, spell, revived, healed: 0 }),
            _ => None,
        }));
    }

    fn push_blows<'a>(&mut self, strikes: impl Iterator<Item = &'a StrikeReport>, action: &'static str) {
        for strike in strikes {
            match self.steps.back_mut() {
                Some(Step::Blows(blows, _)) if strike.simultaneous => blows.push(strike.clone()),
                _ => self.steps.push_back(Step::Blows(vec![strike.clone()], action)),
            }
            // What comes back at the striker, and the like, waits for the blows to be over.
            // Of two simultaneous ones only the second has anything here.
            self.steps.extend(strike.after.iter().filter_map(|after| match *after {
                AfterHit::Damage { unit, effect, losses } => {
                    Some(Step::Spell { unit, spell: effect, losses: Some(losses) })
                }
                AfterHit::Killed { unit, by_stone, losses } => {
                    let spell = if by_stone { effect::STONE_GAZE } else { effect::DEVOUR };
                    Some(Step::Spell { unit, spell, losses: Some(losses) })
                }
                AfterHit::Effect { .. } | AfterHit::Healed { .. } | AfterHit::Resisted { .. } => None,
                AfterHit::Saved { .. } => None,
                // no blow does these
                AfterHit::Appeared { .. } | AfterHit::Vanished { .. } => None,
                AfterHit::Carried { .. } | AfterHit::Quicksand => None,
            }));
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
            Some(Running::Waits(left)) => {
                let goes_on = left > dt;
                if goes_on {
                    self.running = Some(Running::Waits(left - dt));
                }
                !goes_on
            }
            Some(Running::Walk { unit, points, frames, clock }) => {
                let clock = clock + dt;
                let goes_on = self.show_walk(unit, &points, &frames, clock);
                if goes_on {
                    self.running = Some(Running::Walk { unit, points, frames, clock });
                } else if !frames.is_empty() {
                    self.cues.push(Cue::WalkEnds);
                }
                !goes_on
            }
            Some(Running::Acts(mut scene)) => {
                self.update_scene(battle, clips, &mut scene, dt);
                let finished = scene.is_over();
                if !finished {
                    self.running = Some(Running::Acts(scene));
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
            Step::GateOpens => {
                if let Some(gate) = &mut self.gate {
                    gate.1 = true;
                }
                self.cues.push(Cue::GateMoves);
                Running::Waits(clips.gate_seconds())
            }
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
                if !frames.is_empty() {
                    self.cues.push(Cue::WalkBegins(report.unit));
                } else if teleports {
                    // The game plays one as the unit goes and the other as it comes
                    // (`47e2a0`, `47e450`). Here it is there at once.
                    self.cues.extend(["prewalk", "postwalk"].map(|action| Cue::Action(report.unit, action)));
                }
                Running::Walk { unit: report.unit, points, frames, clock: 0. }
            }
            Step::Blows(blows, action) => {
                let mut acts = Vec::new();
                let after = blows.iter().flat_map(|blow| blow.after.clone()).collect();
                for blow in blows {
                    let facing = match blow.fell_on {
                        Some(point) => battle.facing_to_point(blow.striker, point),
                        None => battle.facing_toward(blow.striker, blow.victim),
                    };
                    if let (Some(shown), Ok(facing)) = (self.shown.get_mut(&blow.striker), facing) {
                        shown.facing = facing;
                    }
                    let others = blow.others.iter().map(|o| (o.victim, &o.losses, o.blocked, o.luck));
                    let hits = std::iter::once((blow.victim, &blow.losses, blow.blocked, blow.luck))
                        .chain(others)
                        .map(|(victim, losses, blocked, luck)| Hit { blocked, luck, ..self.hit(battle, victim, losses) })
                        .collect();
                    let missile = battle.unit(blow.striker).filter(|_| action == "ranged").and_then(missiles::of_unit);
                    acts.push(Act { missile, fell_on: blow.fell_on, ..self.act(battle, clips, blow.striker, action, hits) });
                }
                Running::Acts(Scene { acts, after, ..Default::default() })
            }
            Step::GateBlow(unit, blow) => {
                if let Some(shown) = self.shown.get_mut(&unit) {
                    shown.facing = blow.facing;
                }
                let acts = vec![self.act(battle, clips, unit, "melee", Vec::new())];
                Running::Acts(Scene { acts, gate: Some(blow.look), ..Default::default() })
            }
            Step::Cast { caster, spell, after, impacts } => {
                if let (Some(shown), Some(unit)) = (self.shown.get_mut(&caster), battle.unit(caster)) {
                    shown.facing = unit.facing;
                }
                // What works on the field sounds as it begins (`2123c0`), and so does damage
                // without a picture (`16b500`). A blessing nobody gets makes no sound.
                let on_the_field = !impacts.is_empty() || missiles::hits_without_picture(spell) || {
                    let changes = |a: &AfterHit| {
                        matches!(a, AfterHit::Damage { .. } | AfterHit::Appeared { .. } | AfterHit::Carried { .. })
                    };
                    after.iter().any(changes)
                };
                let spell = on_the_field.then_some(spell);
                let act = Act { magic: after, bursts: impacts, ..self.act(battle, clips, caster, "cast_spell", Vec::new()) };
                Running::Acts(Scene { acts: vec![act], spell, ..Default::default() })
            }
            Step::Spell { unit, spell, losses } => {
                let mut hit = losses.map(|losses| self.hit(battle, unit, &losses));
                let stoned = spell == effect::STONE_GAZE;
                if let Some(hit) = hit.as_mut().filter(|_| stoned) {
                    // told at once and with a picture of its own, not when they fall (`478fb0`)
                    self.messages.push(Message { unit, lines: vec![(Icon::Stoned, hit.killed)] });
                    hit.killed = 0;
                }
                let mut scene = Scene { flashes: vec![flash(clips, unit, spell, hit)], ..Default::default() };
                if stoned {
                    scene.fades.push(Fade { unit, tint: Tint::Stone, clock: 0. });
                }
                Running::Acts(scene)
            }
            Step::Rebirth { unit, spell, revived, healed } => {
                let rises = self.show_healed(battle, unit, revived, healed);
                let flashes = vec![flash(clips, unit, spell, None)];
                Running::Acts(Scene { flashes, rising: rises.then_some(unit).into_iter().collect(), ..Default::default() })
            }
        }
    }

    /// What losses mean for the number under a unit.
    fn hit(&self, battle: &BattleState, victim: UnitId, losses: &Losses) -> Hit {
        let number = match battle.unit(victim).map(|u| &u.kind) {
            // A hero's number is its hit points, a stack's its creatures.
            Some(UnitKind::Hero { .. }) => {
                self.shown.get(&victim).map_or(0, |s| (s.number - losses.damage).max(0))
            }
            _ => losses.count,
        };
        Hit {
            victim,
            number,
            died: losses.died,
            blocked: false,
            damage: losses.damage,
            killed: losses.killed,
            luck: TargetLuck::Normal,
        }
    }

    fn act(
        &self,
        battle: &BattleState,
        clips: &mut dyn Clips,
        unit: UnitId,
        action: &'static str,
        hits: Vec<Hit>,
    ) -> Act {
        let facing = self.shown.get(&unit).map_or(0, |s| s.facing);
        let clip = battle.unit(unit).and_then(|u| clips.clip(u, action, facing));
        // Without an animation the act is over at once, its consequences still happen.
        let clip = clip.unwrap_or(Clip { frames: 0, fps: 10, key_frame: 0 });
        Act { unit, action, backwards: false, clip, clock: 0., hits, missile: None, fell_on: None, magic: Vec::new(), bursts: Vec::new(), heard: false }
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

    /// Send a missile on its way. `None` if its model is missing: the shot hits at once then.
    fn launch(
        &self,
        battle: &BattleState,
        clips: &mut dyn Clips,
        shooter: UnitId,
        missile: Missile,
        hits: &[Hit],
        fell_on: Option<(i32, i32)>,
    ) -> Option<Flight> {
        let corner = |unit: &BattleUnit| unit.position.map(|p| (p.at.0 * 16, p.at.1 * 16, i32::from(p.size)));
        let shooter = battle.unit(shooter)?;
        let muzzle = clips.muzzle(shooter, self.shown.get(&shooter.id)?.facing)?;
        let (x, y, size) = corner(shooter)?;
        // Heights count from the ground under whoever shoots and is shot at.
        let ground = |x: i32, y: i32| clips.ground((x as f32 / 16., y as f32 / 16.)) as i32;
        let floor = |unit: UnitId| battle.tower_of(unit).map_or(0, |tower| i32::from(tower.height));
        let from = (x + muzzle.0, y + muzzle.1, muzzle.2 + ground(x + size * 8, y + size * 8) + floor(shooter.id));
        let to = match fell_on {
            // An area shot falls on the ground (`169130`).
            Some((x, y)) => (x, y, ground(x, y)),
            // It aims at the middle of the victim, half its height up (`168ae0`).
            None => {
                let victim = battle.unit(hits.first()?.victim)?;
                let (x, y, size) = corner(victim)?;
                let (x, y) = (x + size * 8, y + size * 8);
                let ground = ground(x, y);
                (x, y, clips.height(victim) / 2 + ground + floor(victim.id))
            }
        };

        let model = format!("missile.{}", missile.name);
        let facing = facing::straight((from.0, from.1), (to.0, to.1));
        let clip = clips.effect_clip(&model, "walk", facing)?;
        let stride = clips.missile_stride(&model)?.max(1) as i32;
        let (dx, dy, dz) = ((to.0 - from.0) as f32, (to.1 - from.1) as f32, (to.2 - from.2) as f32);
        let length = (dx * dx + dy * dy + dz * dz).sqrt() as i32;
        Some(Flight { missile, facing, from, to, length, stride, clip, clock: 0., hits: hits.to_vec() })
    }

    fn update_scene(&mut self, battle: &BattleState, clips: &mut dyn Clips, scene: &mut Scene, dt: f32) {
        let Scene { acts, flights, impacts, flashes, fades, slides, after, die_later, rising, spell, gate } = scene;
        call_for_sounds(&mut self.cues, acts, flashes);
        let mut landed = Vec::new();
        let mut cast = None;
        fades.retain_mut(|fade| {
            fade.clock += dt;
            let moves = (fade.clock / FADE_TICK).floor();
            let goes_on = moves < FADE_MOVES + FADE_HOLD;
            if let Some(shown) = self.shown.get_mut(&fade.unit) {
                shown.tint = Some((fade.tint, (moves / FADE_MOVES).min(1.)));
                // Those who are left get their colours back, ice stays.
                if !goes_on && fade.tint == Tint::Stone {
                    shown.tint = None;
                }
            }
            goes_on
        });
        slides.retain_mut(|slide| {
            slide.clock += dt;
            let share = (slide.clock / SLIDE_SECONDS).min(1.);
            let between = |a: i32, b: i32| a as f32 + (b - a) as f32 * share;
            if let Some(shown) = self.shown.get_mut(&slide.unit) {
                shown.corner = (between(slide.from.0, slide.to.0), between(slide.from.1, slide.to.1));
            }
            share < 1.
        });
        for flash in flashes.iter_mut() {
            flash.clock += dt;
        }
        flashes.retain(|flash| {
            // Whoever turns to stone falls or stands up again when all of it is grey.
            let turning = fades.iter().any(|fade| fade.unit == flash.unit);
            let goes_on = flash.step() < flash.clip.steps || turning;
            if !goes_on {
                landed.extend(flash.hit);
            }
            goes_on
        });
        for impact in impacts.iter_mut() {
            impact.clock += dt;
            while impact.clock >= impact.clip.frame_seconds() * impact.clip.frames as f32 {
                let Some((action, clip)) = impact.rest.pop_front() else { break };
                impact.clock -= impact.clip.frame_seconds() * impact.clip.frames as f32;
                (impact.effect.action, impact.clip) = (action, clip);
            }
            impact.effect.frame = (impact.clock / impact.clip.frame_seconds()) as usize;
        }
        impacts.retain(|i| i.effect.frame < i.clip.frames);
        for flight in flights.iter_mut() {
            flight.clock += dt;
            if !flight.arrived() {
                continue;
            }
            landed.append(&mut flight.hits);
            impacts.extend(flight.missile.impact.and_then(|what| impact(clips, what, flight.to, 0)));
        }
        flights.retain(|f| !f.arrived());
        for act in acts.iter_mut() {
            act.clock += dt;
            let frame = (act.clock / act.clip.frame_seconds()) as usize;
            let last = act.clip.frames.saturating_sub(1);
            // The blow lands on its frame, on the last one at the latest.
            if frame >= act.clip.key_frame.min(last) {
                cast = cast.or(spell.take());
                if let (Some(look), Some(shown)) = (gate.take(), &mut self.gate) {
                    shown.0 = look;
                    self.cues.push(Cue::GateStruck(look == GateLook::Destroyed));
                }
                for FieldPicture { picture, at: (x, y), facing } in std::mem::take(&mut act.bursts) {
                    let ground = clips.ground((x as f32 / 16., y as f32 / 16.)) as i32;
                    impacts.extend(impact(clips, picture, (x, y, ground), facing));
                }
                // A spell works on everybody at the same time.
                for magic in std::mem::take(&mut act.magic) {
                    match magic {
                        AfterHit::Damage { unit, effect, losses } => {
                            let hit = self.hit(battle, unit, &losses);
                            if missiles::hits_without_picture(effect) {
                                landed.push(hit);
                                continue;
                            }
                            flashes.push(flash(clips, unit, effect, Some(hit)));
                        }
                        // The picture is that of the spell, which is an effect of its own here.
                        AfterHit::Healed { unit, revived, healed } => {
                            let rises = self.show_healed(battle, unit, revived, healed);
                            rising.extend(rises.then_some(unit));
                        }
                        other => after.push(other),
                    }
                }
                let hits = std::mem::take(&mut act.hits);
                // One missile for everybody around a point, otherwise one for each.
                let together = if act.fell_on.is_some() { hits.len().max(1) } else { 1 };
                for hits in hits.chunks(together) {
                    match act.missile.and_then(|m| self.launch(battle, clips, act.unit, m, hits, act.fell_on)) {
                        Some(flight) => flights.push(flight),
                        None => landed.extend(hits),
                    }
                }
            }
            if let Some(shown) = self.shown.get_mut(&act.unit) {
                let frame_shown = if act.backwards { last.saturating_sub(frame) } else { frame.min(last) };
                shown.action = Some((act.action, frame_shown));
                // A body stays as it fell; everybody else goes back to standing.
                if frame >= act.clip.frames && (act.action != "die" || act.backwards) {
                    shown.action = None;
                }
            }
        }
        acts.retain(|act| ((act.clock / act.clip.frame_seconds()) as usize) < act.clip.frames);
        for hit in landed {
            if let Some(victim) = self.shown.get_mut(&hit.victim) {
                victim.number = hit.number;
            }
            self.messages.extend(losses_message(&hit));
            // Two that strike each other both finish their blows: no flinching in between,
            // and whoever is killed falls afterwards.
            let busy = acts.iter().any(|a| a.unit == hit.victim);
            match (busy, hit.died) {
                (true, true) => die_later.push(hit.victim),
                (true, false) => {}
                (false, true) => acts.push(self.fall(battle, clips, hit.victim)),
                (false, false) => {
                    let block = self.act(battle, clips, hit.victim, "block", Vec::new());
                    // Whoever has no such animation flinches, and no shield is shown (`1f5e90`).
                    if hit.blocked && block.clip.frames > 0 {
                        flashes.push(flash(clips, hit.victim, effect::BLOCK, None));
                        acts.push(block);
                    } else {
                        acts.push(self.act(battle, clips, hit.victim, "flinch", Vec::new()));
                    }
                }
            }
        }
        // All blows of the moment have fallen: what they did besides.
        if flights.is_empty() && acts.iter().all(|act| act.hits.is_empty()) {
            for after in after.drain(..) {
                match after {
                    // The unit itself freezes, there is no picture over it.
                    AfterHit::Effect { unit, effect: effect::FROZEN } => {
                        fades.push(Fade { unit, tint: Tint::Ice, clock: 0. });
                        self.cues.push(Cue::Spell(effect::FROZEN)); // `4792c0`
                        cast = None;
                    }
                    // One picture over the martyr, another over whom it suffers for (`38b970`).
                    AfterHit::Effect { unit, effect: effect::MARTYR } => {
                        let martyr = battle.unit(unit).and_then(|u| u.body.martyr);
                        flashes.extend(martyr.map(|martyr| flash(clips, martyr, effect::MARTYR, None)));
                        flashes.push(flash(clips, unit, effect::MARTYR_CLIENT, None));
                    }
                    AfterHit::Effect { unit, effect } => flashes.push(flash(clips, unit, effect, None)),
                    AfterHit::Healed { unit, revived, healed } => {
                        self.show_healed(battle, unit, revived, healed);
                        flashes.push(flash(clips, unit, effect::VAMPIRISM, None));
                    }
                    AfterHit::Saved { unit, revived } => {
                        self.show_healed(battle, unit, revived, 0);
                        flashes.push(flash(clips, unit, effect::GUARDIAN_ANGEL, None));
                    }
                    // These have steps of their own.
                    AfterHit::Damage { .. } | AfterHit::Killed { .. } => {}
                    AfterHit::Appeared { unit, spell } => {
                        if let Some(newcomer) = battle.unit(unit).and_then(standing) {
                            self.shown.insert(unit, newcomer);
                        }
                        flashes.push(flash(clips, unit, spell, None));
                    }
                    AfterHit::Vanished { unit } => {
                        self.shown.remove(&unit);
                    }
                    AfterHit::Resisted { .. } => {}
                    AfterHit::Carried { unit, from, to, pushed: true } => {
                        slides.push(Slide { unit, from, to, clock: 0. });
                    }
                    AfterHit::Carried { unit, to, pushed: false, .. } => {
                        if let Some(shown) = self.shown.get_mut(&unit) {
                            shown.corner = (to.0 as f32, to.1 as f32);
                        }
                    }
                    // It is seen growing where the spell bursts.
                    AfterHit::Quicksand => {}
                }
            }
        }
        let (ready, waiting) = die_later.iter().partition(|&&unit| !acts.iter().any(|a| a.unit == unit));
        *die_later = waiting;
        let ready: Vec<UnitId> = ready;
        acts.extend(ready.into_iter().map(|unit| self.fall(battle, clips, unit)));
        acts.extend(rising.drain(..).map(|unit| Act { backwards: true, ..self.act(battle, clips, unit, "die", Vec::new()) }));
        // Spells seen on the field have their own sound; the others are heard with the
        // pictures over the units.
        if let Some(spell) = cast.filter(|_| flashes.iter().all(|flash| flash.heard || flash.clip.steps == 0)) {
            self.cues.push(Cue::Spell(spell));
        }
        call_for_sounds(&mut self.cues, acts, flashes);
    }

    /// The number of a healed unit, and what it got over it. Returns whether it was dead and
    /// has to stand up.
    fn show_healed(&mut self, battle: &BattleState, unit: UnitId, revived: i32, healed: i32) -> bool {
        let is_hero = matches!(battle.unit(unit).map(|u| &u.kind), Some(UnitKind::Hero { .. }));
        if let Some(shown) = self.shown.get_mut(&unit) {
            shown.number += if is_hero { healed } else { revived };
        }
        // all the hit points it got, with those of whoever came back (`1f34a0`)
        let points = healed + revived * battle.unit(unit).map_or(0, |u| u.hit_points());
        if points > 0 {
            self.messages.push(Message { unit, lines: vec![(Icon::Healing, points)] });
        }
        match self.shown.get_mut(&unit) {
            Some(shown) if !shown.alive && revived > 0 => {
                shown.alive = true;
                true
            }
            _ => false,
        }
    }

    /// What to show for a spell aimed at a place. A ring is made of flames 2 cells wide standing
    /// side by side (`314af0`).
    fn impacts_of(&self, report: &CastReport) -> Vec<FieldPicture> {
        const FLAME: f32 = 32.;
        let Some(picture) = missiles::burst_of_spell(report.spell) else { return Vec::new() };
        let straight = |at| FieldPicture { picture, at, facing: 0 };
        let mut impacts = Vec::new();
        if let SpellTarget::Sand(cells) = &report.target {
            impacts.extend(cells.iter().map(|&cell| straight(cell_center(cell))));
        }
        // A hand pushes the unit, from the edge it leaves behind (`4607b0`).
        impacts.extend(report.after.iter().filter_map(|after| match *after {
            AfterHit::Carried { unit, from, to, pushed: true } => {
                let half = i32::from(self.shown.get(&unit)?.size) * 8;
                let facing = facing::straight((from.0 * 16, from.1 * 16), (to.0 * 16, to.1 * 16));
                let (dx, dy) = DIRECTIONS[usize::from(facing % 8)];
                let at = (from.0 * 16 + half - dx * half, from.1 * 16 + half - dy * half);
                Some(FieldPicture { picture, at, facing })
            }
            _ => None,
        }));
        for burst in &report.bursts {
            let Some(half) = burst.ring else {
                impacts.push(straight(burst.at));
                continue;
            };
            let radius = half as f32 + FLAME / 2.;
            let flames = (TAU * radius / FLAME) as i32;
            for i in 0..flames {
                let (sin, cos) = (TAU * i as f32 / flames as f32).sin_cos();
                impacts.push(straight((burst.at.0 + (radius * sin) as i32, burst.at.1 + (radius * cos) as i32)));
            }
        }
        impacts
    }

    fn fall(&mut self, battle: &BattleState, clips: &mut dyn Clips, unit: UnitId) -> Act {
        if let Some(shown) = self.shown.get_mut(&unit) {
            shown.alive = false;
        }
        self.act(battle, clips, unit, "die", Vec::new())
    }
}

/// The damage and, below it, the deaths (`1eee40`, `166010`).
fn losses_message(hit: &Hit) -> Option<Message> {
    let damage = match hit.luck {
        TargetLuck::Normal => Icon::Damage,
        TargetLuck::Lucky => Icon::LuckyDamage,
        TargetLuck::Unlucky => Icon::UnluckyDamage,
    };
    let lines: Vec<_> = [(damage, hit.damage), (Icon::Deaths, hit.killed)].into_iter().filter(|line| line.1 > 0).collect();
    (!lines.is_empty()).then_some(Message { unit: hit.victim, lines })
}

/// The first part of what is seen where something burst. `None` if there are no pictures.
fn impact(
    clips: &mut dyn Clips,
    what: missiles::Impact,
    (x, y, height): (i32, i32, i32),
    facing: u8,
) -> Option<Impact> {
    let missiles::Impact { model, actions } = what;
    let mut parts: VecDeque<_> =
        actions.iter().filter_map(|&action| Some((action, clips.effect_clip(model, action, facing)?))).collect();
    let (action, clip) = parts.pop_front()?;
    let at = (x as f32 / 16., y as f32 / 16.);
    let effect = Effect { model: model.into(), action, facing, frame: 0, at, height: height as f32 };
    Some(Impact { effect, clip, clock: 0., rest: parts })
}

fn flash(clips: &mut dyn Clips, unit: UnitId, spell: u8, hit: Option<Hit>) -> Flash {
    // Without a picture it is over at once, what it does still happens.
    let clip = clips.spell_clip(spell).unwrap_or(SpellClip { steps: 0, milliseconds: 1 });
    Flash { unit, spell, clip, clock: 0., hit, heard: false }
}

/// The sounds of what has just begun. An action or a picture that isn't there is not heard
/// either, as in the game.
fn call_for_sounds(cues: &mut Vec<Cue>, acts: &mut [Act], flashes: &mut [Flash]) {
    for act in acts.iter_mut().filter(|act| !act.heard) {
        act.heard = true;
        if act.clip.frames > 0 {
            cues.push(Cue::Action(act.unit, act.action));
        }
    }
    let begun = cues.len();
    for flash in flashes.iter_mut().filter(|flash| !flash.heard) {
        flash.heard = true;
        let cue = Cue::Spell(flash.spell);
        // One spell on many units is heard once: ten times the same would only be too loud.
        if flash.clip.steps > 0 && !cues[begun..].contains(&cue) {
            cues.push(cue);
        }
    }
}

/// A unit standing where the battle has it; a dead one lies there.
fn standing(unit: &BattleUnit) -> Option<Shown> {
    let UnitPosition { at, size } = unit.position?;
    Some(Shown {
        corner: (at.0 as f32, at.1 as f32),
        size,
        facing: unit.facing,
        number: match unit.kind {
            UnitKind::Creature { .. } => unit.body.count,
            UnitKind::Hero { .. } => unit.top_hit_points(),
        },
        // More frames than any animation has: the view shows the last one.
        action: (!unit.alive()).then_some(("die", usize::MAX)),
        alive: unit.alive(),
        sign: sign(unit),
        tint: (unit.alive() && unit.has_effect(effect::FROZEN)).then_some((Tint::Ice, 1.)),
    })
}

/// The sign over a berserk or a hypnotized unit (`1f6d00`).
fn sign(unit: &BattleUnit) -> Option<u8> {
    if !unit.alive() {
        None
    } else if unit.has_effect(effect::BERSERK) {
        Some(effect::BERSERK_SIGN)
    } else if unit.has_effect(effect::HYPNOTIZE) || unit.has_effect(effect::SHORT_HYPNOTISM) {
        Some(effect::HYPNOTIZE_SIGN)
    } else {
        None
    }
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
