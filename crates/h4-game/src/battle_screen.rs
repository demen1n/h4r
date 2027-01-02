//! The battle on screen: the player gives orders to their units, the computer
//! (`h4_rules::combat_ai`, ours, not the game's) moves the others.
//!
//! The battle itself belongs to the rules ([`MapBattle`]); this is only what shows it and
//! turns clicks into its actions. Beside the field is the game's panel ([`BattlePanel`]),
//! after the battle comes its results window ([`ResultsWindow`]). The lines over the field
//! that tell what happened are ours, the game has only cursors and numbers.

use h4_audio::Audio;
use h4_battle_view::files::BattleData;
use h4_battle_view::cursors::Cursors;
use h4_battle_view::orders::{
    action_at, describe, idle_pointer, name, preview, spell_name, turn_news, Aimed, Click, Pointer, Preview,
};
use h4_battle_view::view::{BattleView, Layout, Marks};
use h4_formats::archive::Resources;
use h4_rules::battle::action::{options, perform, Action, ActionReport, Performed, Options};
use h4_rules::battle::area_spells::SpellTarget;
use h4_rules::battle::casting::Aim;
use h4_rules::battle::state::{BattleState, UnitId, UnitKind};
use h4_rules::leaving::{Leaving, Refusal};
use h4_rules::magic::{most_points, SpellInfo};
use h4_rules::battle::Side;
use h4_rules::map_battle::MapBattle;
use h4_ui::{Align, Ink, Screen, Ui};
use macroquad::prelude::*;

use crate::battle_panel::{BattlePanel, PanelButton, PanelState};
use crate::battle_results::ResultsWindow;
use crate::fonts::{Fonts, MARGIN};
use crate::leave_window::{refusal_text, sure_text, LeaveWindow, Places, Question};
use crate::magic_window::{Book, BookClick, Facts, MagicWindow, Paper};
use crate::play::BattleSettings;
use crate::portraits::Portraits;
use crate::texts::Texts;

/// Seconds between one action's end and the computer's next one.
const AI_PAUSE: f32 = 0.3;
/// Lines of the log over the field: usually, and after L.
const SHORT_LOG: usize = 3;
const LONG_LOG: usize = 16;
/// The bookmark of the spells for battles (`magic_window::BOOKMARKS`).
const COMBAT_BOOKMARK: usize = 6;

/// What the player can say during a battle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BattleOrder {
    /// A click on a cell of the field: walk there or attack who stands there.
    Click(Click),
    /// The mouse goes over the field while quicksand is drawn.
    Draw(Click),
    Wait,
    Defend,
    /// Let the computer play for the player too, or take the units back.
    ToggleAuto,
    /// Strike enemies that could be shot, or shoot them again.
    ToggleMelee,
    /// Open the spell book of the unit; close it, or take the chosen spell back.
    ToggleBook,
    /// A page of the open book: the bookmark and the pair of pages.
    TurnBook(usize, usize),
    /// Cast this spell: at once, or where the player clicks next.
    ChooseSpell(u8),
    /// Open the window that asks whether the player's side shall leave the battle so.
    AskToLeave(Leaving),
    /// Yes or no in that window.
    Answer(bool),
    /// Close the screen of a finished battle.
    Leave,
}

pub struct BattleScreen {
    view: BattleView,
    cursors: Cursors,
    panel: BattlePanel,
    results: ResultsWindow,
    portraits: Portraits,
    texts: Texts,
    /// The sides played by a person.
    by_hand: Vec<Side>,
    /// The computer plays for everybody.
    auto: bool,
    settings: BattleSettings,
    /// What the player's unit can do; made when its turn comes, as it takes a path search.
    options: Option<Options>,
    /// The cells it can get to in this turn, shown with the grid.
    reach: Vec<(i32, i32)>,
    /// The player wants this unit to strike although it could shoot. Forgotten at the end
    /// of its turn.
    melee: bool,
    magic: MagicWindow,
    /// All spells, for the book.
    spells: Vec<SpellInfo>,
    /// The bookmark and the pair of pages the book is open at.
    book: Option<(usize, usize)>,
    /// What was clicked in the book. It lies over the field, so it is drawn, and asked,
    /// last in a frame; the order is carried out in the next one.
    from_book: Option<BattleOrder>,
    /// The spell that waits for its target.
    aimed: Option<Aimed>,
    leaving: LeaveWindow,
    places: Places,
    /// Who acted last and what it was, to show in the panel while it is played.
    acting: Option<(UnitId, Option<&'static str>)>,
    /// The player has closed the finished battle.
    left: bool,
    grid: bool,
    long_log: bool,
    log: Vec<String>,
    clock: f32,
    /// Seconds since the last action.
    since_action: f32,
}

impl BattleScreen {
    pub fn new(
        res: &Resources,
        data: &BattleData,
        battle: &MapBattle,
        by_hand: Vec<Side>,
        settings: BattleSettings,
        places: Places,
        spells: &[SpellInfo],
    ) -> Result<BattleScreen, String> {
        Ok(BattleScreen {
            view: BattleView::new(res, data, &battle.battle, battle.scenery.clone(), battle.heights.clone(), &battle.beyond, places.colors)?,
            cursors: Cursors::load(res)?,
            panel: BattlePanel::load(res)?,
            results: ResultsWindow::load(res)?,
            portraits: Portraits::default(),
            texts: Texts::load(res)?,
            by_hand,
            auto: false,
            settings,
            options: None,
            reach: Vec::new(),
            melee: false,
            magic: MagicWindow::load(res)?,
            spells: spells.to_vec(),
            book: None,
            from_book: None,
            aimed: None,
            leaving: LeaveWindow::load(res)?,
            places,
            acting: None,
            left: false,
            grid: settings.grid,
            long_log: false,
            log: Vec::new(),
            clock: 0.,
            since_action: 0.,
        })
    }

    pub fn play_sounds(&mut self, battle: &MapBattle, audio: &mut Audio) {
        self.view.play_sounds(&battle.battle, audio);
    }

    /// The battle stands still until the player says something.
    pub fn waits_for_order(&self) -> bool {
        self.options.is_some() || self.leaving.is_open()
    }

    pub fn has_grid(&self) -> bool {
        self.grid
    }

    /// No action is being played.
    pub fn is_still(&self) -> bool {
        !self.view.is_playing()
    }

    /// Go on by `dt` seconds: start the next turn, let the computer act if it's its turn.
    /// Returns whether the screen can be closed. An error means the battle can't go on.
    pub fn update(&mut self, res: &Resources, battle: &mut MapBattle, dt: f32) -> Result<bool, String> {
        self.clock += dt;
        if self.view.is_playing() {
            // the animations are timed for the usual speed
            let speed = self.settings.speed as f32 / h4_battle_view::playback::SPEED as f32;
            self.view.update(res, &battle.battle, dt * speed);
            return Ok(false);
        }
        self.since_action += dt;
        if let Some(side) = battle.offer() {
            if self.auto && self.settings.unattended {
                self.answer(battle, true); // nobody is there to ask
            } else if !self.leaving.is_open() {
                let price = battle.price(side).to_string();
                let values = [("town_name", self.places.refuges[place_of(side)].as_str()), ("surrender_cost", &price)];
                let text = self.texts.fill("request_surrender.misc", &values);
                self.leaving.show(Question::Mercy, text);
            }
            return Ok(false);
        }
        let seen = battle.battle.events().len();
        let turn = battle.begin_turn()?;
        let news = turn_news(&battle.battle, &battle.battle.events()[seen..]);
        if !news.is_empty() {
            news.into_iter().for_each(|line| self.say(line));
            // The turn itself waits until this has been seen.
            self.view.play_turn_start(&battle.battle.events()[seen..]);
            return Ok(false);
        }
        let Some(unit) = turn else { return Ok(self.left || self.settings.unattended && !self.settings.show_results) };
        if self.options.is_some() {
            return Ok(false);
        }
        let mover = battle.battle.unit(unit).ok_or("unknown battle unit")?;
        // The berserk take no orders.
        if self.by_hand.contains(&mover.controller()) && !mover.acts_by_itself() && !self.auto {
            let options = options(&battle.battle)?;
            self.reach = options.reach(&battle.battle);
            self.options = Some(options);
            self.melee = false;
        } else if self.auto || self.settings.unattended || self.since_action > AI_PAUSE {
            let who = name(&battle.battle, unit);
            if let Some(report) = battle.play_turn().or_else(|e| battle.defend_after(e))? {
                self.show(battle, unit, &who, &report);
            } else {
                self.tell_escape(battle);
            }
        }
        Ok(false)
    }

    /// Carry out what the player said. Orders for a unit are ignored while the computer
    /// moves; one that can't be done leaves the turn to the player.
    pub fn order(&mut self, battle: &mut MapBattle, order: BattleOrder) {
        let options = match order {
            BattleOrder::Leave => {
                self.left = battle.is_over();
                return;
            }
            BattleOrder::AskToLeave(how) => {
                self.ask_to_leave(battle, how);
                return;
            }
            BattleOrder::Answer(yes) => {
                self.answer(battle, yes);
                return;
            }
            // the window must be answered first
            _ if self.leaving.is_open() => return,
            BattleOrder::ToggleAuto => {
                self.auto = !self.auto;
                self.options = None;
                self.forget_spell();
                return;
            }
            BattleOrder::ToggleMelee => {
                self.melee = !self.melee;
                return;
            }
            BattleOrder::ToggleBook => {
                let open = self.book.is_none() && self.aimed.is_none() && self.options.is_some();
                self.forget_spell();
                self.book = open.then_some((COMBAT_BOOKMARK, 0));
                return;
            }
            BattleOrder::TurnBook(bookmark, page) => {
                self.book = self.book.map(|_| (bookmark, page));
                return;
            }
            _ => match self.options.take() {
                Some(options) => options,
                None => return,
            },
        };
        let who = name(&battle.battle, options.unit);
        let action = match order {
            BattleOrder::ChooseSpell(spell) => match options.spells.iter().find(|s| s.spell == spell) {
                Some(option) if matches!(option.aim, Aim::All | Aim::Caster) => {
                    Ok(Action::Cast { spell, target: SpellTarget::Nobody })
                }
                Some(option) => {
                    self.forget_spell();
                    self.aimed = Some(Aimed::new(option.clone()));
                    self.options = Some(options); // now it needs a target
                    return;
                }
                None => Err(format!("{} can't be cast now", spell_name(spell))),
            },
            BattleOrder::Click(click) => match &mut self.aimed {
                Some(aimed) => match aimed.click(&battle.battle, &options, click) {
                    Ok(None) => {
                        self.options = Some(options); // the spell needs another click
                        return;
                    }
                    Ok(Some(action)) => Ok(action),
                    Err(e) => Err(e),
                },
                None => action_at(&battle.battle, &options, click),
            },
            BattleOrder::Draw(click) => match self.aimed.as_mut().and_then(|a| a.draw(&battle.battle, click)) {
                Some(action) => Ok(action),
                None => {
                    self.options = Some(options); // there is sand left
                    return;
                }
            },
            BattleOrder::Wait => Ok(Action::Wait),
            _ => Ok(Action::Defend),
        };
        match action.and_then(|action| perform(&mut battle.battle, &options, action)) {
            Ok(report) => {
                self.forget_spell();
                self.show(battle, options.unit, &who, &report);
            }
            Err(e) => {
                self.say(format!("{who}: {e}"));
                self.options = Some(options); // still this unit's turn
            }
        }
    }

    /// The player wants the side of the unit in turn to leave: ask whether it is meant so, or
    /// tell why it can't be done.
    fn ask_to_leave(&mut self, battle: &MapBattle, how: Leaving) {
        let Some(unit) = self.options.as_ref().and_then(|o| battle.battle.unit(o.unit)) else { return };
        self.forget_spell();
        let side = unit.controller();
        match battle.way_out(side, how) {
            Ok(escape) => {
                let text = sure_text(&self.texts, &escape, &self.places.refuges[place_of(side)]);
                self.leaving.show(Question::Sure(how), text);
            }
            Err(refusal) => {
                let hero = match refusal {
                    Refusal::Shackled { side, slot, .. } => battle.battle.units().iter().find(|u| u.side == side && u.slot == Some(slot)),
                    _ => None,
                };
                let hero = hero.map_or(String::new(), |u| name(&battle.battle, u.id));
                let text = refusal_text(&self.texts, how, refusal, &self.places, &hero);
                self.leaving.show(Question::Refused, text);
            }
        }
    }

    fn answer(&mut self, battle: &mut MapBattle, yes: bool) {
        match self.leaving.close() {
            Some(Question::Sure(how)) if yes => {
                let unit = self.options.as_ref().and_then(|o| battle.battle.unit(o.unit));
                let Some(side) = unit.map(|u| u.controller()) else { return };
                // It could be done when the player was asked, and nothing has happened since.
                if battle.leave(side, how).is_ok() {
                    self.options = None;
                }
            }
            // `None`: a script's battle goes on without showing the question
            Some(Question::Mercy) | None => battle.answer(yes),
            Some(Question::Sure(_) | Question::Refused) => return,
        }
        self.tell_escape(battle);
    }

    fn tell_escape(&mut self, battle: &MapBattle) {
        let Some(result) = battle.result() else { return };
        if let (Some(winner), Some(escape)) = (result.winner, result.escape) {
            let who = match winner.other() {
                Side::Attacker => "the attacker",
                Side::Defender => "the defender",
            };
            self.say(match escape.how {
                Leaving::Retreat => format!("{who} retreats"),
                Leaving::Surrender => format!("{who} surrenders for {} gold", escape.price),
            });
        }
    }

    /// Close the book and take back the spell chosen in it.
    fn forget_spell(&mut self) {
        (self.book, self.aimed) = (None, None);
    }

    /// Tell what an action did and start playing it.
    fn show(&mut self, battle: &MapBattle, unit: UnitId, who: &str, done: &Performed) {
        self.acting = Some((unit, action_text(&done.report)));
        self.say(format!("{who} {}", describe(&battle.battle, done)));
        self.since_action = 0.;
        self.view.play(done);
        if self.settings.unattended {
            self.view.skip(&battle.battle);
        }
    }

    fn say(&mut self, line: String) {
        log::info!("{line}");
        self.log.push(line);
    }

    fn panel_state(&self, battle: &BattleState) -> PanelState {
        let options = self.options.as_ref();
        PanelState {
            can_order: options.is_some(),
            can_wait: options.is_some_and(|o| o.can_wait),
            can_choose: options.is_some_and(|o| !o.shots.is_empty()),
            // a unit that has nobody to shoot can only strike
            melee: self.melee || options.is_some_and(|o| o.shots.is_empty()),
            has_book: options.is_some_and(|o| !battle.known_spells(o.unit).is_empty()),
            aiming: self.aimed.is_some(),
            auto: self.auto,
        }
    }

    /// The order the mouse or the keyboard gives in this frame.
    pub fn read_input(&mut self, ui: &mut Ui, battle: &MapBattle) -> Option<BattleOrder> {
        let playing = self.view.is_playing();
        if battle.is_over() && !playing {
            return self.results.input(ui).then_some(BattleOrder::Leave);
        }
        if self.leaving.is_open() {
            return self.leaving.input(ui).map(BattleOrder::Answer);
        }
        if self.book.is_some() {
            // nothing below the book is touched
            let close = is_key_pressed(KeyCode::C) || is_key_pressed(KeyCode::Escape);
            return self.from_book.take().or(close.then_some(BattleOrder::ToggleBook));
        }
        let state = self.panel_state(&battle.battle);
        let button = self.panel.input(ui, &state);
        if is_key_pressed(KeyCode::G) {
            self.grid = !self.grid;
        }
        if is_key_pressed(KeyCode::L) {
            self.long_log = !self.long_log;
        }
        let clicked = is_mouse_button_pressed(MouseButton::Left) && ui.pointer_is_free();
        let space = is_key_pressed(KeyCode::Space) && ui.keys_are_free();
        if playing && (clicked || space) {
            self.view.skip(&battle.battle);
            return None;
        }
        // the keys the game has for the same (`*.hot_keys` in its texts)
        let take_back = self.aimed.is_some() && (is_key_pressed(KeyCode::Escape) || is_mouse_button_pressed(MouseButton::Right));
        if button == Some(PanelButton::CastSpell) || state.has_book && is_key_pressed(KeyCode::C) || take_back {
            Some(BattleOrder::ToggleBook)
        } else if button == Some(PanelButton::Auto) || is_key_pressed(KeyCode::A) {
            Some(BattleOrder::ToggleAuto)
        } else if button == Some(PanelButton::Wait) || is_key_pressed(KeyCode::W) {
            Some(BattleOrder::Wait)
        } else if button == Some(PanelButton::Defend) || is_key_pressed(KeyCode::D) {
            Some(BattleOrder::Defend)
        } else if button == Some(PanelButton::Retreat) || is_key_pressed(KeyCode::R) {
            Some(BattleOrder::AskToLeave(Leaving::Retreat))
        } else if button == Some(PanelButton::Surrender) || is_key_pressed(KeyCode::S) {
            Some(BattleOrder::AskToLeave(Leaving::Surrender))
        } else if button == Some(PanelButton::Attack) {
            Some(BattleOrder::ToggleMelee)
        } else if clicked {
            self.click_under_mouse(ui, &battle.battle).map(BattleOrder::Click)
        } else if self.aimed.as_ref().is_some_and(Aimed::is_drawing) && mouse_delta_position() != Vec2::ZERO {
            self.click_under_mouse(ui, &battle.battle).map(BattleOrder::Draw)
        } else {
            None
        }
    }

    /// Uses the pointer as [`Self::read_input`] left it in this frame.
    pub fn draw(&mut self, res: &Resources, ui: &mut Ui, fonts: &Fonts, battle: &MapBattle) {
        let screen = &ui.screen.clone();
        let state = &battle.battle;
        let layout = self.layout(screen);
        let click = self.click_under_mouse(ui, state).filter(|_| self.book.is_none() && !self.leaving.is_open());
        let under_mouse = self.options.as_ref().and_then(|options| match &self.aimed {
            Some(aimed) => Some(aimed.preview(state, options, click?)),
            None => preview(state, options, click?),
        });
        let place = under_mouse.as_ref().and_then(|p| p.place);
        let playing = self.view.is_playing();
        // while an action is shown the panel and the arrow tell of the one who acts, not of the next one
        let (unit, action) = match self.acting {
            Some((unit, action)) if playing => (Some(unit), action),
            _ => (state.turns().active, None),
        };
        let targets = under_mouse.as_ref().map(|p| p.targets.clone()).unwrap_or_default();
        let stroke = under_mouse.as_ref().map(|p| p.stroke.clone()).unwrap_or_default();
        // only while the player chooses, as in the game (`17bd90`)
        let reach = if self.grid && self.options.is_some() { self.reach.clone() } else { Vec::new() };
        let marks = Marks { active: unit, targets, place, stroke, grid: self.grid, reach };
        self.view.draw(res, state, &layout, &marks, self.clock);
        let unit = unit.and_then(|id| state.unit(id));
        let action = action.map(|key| self.texts.get(key));
        let panel = self.panel_state(state);
        self.panel.draw(res, screen, &self.texts, &mut self.portraits, state.spells(), &panel, unit, action);

        // the pictures of effects are there only while no action takes their place
        let effect = unit.filter(|_| action.is_none()).and_then(|unit| self.panel.effect_under_mouse(unit));

        let width = self.panel.field(screen).x - 2. * MARGIN;
        let below_title = 8. + fonts.title.line_height();
        if let Some(hint) = self.panel.hint(&self.texts, &panel) {
            fonts.title.draw(screen, &hint.name, vec2(MARGIN, 6.), Ink::light(WHITE));
            let area = Rect::new(MARGIN, below_title, width, screen.size.y - below_title);
            fonts.text.draw_in(screen, &hint.text, area, Align::Left, Ink::light(WHITE));
        } else if let Some(name) = effect.and_then(|id| self.texts.spell(id)) {
            fonts.title.draw(screen, name, vec2(MARGIN, 6.), Ink::light(WHITE));
        } else {
            fonts.title.draw(screen, &self.headline(battle, under_mouse.as_ref()), vec2(MARGIN, 6.), Ink::light(WHITE));
            let count = if self.long_log { LONG_LOG } else { SHORT_LOG };
            for (i, line) in self.log.iter().rev().take(count).enumerate() {
                let at = vec2(MARGIN, below_title + fonts.text.line_height() * i as f32);
                fonts.text.draw(screen, line, at, Ink::light(LIGHTGRAY));
            }
        }
        if let (Some(result), false) = (battle.result(), playing) {
            let town = result.winner.map_or("", |winner| &self.places.refuges[place_of(winner.other())]);
            self.results.draw(res, screen, &self.texts, &mut self.portraits, state, &result, town, &self.by_hand);
        }
        if let (Some(at), Some(options)) = (self.book, &self.options) {
            self.from_book = self.show_book(at, options, ui, fonts, state);
        }
        self.leaving.draw(screen);
        let pointer = match (under_mouse, click) {
            (Some(preview), _) => preview.pointer,
            // units can be looked at only while the player chooses (`1718f0`)
            (None, Some(click)) if self.options.is_some() => idle_pointer(state, click.cell),
            _ => Pointer::Normal,
        };
        self.cursors.draw(pointer);
    }

    /// The book of the unit whose turn it is. Returns the order a click in it means.
    fn show_book(
        &self,
        (bookmark, page): (usize, usize),
        options: &Options,
        ui: &mut Ui,
        fonts: &Fonts,
        battle: &BattleState,
    ) -> Option<BattleOrder> {
        let unit = battle.unit(options.unit)?;
        let (owner, most) = match &unit.kind {
            UnitKind::Hero { hero, .. } => (hero.name.as_str(), most_points(hero)),
            UnitKind::Creature { stats, .. } => (stats.name.as_str(), stats.spell_points),
        };
        let known = battle.known_spells(unit.id);
        let book = Book { owner, points: (unit.body.spell_points, most), known: &known };
        let facts = |spell: u8| Facts {
            cost: battle.spell_cost(unit.id, spell),
            usable: options.spells.iter().any(|s| s.spell == spell),
            power: battle.spell_power(unit.id, spell),
        };
        let paper = Paper { fonts, spells: &self.spells };
        Some(match self.magic.open_book(&book, (bookmark, page), &facts, &paper, ui)? {
            BookClick::Bookmark(bookmark) => BattleOrder::TurnBook(bookmark, 0),
            BookClick::Page(page) => BattleOrder::TurnBook(bookmark, page),
            BookClick::Spell(spell) => BattleOrder::ChooseSpell(spell),
            BookClick::Close => BattleOrder::ToggleBook,
        })
    }

    fn headline(&self, battle: &MapBattle, under_mouse: Option<&Preview>) -> String {
        let state = &battle.battle;
        if self.view.is_playing() {
            return "Click or Space to skip.".into();
        }
        let Some(active) = state.turns().active else { return String::new() };
        let turn = format!("Round {}: {}", state.turns().round, name(state, active));
        match under_mouse {
            Some(p) => format!("{turn} - {}", p.text),
            None => turn,
        }
    }

    /// What a click would be now. `None` when the mouse is over the panel, not the field.
    fn click_under_mouse(&self, ui: &Ui, battle: &BattleState) -> Option<Click> {
        let shift = is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
        let click = self.view.click_at(battle, &self.layout(&ui.screen), mouse_position().into(), self.melee || shift);
        ui.pointer_is_free().then_some(click)
    }

    /// The field fills the window beside the panel.
    fn layout(&self, screen: &Screen) -> Layout {
        let field = self.panel.field(screen);
        Layout::fit(screen.to_window(Rect::new(0., 0., field.x, field.y)))
    }
}

/// The place of a side in lists of both.
fn place_of(side: Side) -> usize {
    usize::from(side == Side::Defender)
}

/// The key of the game's words for an action; it has none for a mere walk.
fn action_text(report: &ActionReport) -> Option<&'static str> {
    match report {
        ActionReport::Waited => Some("combat_action.wait"),
        ActionReport::Defended => Some("combat_action.defend"),
        ActionReport::Moved(_) => None,
        ActionReport::Struck(_) | ActionReport::Gate(_) => Some("combat_action.melee_attack"),
        ActionReport::Shot(_) => Some("combat_action.ranged_attack"),
        ActionReport::Cast(_) => Some("combat_action.cast_spell"),
    }
}
