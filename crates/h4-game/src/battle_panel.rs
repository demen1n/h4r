//! The panel at the right side of a battle: the game's own pictures at the places the game
//! stores with them (`decomp/battle_window.md`).
//!
//! The game has three such windows, for screens of 800x600, 1024x768 and 1280x1024. Ours
//! can have any size, so we take the largest one that fits and make up for the rest.

use h4_formats::archive::Resources;
use h4_rules::abilities::{RANGED, UNLIMITED_SHOTS};
use h4_rules::battle::state::BattleUnit;
use h4_rules::battle::unit_effects::UnitEffect;
use h4_rules::spells::SpellTable;
use h4_ui::{font_for_height, Align, Button, ButtonLook, Ink, Layers, Screen, TextFont, Ui};
use macroquad::prelude::*;

use crate::portraits::{PortraitSize, Portraits};
use crate::texts::{Help, Texts};

/// The game's windows, the largest first: the screen each is made for, and its name.
const WINDOWS: [(Vec2, &str); 3] =
    [(vec2(1280., 1024.), "combat.1280"), (vec2(1024., 768.), "combat.1024"), (vec2(800., 600.), "combat.0800")];

/// Size of all numbers in the panel (rva `230330`).
const TEXT_SIZE: u32 = 14;

/// Places for the effects on the unit. Only the largest of the windows has them, see
/// [`Fitted::effect_area`].
const EFFECT_PLACES: [&str; 4] = ["spell_1", "spell_2", "spell_3", "spell_4"];

/// Width and height of the picture of an effect.
const EFFECT_SIZE: f32 = 52.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelButton {
    CastSpell,
    Defend,
    Wait,
    /// Switches between shooting and striking when an enemy is clicked.
    Attack,
    Auto,
    Options,
    Retreat,
    Surrender,
}

const BUTTONS: [PanelButton; 8] = [
    PanelButton::CastSpell,
    PanelButton::Defend,
    PanelButton::Wait,
    PanelButton::Attack,
    PanelButton::Auto,
    PanelButton::Options,
    PanelButton::Retreat,
    PanelButton::Surrender,
];

impl PanelButton {
    /// The layer that tells its place, and its name for [`Ui`].
    fn place(self) -> &'static str {
        match self {
            PanelButton::CastSpell => "cast_spell",
            PanelButton::Defend => "defend",
            PanelButton::Wait => "wait",
            PanelButton::Attack => "melee",
            PanelButton::Auto => "auto_attack",
            PanelButton::Options => "combat_options",
            PanelButton::Retreat => "retreat",
            PanelButton::Surrender => "surrender",
        }
    }

    /// Its pictures and its row in the table of hints. The button of the kind of attack
    /// shows the kind that is chosen.
    /// While a spell is being aimed, the button of the book takes it back.
    fn picture_and_hint(self, melee: bool, aiming: bool) -> (&'static str, &'static str) {
        match self {
            PanelButton::CastSpell if aiming => ("cancel_spell", "cancel_spell"),
            PanelButton::CastSpell => ("cast_spell", "cast_spell"),
            PanelButton::Defend => ("defend", "defend"),
            PanelButton::Wait => ("wait", "wait"),
            PanelButton::Attack if melee => ("melee", "melee_mode"),
            PanelButton::Attack => ("shoot", "ranged_mode"),
            PanelButton::Auto => ("auto", "auto_combat"),
            PanelButton::Options => ("options", "options"),
            PanelButton::Retreat => ("retreat", "retreat"),
            PanelButton::Surrender => ("surrender", "surrender"),
        }
    }
}

/// What the panel has to know about the battle in this frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct PanelState {
    /// The player's unit waits for an order.
    pub can_order: bool,
    pub can_wait: bool,
    /// The unit can both shoot and strike, so there is something to choose.
    pub can_choose: bool,
    /// A click on an enemy means a strike, not a shot.
    pub melee: bool,
    /// The unit knows spells for battles.
    pub has_book: bool,
    /// A spell has been chosen and waits for its target.
    pub aiming: bool,
    /// The computer plays for the player.
    pub auto: bool,
}

impl PanelState {
    fn enabled(&self, button: PanelButton) -> bool {
        match button {
            PanelButton::Defend => self.can_order,
            PanelButton::Wait => self.can_order && self.can_wait,
            PanelButton::Attack => self.can_order && self.can_choose,
            PanelButton::Auto => true,
            PanelButton::CastSpell => self.can_order && self.has_book,
            // if it can't be done, a window tells why
            PanelButton::Retreat | PanelButton::Surrender => self.can_order,
            PanelButton::Options => false,
        }
    }
}

pub struct BattlePanel {
    windows: Vec<(Vec2, Layers)>,
    buttons: Vec<(&'static str, Button)>,
    font: TextFont,
    /// How the buttons were after the last [`BattlePanel::input`], in the order of `BUTTONS`.
    looks: [ButtonLook; BUTTONS.len()],
    pointed: Option<PanelButton>,
    /// Which of `EFFECT_PLACES` the mouse was over.
    pointed_effect: Option<usize>,
}

/// One of the windows, put into the screen.
///
/// The panel keeps to the right edge. If the screen is higher than the window was made for,
/// the panel is cut below the buttons: the unit's part goes to the bottom, and plain
/// parchment fills the gap.
struct Fitted<'a> {
    layers: &'a Layers,
    /// Where the window's left edge would be. The part to the left of the panel, the
    /// field, isn't drawn from it.
    left: f32,
    /// Left edge of the panel in the window.
    panel: f32,
    /// The height at which the panel is cut, and how far the lower part moves down.
    cut: f32,
    gap: f32,
}

impl<'a> Fitted<'a> {
    fn new(windows: &'a [(Vec2, Layers)], screen: Vec2) -> Option<Fitted<'a>> {
        // a tiny screen gets the smallest one, whatever is cut off
        let fits = windows.iter().find(|(size, _)| size.x <= screen.x && size.y <= screen.y);
        let (size, layers) = fits.or(windows.last())?;
        let last_button = layers.place("surrender")?;
        Some(Fitted {
            layers,
            left: screen.x - size.x,
            panel: layers.place("battle_scene")?.w,
            cut: last_button.y + last_button.h,
            gap: (screen.y - size.y).max(0.),
        })
    }

    /// A layer's place on the screen.
    fn place(&self, name: &str) -> Option<Rect> {
        let place = self.layers.place(name)?;
        let down = if place.y >= self.cut { self.gap } else { 0. };
        Some(place.offset(vec2(self.left, down)))
    }

    /// Where the picture of the effect number `index` goes.
    ///
    /// The game shows no effects in its two smaller windows, and those are the ones a large
    /// screen gets once everything is enlarged. There we put them at half the size on the
    /// field, beside the unit's portrait.
    fn effect_area(&self, index: usize) -> Option<Rect> {
        if let Some(place) = self.place(EFFECT_PLACES.get(index)?) {
            return Some(Rect::new(place.x, place.y, EFFECT_SIZE, EFFECT_SIZE));
        }
        let size = EFFECT_SIZE / 2.;
        let step = size + 2.;
        let portrait = self.place("ring_released")?;
        Some(Rect::new(self.left + self.panel - step, portrait.y + step * index as f32, size, size))
    }

    /// The panel's place on the screen.
    fn area(&self, screen: Vec2) -> Rect {
        let left = self.left + self.panel;
        Rect::new(left, 0., screen.x - left, screen.y)
    }

    /// Draw one of the pictures that run down the whole panel.
    fn draw_column(&self, screen: &Screen, name: &str) {
        let (Some(column), Some(first)) = (self.layers.place(name), self.layers.place("cast_spell")) else { return };
        let part = |from: f32, height: f32, to: f32| {
            let at = vec2(self.left + column.x, to);
            self.layers.draw_part(screen, name, Rect::new(0., from, column.w, height), at);
        };
        part(0., self.cut, 0.);
        // the parchment behind the upper buttons has no ornaments
        let plain = (self.layers.place("melee").map_or(self.cut, |b| b.y) - first.y).max(1.);
        let mut filled = 0.;
        while filled < self.gap {
            let height = plain.min(self.gap - filled);
            part(first.y, height, self.cut + filled);
            filled += height;
        }
        part(self.cut, column.h - self.cut, self.cut + self.gap);
    }
}

impl BattlePanel {
    pub fn load(res: &Resources) -> Result<BattlePanel, String> {
        let windows = WINDOWS.iter().map(|&(size, name)| Ok((size, Layers::load(res, name)?)));
        let mut buttons = Vec::new();
        for button in BUTTONS {
            for (melee, aiming) in [(false, false), (true, false), (false, true)] {
                let (name, _) = button.picture_and_hint(melee, aiming);
                if !buttons.iter().any(|(known, _)| *known == name) {
                    buttons.push((name, Button::load(res, &format!("combat.{name}"))?));
                }
            }
        }
        Ok(BattlePanel {
            windows: windows.collect::<Result<_, String>>()?,
            buttons,
            font: TextFont::load(res, font_for_height(TEXT_SIZE))?,
            looks: [ButtonLook::default(); BUTTONS.len()],
            pointed: None,
            pointed_effect: None,
        })
    }

    /// What is left of the screen for the field.
    pub fn field(&self, screen: &Screen) -> Vec2 {
        let panel = Fitted::new(&self.windows, screen.size).map_or(0., |window| window.area(screen.size).w);
        screen.size - vec2(panel, 0.)
    }

    /// Give the panel its turn with the mouse: which button was clicked.
    pub fn input(&mut self, ui: &mut Ui, state: &PanelState) -> Option<PanelButton> {
        let window = Fitted::new(&self.windows, ui.screen.size)?;
        let pointer = ui.pointer();
        let mut chosen = None;
        self.pointed = None;
        for (i, button) in BUTTONS.into_iter().enumerate() {
            let (name, _) = button.picture_and_hint(state.melee, state.aiming);
            let pictures = self.buttons.iter().find(|(known, _)| *known == name);
            let (Some(place), Some((_, pictures))) = (window.place(button.place()), pictures) else { continue };
            let area = pictures.area(place.point());
            let (look, clicked) = ui.button(button.place(), area, state.enabled(button));
            self.looks[i] = look;
            if area.contains(pointer) {
                self.pointed = Some(button);
            }
            if clicked {
                chosen = Some(button);
            }
        }
        self.pointed_effect =
            (0..EFFECT_PLACES.len()).find(|&i| window.effect_area(i).is_some_and(|area| area.contains(pointer)));
        ui.cover(window.area(ui.screen.size));
        chosen
    }

    /// The hint for the button under the mouse.
    pub fn hint<'a>(&self, texts: &'a Texts, state: &PanelState) -> Option<&'a Help> {
        let (_, hint) = self.pointed?.picture_and_hint(state.melee, state.aiming);
        texts.help("combat_screen", hint)
    }

    /// The effect on the unit whose picture is under the mouse.
    pub fn effect_under_mouse(&self, unit: &BattleUnit) -> Option<u8> {
        shown_effects(&unit.body.effects).nth(self.pointed_effect?)
    }

    /// `unit`: whose turn it is. `action`: what is being shown right now; it takes the
    /// place of the numbers, as in the game (rva `2314c0`).
    #[allow(clippy::too_many_arguments)] // all of them are only read, a struct would hide nothing
    pub fn draw(
        &self,
        res: &Resources,
        screen: &Screen,
        texts: &Texts,
        portraits: &mut Portraits,
        spells: &SpellTable,
        state: &PanelState,
        unit: Option<&BattleUnit>,
        action: Option<&str>,
    ) {
        let Some(window) = Fitted::new(&self.windows, screen.size) else { return };
        screen.fill(window.area(screen.size), BLACK);
        window.draw_column(screen, "background");
        window.draw_column(screen, "border");
        for (button, look) in BUTTONS.into_iter().zip(self.looks) {
            let (name, _) = button.picture_and_hint(state.melee, state.aiming);
            let pictures = self.buttons.iter().find(|(known, _)| *known == name);
            if let (Some(place), Some((_, pictures))) = (window.place(button.place()), pictures) {
                // while the computer plays, its button stays down
                let look = if button == PanelButton::Auto && state.auto { ButtonLook::Pressed } else { look };
                pictures.draw(screen, place.point(), look);
            }
        }

        let ring = window.place("ring_released");
        if let (Some(ring), Some(unit)) = (ring, unit) {
            let middle = ring.point() + ring.size() / 2.;
            portraits.draw(res, screen, unit, PortraitSize::Small, middle);
        }
        if let Some(ring) = ring {
            self.draw_picture(screen, &window, "ring_released", ring);
        }
        if let (Some(action), Some(place)) = (action, window.place("action_text")) {
            self.font.draw_centered(screen, action, place, Ink::PLAIN);
            return;
        }
        for (icon, text) in [("health_icon", "health_text"), ("spell_points_icon", "spell_points_text"), ("shots_icon", "shots_text")] {
            let (Some(icon_place), Some(place)) = (window.place(icon), window.place(text)) else { continue };
            self.draw_picture(screen, &window, icon, icon_place);
            let Some(unit) = unit else { continue };
            let text = match icon {
                "health_icon" => unit.top_hit_points().to_string(),
                "shots_icon" => shots(unit, texts),
                _ => unit.body.spell_points.to_string(),
            };
            self.font.draw_in(screen, &text, place, Align::Center, Ink::PLAIN);
        }
        let effects = unit.map_or(&[][..], |unit| &unit.body.effects);
        for (i, effect) in shown_effects(effects).enumerate() {
            if let Some(area) = window.effect_area(i) {
                portraits.draw_spell(res, screen, spells, effect, area);
            }
        }
    }

    /// Draw a whole layer at its place on the screen.
    fn draw_picture(&self, screen: &Screen, window: &Fitted, name: &str, place: Rect) {
        window.layers.draw_part(screen, name, Rect::new(0., 0., place.w, place.h), place.point());
    }
}

/// The effects there is room for: the last ones, the newest first. The game puts a new
/// effect at the front of its list (`1f020f`) and shows the list from there (`2315f0`).
fn shown_effects(effects: &[UnitEffect]) -> impl Iterator<Item = u8> + '_ {
    effects.iter().rev().take(EFFECT_PLACES.len()).map(|effect| effect.id)
}

/// The shots a unit has left, in the words of rva `2315f0`.
fn shots(unit: &BattleUnit, texts: &Texts) -> String {
    if !unit.abilities().contains(&RANGED) {
        texts.get("not_applicable.dialog").to_string()
    } else if unit.abilities().contains(&UNLIMITED_SHOTS) {
        texts.get("infinity_abbreviation.misc").to_string()
    } else {
        format!("{} {}", unit.body.shots, texts.get("shots.dialog"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_four_newest_effects_from_the_last() {
        let effects = [1, 2, 3, 4, 5].map(|id| UnitEffect { id, turns: 0, strength: 0, lasting: false });
        assert_eq!(shown_effects(&effects).collect::<Vec<_>>(), [5, 4, 3, 2]);
        assert_eq!(shown_effects(&effects[..1]).collect::<Vec<_>>(), [1]);
    }
}
