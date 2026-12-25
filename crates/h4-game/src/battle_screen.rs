//! The battle on screen: the player gives orders to their units, the computer
//! (`h4_rules::combat_ai`, ours, not the game's) moves the others.
//!
//! The battle itself belongs to the rules ([`MapBattle`]); this is only what shows it and
//! turns clicks into its actions. Beside the field is the game's panel ([`BattlePanel`]),
//! after the battle comes its results window ([`ResultsWindow`]). The lines over the field
//! that tell what happened are ours, the game has only cursors and numbers.

use h4_battle_view::files::BattleData;
use h4_battle_view::cursors::Cursors;
use h4_battle_view::orders::{action_at, describe, idle_pointer, name, preview, turn_news, Click, Pointer, Preview};
use h4_battle_view::view::{BattleView, Layout, Marks};
use h4_formats::archive::Resources;
use h4_rules::battle::action::{options, perform, Action, ActionReport, Options};
use h4_rules::battle::state::{BattleState, UnitId};
use h4_rules::battle::Side;
use h4_rules::map_battle::MapBattle;
use h4_ui::{Align, Ink, Screen, Ui};
use macroquad::prelude::*;

use crate::battle_panel::{BattlePanel, PanelButton, PanelState};
use crate::battle_results::ResultsWindow;
use crate::fonts::{Fonts, MARGIN};
use crate::play::BattleSettings;
use crate::portraits::Portraits;
use crate::texts::Texts;

/// Seconds between one action's end and the computer's next one.
const AI_PAUSE: f32 = 0.3;
/// Lines of the log over the field: usually, and after L.
const SHORT_LOG: usize = 3;
const LONG_LOG: usize = 16;

/// What the player can say during a battle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BattleOrder {
    /// A click on a cell of the field: walk there or attack who stands there.
    Click(Click),
    Wait,
    Defend,
    /// Let the computer play for the player too, or take the units back.
    ToggleAuto,
    /// Strike enemies that could be shot, or shoot them again.
    ToggleMelee,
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
        colors: [&str; 2],
    ) -> Result<BattleScreen, String> {
        Ok(BattleScreen {
            view: BattleView::new(res, data, &battle.battle, battle.scenery.clone(), battle.heights.clone(), colors)?,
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
            acting: None,
            left: false,
            grid: false,
            long_log: false,
            log: Vec::new(),
            clock: 0.,
            since_action: 0.,
        })
    }

    /// The battle stands still until the player says something.
    pub fn waits_for_order(&self) -> bool {
        self.options.is_some()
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
            self.view.update(res, &battle.battle, dt);
            return Ok(false);
        }
        self.since_action += dt;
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
        let side = battle.battle.unit(unit).ok_or("unknown battle unit")?.controller();
        if self.by_hand.contains(&side) && !self.auto {
            let options = options(&battle.battle)?;
            self.reach = options.reach(&battle.battle);
            self.options = Some(options);
            self.melee = false;
        } else if self.auto || self.settings.unattended || self.since_action > AI_PAUSE {
            let who = name(&battle.battle, unit);
            if let Some(report) = battle.play_turn()? {
                self.show(battle, unit, &who, &report);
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
            BattleOrder::ToggleAuto => {
                self.auto = !self.auto;
                self.options = None;
                return;
            }
            BattleOrder::ToggleMelee => {
                self.melee = !self.melee;
                return;
            }
            _ => match self.options.take() {
                Some(options) => options,
                None => return,
            },
        };
        let who = name(&battle.battle, options.unit);
        let action = match order {
            BattleOrder::Click(click) => action_at(&battle.battle, &options, click),
            BattleOrder::Wait => Ok(Action::Wait),
            _ => Ok(Action::Defend),
        };
        match action.and_then(|action| perform(&mut battle.battle, &options, action)) {
            Ok(report) => {
                self.show(battle, options.unit, &who, &report);
            }
            Err(e) => {
                self.say(format!("{who}: {e}"));
                self.options = Some(options); // still this unit's turn
            }
        }
    }

    /// Tell what an action did and start playing it.
    fn show(&mut self, battle: &MapBattle, unit: UnitId, who: &str, report: &ActionReport) {
        self.acting = Some((unit, action_text(report)));
        self.say(format!("{who} {}", describe(report)));
        self.since_action = 0.;
        self.view.play(report);
        if self.settings.unattended {
            self.view.skip(&battle.battle);
        }
    }

    fn say(&mut self, line: String) {
        log::info!("{line}");
        self.log.push(line);
    }

    fn panel_state(&self) -> PanelState {
        let options = self.options.as_ref();
        PanelState {
            can_order: options.is_some(),
            can_wait: options.is_some_and(|o| o.can_wait),
            can_choose: options.is_some_and(|o| !o.shots.is_empty()),
            // a unit that has nobody to shoot can only strike
            melee: self.melee || options.is_some_and(|o| o.shots.is_empty()),
            auto: self.auto,
        }
    }

    /// The order the mouse or the keyboard gives in this frame.
    pub fn read_input(&mut self, ui: &mut Ui, battle: &MapBattle) -> Option<BattleOrder> {
        let playing = self.view.is_playing();
        if battle.is_over() && !playing {
            return self.results.input(ui).then_some(BattleOrder::Leave);
        }
        let state = self.panel_state();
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
        if button == Some(PanelButton::Auto) || is_key_pressed(KeyCode::A) {
            Some(BattleOrder::ToggleAuto)
        } else if button == Some(PanelButton::Wait) || is_key_pressed(KeyCode::W) {
            Some(BattleOrder::Wait)
        } else if button == Some(PanelButton::Defend) || is_key_pressed(KeyCode::D) {
            Some(BattleOrder::Defend)
        } else if button == Some(PanelButton::Attack) {
            Some(BattleOrder::ToggleMelee)
        } else if clicked {
            self.click_under_mouse(ui, &battle.battle).map(BattleOrder::Click)
        } else {
            None
        }
    }

    /// Uses the pointer as [`Self::read_input`] left it in this frame.
    pub fn draw(&mut self, res: &Resources, ui: &Ui, fonts: &Fonts, battle: &MapBattle) {
        let screen = &ui.screen;
        let state = &battle.battle;
        let layout = self.layout(screen);
        let click = self.click_under_mouse(ui, state);
        let under_mouse = self.options.as_ref().and_then(|options| preview(state, options, click?));
        let place = under_mouse.as_ref().and_then(|p| p.place);
        let playing = self.view.is_playing();
        // while an action is shown the panel and the arrow tell of the one who acts, not of the next one
        let (unit, action) = match self.acting {
            Some((unit, action)) if playing => (Some(unit), action),
            _ => (state.turns().active, None),
        };
        let targets = under_mouse.as_ref().map(|p| p.targets.clone()).unwrap_or_default();
        // only while the player chooses, as in the game (`17bd90`)
        let reach = if self.grid && self.options.is_some() { self.reach.clone() } else { Vec::new() };
        let marks = Marks { active: unit, targets, place, grid: self.grid, reach };
        self.view.draw(res, state, &layout, &marks, self.clock);
        let unit = unit.and_then(|id| state.unit(id));
        let action = action.map(|key| self.texts.get(key));
        let panel = self.panel_state();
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
        if let (Some(result), false) = (state.result(), playing) {
            self.results.draw(res, screen, &self.texts, &mut self.portraits, state, result.winner, &self.by_hand);
        }
        let pointer = match (under_mouse, click) {
            (Some(preview), _) => preview.pointer,
            // units can be looked at only while the player chooses (`1718f0`)
            (None, Some(click)) if self.options.is_some() => idle_pointer(state, click.cell),
            _ => Pointer::Normal,
        };
        self.cursors.draw(pointer);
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

/// The key of the game's words for an action; it has none for a mere walk.
fn action_text(report: &ActionReport) -> Option<&'static str> {
    match report {
        ActionReport::Waited => Some("combat_action.wait"),
        ActionReport::Defended => Some("combat_action.defend"),
        ActionReport::Moved(_) => None,
        ActionReport::Struck(_) => Some("combat_action.melee_attack"),
        ActionReport::Shot(_) => Some("combat_action.ranged_attack"),
    }
}
