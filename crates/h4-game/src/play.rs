//! The game being played: the rules' [`GameState`] and the figures that show its armies.
//!
//! The state is the truth. Walking, battles and turns are done by `h4_rules` on the state
//! at once, and the figures ([`Mover`]) only catch up on screen: when a click comes, the
//! walk is decided and the army is already at its end in the state; its figure then walks
//! the steps, and a battle at the end of the walk starts when the figure has arrived. A
//! battle with a human player in it opens the battle screen ([`BattleScreen`]); the others,
//! and all of them with [`BattleSettings::auto`], are played by the computer behind the
//! map, one turn a frame.
//!
//! What a player can do: pick one of their armies, walk it, attack by walking onto an
//! enemy, end the turn. Players who aren't human have no AI yet and pass their turn at
//! once.

use std::collections::BTreeMap;

use h4_battle_view::files::BattleData;
use h4_formats::archive::Resources;
use h4_rules::battle::{Aftermath, Side};
use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::heroes::BASE_CLASSES;
use h4_rules::map_battle::MapBattle;
use h4_rules::movement::{self, MoveEvent, Obstacle};
use h4_rules::random::GlobalRandom;
use h4_rules::turns;
use h4_state::army::{Army, ArmyId, Slot, Stack};
use h4_state::GameState;
use h4_ui::Ui;

use crate::actor_view::Actors;
use crate::armies::ArmyLooks;
use crate::battle_screen::{BattleOrder, BattleScreen};
use crate::fonts::Fonts;
use crate::mover::Mover;
use crate::world::Pos;

/// A tile of the shown level in the state's terms. The view only knows column and row.
fn state_pos(level: u8, p: Pos) -> h4_state::Pos {
    h4_state::Pos { level, row: p.row, col: p.col }
}

/// A tile of the state in the view's terms (the level is the shown one).
pub fn view_pos(p: h4_state::Pos) -> Pos {
    Pos { col: p.col, row: p.row }
}

/// What a click on a tile would do with the selected army.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hover {
    Walk,
    Attack,
    Blocked,
}

/// A battle under way, and who the enemy was before it, for the messages.
struct Fight {
    battle: MapBattle,
    attacker: ArmyId,
    enemy: String,
    /// `None`: the computer plays both sides and only the result is told.
    screen: Option<BattleScreen>,
    /// The battle has a person in it but its screen could not be opened: it waits until they
    /// let the computer play or try again. Losing an army unseen would be a nasty surprise.
    waits_for_consent: bool,
}

/// How battles are played.
#[derive(Debug, Clone, Copy, Default)]
pub struct BattleSettings {
    /// The computer plays every battle, without showing it.
    pub auto: bool,
    /// Orders come from a script: the battle screen doesn't pause for anybody to see.
    pub unattended: bool,
    /// Then the results window stays open all the same, for a screenshot of it.
    pub show_results: bool,
}

pub struct Play {
    pub state: GameState,
    creatures: Vec<CreatureStats>,
    /// The game's global generator: it has decided the random objects and now seeds every
    /// battle, as in the game.
    rng: GlobalRandom,
    /// The level on screen; armies on the other one have no figure.
    level: u8,
    /// One figure per army on the shown level. A `BTreeMap` so they are always visited in
    /// the same order.
    figures: BTreeMap<ArmyId, Mover>,
    /// The army the player moves.
    selected: Option<ArmyId>,
    /// A battle that waits for the attacker's figure to arrive: (attacker, defender).
    pending_attack: Option<(ArmyId, ArmyId)>,
    /// The battle being fought. The armies on the map change only when it is over.
    battle: Option<Fight>,
    battle_data: BattleData,
    pub battle_settings: BattleSettings,
    /// The last thing that happened, for the status line.
    pub message: String,
}

impl Play {
    /// Start playing `state` (just made by `new_game::from_map` or by hand), showing
    /// `level`. Armies whose model can't be found stay in the game but aren't drawn.
    pub fn new(
        mut state: GameState,
        creatures: Vec<CreatureStats>,
        rng: GlobalRandom,
        battle_data: BattleData,
        level: u8,
        actors: &Actors,
        looks: &ArmyLooks,
    ) -> Play {
        turns::begin_game(&mut state, &creatures);
        let mut play = Play {
            state,
            creatures,
            rng,
            level,
            figures: BTreeMap::new(),
            selected: None,
            pending_attack: None,
            battle: None,
            battle_data,
            battle_settings: BattleSettings::default(),
            message: String::new(),
        };
        play.rebuild_figures(actors, looks);
        if !play.is_human_turn() {
            play.end_turn();
        }
        play.select_next();
        play
    }

    /// Change only the view: never reset movement, turns or the random generator.
    /// Walking and deferred battles must finish before their figures can be replaced.
    pub fn show_level(&mut self, level: u8, actors: &Actors, looks: &ArmyLooks) {
        if self.busy() {
            return;
        }
        self.level = level;
        self.rebuild_figures(actors, looks);
        self.selected = None;
        self.select_next();
    }

    fn rebuild_figures(&mut self, actors: &Actors, looks: &ArmyLooks) {
        self.figures.clear();
        let shown = self.state.armies.iter().filter(|a| a.at.level == self.level);
        for id in shown.map(|a| a.id).collect::<Vec<_>>() {
            self.rebuild_figure(id, actors, looks);
        }
    }

    /// Make the army's figure anew: its model shows who leads it now.
    fn rebuild_figure(&mut self, id: ArmyId, actors: &Actors, looks: &ArmyLooks) {
        let Some(a) = self.state.army(id) else { return };
        let name = looks.actor(&a.army);
        let Some(actor) = name.as_deref().and_then(|n| actors.get(n)) else {
            log::warn!("army at ({}, {}): no model for {}", a.at.col, a.at.row, describe(&a.army));
            return;
        };
        // the player's heroes look to the right like in the original, monsters at the viewer
        let facing = if a.owner.is_some() { "e" } else { "sw" };
        self.figures.insert(id, Mover::new(actor, view_pos(a.at), facing));
    }

    fn is_human_turn(&self) -> bool {
        self.state.players.get(self.state.current_player).is_some_and(|p| p.human)
    }

    /// Something is still being shown (a walk, a battle): new orders wait.
    pub fn busy(&self) -> bool {
        self.pending_attack.is_some() || self.battle.is_some() || self.figures.values().any(Mover::is_moving)
    }

    pub fn figures(&self) -> impl Iterator<Item = &Mover> {
        self.figures.values()
    }

    pub fn selected_figure(&self) -> Option<&Mover> {
        self.figures.get(&self.selected?)
    }

    /// The current player's armies that have a figure, in the state's order.
    fn own_armies(&self) -> Vec<ArmyId> {
        let Some(player) = self.state.players.get(self.state.current_player) else { return Vec::new() };
        let own = self.state.armies.iter().filter(|a| a.owner == Some(player.color));
        own.map(|a| a.id).filter(|id| self.figures.contains_key(id)).collect()
    }

    /// Select the current player's next army (the first one if none is selected).
    pub fn select_next(&mut self) {
        let own = self.own_armies();
        let next = match self.selected.and_then(|s| own.iter().position(|&a| a == s)) {
            Some(i) => own.get((i + 1) % own.len()),
            None => own.first(),
        };
        self.selected = next.copied();
    }

    /// The selected army walks towards `target` as far as its movement goes today, or up
    /// to an enemy standing there and attacks it.
    pub fn walk_to(&mut self, target: Pos) {
        if self.busy() {
            return;
        }
        let Some(id) = self.selected else { return };
        let to = state_pos(self.level, target);
        let Some(path) = movement::find_path(&self.state, id, to, &self.creatures) else {
            self.message = "no way there".into();
            return;
        };
        let events = match movement::move_army(&mut self.state, id, &path, &self.creatures) {
            Ok(events) => events,
            // the path was just found for this army, so this would be a bug in the rules
            Err(e) => {
                self.message = format!("cannot walk: {e:?}");
                return;
            }
        };
        let mut steps = Vec::new();
        for e in events {
            match e {
                MoveEvent::Stepped { to, .. } => steps.push(view_pos(to)),
                MoveEvent::OutOfMovement { .. } => self.message = "no movement left today".into(),
                MoveEvent::Blocked { .. } => self.message = "the way is blocked".into(),
                MoveEvent::Attack { defender } => self.pending_attack = Some((id, defender)),
            }
        }
        if let Some(figure) = self.figures.get_mut(&id) {
            figure.walk(steps);
        }
    }

    /// Animate the figures, start a battle once its attacker has arrived, and play it.
    pub fn update(&mut self, res: &Resources, actors: &Actors, looks: &ArmyLooks, dt: f32) {
        for f in self.figures.values_mut() {
            f.update(res, dt);
        }
        if self.battle.is_some() {
            self.update_battle(res, actors, looks, dt);
        } else if let Some((attacker, defender)) = self.pending_attack {
            if !self.figures.get(&attacker).is_some_and(Mover::is_moving) {
                self.pending_attack = None;
                self.start_battle(res, attacker, defender);
            }
        }
    }

    fn start_battle(&mut self, res: &Resources, attacker: ArmyId, defender: ArmyId) {
        let enemy = self.state.army(defender).map(|a| describe(&a.army)).unwrap_or_default();
        let (state, creatures, rng) = (&self.state, &self.creatures, &mut self.rng);
        let battle = self
            .battle_data
            .with_files(res, |files| MapBattle::begin(state, attacker, defender, creatures, files, rng));
        let battle = match battle {
            Ok(battle) => battle,
            Err(e) => {
                self.message = format!("battle error: {e}");
                return;
            }
        };
        self.message = format!("fighting {enemy}...");
        self.battle = Some(Fight { battle, attacker, enemy, screen: None, waits_for_consent: false });
        self.open_battle_screen(res);
    }

    /// Show the battle if a person plays in it.
    fn open_battle_screen(&mut self, res: &Resources) {
        let Some(fight) = &self.battle else { return };
        let sides = [(Side::Attacker, fight.battle.attacker), (Side::Defender, fight.battle.defender)];
        let by_hand: Vec<Side> = sides.into_iter().filter(|&(_, id)| self.is_human_army(id)).map(|(side, _)| side).collect();
        if self.battle_settings.auto || by_hand.is_empty() {
            return;
        }
        let screen = BattleScreen::new(res, &self.battle_data, &fight.battle, by_hand, self.battle_settings);
        let Some(fight) = &mut self.battle else { return };
        fight.waits_for_consent = false;
        match screen {
            Ok(screen) => fight.screen = Some(screen),
            Err(e) => {
                log::error!("cannot show the battle: {e}");
                // a script has nobody to ask
                fight.waits_for_consent = !self.battle_settings.unattended;
                self.message = format!("cannot show the battle: {e}. Y: let the computer play it, R: try again");
            }
        }
    }

    /// The battle can't be shown, and the player lets the computer play it.
    pub fn accept_auto_battle(&mut self) {
        if let Some(fight) = self.battle.as_mut().filter(|f| f.waits_for_consent) {
            fight.waits_for_consent = false;
            self.message = format!("fighting {}...", fight.enemy);
        }
    }

    /// The battle couldn't be shown; perhaps it can now.
    pub fn retry_battle_screen(&mut self, res: &Resources) {
        if self.battle.as_ref().is_some_and(|f| f.waits_for_consent) {
            self.open_battle_screen(res);
        }
    }

    /// Whether a person plays the army's owner. Neutral armies belong to nobody.
    fn is_human_army(&self, id: ArmyId) -> bool {
        let owner = self.state.army(id).and_then(|a| a.owner);
        owner.is_some_and(|color| self.state.players.iter().any(|p| p.color == color && p.human))
    }

    /// A battle fills the window instead of the map.
    pub fn in_battle(&self) -> bool {
        self.battle.as_ref().is_some_and(|f| f.screen.is_some())
    }

    /// The battle on screen waits for the player's order.
    pub fn battle_waits_for_order(&self) -> bool {
        self.battle.as_ref().and_then(|f| f.screen.as_ref()).is_some_and(BattleScreen::waits_for_order)
    }

    /// The results of a battle are on screen.
    pub fn results_shown(&self) -> bool {
        self.battle.as_ref().is_some_and(|f| f.battle.is_over() && f.screen.as_ref().is_some_and(BattleScreen::is_still))
    }

    /// Mouse and keyboard during a battle on screen.
    pub fn read_battle_input(&mut self, ui: &mut Ui) {
        let Some(Fight { battle, screen: Some(screen), .. }) = &mut self.battle else { return };
        if let Some(order) = screen.read_input(ui, battle) {
            screen.order(battle, order);
        }
    }

    /// An order to the battle on screen from a script.
    pub fn battle_order(&mut self, order: BattleOrder) {
        if let Some(Fight { battle, screen: Some(screen), .. }) = &mut self.battle {
            screen.order(battle, order);
        }
    }

    pub fn draw_battle(&mut self, res: &Resources, ui: &Ui, fonts: &Fonts) {
        if let Some(Fight { battle, screen: Some(screen), .. }) = &mut self.battle {
            screen.draw(res, ui, fonts, battle);
        }
    }

    /// Go on with the battle, on its screen or behind the map. The computer thinks for a
    /// few hundredths of a second, so at most one turn a frame keeps the window alive.
    /// After the battle the result is written to the map.
    fn update_battle(&mut self, res: &Resources, actors: &Actors, looks: &ArmyLooks, dt: f32) {
        let Some(fight) = &mut self.battle else { return };
        if fight.waits_for_consent {
            return;
        }
        let done = match &mut fight.screen {
            Some(screen) => screen.update(res, &mut fight.battle, dt),
            None => fight.battle.play_turn().map(|_| fight.battle.is_over()),
        };
        let aftermath = match done {
            Ok(false) => return,
            Ok(true) => fight.battle.finish(&mut self.state, &self.creatures),
            Err(e) => Err(e),
        };
        let rounds = fight.battle.battle.turns().round;
        let Some(fight) = self.battle.take() else { return };
        let after = match aftermath {
            Ok(after) => after,
            // the armies stay on the map as they were before the battle
            Err(e) => {
                self.message = format!("battle error: {e}");
                return;
            }
        };
        for id in &after.removed {
            self.figures.remove(id);
        }
        // the winner's leader may have died
        if let Some(id) = after.winner {
            self.rebuild_figure(id, actors, looks);
        }
        let enemy = &fight.enemy;
        let [lost, killed] = after.losses.map(|side| side.iter().sum::<i32>());
        let numbers = format!("in {rounds} rounds: killed {killed}, lost {lost}");
        self.message = match after.winner {
            Some(id) if id == fight.attacker => format!("won against {enemy} {numbers}{}", rewards(&after)),
            Some(_) => format!("lost against {enemy} {numbers}"),
            None => format!("nobody is left after fighting {enemy} {numbers}"),
        };
        if self.selected.is_some_and(|id| after.removed.contains(&id)) {
            self.selected = None;
            self.select_next();
        }
    }

    /// The current player ends the turn. The next human player moves next; the others pass
    /// at once, as there is no AI yet.
    pub fn end_turn(&mut self) {
        if self.busy() {
            return;
        }
        // at most one round: if nobody is human, we stop somewhere instead of looping
        for _ in 0..=self.state.players.len() {
            turns::end_turn(&mut self.state, &self.creatures);
            if self.is_human_turn() {
                break;
            }
        }
        self.selected = None;
        self.select_next();
        let color = self.state.players.get(self.state.current_player).map_or(0, |p| p.color);
        self.message = format!("day {}, player {color} to move", self.state.day);
    }

    /// What a click on `p` would do.
    pub fn hover(&self, p: Pos) -> Hover {
        let at = state_pos(self.level, p);
        let Some(army) = self.selected.and_then(|id| self.state.army(id)) else {
            return Hover::Blocked;
        };
        match movement::obstacle(&self.state, army, at) {
            Obstacle::None => Hover::Walk,
            Obstacle::Enemy(_) => Hover::Attack,
            Obstacle::Impassable | Obstacle::Friend(_) => Hover::Blocked,
        }
    }

    /// Who stands on `p`, for the status line.
    pub fn army_at(&self, p: Pos) -> Option<String> {
        let a = self.state.army_at(state_pos(self.level, p))?;
        let owner = a.owner.map_or("neutral".to_string(), |c| format!("player {c}"));
        Some(format!("{owner}: {}", describe(&a.army)))
    }

    /// The day, whose turn it is, and the selected army with its movement.
    pub fn status(&self) -> String {
        let s = &self.state;
        let color = s.players.get(s.current_player).map_or(0, |p| p.color);
        let mut line = format!("day {} (week {}, month {})   player {color}", s.day, s.week(), s.month());
        if let Some(a) = self.selected.and_then(|id| s.army(id)) {
            let left = movement::movement_left(a, &self.creatures);
            let full = movement::max_movement(&a.army, &self.creatures);
            line += &format!("   {}   move {left}/{full}", describe(&a.army));
        }
        line
    }
}

/// What the winner got, in words.
fn rewards(after: &Aftermath) -> String {
    let stack = |s: &Stack| format!("{} {}", s.count, KEYWORDS.get(s.creature).unwrap_or(&"?"));
    let mut text = String::new();
    if !after.heroes.is_empty() {
        text += &format!(", +{} experience", after.experience);
    }
    for hero in after.heroes.iter().filter(|h| h.levels_gained > 0) {
        text += &format!(", hero in slot {} reached level {}", hero.slot + 1, hero.level);
    }
    for back in &after.resurrected {
        text += &format!(", resurrected {}", stack(back));
    }
    if let Some(raised) = &after.raised {
        text += &format!(", raised {}", stack(raised));
    }
    text
}

/// An army in words: "knight (level 1, exp 0), 20 crossbowman".
fn describe(army: &Army) -> String {
    let members: Vec<String> = army
        .slots
        .iter()
        .flatten()
        .map(|s| match s {
            Slot::Hero(h) => {
                let class = BASE_CLASSES.get(h.class).map_or("hero", |c| c.keyword);
                let dead = if h.dead { ", dead" } else { "" };
                format!("{class} (level {}, exp {}{dead})", h.level, h.experience)
            }
            Slot::Creatures(c) => format!("{} {}", c.count, KEYWORDS.get(c.creature).unwrap_or(&"?")),
        })
        .collect();
    members.join(", ")
}
