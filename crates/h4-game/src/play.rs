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
//! enemy, enter mines, towns and chests, build and hire, end the turn. Visiting works like
//! attacking: it happens when the figure has arrived. For players who aren't human
//! [`MapAi`] gives the orders, and they go the same way, only without windows and questions.
//! So do the neutral armies, when the last player of the day has ended their turn.

mod hiring;
mod market;
mod rearrange;

use std::collections::BTreeMap;

use h4_battle_view::files::BattleData;
use h4_audio::Audio;
use h4_formats::archive::Resources;
use h4_rules::battle::{Aftermath, Side};
use h4_rules::armies;
use h4_rules::artifacts;
use h4_rules::academies::{self, LessonError};
use h4_rules::bonuses::{self, Gives, Prayer};
use h4_rules::creatures::KEYWORDS;
use h4_rules::encounter::{self, Approach, Joined};
use h4_rules::heroes::CLASSES;
use h4_rules::leaving::Leaving;
use h4_rules::magic;
use h4_rules::goals::{self, Click};
use h4_rules::map_ai::{self, MapAi};
use h4_rules::map_battle::MapBattle;
use h4_rules::map_magic::Target;
use h4_rules::mana;
use h4_rules::marketplace::Market;
use h4_rules::movement::{self, MoveEvent, Obstacle};
use h4_rules::neutral_turn::NeutralTurn;
use h4_rules::objects::{self, VisitEvent};
use h4_rules::random::GlobalRandom;
use h4_rules::passages;
use h4_rules::ships;
use h4_rules::skills;
use h4_rules::special_buildings::{self, Gift};
use h4_rules::standing::{self, StandingEvent};
use h4_rules::tables::Tables;
use h4_rules::turns::{self, TurnEvent};
use h4_rules::tavern;
use h4_rules::teachers;
use h4_rules::timed_events;
use h4_rules::towns::building::{ARENA, GROVE, TRAINING_GROUNDS};
use h4_rules::towns::{self, TownError};
use h4_rules::vision;
use h4_rules::zone_attack::{self, Assault};
use h4_state::army::{ArmyId, BonusSource, Boost, Hero, Slot, Stack, SLOTS};
use h4_state::map::{AcademyKind, Content, ObjectId, SeaFind};
use h4_state::GameState;
use h4_ui::Ui;
use macroquad::prelude::show_mouse;

use crate::actor_view::Actors;
use crate::armies::ArmyLooks;
use crate::army_rows::Rows;
use crate::battle_screen::{BattleOrder, BattleScreen};
use crate::eyes::{self, Eyes};
use crate::fonts::Fonts;
use crate::hire_window::{Offer, Told};
use crate::leave_window::Places;
use crate::mover::Mover;
use crate::magic_window::BOOKMARKS;
use crate::places_window;
use crate::settings::{self, Key, Settings};
use crate::sounds::{GameSounds, MapSound, Scene, Walker, WindowSound};
use crate::tavern_window::Guest;
use crate::town_list::GROUNDS;
use crate::windows::{color_name, describe, gem_effect, passage_name, standing_line, town_name, Window, WindowOrder};
use crate::world::Pos;

pub mod map_spells;

/// An army this fast, in percent, arrives in the next frame.
const AT_ONCE: u32 = 100_000;

/// Creatures for the message line: "5 pikeman, 3 squire".
fn describe_stacks(stacks: &[Stack]) -> String {
    let words: Vec<String> = stacks.iter().map(|s| format!("{} {}", s.count, KEYWORDS.get(s.creature).unwrap_or(&"?"))).collect();
    words.join(", ")
}

/// A tile of the shown level in the state's terms. The view only knows column and row.
fn state_pos(level: u8, p: Pos) -> h4_state::Pos {
    h4_state::Pos { level, row: p.row, col: p.col }
}

/// A tile of the state in the view's terms (the level is the shown one).
pub fn view_pos(p: h4_state::Pos) -> Pos {
    Pos { col: p.col, row: p.row }
}

/// What a click on a tile would do with the selected army (the second one, if it takes two).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hover {
    Walk,
    Attack,
    /// A building or a chest that can be entered.
    Enter,
    /// A ship to board, or land to go ashore.
    Embark,
    /// Another army of the player: select it, or exchange troops if it stands beside.
    OwnArmy,
    /// The spell that is being aimed may hit whoever stands there.
    Cast,
    Blocked,
}

/// The way of the selected army to its goal, for the arrows on the map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    army: ArmyId,
    to: h4_state::Pos,
    pub from: Pos,
    /// The tiles to step on, without `from`.
    pub steps: Vec<Pos>,
    /// How many of the steps can be made today.
    pub today: usize,
}

/// Two armies have met. Before they fight they may talk, and the weaker one may run
/// ([`h4_rules::encounter`]).
struct Meeting {
    attacker: ArmyId,
    defender: ArmyId,
    /// As in [`Fight`].
    assault: Option<Assault>,
    next: Next,
}

/// What comes next in a meeting, once no window is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Talk,
    MayRun,
    /// `quick`: the computer plays the battle.
    Fight { quick: bool },
}

/// A battle under way, and who the enemy was before it, for the messages.
struct Fight {
    battle: MapBattle,
    attacker: ArmyId,
    /// Who wanted the battle: the attacker, or a defender to whom it has come too near.
    assailant: ArmyId,
    /// Where such a defender came from: it goes back there after the battle.
    assault: Option<Assault>,
    enemy: String,
    /// The computer's color, if it attacks a person: they should hear of it.
    computer_against_person: Option<h4_state::Color>,
    /// The person whom neutral armies attack in their own turn: they hear of it when they move.
    neutral_against: Option<h4_state::Color>,
    /// Whose battle the messages tell about: the attacker's, or that of a person's army which
    /// has come too near to somebody.
    ours: ArmyId,
    /// The town or mine the enemy guards: the winner goes on into it.
    guarded: Option<ObjectId>,
    /// `None`: the computer plays both sides and only the result is told.
    screen: Option<BattleScreen>,
    /// The battle has a person in it but its screen could not be opened: it waits until they
    /// let the computer play or try again. Losing an army unseen would be a nasty surprise.
    waits_for_consent: bool,
}

/// How battles are played.
#[derive(Debug, Clone, Copy)]
pub struct BattleSettings {
    /// The computer plays every battle, without showing it.
    pub auto: bool,
    /// How fast what happens is shown, in percent.
    pub speed: u32,
    /// The cells of the field are drawn.
    pub grid: bool,
    /// Orders come from a script: the battle screen doesn't pause for anybody to see.
    pub unattended: bool,
    /// Then the results window stays open all the same, for a screenshot of it.
    pub show_results: bool,
}

pub struct Play {
    pub state: GameState,
    pub tables: Tables,
    /// The game's global generator: it has decided the random objects and now seeds every
    /// battle, as in the game.
    pub rng: GlobalRandom,
    /// The level on screen; armies on the other one have no figure.
    level: u8,
    /// One figure per army on the shown level. A `BTreeMap` so they are always visited in
    /// the same order.
    figures: BTreeMap<ArmyId, Mover>,
    /// The ships on the shown level that nobody is on. They never move, and change together with
    /// the figures: a ship stays in its place until whoever boards it has come.
    boats: Vec<Mover>,
    /// The army the player moves.
    selected: Option<ArmyId>,
    /// The way that arrows show now. Finding one takes a while on a large map, so it is kept
    /// until something has happened in the game: whatever changes the state must empty this.
    route: Option<Route>,
    /// A spell chosen in the book waits for a click on its target.
    aiming: Option<map_spells::Aiming>,
    /// A battle that waits for the attacker's figure to arrive: (attacker, defender).
    pending_attack: Option<(ArmyId, ArmyId)>,
    /// The attack on a creature bank that the player has agreed to.
    agreed_attack: Option<(ArmyId, ArmyId)>,
    /// Two armies face each other, and a person is asked about it.
    meeting: Option<Meeting>,
    /// The same for an object to be visited: (visitor, object).
    pending_visit: Option<(ArmyId, ObjectId)>,
    /// An army that has come to another place. Once all it came for is done, battles too, an
    /// enemy near by may attack it there.
    arrived: Option<ArmyId>,
    /// Armies that were rearranged: one after the other they count as just arrived.
    arrivals: Vec<ArmyId>,
    /// An enemy walks up to the army that has come near, to attack it.
    assault: Option<(Assault, ArmyId)>,
    /// The computer player whose turn it is; `None` in a person's turn.
    computer: Option<MapAi>,
    /// The neutral armies under way after the last player's turn. It still counts as that
    /// player's until the new day begins.
    neutrals: Option<NeutralTurn>,
    /// What the neutral armies and others' heroes did to each person, and what the map gave them,
    /// until it is their turn.
    neutral_news: Vec<(h4_state::Color, String)>,
    /// What the computer players did that a person should know, since the last person's turn.
    news: Vec<String>,
    /// The window over the map. Armies wait while it is open.
    pub window: Option<Window>,
    /// What [`Window::SeaFind`] shows: the last thing taken out of the sea.
    pub find: Option<SeaFind>,
    /// The army window from which a spell book was opened.
    behind: Option<Window>,
    /// Armies have appeared, gone or changed: their figures must be looked through.
    figures_stale: bool,
    /// The view should move to the selected army.
    pub wants_focus: bool,
    /// The selected army is on this level, which isn't on screen yet: whoever draws the map has
    /// to call [`Self::follow`]. Until then nothing goes on.
    pub level_wanted: Option<u8>,
    /// The battle being fought. The armies on the map change only when it is over.
    battle: Option<Fight>,
    battle_data: BattleData,
    pub battle_settings: BattleSettings,
    /// The first click shows the way and the second sends the army, as in the game; otherwise
    /// one click sends it and no way is ever shown.
    pub two_clicks: bool,
    /// How fast people's and the computer's armies walk, in percent.
    army_speed: u32,
    enemy_speed: u32,
    /// The last thing that happened, for the status line.
    pub message: String,
    /// What the person at the screen may see.
    pub eyes: Eyes,
    /// The next person hasn't sat down yet: the map is hidden, and nothing goes on.
    changing_seats: bool,
    /// A person's turn has just begun: it is time to save it. Whoever looks at this takes it.
    pub turn_began: bool,
    /// What happened that is heard but not seen, for [`Self::play_sounds`].
    heard: Vec<MapSound>,
    sounds: GameSounds,
}

impl Play {
    /// Start playing `state`, showing `level`. `fresh`: it was just made by
    /// `new_game::from_map` or by hand, not loaded. Armies whose model can't be found stay in the game but aren't drawn.
    #[allow(clippy::too_many_arguments)] // everything a game is made of, once
    pub fn new(
        fresh: bool,
        mut state: GameState,
        tables: Tables,
        rng: GlobalRandom,
        battle_data: BattleData,
        level: u8,
        actors: &Actors,
        looks: &ArmyLooks,
    ) -> Play {
        // a loaded game is under way
        let begun = if fresh { turns::begin_game(&mut state, &tables.creatures) } else { Vec::new() };
        let eyes = Eyes::new(&state);
        let mut play = Play {
            eyes,
            changing_seats: false,
            state,
            tables,
            rng,
            level,
            figures: BTreeMap::new(),
            boats: Vec::new(),
            selected: None,
            route: None,
            aiming: None,
            pending_attack: None,
            agreed_attack: None,
            meeting: None,
            pending_visit: None,
            arrived: None,
            arrivals: Vec::new(),
            assault: None,
            computer: None,
            neutrals: None,
            neutral_news: Vec::new(),
            news: Vec::new(),
            window: None,
            find: None,
            behind: None,
            figures_stale: false,
            wants_focus: true,
            level_wanted: None,
            battle: None,
            battle_data,
            battle_settings: BattleSettings { auto: false, speed: 150, grid: false, unattended: false, show_results: false },
            two_clicks: true,
            army_speed: 150,
            enemy_speed: 600,
            message: String::new(),
            turn_began: false,
            heard: Vec::new(),
            sounds: GameSounds::default(),
        };
        play.rebuild_figures(actors, looks);
        play.tell_turn(begun);
        play.begin_turn();
        play.turn_began &= fresh; // a loaded turn began long ago
        play.ask_for_skill();
        play.look();
        play
    }

    /// Begin a game on a map that was just made, in place of this one.
    pub fn restart(&mut self, mut state: GameState, rng: GlobalRandom, level: u8, actors: &Actors, looks: &ArmyLooks) {
        let begun = turns::begin_game(&mut state, &self.tables.creatures);
        self.load(state, rng, level, actors, looks);
        self.tell_turn(begun);
        // once more, with the news
        self.begin_turn();
    }

    /// Go on with a loaded game in place of this one. Everything on screen starts anew.
    pub fn load(&mut self, state: GameState, rng: GlobalRandom, level: u8, actors: &Actors, looks: &ArmyLooks) {
        self.state = state;
        self.rng = rng;
        self.level = level;
        self.route = None;
        self.aiming = None;
        (self.pending_attack, self.pending_visit, self.battle) = (None, None, None);
        self.arrived = None;
        self.arrivals.clear();
        self.behind = None;
        self.assault = None;
        self.level_wanted = None;
        self.agreed_attack = None;
        self.meeting = None;
        self.changing_seats = false;
        self.eyes.forget(&self.state);
        self.window = None;
        self.rebuild_figures(actors, looks);
        self.news.clear();
        self.neutrals = None;
        self.neutral_news.clear();
        self.begin_turn();
        self.turn_began = false; // it began long ago
        self.ask_for_skill();
        self.look();
        self.message = format!("loaded: day {}, {} to move", self.state.day, color_name(self.color()));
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

    /// Show the level the selected army has gone to, in the middle of whatever goes on.
    pub fn follow(&mut self, level: u8, actors: &Actors, looks: &ArmyLooks) {
        self.level_wanted = None;
        self.level = level;
        self.route = None;
        self.rebuild_figures(actors, looks);
        self.wants_focus = true;
        self.look();
    }

    fn rebuild_figures(&mut self, actors: &Actors, looks: &ArmyLooks) {
        self.figures.clear();
        let shown = self.state.armies.iter().filter(|a| a.at.level == self.level && a.garrison_of.is_none());
        for id in shown.map(|a| a.id).collect::<Vec<_>>() {
            self.rebuild_figure(id, actors, looks);
        }
        let boats = self.state.ships.iter().filter(|ship| ship.at.level == self.level);
        self.boats = boats
            .filter_map(|ship| Some(Mover::new(actors.get(&ArmyLooks::ship(ship.hull)?)?, view_pos(ship.at), "e")))
            .collect();
    }

    /// Give every army on the map its figure again, after armies came, went or changed.
    fn refresh_figures(&mut self, actors: &Actors, looks: &ArmyLooks) {
        self.figures_stale = false;
        let selected = self.selected;
        self.rebuild_figures(actors, looks);
        if !selected.is_some_and(|id| self.figures.contains_key(&id)) {
            self.selected = None;
            self.select_next();
        }
    }

    /// Make the army's figure anew: its model shows who leads it now.
    fn rebuild_figure(&mut self, id: ArmyId, actors: &Actors, looks: &ArmyLooks) {
        let Some(a) = self.state.army(id) else { return };
        let name = match a.ship {
            Some(ship) => ArmyLooks::ship(ship.hull),
            None => looks.actor(&a.army),
        };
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

    /// It isn't the time for a person's orders: something is still being shown, or the
    /// computer moves.
    pub fn busy(&self) -> bool {
        self.others_move() || self.is_showing() || self.changing_seats
    }

    /// The computer's armies or the neutral ones move.
    fn others_move(&self) -> bool {
        (self.computer.is_some() || self.neutrals.is_some()) && !self.is_over()
    }

    /// People who play against each other see nothing of the neutral turn: it is nobody's, and
    /// a battle in it may be that of somebody else than who has just ended their turn.
    fn hides_neutrals(&self) -> bool {
        self.neutrals.is_some() && self.eyes.fog && eyes::people_are_rivals(&self.state)
    }

    /// Something is still being shown (a walk, a battle).
    fn is_showing(&self) -> bool {
        // arrivals wait until the armies are no longer rearranged
        let armies_to_look_at = !self.arrivals.is_empty() && self.window.is_none();
        armies_to_look_at || self.state.homeless.is_some() || self.pending_attack.is_some() || self.pending_visit.is_some() || self.arrived.is_some() || self.assault.is_some() || self.meeting.is_some() || self.battle.is_some() || self.figures.values().any(Mover::is_moving)
    }

    /// The figures to draw: those that the person at the screen sees.
    pub fn figures(&self) -> impl Iterator<Item = &Mover> {
        let boats = self.boats.iter().filter(|boat| self.eyes.visible(state_pos(self.level, boat.tile)));
        let armies = self.figures.iter().filter(|(&id, figure)| self.sees_figure(id, figure)).map(|(_, figure)| figure);
        boats.chain(armies)
    }

    fn sees_figure(&self, id: ArmyId, figure: &Mover) -> bool {
        let at = state_pos(self.level, figure.tile);
        self.state.army(id).is_some_and(|army| self.eyes.see(&self.state, army, at))
    }

    /// Whether the person at the screen sees an army, or it is their own. A garrison is where
    /// its building is.
    fn sees_army(&self, id: ArmyId) -> bool {
        self.state.army(id).is_some_and(|army| self.eyes.see(&self.state, army, army.at))
    }

    /// Look around for the screen. Called every frame, before anything is drawn or decided by
    /// what is seen.
    fn look(&mut self) {
        let walking = self.figures.iter().find(|(_, figure)| figure.is_moving());
        let walking = walking.map(|(&id, figure)| (id, state_pos(self.level, figure.tile)));
        let covered = self.changing_seats || self.hides_neutrals();
        self.eyes.update(&self.state, &self.tables.creatures, walking, covered);
    }

    /// Whether the map waits for the next person.
    pub fn changes_seats(&self) -> bool {
        self.changing_seats
    }

    /// The next person sits at the screen.
    pub fn sit_down(&mut self) {
        self.changing_seats = false;
        self.wants_focus = true;
        self.look();
    }

    /// The color whose turn it is, in a word.
    pub fn whose_turn(&self) -> &'static str {
        color_name(self.color())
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
        // nobody looks over the computer's shoulder
        if self.computer.is_some() || self.neutrals.is_some() {
            self.selected = None;
            return;
        }
        let own = self.own_armies();
        let next = match self.selected.and_then(|s| own.iter().position(|&a| a == s)) {
            Some(i) => own.get((i + 1) % own.len()),
            None => own.first(),
        };
        self.selected = next.copied();
        self.wants_focus = true;
    }

    /// Select the current player's next army on any level; the view goes there.
    pub fn select_next_anywhere(&mut self) {
        if self.busy() || self.level_wanted.is_some() {
            return;
        }
        let color = Some(self.color());
        let own: Vec<(ArmyId, u8)> =
            self.state.armies.iter().filter(|a| a.owner == color && a.garrison_of.is_none()).map(|a| (a.id, a.at.level)).collect();
        let Some(now) = self.selected.and_then(|id| own.iter().position(|&(a, _)| a == id)) else {
            // first somebody who is on screen
            self.select_next();
            if let Some(&(id, level)) = own.first().filter(|_| self.selected.is_none()) {
                self.look_at(id, level);
            }
            return;
        };
        let (id, level) = own[(now + 1) % own.len()];
        self.look_at(id, level);
    }

    pub fn selected(&self) -> Option<ArmyId> {
        self.selected
    }

    /// The current player's armies on all levels, as the list beside the map shows them.
    pub fn own_armies_anywhere(&self) -> impl Iterator<Item = ArmyId> + '_ {
        let color = Some(self.color());
        self.state.armies.iter().filter(move |a| a.owner == color && a.garrison_of.is_none()).map(|a| a.id)
    }

    /// The current player's towns.
    pub fn own_towns(&self) -> impl Iterator<Item = ObjectId> + '_ {
        let color = Some(self.color());
        self.state.objects.iter().filter(move |o| o.owner == color && matches!(o.content, Content::Town(_))).map(|o| o.id)
    }

    /// Select an army from the list; the view goes to it, also on another level.
    pub fn select(&mut self, id: ArmyId) {
        if self.busy() || self.level_wanted.is_some() || !self.own_armies_anywhere().any(|own| own == id) {
            return;
        }
        if let Some(level) = self.state.army(id).map(|a| a.at.level) {
            self.look_at(id, level);
        }
    }

    /// Where the armies that the person at the screen sees are now on this level, and whose
    /// they are.
    pub fn seen_armies(&self) -> impl Iterator<Item = (h4_state::Pos, Option<h4_state::Color>)> + '_ {
        let seen = self.figures.iter().filter(|(&id, figure)| self.sees_figure(id, figure));
        seen.filter_map(|(&id, figure)| Some((state_pos(self.level, figure.tile), self.state.army(id)?.owner)))
    }

    /// Select an army that may be on another level.
    fn look_at(&mut self, id: ArmyId, level: u8) {
        self.aiming = None;
        self.selected = Some(id);
        self.wants_focus = true;
        self.level_wanted = Some(level).filter(|&level| level != self.level);
    }

    /// The way of an army to a tile, as far as the person at the screen knows the land.
    fn way_to(&self, id: ArmyId, to: h4_state::Pos) -> Option<Vec<h4_state::Pos>> {
        let creatures = &self.tables.creatures;
        match self.eyes.sight() {
            Some(sight) => movement::find_known_path(&self.state, id, to, creatures, sight),
            None => movement::find_path(&self.state, id, to, creatures),
        }
    }

    /// The way the selected army remembers, to be drawn with arrows. `None` when there is nothing
    /// to show or it isn't the time for a person's orders.
    ///
    /// It says no more than the person knows: somebody unseen on the way doesn't shorten it,
    /// although the walk will stop there.
    pub fn route(&mut self) -> Option<&Route> {
        if !self.two_clicks || self.busy() || self.is_over() {
            return None;
        }
        let army = self.selected?;
        let to = self.state.army(army)?.goal?;
        if !self.route.as_ref().is_some_and(|r| (r.army, r.to) == (army, to)) {
            let from = self.state.army(army)?.at;
            let Some(way) = self.way_to(army, to).filter(|way| !way.is_empty()) else {
                // something has closed the way: the game forgets the goal then
                goals::set(&mut self.state, army, None);
                return None;
            };
            let today = movement::steps_today(&self.state, army, &way, &self.tables.creatures);
            let steps = way.into_iter().map(view_pos).collect();
            self.route = Some(Route { army, to, from: view_pos(from), steps, today });
        }
        self.route.as_ref()
    }

    /// Whom or what a click on a tile is about: right beside an enemy it is the enemy.
    fn target_meant(&self, id: ArmyId, to: h4_state::Pos) -> h4_state::Pos {
        movement::target_meant(&self.state, id, to, &self.tables.creatures, self.eyes.sight())
    }

    /// A person's click on a tile. The first one shows the selected army's way there, a second
    /// one on the same tile sends it. An enemy and a building take two clicks as well. Without
    /// [`Self::two_clicks`] the first one sends it.
    pub fn click(&mut self, target: Pos) {
        let Some((id, to)) = self.aim(target) else { return };
        let way = self.way_to(id, to);
        match goals::click(&mut self.state, id, to, way.as_deref(), self.two_clicks) {
            Click::Shown => self.message = "click there again, or press Enter, to send the army".into(),
            Click::Send => self.walk(id, to),
            Click::Nothing if way.is_none() => self.message = "no way there".into(),
            Click::Nothing => {}
        }
    }

    /// The selected army goes to `target` at once: what a script orders.
    pub fn send_to(&mut self, target: Pos) {
        let Some((id, to)) = self.aim(target) else { return };
        if self.way_to(id, to).is_some_and(|way| !way.is_empty()) {
            goals::set(&mut self.state, id, Some(to));
        }
        self.walk(id, to);
    }

    /// The selected army goes on to where it was told to go before.
    pub fn send_on(&mut self) {
        if self.busy() || self.window.is_some() || self.is_over() {
            return;
        }
        let Some(id) = self.selected else { return };
        match self.state.army(id).and_then(|a| a.goal) {
            Some(to) => self.walk(id, to),
            None => self.message = "this army has nowhere to go: click on the map first".into(),
        }
    }

    /// The selected army and what a click on `target` means for it. `None` if the click isn't
    /// about its way: then all is done here.
    fn aim(&mut self, target: Pos) -> Option<(ArmyId, h4_state::Pos)> {
        if self.busy() || self.window.is_some() || self.is_over() || self.aim_spell(target) {
            return None;
        }
        let to = state_pos(self.level, target);
        // One's own army there: pick it, or exchange troops with it if it is near. (Ours, at
        // the first click: the game picks armies from a list beside the map.)
        if let Some(there) = self.state.army_at(to).filter(|a| a.owner == Some(self.color())).map(|a| a.id) {
            let near = |a: &h4_state::army::MapArmy| (a.at.row - to.row).abs().max((a.at.col - to.col).abs()) == 1;
            match self.selected.and_then(|id| self.state.army(id)).filter(|a| near(a)) {
                Some(here) => self.open_two_armies(here.id, there),
                None => self.selected = Some(there),
            }
            return None;
        }
        let id = self.selected?;
        if !self.eyes.explored(to) {
            self.message = "nobody has been there yet".into();
            return None;
        }
        Some((id, self.target_meant(id, to)))
    }

    /// An army of a person walks towards `to` as far as its movement goes today, or up to an
    /// enemy standing there and attacks it.
    fn walk(&mut self, id: ArmyId, to: h4_state::Pos) {
        let Some(mut path) = self.way_to(id, to) else {
            self.message = "no way there".into();
            return;
        };
        // Somebody may stand in the fog. The army stops before them, and then the player sees
        // who it is: walking on into a fight would be a bad surprise. (Ours; what the game does
        // is not found.) Those who hide where one looks are run into.
        let stranger = |at: &h4_state::Pos| !self.eyes.visible(*at) && self.state.army_at(*at).is_some_and(|a| !self.sees_army(a.id));
        if let Some(before) = path.iter().position(stranger) {
            path.truncate(before);
        }
        self.route = None;
        let events = match movement::move_army(&mut self.state, id, &path, &self.tables.creatures) {
            Ok(events) => events,
            // the path was just found for this army, so this would be a bug in the rules
            Err(e) => {
                self.message = format!("cannot walk: {e:?}");
                return;
            }
        };
        goals::walked(&mut self.state, id, &events);
        match events.last() {
            Some(MoveEvent::OutOfMovement { .. }) => self.message = "no movement left today".into(),
            Some(MoveEvent::Blocked { .. }) => self.message = "the way is blocked".into(),
            Some(MoveEvent::Boarded { .. }) => self.message = format!("the army is aboard{}", self.day_lost(id)),
            Some(MoveEvent::Landed { .. }) => self.message = format!("the army is ashore{}", self.day_lost(id)),
            Some(MoveEvent::ShipTaken { .. }) => self.message = "the ship is yours now".into(),
            Some(&(MoveEvent::Noticed { enemy, .. } | MoveEvent::Held { enemy, .. })) => {
                let who = self.state.army(enemy).map(|a| describe(&a.army)).unwrap_or_default();
                self.message = format!("the army stops before {who}");
            }
            _ => {}
        }
        self.show_walk(id, events);
    }

    /// Why an army that has just changed between ship and shore stands still.
    fn day_lost(&self, id: ArmyId) -> &'static str {
        let left = self.state.army(id).map_or(0, |a| movement::movement_left(a, &self.tables.creatures));
        if left > 0 { "" } else { ", its movement for today is spent" }
    }

    /// The army has walked in the state: its figure follows, and what the way leads to waits
    /// until it arrives.
    fn show_walk(&mut self, id: ArmyId, events: Vec<MoveEvent>) {
        let mut steps = Vec::new();
        // The game doesn't even begin a walk whose first step costs too much (`b43a0`). Any other
        // may end in a zone, also when somebody stops the army before its first step.
        let set_out = !matches!(events.first(), None | Some(MoveEvent::OutOfMovement { .. }));
        self.arrived = set_out.then_some(id);
        for e in events {
            match e {
                MoveEvent::Stepped { to, .. } => steps.push(view_pos(to)),
                // it walks onto the ship, and then only the ship is seen
                MoveEvent::Boarded { at, .. } => {
                    steps.push(view_pos(at));
                    self.figures_stale = true;
                }
                // The ship doesn't climb ashore: once it has come, the army stands on land. (Ours;
                // how the game shows it isn't known.)
                MoveEvent::Landed { .. } | MoveEvent::ShipTaken { .. } => self.figures_stale = true,
                MoveEvent::OutOfMovement { .. }
                | MoveEvent::Blocked { .. }
                | MoveEvent::Noticed { .. }
                | MoveEvent::Held { .. } => {}
                MoveEvent::Attack { defender } => self.pending_attack = Some((id, defender)),
                MoveEvent::Entered { object } => self.pending_visit = Some((id, object)),
            }
        }
        self.show_steps(id, steps);
    }

    /// The figure of an army walks where the army has gone in the state.
    fn show_steps(&mut self, id: ArmyId, steps: Vec<Pos>) {
        // what the computer does unseen takes no time
        let end = steps.last().copied();
        let seen = self.figures.get(&id).is_some_and(|figure| {
            let way = std::iter::once(figure.tile).chain(steps.iter().copied());
            let army = self.state.army(id);
            army.is_some_and(|a| way.into_iter().any(|p| self.eyes.see(&self.state, a, state_pos(self.level, p))))
        });
        let Some(figure) = self.figures.get_mut(&id) else { return };
        match end {
            Some(end) if !seen => figure.stand_at(end),
            _ => figure.walk(steps),
        }
    }

    /// An army has come out of a passage at `to`: its figure is there at once.
    fn show_arrival(&mut self, id: ArmyId, to: h4_state::Pos) {
        if to.level == self.level {
            match self.figures.get_mut(&id) {
                Some(figure) => figure.stand_at(view_pos(to)),
                // it comes from another level
                None => self.figures_stale = true,
            }
        } else {
            self.figures.remove(&id);
        }
        if self.selected == Some(id) {
            self.look_at(id, to.level);
        }
    }

    /// Somebody stands at the exit of a passage and is attacked through it. The attacker stays at
    /// the entrance, also when it wins; whose zone that is may attack it there afterwards.
    fn attack_through(&mut self, attacker: ArmyId, defender: ArmyId) {
        self.pending_attack = Some((attacker, defender));
    }

    /// What a person has chosen. A battle that is on screen goes on as it began.
    pub fn use_settings(&mut self, settings: &Settings) {
        let on = |key: Key| settings.is_on(key);
        self.two_clicks = on(Key::ShowPath);
        self.army_speed = settings.get(Key::ArmySpeed);
        self.enemy_speed = settings.get(Key::EnemySpeed);
        self.battle_settings.auto = on(Key::QuickCombat);
        self.battle_settings.speed = settings.get(Key::CombatSpeed);
        self.battle_settings.grid = on(Key::CombatGrid);
    }

    /// Whether the battle on screen shows its grid, if there is one.
    pub fn battle_grid(&self) -> Option<bool> {
        Some(self.battle.as_ref()?.screen.as_ref()?.has_grid())
    }

    /// Animate the figures, start a battle once its attacker has arrived, and play it.
    pub fn update(&mut self, res: &Resources, actors: &Actors, looks: &ArmyLooks, dt: f32) {
        // battles, visits and the computer's moves change the game below
        if self.busy() {
            self.route = None;
        }
        let speed = if self.others_move() { self.enemy_speed } else { self.army_speed };
        for boat in &mut self.boats {
            boat.update(res, dt);
        }
        for f in self.figures.values_mut() {
            f.speed = if speed == settings::NOT_SHOWN { AT_ONCE } else { speed };
            f.update(res, dt);
        }
        self.look();
        if self.changing_seats || self.level_wanted.is_some() {
            return;
        }
        if self.window.is_some() {
            // whatever comes next waits for the answer
        } else if self.battle.is_some() {
            self.update_battle(res, actors, looks, dt);
        } else if let Some(meeting) = self.meeting.take() {
            self.meet(res, meeting);
        } else if let Some((attacker, defender)) = self.pending_attack {
            if !self.figures.get(&attacker).is_some_and(Mover::is_moving) {
                self.pending_attack = None;
                if self.asks_before(attacker, defender) {
                    self.window = Some(Window::Bank { army: attacker, guards: defender });
                } else {
                    self.meet(res, Meeting { attacker, defender, assault: None, next: Next::Talk });
                }
            }
        } else if let Some((visitor, object)) = self.pending_visit {
            if !self.figures.get(&visitor).is_some_and(Mover::is_moving) {
                self.pending_visit = None;
                self.visit(visitor, object);
            }
        } else if let Some(id) = self.arrived {
            if !self.figures.get(&id).is_some_and(Mover::is_moving) {
                self.arrived = None;
                // it may have come from another level just now
                if self.figures_stale {
                    self.refresh_figures(actors, looks);
                }
                let assault = if self.is_over() { None } else { zone_attack::come(&mut self.state, id, &self.tables.creatures) };
                if let Some(assault) = assault {
                    self.show_steps(assault.enemy, assault.way.iter().copied().map(view_pos).collect());
                    self.assault = Some((assault, id));
                }
            }
        } else if let Some((assault, _)) = &self.assault {
            if !self.figures.get(&assault.enemy).is_some_and(Mover::is_moving) {
                if let Some((assault, prey)) = self.assault.take() {
                    // as in the game: whoever came near is the attacker of the battle
                    let defender = assault.enemy;
                    self.meet(res, Meeting { attacker: prey, defender, assault: Some(assault), next: Next::Talk });
                }
            }
        } else if let Some(id) = self.arrivals.pop() {
            self.arrived = self.state.army(id).map(|a| a.id);
        } else if self.computer.is_some() && !self.is_showing() && !self.is_over() {
            self.computer_moves();
        } else if self.neutrals.is_some() && !self.is_showing() && !self.is_over() {
            self.neutrals_move();
        }
        if self.figures_stale && !self.is_showing() && self.level_wanted.is_none() {
            self.refresh_figures(actors, looks);
        }
        // a player who lost everything in their own turn has nothing more to do
        let out = self.state.players.get(self.state.current_player).is_some_and(|p| !p.alive);
        if out && self.neutrals.is_none() && !self.is_showing() && !self.is_over() {
            self.pass_turn();
        }
        if !self.changing_seats {
            self.ask_for_skill();
        }
        self.look();
    }

    /// Open the window for the next hero that has gained a level, once nothing else is going
    /// on. Heroes without a player choose by themselves here.
    fn ask_for_skill(&mut self) {
        let walking = self.figures.values().any(Mover::is_moving);
        if walking || self.window.is_some() || self.battle.is_some() || self.is_over() {
            return;
        }
        let next = skills::next_choice(&mut self.state, &self.tables, &mut self.rng);
        self.window = next.map(|(army, slot)| Window::Skill { army, slot });
    }

    /// The color of whose turn it is.
    fn color(&self) -> h4_state::Color {
        self.state.players.get(self.state.current_player).map_or(0, |p| p.color)
    }

    pub fn is_over(&self) -> bool {
        self.state.standing.is_over() || self.people_are_out()
    }

    /// All people have lost. The computers could go on among themselves, but nobody would play.
    fn people_are_out(&self) -> bool {
        let mut people = self.state.players.iter().filter(|p| p.human).peekable();
        people.peek().is_some() && people.all(|p| !p.alive)
    }

    /// A person is asked before attacking a creature bank, once: its guards don't show
    /// themselves on the map.
    fn asks_before(&self, attacker: ArmyId, defender: ArmyId) -> bool {
        let guarded = self.state.army(defender).and_then(|a| a.garrison_of).and_then(|id| self.state.object(id));
        let bank = guarded.is_some_and(|o| matches!(o.content, Content::Bank(_)));
        bank && self.is_human_army(attacker) && self.agreed_attack != Some((attacker, defender))
    }

    /// The computer gives its next order. One a frame: it thinks for a few milliseconds.
    fn computer_moves(&mut self) {
        let Some(mut ai) = self.computer.take() else { return };
        let Some(order) = ai.next(&self.state, &self.tables) else {
            self.pass_turn();
            return;
        };
        log::debug!("{}: {order:?}", color_name(self.color()));
        let sent = order.sends(&self.state);
        let events = ai.carry_out(&order, &mut self.state, &self.tables, &mut self.rng);
        self.computer = Some(ai);
        match order {
            map_ai::Order::Walk { army, .. } => self.show_walk(army, events),
            // troops came or went
            _ => {
                self.figures_stale = true;
                self.arrived = sent;
            }
        }
    }

    /// The next neutral army does what it wants, one a frame. When all have, the day is over.
    fn neutrals_move(&mut self) {
        let Some(turn) = &mut self.neutrals else { return };
        let Some(walk) = turn.next(&mut self.state, &self.tables, &mut self.rng) else {
            self.neutrals = None;
            self.finish_turn();
            return;
        };
        let was_put_back = walk.events.is_empty();
        self.show_walk(walk.army, walk.events);
        let at = self.state.army(walk.army).map(|a| view_pos(a.at));
        if let Some((figure, at)) = self.figures.get_mut(&walk.army).zip(at).filter(|_| was_put_back) {
            figure.stand_at(at);
        }
    }

    /// Enter an object that nobody guards (any more).
    fn visit(&mut self, visitor: ArmyId, object: ObjectId) {
        if !self.is_human_army(visitor) {
            let (state, tables, rng) = (&mut self.state, &self.tables, &mut self.rng);
            let events = match &mut self.computer {
                Some(ai) => ai.visit(state, visitor, object, tables, rng),
                None => map_ai::visit(state, visitor, object, tables, rng),
            };
            for event in events {
                match event {
                    VisitEvent::Carried { to } => self.show_arrival(visitor, to),
                    VisitEvent::ExitHeld { defender } => self.attack_through(visitor, defender),
                    _ => {}
                }
                // what else the computer finds is its secret
                if let VisitEvent::Captured { object, from: Some(from) } = event {
                    let Some(taken) = self.state.object(object) else { continue };
                    let was_a_persons = self.state.player(from).is_some_and(|p| p.human);
                    if !was_a_persons && !self.eyes.visible(taken.at) {
                        continue;
                    }
                    let name = object_name(taken);
                    if self.neutrals.is_some() {
                        let news = format!("neutral armies drive {} out of {name}", color_name(from));
                        match was_a_persons {
                            true => self.neutral_news.push((from, news)),
                            false => self.message = news,
                        }
                        continue;
                    }
                    self.news.push(format!("{} takes {name} from {}", color_name(self.color()), color_name(from)));
                }
            }
            self.check_standing();
            return;
        }
        let events = objects::visit(&mut self.state, visitor, object, &self.tables, &mut self.rng);
        self.heard.extend(MapSound::of_visit(&events));
        self.place_says(visitor, object, &events);
        self.tell_visit(visitor, events);
        self.check_standing();
    }

    /// Show what a visit did: a message, and a window if there is something to choose.
    fn tell_visit(&mut self, army: ArmyId, events: Vec<VisitEvent>) {
        let mut said = Vec::new();
        for event in events {
            match event {
                VisitEvent::Received { material, amount } => said.push(format!("+{amount} {}", MATERIALS[material])),
                VisitEvent::Found { artifact, .. } => {
                    said.push(format!("found: {}", artifacts::KEYWORDS.get(artifact).unwrap_or(&"?")));
                }
                VisitEvent::FromTheSea(find) => {
                    said.push(find_text(&find));
                    self.window = Some(Window::SeaFind { is_letter: matches!(find, SeaFind::Bottle { .. }) });
                    self.find = Some(find);
                }
                VisitEvent::GemChoice { object, gem } => self.window = Some(Window::Gem { army, object, gem }),
                VisitEvent::Improved { gem, .. } => said.push(format!("a gem gives a hero {}", gem_effect(gem))),
                VisitEvent::Learned { heroes } => {
                    for h in heroes {
                        let level = if h.levels_gained > 0 { format!(", level {}", h.level) } else { String::new() };
                        said.push(format!("+{} experience{level}", h.experience));
                    }
                }
                VisitEvent::TownGave { army, slot, gift } => said.push(self.gift_text(army, slot, &gift)),
                VisitEvent::Captured { object, .. } => {
                    let name = self.state.object(object).map_or(String::new(), object_name);
                    said.push(format!("{} owns {name} now", color_name(self.color())));
                }
                VisitEvent::ChestChoice { object, gold, experience } => {
                    said.push("a treasure chest".into());
                    self.window = Some(Window::Chest { army, object, gold, experience });
                }
                VisitEvent::Opened { object } => {
                    self.open_object(object, Some(army));
                }
                VisitEvent::AltarChoice { object } => {
                    if let Some(&Content::Teacher { skill }) = self.state.object(object).map(|o| &o.content) {
                        self.window = Some(Window::Altar { army, object, skill });
                    }
                }
                VisitEvent::SchoolChoice { object } => self.window = Some(Window::School { army, object }),
                VisitEvent::AcademyChoice { object } => {
                    let pupil = academies::pupils(&self.state, army, object).first().copied();
                    self.window = pupil.map(|slot| Window::Academy { army, object, slot });
                }
                VisitEvent::TreeChoice { object } | VisitEvent::VortexChoice { object } => {
                    self.window = Some(Window::Place { army, object });
                }
                VisitEvent::Recharged { .. } => said.push("the heroes have spell points again".into()),
                VisitEvent::Prayed(prayer) => said.push(match prayer {
                    Prayer::Heard => "the prayer gives courage until the next battle".into(),
                    Prayer::Enough => "another prayer doesn't help".into(),
                    Prayer::Strange => "nobody here prays in such a temple".into(),
                }),
                VisitEvent::SkillLearned { hero_slot, skill } => {
                    said.push(format!("{} learns: {}", self.hero_name(army, hero_slot), self.tables.skills.name(skill)));
                }
                VisitEvent::SpellLearned { hero_slot, spell } => {
                    said.push(format!("{} learns {}", self.hero_name(army, hero_slot), self.spell_name(spell)));
                }
                VisitEvent::NobodyLearns { spell: Some(spell) } => {
                    said.push(format!("the shrine teaches {}, but nobody here can learn it", self.spell_name(spell)));
                }
                VisitEvent::NobodyLearns { spell: None } => said.push("nobody here has anything to learn".into()),
                VisitEvent::BankEmpty => said.push("nobody lives here now, and nothing is left".into()),
                VisitEvent::Bonus { gifts, days } => said.push(format!("everybody: {}", bonus_text(&gifts, days))),
                VisitEvent::Enchanted { spells } => {
                    let names: Vec<&str> = spells.iter().map(|&s| self.spell_name(s)).collect();
                    said.push(format!("on the heroes in their next battle: {}", names.join(", ")));
                }
                VisitEvent::Shipyard { object } => self.window = Some(Window::Shipyard { object, army: Some(army) }),
                VisitEvent::TradingPost { .. } => self.show_market(Market::TradingPost, None),
                VisitEvent::ExitChoice { object } => self.window = Some(Window::Passage { army, object }),
                VisitEvent::Carried { to } => {
                    self.show_arrival(army, to);
                    said.push(format!("the army comes out at {},{}", to.col, to.row));
                }
                VisitEvent::ExitHeld { defender } => {
                    self.attack_through(army, defender);
                    let who = self.state.army(defender).map(|a| describe(&a.army)).unwrap_or_default();
                    said.push(format!("{who} stand at the exit!"));
                }
                VisitEvent::ExitShared { with } => {
                    said.push("another army of yours stands at the exit".into());
                    self.open_two_armies(army, with);
                }
                VisitEvent::ExitBlocked { by } => {
                    let own = self.is_own_army(by);
                    let whose = if own { "another army of yours" } else { "the army of an ally" };
                    said.push(format!("{whose} has to leave the exit first"));
                }
                VisitEvent::NoRoomAtExit => said.push("there is no room at the other end".into()),
                VisitEvent::LeadsNowhere => said.push("this leads nowhere".into()),
                VisitEvent::Revealed => said.push("more of the map is known now".into()),
                VisitEvent::NothingMore => said.push("you already have all that this place gives".into()),
                VisitEvent::NeedsHero => said.push("only a hero can do that".into()),
                VisitEvent::Nothing => said.push("nothing to do here".into()),
            }
        }
        if !said.is_empty() {
            self.message = said.join(", ");
        }
    }

    /// Whether somebody is out or has won now.
    fn check_standing(&mut self) {
        for event in standing::update(&mut self.state) {
            self.tell_standing(event);
        }
        if self.people_are_out() && !self.state.standing.is_over() {
            self.window = Some(Window::End { winner: None });
        }
    }

    fn tell_standing(&mut self, event: StandingEvent) {
        let said = match event {
            StandingEvent::Eliminated { color } => format!("{} is defeated", color_name(color)),
            StandingEvent::Interrupted { .. } => "both sides have towns again".into(),
            StandingEvent::AloneWithTowns { .. } => standing_line(&self.state),
            StandingEvent::Won { team } => {
                self.window = Some(Window::End { winner: Some(team) });
                standing_line(&self.state)
            }
            StandingEvent::NobodyLeft => {
                self.window = Some(Window::End { winner: None });
                standing_line(&self.state)
            }
        };
        self.message = if self.message.is_empty() { said } else { format!("{}; {said}", self.message) };
    }

    /// Open the window of one of the player's towns.
    pub fn open_this_town(&mut self, town: ObjectId) {
        if !self.busy() && !self.is_over() && self.own_towns().any(|own| own == town) {
            self.show_town(town);
        }
    }

    /// Open the window of the player's next town.
    pub fn open_town(&mut self) {
        if self.busy() || self.is_over() {
            return;
        }
        let towns: Vec<ObjectId> = self.own_towns().collect();
        let shown = match self.window {
            Some(Window::Town { town, .. }) => Some(town),
            Some(window) => window.within_town(&self.state),
            None => None,
        };
        let next = shown.and_then(|t| towns.iter().position(|&id| id == t)).map_or(0, |i| (i + 1) % towns.len());
        match towns.get(next) {
            Some(&town) => self.show_town(town),
            None => self.message = "no towns".into(),
        }
    }

    /// Show a town, and the player's army at its door, if any.
    pub(super) fn show_town(&mut self, object: ObjectId) {
        let color = Some(self.color());
        let doors = self.state.object(object).map(|o| &o.doors[..]).unwrap_or_default();
        let at_door = |a: &&h4_state::army::MapArmy| {
            a.owner == color && a.garrison_of.is_none() && doors.iter().any(|d| d.outside == a.at)
        };
        // the selected army first, if it is there
        let selected = self.selected.and_then(|id| self.state.army(id)).filter(at_door);
        let army = selected.or_else(|| self.state.armies.iter().find(at_door)).map(|a| a.id);
        self.open_object(object, army);
    }

    /// The troops of a town, with the rows of armies of the town's own window.
    pub(super) fn open_troops(&mut self, town: ObjectId) {
        if !matches!(self.window, Some(Window::Town { .. })) {
            self.show_town(town);
        }
        if let Some(Window::Town { town, rows, .. }) = self.window {
            self.window = Some(Window::Troops { town, rows: Rows { picked: None, dividing: false, ..rows } });
        }
    }

    /// Esc, or the button that closes a window: from a window of a town back to the town. The
    /// order to close, which scripts give, leaves the town altogether.
    pub fn step_back(&mut self) {
        let Some(window) = self.window else { return };
        match window.within_town(&self.state) {
            // something is told over it
            Some(_) if matches!(window, Window::HireAll { told: Some(_), .. }) => self.window_order(WindowOrder::Close),
            // in the troops something may be picked up or asked first
            Some(_) if matches!(window, Window::Troops { rows, .. } if rows.is_busy()) => self.window_order(WindowOrder::Close),
            Some(town) => match window {
                Window::Troops { rows, .. } => self.window = Some(Window::Town { town, rows, told: None }),
                Window::Hire(Offer { from_all: true, .. }) => self.window = Some(Window::HireAll { town, told: None }),
                _ => self.show_town(town),
            },
            None => self.window_order(WindowOrder::Close),
        }
    }

    /// The town whose window is open, or one of whose windows is.
    fn town_open(&self) -> Option<ObjectId> {
        match self.window? {
            Window::Town { town, .. } => Some(town),
            window => window.within_town(&self.state),
        }
    }

    /// What can be ordered in the window of a town just as in its own window of buildings or
    /// of troops. `None`: this order is about something else.
    fn town_order(&mut self, town: ObjectId, order: WindowOrder) -> Option<Result<(), String>> {
        Some(match order {
            WindowOrder::Buildings => {
                self.window = Some(Window::Buildings { town });
                Ok(())
            }
            WindowOrder::Troops => {
                self.open_troops(town);
                Ok(())
            }
            WindowOrder::ShowTown(other) => {
                self.open_this_town(other);
                Ok(())
            }
            WindowOrder::Describe(b) => {
                self.tell_in_town(town, Told::Building(b));
                Ok(())
            }
            WindowOrder::Build(b) => {
                let built = towns::build(&mut self.state, town, b, &self.tables).map_err(|e| e.to_string());
                if built.is_ok() {
                    self.heard.push(MapSound::Built);
                    // look at it
                    self.show_town(town);
                }
                built
            }
            // (a town's recruits go into its garrison)
            WindowOrder::Hire { dwelling, count } => self.hire(town, None, dwelling, count),
            WindowOrder::HireAll => {
                self.open_fort(town);
                Ok(())
            }
            WindowOrder::OpenDwelling(dwelling) => self.open_dwelling(town, dwelling, None),
            WindowOrder::HireMost => {
                self.hire_most(town);
                Ok(())
            }
            WindowOrder::ShowMember(place) => {
                self.open_troops(town);
                self.rows_order(WindowOrder::Choose(Rows::number(place))).unwrap_or(Ok(()))
            }
            WindowOrder::Spells => {
                let guild = match self.state.object(town).map(|o| &o.content) {
                    Some(Content::Town(town)) => magic::guild_level(town),
                    _ => 0,
                };
                if guild > 0 {
                    self.window = Some(Window::Guild { town, page: 0 });
                }
                (guild > 0).then_some(()).ok_or_else(|| "no mage guild here".into())
            }
            WindowOrder::Tavern => match self.state.object(town).map(|o| &o.content) {
                Some(Content::Town(t)) if t.built.contains(towns::building::TAVERN) => {
                    let guest = Guest::of_town(&self.state, t, &self.tables);
                    self.window = Some(Window::Tavern { town, guest });
                    Ok(())
                }
                _ => Err(TownError::NoTavern.to_string()),
            },
            WindowOrder::Vortex => match self.state.object(town).map(|o| &o.content) {
                Some(Content::Town(t)) if !t.built.contains(towns::building::MANA_VORTEX) => Err(TownError::NoVortex.to_string()),
                Some(Content::Town(t)) if t.days_to_vortex > 0 => {
                    Err(format!("{} ({} days left)", TownError::VortexRests, t.days_to_vortex))
                }
                _ => {
                    self.window = Some(Window::Vortex { town });
                    Ok(())
                }
            },
            WindowOrder::Shipyard => match self.state.object(town).map(|o| &o.content) {
                Some(Content::Town(t)) if t.built.contains(ships::SHIPYARD) => {
                    self.window = Some(Window::Shipyard { object: town, army: None });
                    Ok(())
                }
                _ => Err("there is no shipyard in this town".into()),
            },
            WindowOrder::MarchOut => self.march_out(town),
            _ => return None,
        })
    }

    /// The garrison of an object leaves it.
    fn march_out(&mut self, object: ObjectId) -> Result<(), String> {
        let id = armies::march_out(&mut self.state, object).map_err(|e| e.to_string())?;
        self.figures_stale = true;
        self.selected = Some(id);
        self.arrived = Some(id);
        self.window = None;
        Ok(())
    }

    /// Do what was clicked in the open window, or what a script says.
    pub fn window_order(&mut self, order: WindowOrder) {
        let Some(window) = self.window else {
            log::warn!("order {order:?} skipped: no window is open");
            return;
        };
        self.route = None;
        self.aiming = None;
        // armies that are rearranged
        let town = self.town_open();
        let of_hero = order == WindowOrder::Spells && self.hero_shown().is_some();
        let town = town.filter(|_| !of_hero); // the book of the hero, not of the guild
        let in_market = match window {
            Window::Market(counter) => self.market_order(counter, order),
            _ => None,
        };
        let result = in_market.or_else(|| self.rows_order(order)).or_else(|| town.and_then(|town| self.town_order(town, order)));
        let result = result.unwrap_or_else(|| self.other_order(window, order));
        if let Err(e) = result {
            self.message = e;
        }
        // troops, artifacts and skills change how far one sees
        vision::refresh(&mut self.state, &self.tables.creatures);
    }

    /// All but what [`Self::rows_order`] does.
    fn other_order(&mut self, window: Window, order: WindowOrder) -> Result<(), String> {
        match (window, order) {
            // the level is gained: something has to be learnt
            (Window::Skill { .. }, WindowOrder::Close) => Ok(()),
            // neither can be put off
            (Window::EnemyRuns { .. }, WindowOrder::Close) => Ok(()),
            (Window::Skill { army, slot }, WindowOrder::Choose(index)) => {
                skills::choose(&mut self.state, army, slot, index, &mut self.rng).map(|learned| {
                    self.window = None;
                    let class = learned.new_class.and_then(|c| CLASSES.get(c));
                    let class = class.map_or(String::new(), |c| format!(", now a {}", c.keyword.replace('_', " ")));
                    self.message = format!("learnt: {}{class}", self.tables.skills.name(learned.skill));
                })
            }
            (Window::FullArmy(rows), WindowOrder::Close) => {
                self.others_go(&rows);
                Ok(())
            }
            (Window::Town { town, rows, told: Some(_) }, WindowOrder::Close) => {
                self.window = Some(Window::Town { town, rows, told: None });
                Ok(())
            }
            (Window::HireAll { town, told: Some(_) }, WindowOrder::Close) => {
                self.window = Some(Window::HireAll { town, told: None });
                Ok(())
            }
            (_, WindowOrder::Close) => {
                // the chest stays for another visit
                self.window = None;
                Ok(())
            }
            (Window::Buildings { town } | Window::Town { town, .. }, WindowOrder::OtherPage) => {
                self.open_troops(town);
                Ok(())
            }
            (Window::Troops { town, .. } | Window::HireAll { town, .. }, WindowOrder::OtherPage) => {
                self.window = Some(Window::Buildings { town });
                Ok(())
            }
            (Window::Hire(offer), _) => self.hire_order(offer, order),
            (Window::Notice { army: Some(army), .. }, WindowOrder::Troops) => {
                self.show_army_at_door(army);
                Ok(())
            }
            (Window::Garrison { object, .. }, WindowOrder::MarchOut) => self.march_out(object),
            (Window::Army(_) | Window::Troops { .. }, WindowOrder::Spells) => {
                let (army, slot) = self.hero_shown().ok_or("no hero is shown")?;
                self.behind = self.window;
                self.window = Some(Window::Book { army, slot, bookmark: 0, page: 0 });
                Ok(())
            }
            (Window::Book { army, slot, .. }, WindowOrder::Choose(bookmark)) if bookmark < BOOKMARKS.len() => {
                self.window = Some(Window::Book { army, slot, bookmark, page: 0 });
                Ok(())
            }
            (Window::Book { army, slot, bookmark, .. }, WindowOrder::TurnTo(page)) => {
                self.window = Some(Window::Book { army, slot, bookmark, page });
                Ok(())
            }
            (Window::Book { army, slot, .. }, WindowOrder::Cast(spell)) => self.choose_spell(army, slot, spell),
            (Window::Heal { army, slot, spell }, WindowOrder::Choose(hero)) => self.cast(army, slot, spell, Target::Hero(hero)),
            (Window::Book { army, slot, .. }, WindowOrder::OtherPage) => {
                self.back_from_book(army, slot);
                Ok(())
            }
            (Window::Guild { town, .. }, WindowOrder::TurnTo(page)) if page < 2 => {
                self.window = Some(Window::Guild { town, page });
                Ok(())
            }
            (Window::Tavern { town, guest }, WindowOrder::HireHero) => {
                let Guest { class, male, index } = guest;
                let hired = tavern::hire(&mut self.state, town, (class, male, index), &self.tables, &mut self.rng);
                hired.map_err(|e| e.to_string()).map(|_| {
                    // where the hero is now
                    self.show_town(town);
                    self.message = "a hero joined the garrison".into();
                })
            }
            (Window::Tavern { town, guest }, WindowOrder::Choose(_) | WindowOrder::OtherGender | WindowOrder::TurnTo(_)) => {
                let guest = match order {
                    WindowOrder::Choose(class) => Guest::first(&self.state, class, &self.tables),
                    WindowOrder::TurnTo(index) => Guest { index, ..guest },
                    _ => Guest { male: !guest.male, index: 0, ..guest },
                };
                let there = tavern::candidates(&self.state, guest.class, guest.male, &self.tables).len() > guest.index;
                if there {
                    self.window = Some(Window::Tavern { town, guest });
                }
                there.then_some(()).ok_or_else(|| TownError::NoSuchHero.to_string())
            }
            (Window::Vortex { town }, WindowOrder::Choose(index)) => {
                // the slots of all armies here in one row
                let armies = special_buildings::guests(&self.state, town, self.color());
                let army = armies.get(index / SLOTS).copied().ok_or_else(|| TownError::NoSuchHero.to_string());
                army.and_then(|army| {
                    special_buildings::use_vortex(&mut self.state, town, army, index % SLOTS).map_err(|e| e.to_string())?;
                    self.show_town(town);
                    self.message = "twice the spell points".into();
                    Ok(())
                })
            }
            (Window::Guild { town, .. } | Window::Tavern { town, .. } | Window::Vortex { town }, WindowOrder::OtherPage) => {
                self.show_town(town);
                Ok(())
            }
            (Window::Shipyard { object, army }, WindowOrder::Agree) => self.buy_ship(object, army),
            (Window::Shipyard { .. }, WindowOrder::Refuse) => {
                self.step_back();
                Ok(())
            }
            (Window::Gem { army, object, .. }, WindowOrder::Choose(slot)) => {
                self.window = None;
                let events = objects::use_gem(&mut self.state, army, object, slot);
                self.tell_visit(army, events);
                Ok(())
            }
            (Window::Altar { army, object, .. }, WindowOrder::Choose(hero_slot)) => {
                let learned = teachers::use_altar(&mut self.state, army, object, hero_slot, &mut self.rng);
                learned.map_err(|e| e.to_string()).map(|skill| {
                    self.window = None;
                    self.tell_visit(army, vec![VisitEvent::SkillLearned { hero_slot, skill }]);
                })
            }
            (Window::School { army, object }, WindowOrder::Choose(hero_slot)) => {
                let learned = teachers::attend_school(&mut self.state, army, object, hero_slot, &self.tables, &mut self.rng);
                learned.map_err(|e| e.to_string()).map(|skill| {
                    // the other heroes may want a lesson too
                    if teachers::pupils(&self.state, army, object, &self.tables).is_empty() {
                        self.window = None;
                    }
                    self.tell_visit(army, vec![VisitEvent::SkillLearned { hero_slot, skill }]);
                })
            }
            (Window::Academy { army, object, .. }, WindowOrder::Choose(slot)) => {
                // whoever is alive may look at the lessons
                let alive = self.state.army(army).is_some_and(|a| matches!(a.army.slots.get(slot), Some(Some(Slot::Hero(h))) if !h.dead));
                if alive {
                    self.window = Some(Window::Academy { army, object, slot });
                }
                alive.then_some(()).ok_or_else(|| LessonError::NoHero.to_string())
            }
            (Window::Academy { army, object, slot }, WindowOrder::TakeLesson(lesson)) => {
                let learned = academies::take_lesson(&mut self.state, army, object, slot, lesson, &mut self.rng);
                learned.map_err(|e| e.to_string()).map(|skill| {
                    let pupils = academies::pupils(&self.state, army, object);
                    let free = matches!(self.state.object(object).map(|o| &o.content), Some(Content::Academy(a)) if a.kind == AcademyKind::Hut);
                    // the same hero may have more to learn, or else another one
                    let next = if pupils.contains(&slot) { Some(slot) } else { pupils.first().copied() };
                    self.window = match next {
                        Some(slot) => Some(Window::Academy { army, object, slot }),
                        None if free => Some(Window::Notice { object, army: Some(army), told: Told::Place("accept") }),
                        None => None,
                    };
                    self.tell_visit(army, vec![VisitEvent::SkillLearned { hero_slot: slot, skill }]);
                })
            }
            (Window::Place { army, object }, WindowOrder::Choose(slot)) => self.choose_for_place(army, object, slot),
            (Window::Passage { army, object }, WindowOrder::Choose(index)) => {
                match passages::exits(&self.state, object).get(index) {
                    Some(&exit) => {
                        self.window = None;
                        let event = passages::travel(&mut self.state, army, object, exit, &self.tables.creatures);
                        self.heard.extend(MapSound::of_visit(std::slice::from_ref(&event)));
                        self.tell_visit(army, vec![event]);
                        Ok(())
                    }
                    None => Err(format!("there is no exit {index}")),
                }
            }
            (Window::Bank { army, guards }, WindowOrder::Attack) => {
                self.window = None;
                // `update` starts it, and doesn't ask again
                self.agreed_attack = Some((army, guards));
                self.pending_attack = self.agreed_attack;
                Ok(())
            }
            (Window::Offers { army, other }, WindowOrder::Persuade(approach)) => {
                let joined = encounter::accept(&mut self.state, army, other, approach, &self.tables);
                joined.map_err(|e| e.to_string()).map(|joined| {
                    self.window = None;
                    self.tell_joined(army, other, None, approach, &joined);
                    self.choose_who_stays(army, joined.new_army, &joined.lost);
                })
            }
            (Window::EnemyRuns { army, other }, WindowOrder::LetRun) => {
                self.window = None;
                let enemy = self.state.army(other).map(|a| describe(&a.army)).unwrap_or_default();
                let loot = encounter::let_run(&mut self.state, army, other, &self.tables);
                let loot = loot.iter().map(|a| format!(", dropping {}", artifacts::KEYWORDS.get(*a).unwrap_or(&"?"))).collect::<String>();
                self.message = format!("{enemy} run away{loot}");
                self.armies_changed(other);
                Ok(())
            }
            (Window::EnemyRuns { .. }, WindowOrder::Fight { quick }) => {
                self.window = None;
                if let Some(meeting) = &mut self.meeting {
                    meeting.next = Next::Fight { quick };
                }
                Ok(())
            }
            (Window::Chest { army, object, .. }, WindowOrder::TakeGold | WindowOrder::Learn) => {
                self.window = None;
                let events = objects::open_chest(&mut self.state, army, object, order == WindowOrder::Learn);
                self.tell_visit(army, events);
                Ok(())
            }
            _ => Err(format!("{order:?} is not for this window")),
        }
    }

    /// The hero in this slot takes the level of a tree or the points of a vortex.
    fn choose_for_place(&mut self, army: ArmyId, object: ObjectId, slot: usize) -> Result<(), String> {
        if let Some(Content::ManaVortex { .. }) = self.state.object(object).map(|o| &o.content) {
            if !mana::use_vortex(&mut self.state, army, object, slot) {
                return Err(LessonError::NoHero.to_string());
            }
            self.message = format!("{}: twice the spell points", self.hero_name(army, slot));
            self.window = Some(Window::Notice { object, army: Some(army), told: Told::Place("accepted") });
            return Ok(());
        }
        let level = academies::use_tree(&mut self.state, army, object, slot).map_err(|e| e.to_string())?;
        self.message = format!("{} reaches level {level}", self.hero_name(army, slot));
        // The window for the new skill comes next; who else wants a level can enter again.
        self.window = None;
        Ok(())
    }

    /// Places that have words of the game for what happened tell it in a window.
    fn place_says(&mut self, army: ArmyId, object: ObjectId, events: &[VisitEvent]) {
        let Some(content) = self.state.object(object).map(|o| &o.content).filter(|c| places_window::can_speak(c)) else { return };
        let temple = matches!(content, Content::Bonus(BonusSource::Temple { .. }));
        let key = match (events, content) {
            ([VisitEvent::Prayed(prayer)], _) => match prayer {
                Prayer::Heard => "pray.positive",
                Prayer::Enough => "pray.empty",
                Prayer::Strange => "pray.negative",
            },
            ([VisitEvent::Recharged { .. } | VisitEvent::Bonus { .. }], _) if !temple => "initial",
            ([VisitEvent::NothingMore], Content::ManaWell { .. }) => "full",
            ([VisitEvent::NothingMore], _) => "empty",
            ([VisitEvent::NeedsHero], Content::KnowledgeTree { .. } | Content::ManaWell { .. } | Content::ManaVortex { .. }) => "no_heroes",
            ([VisitEvent::NeedsHero], Content::Academy(a)) if a.kind == AcademyKind::Hut => "no_heroes",
            ([VisitEvent::NobodyLearns { .. }], Content::Academy(a)) if a.kind == AcademyKind::Hut => "cannot_learn",
            ([VisitEvent::NobodyLearns { .. }], _) => "empty",
            _ => return,
        };
        self.window = Some(Window::Notice { object, army: Some(army), told: Told::Place(key) });
    }

    /// A new ship, in the water beside the shipyard. The window of a town comes back.
    fn buy_ship(&mut self, object: ObjectId, army: Option<ArmyId>) -> Result<(), String> {
        let at = ships::buy(&mut self.state, object, army, &self.tables.creatures).map_err(|e| e.to_string())?;
        self.figures_stale = true;
        self.step_back();
        self.message = format!("a new ship lies at {},{}", at.col, at.row);
        Ok(())
    }

    fn hero_name(&self, army: ArmyId, slot: usize) -> &str {
        match self.state.army(army).and_then(|a| a.army.slots[slot].as_ref()) {
            Some(Slot::Hero(hero)) => hero.name.as_str(),
            _ => "a hero",
        }
    }

    fn spell_name(&self, spell: u8) -> &str {
        self.tables.spells.get(usize::from(spell)).map_or("?", |s| s.name.as_str())
    }

    /// What a town gave to whom, for the message line.
    fn gift_text(&self, army: ArmyId, slot: usize, gift: &Gift) -> String {
        let hero = self.hero_name(army, slot);
        let spells = match gift {
            Gift::Spells(spells) => spells,
            Gift::Building(GROVE) => return format!("{hero}: +3 spell points"),
            Gift::Building(ARENA) => return format!("{hero}: +3 defense"),
            Gift::Building(TRAINING_GROUNDS) => return format!("{hero}: +3 attack"),
            Gift::Building(_) => return format!("{hero}: +1000 experience"),
            Gift::Bonus(source) => {
                let text = match bonuses::gives(*source) {
                    Gives::Movement { amount, days } => bonus_text(&[(Boost::Movement, amount)], Some(days)),
                    Gives::UntilBattle(gifts) => bonus_text(gifts, None),
                    // no town has these
                    Gives::LuckOrMorale | Gives::NativeLand { .. } | Gives::Faith { .. } => "something".into(),
                };
                return format!("everybody: {text}");
            }
        };
        let names: Vec<&str> = spells.iter().map(|&s| self.spell_name(s)).collect();
        format!("{hero} learns {}", names.join(", "))
    }

    /// A battle couldn't be fought: the computer mustn't try it again and again.
    fn computer_rests(&mut self, army: ArmyId) {
        if let Some(ai) = &mut self.computer {
            ai.rest(army);
        }
    }

    /// Two armies face each other. The heroes of the one that has come may win creatures over,
    /// then the enemy may run, and if both are still there they fight. A person answers in a
    /// window; the meeting goes on here when it is closed.
    fn meet(&mut self, res: &Resources, mut meeting: Meeting) {
        let (attacker, defender) = (meeting.attacker, meeting.defender);
        if meeting.next == Next::Talk {
            meeting.next = Next::MayRun;
            if self.is_human_army(attacker) {
                if encounter::offers(&self.state, attacker, defender, &self.tables).is_some() {
                    self.window = Some(Window::Offers { army: attacker, other: defender });
                    self.meeting = Some(meeting);
                    return;
                }
            } else {
                let victim = self.state.army(defender).and_then(|a| a.owner).filter(|_| self.is_human_army(defender));
                if let Some((approach, joined)) = map_ai::persuade(&mut self.state, attacker, defender, &self.tables) {
                    self.tell_joined(attacker, defender, victim, approach, &joined);
                }
            }
        }
        if self.state.army(defender).is_none() {
            return; // it has run, or all have come over
        }
        // whoever doesn't want to see battles isn't asked either (`3c93b0`)
        let may_run = meeting.next == Next::MayRun && !self.battle_settings.auto;
        if may_run && encounter::wants_to_run(&self.state, attacker, defender, &self.tables) {
            self.window = Some(Window::EnemyRuns { army: attacker, other: defender });
            self.meeting = Some(meeting);
            return;
        }
        let quick = meeting.next == Next::Fight { quick: true };
        self.start_battle(res, attacker, defender, meeting.assault, quick);
    }

    /// Creatures of `from` have come over to `army`. `victim`: the person they have left for the
    /// computer, who hears of it when it is their turn.
    fn tell_joined(&mut self, army: ArmyId, from: ArmyId, victim: Option<h4_state::Color>, approach: Approach, joined: &Joined) {
        let who = describe_stacks(&joined.stacks);
        if self.is_human_army(army) {
            self.message = match approach {
                Approach::Charm => format!("charmed: {who}"),
                Approach::Diplomacy => format!("{who} join for {} gold", joined.price),
            };
            // the battle that may follow at once has its own message
            log::debug!("{}", self.message);
        }
        if let Some(color) = victim {
            let enemy = self.state.army(army).and_then(|a| a.owner).map_or("somebody", color_name);
            let how = match approach {
                Approach::Charm => "charms away",
                Approach::Diplomacy => "buys away",
            };
            self.neutral_news.push((color, format!("a hero of {enemy} {how} your {who}")));
        }
        self.armies_changed(from);
        if joined.nobody_left {
            self.check_standing();
        }
    }

    /// Armies have got or lost members without a battle, perhaps the last of `loser`.
    fn armies_changed(&mut self, loser: ArmyId) {
        if self.state.army(loser).is_none() {
            self.figures.remove(&loser);
        }
        self.figures_stale = true;
    }

    /// `assault`: the attacker has only come too near to the defender, who wanted the battle.
    /// `quick`: nobody wants to see it.
    fn start_battle(&mut self, res: &Resources, attacker: ArmyId, defender: ArmyId, assault: Option<Assault>, quick: bool) {
        // who wanted it, and who has to take it
        let (assailant, victim) = if assault.is_some() { (defender, attacker) } else { (attacker, defender) };
        // a person whose army is fallen upon in their own turn wants to know by whom
        let fallen_upon = self.computer.is_none() && !self.is_human_army(assailant) && self.is_human_army(victim);
        let (ours, other) = if fallen_upon { (victim, assailant) } else { (assailant, victim) };
        let enemy = self.state.army(other).map(|a| describe(&a.army)).unwrap_or_default();
        self.agreed_attack = None;
        let guarded = self.state.army(defender).and_then(|a| a.garrison_of);
        let owner = self.state.army(assailant).and_then(|a| a.owner);
        let computer_against_person = owner.filter(|_| !fallen_upon && !self.is_human_army(assailant) && self.is_human_army(victim));
        let (state, tables, rng) = (&self.state, &self.tables, &mut self.rng);
        let battle = self
            .battle_data
            .with_files(res, |files| MapBattle::begin(state, attacker, defender, tables, files, rng));
        let battle = match battle {
            Ok(battle) => battle,
            Err(e) => {
                self.computer_rests(attacker);
                self.goes_home(assault);
                self.message = format!("battle error: {e}");
                return;
            }
        };
        if self.hears_of(attacker, defender) {
            self.message = if fallen_upon { format!("{enemy} attack!") } else { format!("fighting {enemy}...") };
        }
        let neutral_against = self.state.army(victim).and_then(|a| a.owner).filter(|_| self.neutrals.is_some() && fallen_upon);
        self.battle = Some(Fight { battle, attacker, assailant, assault, enemy, computer_against_person, neutral_against, ours, guarded, screen: None, waits_for_consent: false });
        if !quick {
            self.open_battle_screen(res);
        }
    }

    /// The enemy that came to attack somebody goes back to its place, if it still can.
    fn goes_home(&mut self, assault: Option<Assault>) {
        let Some(assault) = assault else { return };
        let way = zone_attack::go_home(&mut self.state, &assault, &self.tables.creatures);
        if !way.is_empty() {
            self.show_steps(assault.enemy, way.into_iter().map(view_pos).collect());
        }
    }

    /// Whether the person at the screen knows of a battle: they are in it, or see it.
    fn hears_of(&self, attacker: ArmyId, defender: ArmyId) -> bool {
        let own = |id| self.is_human_army(id) && !self.hides_neutrals();
        own(attacker) || own(defender) || self.sees_army(attacker) || self.sees_army(defender)
    }

    /// Show the battle if a person plays in it.
    fn open_battle_screen(&mut self, res: &Resources) {
        let Some(fight) = &self.battle else { return };
        let sides = [(Side::Attacker, fight.battle.attacker), (Side::Defender, fight.battle.defender)];
        let by_hand: Vec<Side> = sides.into_iter().filter(|&(_, id)| self.is_human_army(id)).map(|(side, _)| side).collect();
        if self.battle_settings.auto || by_hand.is_empty() {
            return;
        }
        let places = self.places_of(fight);
        // The computer's surrender is for the player to take or leave. Two players at one
        // screen aren't asked about each other's, as in the game.
        let answers = [Side::Attacker, Side::Defender].map(|side| by_hand == [side]);
        let screen = BattleScreen::new(res, &self.battle_data, &fight.battle, by_hand, self.battle_settings, places, &self.tables.spells);
        let Some(fight) = &mut self.battle else { return };
        fight.waits_for_consent = false;
        match screen {
            Ok(screen) => {
                fight.battle.answers = answers;
                fight.screen = Some(screen);
            }
            Err(e) => {
                log::error!("cannot show the battle: {e}");
                // a script has nobody to ask
                fight.waits_for_consent = !self.battle_settings.unattended;
                self.message = format!("cannot show the battle: {e}. Y: let the computer play it, R: try again");
            }
        }
    }

    fn places_of(&self, fight: &Fight) -> Places {
        let refuges = fight.battle.ways_out.map(|way| {
            let refuge = way.retreat.or(way.surrender).ok();
            refuge.map_or(String::new(), |refuge| self.town_name(refuge.town))
        });
        let mine = fight.guarded.and_then(|id| self.state.object(id)).and_then(|o| match o.content {
            Content::Mine { material } => Some(material),
            _ => None,
        });
        let color = |id| self.state.army(id).and_then(|a| a.owner).map_or("gray", color_name);
        Places { colors: [fight.battle.attacker, fight.battle.defender].map(color), refuges, mine }
    }

    fn town_name(&self, id: ObjectId) -> String {
        match self.state.object(id).map(|o| &o.content) {
            Some(Content::Town(town)) => town_name(town).to_string(),
            _ => String::new(),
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

    fn is_own_army(&self, id: ArmyId) -> bool {
        self.state.army(id).is_some_and(|a| a.owner == Some(self.color()))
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

    pub fn draw_battle(&mut self, res: &Resources, ui: &mut Ui, fonts: &Fonts) {
        if let Some(Fight { battle, screen: Some(screen), .. }) = &mut self.battle {
            screen.draw(res, ui, fonts, battle);
        } else {
            show_mouse(true); // no screen, no pictures of the mouse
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
        let sides = (fight.battle.attacker, fight.battle.defender);
        let heard = self.hears_of(sides.0, sides.1);
        let Some(fight) = &mut self.battle else { return };
        let done = match &mut fight.screen {
            Some(screen) => screen.update(res, &mut fight.battle, dt),
            None => fight.battle.play_turn().or_else(|e| fight.battle.defend_after(e)).map(|_| fight.battle.is_over()),
        };
        let aftermath = match done {
            Ok(false) => return,
            Ok(true) => fight.battle.finish(&mut self.state, &self.tables),
            Err(e) => Err(e),
        };
        let rounds = fight.battle.battle.turns().round;
        let Some(fight) = self.battle.take() else { return };
        let after = match aftermath {
            Ok(after) => after,
            // the armies stay on the map as they were before the battle
            Err(e) => {
                self.computer_rests(fight.attacker);
                self.goes_home(fight.assault);
                self.message = format!("battle error: {e}");
                return;
            }
        };
        for id in &after.removed {
            self.figures.remove(id);
        }
        // the winner's leader may have died
        if let Some(id) = after.winner {
            if self.state.army(id).is_some_and(|a| a.garrison_of.is_none() && a.at.level == self.level) {
                self.rebuild_figure(id, actors, looks);
            }
        }
        if let Some((id, _)) = after.escaped {
            self.figures.remove(&id);
            if self.state.army(id).is_some_and(|a| a.at.level == self.level) {
                self.rebuild_figure(id, actors, looks);
            }
        }
        self.goes_home(fight.assault);
        let enemy = &fight.enemy;
        let [attackers, defenders] = after.losses.map(|side| side.iter().sum::<i32>());
        let (lost, killed) = if fight.ours == fight.attacker { (attackers, defenders) } else { (defenders, attackers) };
        let mut numbers = format!("in {rounds} rounds: killed {killed}, lost {lost}");
        if let Some((_, escape)) = after.escaped {
            let town = self.town_name(escape.refuge.town);
            numbers += &match escape.how {
                Leaving::Retreat => format!("; the loser retreated to {town}"),
                Leaving::Surrender => format!("; the loser paid {} gold and went to {town}", escape.price),
            };
        }
        let result = match after.winner {
            Some(id) if id == fight.ours => format!("won against {enemy} {numbers}{}", rewards(&after)),
            Some(_) => format!("lost against {enemy} {numbers}"),
            None => format!("nobody is left after fighting {enemy} {numbers}"),
        };
        if let Some(color) = fight.neutral_against {
            self.neutral_news.push((color, format!("neutral armies attacked: {result}")));
        }
        if heard {
            self.message = result;
        } else {
            log::debug!("unseen: {result}");
        }
        if let Some(color) = fight.computer_against_person {
            self.message = match after.winner {
                Some(id) if id == fight.assailant => format!("{} has beaten {enemy} {numbers}", color_name(color)),
                Some(_) => format!("{} attacked {enemy} and lost {numbers}", color_name(color)),
                None => format!("nobody is left after {} attacked {enemy} {numbers}", color_name(color)),
            };
            self.news.push(self.message.clone());
        }
        if self.selected.is_some_and(|id| after.removed.contains(&id)) {
            self.selected = None;
            self.select_next();
        }
        self.check_standing();
        if let Some(object) = fight.guarded.filter(|_| after.winner == Some(fight.attacker)) {
            self.pending_visit = Some((fight.attacker, object));
        }
        if after.new_army.is_some() {
            self.figures_stale = true;
        }
        // a necromancer's army was full; whoever doesn't see the battle isn't asked
        if let Some(winner) = after.winner.filter(|&id| heard && self.is_human_army(id) && !self.is_over()) {
            self.choose_who_stays(winner, after.new_army, after.homeless.as_slice());
        }
    }

    /// The person whose turn it is ends it.
    pub fn end_turn(&mut self) {
        if self.busy() || self.is_over() {
            return;
        }
        self.window = None;
        self.aiming = None;
        self.news.clear();
        self.pass_turn();
    }

    /// The turn goes to the next player, after the last one of the day to the neutral armies.
    fn pass_turn(&mut self) {
        self.route = None;
        self.computer = None;
        self.message.clear();
        if turns::is_last_of_day(&self.state) && !self.is_over() {
            self.neutrals = Some(NeutralTurn::begin(&self.state));
            self.selected = None;
            self.message = "the neutral armies move...".into();
        } else {
            self.finish_turn();
        }
    }

    fn finish_turn(&mut self) {
        self.message.clear();
        let events = turns::end_turn(&mut self.state, &self.tables, &mut self.rng);
        self.tell_turn(events);
        if self.is_over() {
            self.message = self.news.join("; ");
        }
        self.begin_turn();
        // people who play against each other don't see each other's map; a script has no eyes
        let next_person = self.is_human_turn() && !self.is_over() && !self.battle_settings.unattended;
        self.changing_seats = next_person && self.eyes.fog && eyes::people_are_rivals(&self.state);
        // neutral stacks have grown, armies of towns changed
        self.figures_stale = true;
    }

    /// Keep what the change of turns brought for the people it concerns.
    fn tell_turn(&mut self, events: Vec<TurnEvent>) {
        for event in events {
            match event {
                TurnEvent::Standing(event) => {
                    self.tell_standing(event);
                    self.news.push(std::mem::take(&mut self.message));
                }
                TurnEvent::Revived { army, .. } if self.is_human_army(army) => {
                    let owner = self.state.army(army).and_then(|a| a.owner);
                    self.news.push(format!("a dead hero of {} is alive again", owner.map_or("nobody", color_name)));
                }
                // only the one who gets it may know
                TurnEvent::Given { player, gift } if self.state.players[player].human => {
                    let color = self.state.players[player].color;
                    self.neutral_news.push((color, gift_line(&gift)));
                }
                _ => {}
            }
        }
    }

    /// The current player begins to move, or goes on after loading.
    fn begin_turn(&mut self) {
        self.selected = None;
        self.computer = (!self.is_human_turn() && !self.is_over()).then(MapAi::new);
        self.select_next();
        if self.is_over() {
            return;
        }
        self.turn_began = self.computer.is_none();
        self.message = if self.computer.is_some() {
            format!("day {}, {} moves...", self.state.day, color_name(self.color()))
        } else {
            let turn = format!("day {}, {} to move", self.state.day, color_name(self.color()));
            // what happened to somebody else is for them alone
            let mine = self.neutral_news.extract_if(.., |(color, _)| *color == self.state.players[self.state.current_player].color);
            let mine: Vec<String> = mine.map(|(_, news)| news).collect();
            std::iter::once(turn).chain(self.news.iter().cloned()).chain(mine).collect::<Vec<_>>().join("; ")
        };
    }

    /// Let everything be heard that goes on now. Called every frame, after [`Self::update`].
    /// `middle` is the tile in the middle of the screen.
    pub fn play_sounds(&mut self, middle: Pos, audio: &mut Audio) {
        if let Some(Fight { battle, screen: Some(screen), .. }) = &mut self.battle {
            screen.play_sounds(battle, audio);
        }
        // the figure is still on its way when the army in the state has arrived
        let ground = self.selected_figure().map(|f| state_pos(self.level, f.tile)).and_then(|at| self.state.map.tile(at));
        let walker = self.figures.iter().find(|(&id, figure)| figure.is_moving() && self.sees_figure(id, figure)).and_then(|(&id, figure)| {
            let (cols, rows) = ((figure.tile.col - middle.col) as f32, (figure.tile.row - middle.row) as f32);
            let army = self.state.army(id)?;
            // whoever has just stepped onto a ship has walked there
            let at_sea = army.ship.is_some() && !self.figures_stale;
            Some(Walker { id, army: &army.army, at_sea, distance: cols.hypot(rows) })
        });
        let scene = Scene {
            in_battle: self.in_battle(),
            others_move: self.others_move(),
            window: self.window.and_then(|window| WindowSound::of(window, &self.state)),
            terrain: ground.map(|tile| tile.terrain),
            walker,
        };
        self.sounds.update(&scene, std::mem::take(&mut self.heard), audio);
    }

    /// What a click on `p` would do.
    pub fn hover(&self, p: Pos) -> Hover {
        if self.is_aiming() {
            return if self.may_hit(p) { Hover::Cast } else { Hover::Blocked };
        }
        let at = state_pos(self.level, p);
        let Some(army) = self.selected.and_then(|id| self.state.army(id)) else {
            return Hover::Blocked;
        };
        if !self.eyes.explored(at) {
            return Hover::Blocked;
        }
        let at = self.target_meant(army.id, at);
        let there = self.state.army_at(at).filter(|a| self.eyes.see(&self.state, a, at));
        if there.is_some_and(|a| a.owner == army.owner) {
            return Hover::OwnArmy;
        }
        if there.is_none() {
            if let Some(object) = movement::enterable_at(&self.state, at) {
                if !movement::has_door_for(&self.state, army, object) {
                    return Hover::Blocked;
                }
                let guarded = movement::hostile_garrison(&self.state, object.id, army.owner).is_some();
                return if guarded { Hover::Attack } else { Hover::Enter };
            }
        }
        match movement::obstacle(&self.state, army, at) {
            Obstacle::None => Hover::Walk,
            // that somebody hides there must not show
            Obstacle::Enemy(_) if there.is_none() => Hover::Walk,
            Obstacle::Enemy(_) => Hover::Attack,
            Obstacle::Ship | Obstacle::Shore => Hover::Embark,
            Obstacle::Impassable | Obstacle::Friend(_) => Hover::Blocked,
        }
    }

    /// Who or what is on `p`, for the status line.
    pub fn what_is_at(&self, p: Pos) -> Option<String> {
        let at = state_pos(self.level, p);
        let owner = |color: Option<h4_state::Color>| color.map_or("neutral", color_name);
        if !self.eyes.explored(at) {
            return self.state.map.tile(at).filter(|t| t.inside).map(|_| "unknown land".into());
        }
        if let Some(a) = self.state.army_at(at).filter(|a| self.eyes.see(&self.state, a, at)) {
            let aboard = if a.ship.is_some() { " on a ship" } else { "" };
            return Some(format!("{}: {}{aboard}", owner(a.owner), describe(&a.army)));
        }
        if let Some(ship) = self.state.ship_at(at).filter(|_| self.eyes.visible(at)) {
            return Some(format!("{}: an empty ship", owner(ship.owner)));
        }
        let o = movement::enterable_at(&self.state, at)?;
        // guards can be counted only while somebody looks
        let guards = match self.state.garrison(o.id).filter(|g| self.eyes.visible(at) || self.sees_army(g.id)) {
            Some(g) => format!(", guarded by {}", describe(&g.army)),
            None => String::new(),
        };
        Some(match o.content {
            Content::Town(_)
            | Content::Mine { .. }
            | Content::Dwelling { .. }
            | Content::Weekly { .. }
            | Content::Shipyard
            | Content::Lighthouse => {
                format!("{} ({}{guards})", object_name(o), owner(o.owner))
            }
            _ => object_name(o),
        })
    }

    /// The day, whose turn it is, and the selected army with its movement.
    pub fn status(&self) -> String {
        let s = &self.state;
        let mut line = format!("day {} (week {}, month {})   {}", s.day, s.week(), s.month(), color_name(self.color()));
        let selected = self.selected.filter(|_| !self.changing_seats);
        if let Some(a) = selected.and_then(|id| s.army(id)) {
            let left = movement::movement_left(a, &self.tables.creatures);
            let full = movement::max_movement(a, &self.tables.creatures);
            line += &format!("   {}   move {left}/{full}", describe(&a.army));
        }
        line
    }
}

/// An event of the map in one line: what it says and what it gives.
fn gift_line(gift: &timed_events::Gift) -> String {
    let amounts = gift.resources.iter().zip(MATERIALS).filter(|(&amount, _)| amount != 0);
    let amounts: Vec<String> = amounts.map(|(amount, material)| format!("{amount:+} {material}")).collect();
    let message = gift.message.split_whitespace().collect::<Vec<_>>().join(" ");
    [message, amounts.join(", ")].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(": ")
}

/// Words for [`h4_state::Resources`], in their order.
const MATERIALS: [&str; 7] = ["gold", "wood", "ore", "crystal", "sulfur", "mercury", "gems"];

/// What everybody in an army got, and for how long.
fn bonus_text(gifts: &[(Boost, i32)], days: Option<u32>) -> String {
    let word = |boost| match boost {
        Boost::Luck => "luck",
        Boost::Morale => "morale",
        Boost::Movement => "movement",
        Boost::NativeLand(_) => "",
    };
    let gift = |&(boost, amount): &(Boost, i32)| match boost {
        Boost::NativeLand(terrain) => format!("easier ways over {}", GROUNDS.get(usize::from(terrain)).unwrap_or(&"?")),
        _ => format!("+{amount} {}", word(boost)),
    };
    let gifts: Vec<String> = gifts.iter().map(gift).collect();
    let time = match days {
        None => "until the next battle".into(),
        Some(1) => "today".into(),
        Some(days) => format!("for {days} days"),
    };
    format!("{} {time}", gifts.join(" and "))
}

/// What was taken out of the sea, for the line over the map.
fn find_text(find: &SeaFind) -> String {
    let artifact = |id: usize| artifacts::KEYWORDS.get(id).copied().unwrap_or("?");
    match find {
        SeaFind::Flotsam { gold: 0, wood } => format!("+{wood} {}", MATERIALS[1]),
        SeaFind::Flotsam { gold, wood } => format!("+{gold} {}, +{wood} {}", MATERIALS[0], MATERIALS[1]),
        SeaFind::GoldChest { gold } => format!("+{gold} {}", MATERIALS[0]),
        SeaFind::ArtifactChest { artifact: id } | SeaFind::Survivor { artifact: id } => format!("found: {}", artifact(*id)),
        SeaFind::Bottle { .. } => "a message in a bottle".into(),
    }
}

/// What an object is, in a word or two. The game's own names are in its table of
/// adventure objects, which isn't read yet.
fn object_name(o: &h4_state::map::MapObject) -> String {
    match &o.content {
        Content::Plain => o.type_name.replace('_', " "),
        Content::Passage { .. } => passage_name(o),
        // the end of the model's name: `power ups.Fountain of Fortune`
        Content::Bonus(_)
        | Content::HeroFountain { .. }
        | Content::Academy(_)
        | Content::KnowledgeTree { .. }
        | Content::ManaWell { .. }
        | Content::ManaVortex { .. } => {
            o.model.rsplit('.').next().unwrap_or("fountain").to_lowercase()
        }
        Content::Town(t) if t.name.is_empty() => "town".into(),
        Content::Town(t) => format!("town {}", t.name),
        Content::Mine { material } => format!("{} mine", MATERIALS[*material]),
        Content::Weekly { source: Some(material), .. } => format!("weekly {}", MATERIALS[*material]),
        Content::Weekly { source: None, .. } => "windmill".into(),
        Content::Dwelling { creature, stock } => {
            let there = stock / objects::STOCK_UNIT;
            format!("dwelling: {} {there}", KEYWORDS.get(*creature).unwrap_or(&"?"))
        }
        Content::Pile { material, amount } => format!("{amount} {}", MATERIALS[*material]),
        Content::Shipyard => "shipyard".into(),
        Content::Lighthouse => "lighthouse".into(),
        Content::Campfire { .. } => "campfire".into(),
        Content::Chest { .. } => "treasure chest".into(),
        Content::Wagon { .. } => "medicine wagon".into(),
        // what is in it is a secret until somebody takes it
        Content::SeaFind(SeaFind::Flotsam { .. }) => "flotsam".into(),
        Content::SeaFind(SeaFind::GoldChest { .. } | SeaFind::ArtifactChest { .. }) => "sea chest".into(),
        Content::SeaFind(SeaFind::Survivor { .. }) => "shipwreck survivor".into(),
        Content::SeaFind(SeaFind::Bottle { .. }) => "floating bottle".into(),
        Content::Gem(gem) => format!("gem, {}", gem_effect(*gem)),
        // the end of the model's name: `creature bank.Bandit Camp`
        Content::Bank(_) => o.model.rsplit('.').next().unwrap_or("creature bank").to_lowercase(),
        Content::Teacher { .. } => "altar of knowledge".into(),
        // the end of the model's name: `Shroud Removers.Redwood Tree`
        Content::Lookout(h4_state::map::Lookout::Tower) => o.model.rsplit('.').next().unwrap_or("tower").to_lowercase(),
        Content::Lookout(h4_state::map::Lookout::Cartographer) => "cartographer".into(),
        Content::Lookout(h4_state::map::Lookout::Hut { color }) => format!("{} hut of the magi", vision::MAGI_COLORS.get(*color).unwrap_or(&"")),
        Content::Eye { color } => format!("{} eye of the magi", vision::MAGI_COLORS.get(*color).unwrap_or(&"")),
        // which spell it is only its visitors know
        Content::Shrine { .. } => "shrine of magic".into(),
        Content::School { .. } if o.model.ends_with("Library") => "library".into(),
        Content::School { .. } => "veterans' guild".into(),
        Content::Artifact { artifact } => (*artifacts::KEYWORDS.get(*artifact).unwrap_or(&"artifact")).into(),
    }
}

/// The hero in a slot of an army, if one is there.
fn hero_in(state: &mut GameState, army: ArmyId, slot: usize) -> Option<&mut Hero> {
    match state.army_mut(army)?.army.slots.get_mut(slot)? {
        Some(Slot::Hero(hero)) => Some(hero),
        _ => None,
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
    for artifact in &after.loot {
        text += &format!(", took {}", artifacts::KEYWORDS.get(*artifact).unwrap_or(&"?"));
    }
    text
}
