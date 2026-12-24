//! The battle on screen: the player gives orders to their units, the computer
//! (`h4_rules::combat_ai`, ours, not the game's) moves the others.
//!
//! The battle itself belongs to the rules ([`MapBattle`]); this is only what shows it and
//! turns clicks into its actions. The panel, the log window and the results window of the
//! game are #115; retreat and surrender are #73.

use h4_battle_view::files::BattleData;
use h4_battle_view::orders::{action_at, describe, name, preview, Click, Preview};
use h4_battle_view::view::{BattleView, Layout, Marks};
use h4_formats::archive::Resources;
use h4_rules::battle::action::{options, perform, Action, ActionReport, Options};
use h4_rules::battle::Side;
use h4_rules::map_battle::MapBattle;
use h4_ui::{Align, Ink, Screen, Ui};
use macroquad::prelude::*;

use crate::fonts::{Fonts, BAND, MARGIN};

/// Seconds between one action's end and the computer's next one.
const AI_PAUSE: f32 = 0.3;
/// Room for the text above the field, in interface units.
const TOP: f32 = 118.;
/// The keys below the field: two lines, for narrow windows.
const BOTTOM: f32 = 40.;
const LOG_LINES: usize = 4;

/// What the player can say during a battle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BattleOrder {
    /// A click on a cell of the field: walk there or attack who stands there.
    Click(Click),
    Wait,
    Defend,
    /// Let the computer play for the player too, or take the units back.
    ToggleAuto,
    /// Close the screen of a finished battle.
    Leave,
}

pub struct BattleScreen {
    view: BattleView,
    /// The sides played by a person.
    by_hand: Vec<Side>,
    /// The computer plays for everybody.
    auto: bool,
    /// Nobody is watching (scripted orders): no pauses, and a finished battle closes itself.
    unattended: bool,
    /// What the player's unit can do; made when its turn comes, as it takes a path search.
    options: Option<Options>,
    /// The player has closed the finished battle.
    left: bool,
    grid: bool,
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
        unattended: bool,
    ) -> Result<BattleScreen, String> {
        Ok(BattleScreen {
            view: BattleView::new(res, data, &battle.battle, battle.scenery.clone())?,
            by_hand,
            auto: false,
            unattended,
            options: None,
            left: false,
            grid: false,
            log: Vec::new(),
            clock: 0.,
            since_action: 0.,
        })
    }

    /// The battle stands still until the player says something.
    pub fn waits_for_order(&self) -> bool {
        self.options.is_some()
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
        let Some(unit) = battle.begin_turn()? else { return Ok(self.left || self.unattended) };
        if self.options.is_some() {
            return Ok(false);
        }
        let side = battle.battle.unit(unit).ok_or("unknown battle unit")?.side;
        if self.by_hand.contains(&side) && !self.auto {
            self.options = Some(options(&battle.battle)?);
        } else if self.auto || self.unattended || self.since_action > AI_PAUSE {
            let who = name(&battle.battle, unit);
            if let Some(report) = battle.play_turn()? {
                self.show(battle, &who, &report);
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
                self.show(battle, &who, &report);
            }
            Err(e) => {
                self.say(format!("{who}: {e}"));
                self.options = Some(options); // still this unit's turn
            }
        }
    }

    /// Tell what an action did and start playing it.
    fn show(&mut self, battle: &MapBattle, who: &str, report: &ActionReport) {
        self.say(format!("{who} {}", describe(report)));
        self.since_action = 0.;
        self.view.play(report);
        if self.unattended {
            self.view.skip(&battle.battle);
        }
    }

    fn say(&mut self, line: String) {
        log::info!("{line}");
        self.log.push(line);
    }

    /// The order the mouse or the keyboard gives in this frame.
    pub fn read_input(&mut self, ui: &mut Ui, battle: &MapBattle) -> Option<BattleOrder> {
        // the text lies over the field: a click on it is not a click on the field
        ui.cover(ui.screen.top_band(TOP));
        ui.cover(ui.screen.bottom_band(BOTTOM));
        if is_key_pressed(KeyCode::G) {
            self.grid = !self.grid;
        }
        let clicked = is_mouse_button_pressed(MouseButton::Left);
        if self.view.is_playing() && (clicked || is_key_pressed(KeyCode::Space)) {
            self.view.skip(&battle.battle);
            return None;
        }
        if battle.is_over() && !self.view.is_playing() {
            let close = clicked || is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::Space);
            return close.then_some(BattleOrder::Leave);
        }
        if is_key_pressed(KeyCode::A) {
            Some(BattleOrder::ToggleAuto)
        } else if is_key_pressed(KeyCode::W) {
            Some(BattleOrder::Wait)
        } else if is_key_pressed(KeyCode::D) {
            Some(BattleOrder::Defend)
        } else if clicked {
            click_under_mouse(ui).map(BattleOrder::Click)
        } else {
            None
        }
    }

    /// Uses the pointer as [`Self::read_input`] left it in this frame.
    pub fn draw(&mut self, res: &Resources, ui: &Ui, fonts: &Fonts, battle: &MapBattle) {
        let screen = &ui.screen;
        let layout = layout(screen);
        let state = &battle.battle;
        let under_mouse = self.options.as_ref().and_then(|options| preview(state, options, click_under_mouse(ui)?));
        let place = under_mouse.as_ref().and_then(|p| p.place);
        let marks = Marks { active: state.turns().active, place, grid: self.grid };
        self.view.draw(res, state, &layout, &marks, self.clock);

        let top = screen.top_band(TOP);
        screen.fill(top, BAND);
        fonts.title.draw(screen, &self.headline(battle, under_mouse.as_ref()), vec2(MARGIN, 6.), Ink::light(WHITE));
        for (i, line) in self.log.iter().rev().take(LOG_LINES).enumerate() {
            let at = vec2(MARGIN, 32. + fonts.text.line_height() * i as f32);
            fonts.text.draw(screen, line, at, Ink::light(LIGHTGRAY));
        }
        let bottom = screen.bottom_band(BOTTOM);
        screen.fill(bottom, BAND);
        let auto = if self.auto { "A: take command" } else { "A: let the computer play" };
        let keys = format!("click: move / attack   Shift+click: strike, don't shoot   W: wait   D: defend   {auto}   G: grid");
        let area = Rect::new(MARGIN, bottom.y + 4., bottom.w - 2. * MARGIN, bottom.h - 4.);
        fonts.text.draw_in(screen, &keys, area, Align::Left, Ink::light(LIGHTGRAY));
    }

    fn headline(&self, battle: &MapBattle, under_mouse: Option<&Preview>) -> String {
        let state = &battle.battle;
        if self.view.is_playing() {
            return "Click or Space to skip.".into();
        }
        if let Some(result) = state.result() {
            let who = match result.winner {
                Some(side) if self.by_hand == [side] => "Victory!",
                Some(_) if self.by_hand.len() == 1 => "Defeat.",
                Some(Side::Attacker) => "The attacker has won.",
                Some(Side::Defender) => "The defender has won.",
                None => "Nobody is left.",
            };
            return format!("{who} Click to return to the map.");
        }
        let Some(active) = state.turns().active else { return String::new() };
        let turn = format!("Round {}: {}", state.turns().round, name(state, active));
        match under_mouse {
            Some(p) => format!("{turn} - {}", p.text),
            None => turn,
        }
    }
}

/// What a click would be now. `None` when the mouse is over the text, not the field.
fn click_under_mouse(ui: &Ui) -> Option<Click> {
    let melee = is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
    let cell = layout(&ui.screen).cell_at(mouse_position().into());
    ui.pointer_is_free().then_some(Click { cell, melee })
}

/// The field fills the window between the two bands of text.
fn layout(screen: &Screen) -> Layout {
    let window = screen.size * screen.scale;
    Layout::fit(window - vec2(0., BOTTOM * screen.scale), TOP * screen.scale)
}
