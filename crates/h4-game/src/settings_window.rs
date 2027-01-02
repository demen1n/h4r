//! The game's window of settings (`dialog.options`). What was clicked is returned as orders for
//! [`crate::system`]; what a setting is and where it is kept: [`crate::settings`]. See
//! `decomp/system_menu.md`.

use h4_formats::archive::Resources;
use h4_ui::{Button, ButtonLook, Ink, Layers, Screen, Ui};
use macroquad::prelude::*;

use crate::fonts::Fonts;
use crate::number_bar::{NumberBar, Range};
use crate::settings::{speed_of_step, step_of_speed, Key, Options, NOT_SHOWN, SPEED_STEPS};
use crate::system::SystemOrder;
use crate::system_window::{press, GRAY};
use crate::texts::Texts;

/// Text on the three yellow ribbons at the top.
const TITLES: [(&str, &str); 3] =
    [("Title", "options_title.misc"), ("resolution_text", "screen_resolution"), ("Options", "options_right_options.misc")];

/// Where the words of a switch come from.
enum Words {
    /// A key of `strings.Text`.
    Key(&'static str),
    Ours(&'static str),
}

/// A switch: the places of its box and its words in the picture, the words, and its setting, if
/// we have anything to switch.
const SWITCHES: [(&str, &str, Words, Option<Key>); 9] = [
    // the size of the window is changed by dragging its edge here
    ("800_checkbox", "800_text", Words::Ours("800x600"), None),
    ("1024_checkbox", "1024_text", Words::Ours("1024x768"), None),
    ("1280_checkbox", "1280_text", Words::Ours("1280x1024"), None),
    ("full_screen_checkbox", "full_screen_text", Words::Key("full_screen"), None),
    ("Quick_Combat_Checkbox", "Quick_Combat_Text", Words::Key("options_quick_combat.misc"), Some(Key::QuickCombat)),
    ("Coordinates_Checkbox", "Coordinates_Text", Words::Key("options_show_coordinates.misc"), None),
    ("Army_Reminder_Checkbox", "Army_Reminder_Text", Words::Key("options_army_reminder.misc"), None),
    ("Movement_Path_Checkbox", "Movement_Path_Text", Words::Key("options_movement_path.misc"), Some(Key::ShowPath)),
    ("Animation_Checkbox", "Animation_Text", Words::Key("options_adventure_animations.misc"), None),
];

/// Ours, in the free place between the buttons. The grid is an option of the game's battles; it
/// has no single switch for silence.
const OUR_SWITCHES: [(Vec2, Words, Key); 2] = [
    (vec2(135., 492.), Words::Key("combat_options_show_combat_grid.misc"), Key::CombatGrid),
    (vec2(381., 492.), Words::Ours("Mute"), Key::Mute),
];

/// A bar: its place, that of its words, the key of these, its setting.
const BARS: [(&str, &str, &str, Key); 5] = [
    ("army_animation_speed", "Army_Speed_Text", "your_armies.options", Key::ArmySpeed),
    ("combat_animation_speed", "Combat_Speed_text", "combat.dialog", Key::CombatSpeed),
    ("enemy_animation_speed", "Enemy_Speed_Text", "other_armies.options", Key::EnemySpeed),
    ("music_volume", "Music_Text", "music.dialog", Key::MusicVolume),
    ("sound_volume", "sound_text", "sound.dialog", Key::SoundVolume),
];

pub struct SettingsWindow {
    window: Layers,
    checkbox: Layers,
    bar: NumberBar,
    ok: Button,
    cancel: Button,
}

impl SettingsWindow {
    pub fn load(res: &Resources) -> Result<SettingsWindow, String> {
        Ok(SettingsWindow {
            window: Layers::load(res, "dialog.options")?,
            checkbox: Layers::load(res, "button.checkbox")?,
            bar: NumberBar::load(res)?,
            ok: Button::load(res, "ok")?,
            cancel: Button::load(res, "cancel")?,
        })
    }

    /// Name what can be clicked, draw the window, and tell what was clicked. (Esc is common to
    /// all windows of the menus.)
    pub fn show(&self, options: &Options, texts: &Texts, fonts: &Fonts, covered: bool, ui: &mut Ui, orders: &mut Vec<SystemOrder>) {
        let screen = ui.screen;
        let size = self.window.place("Background").unwrap_or_default().size();
        let corner = ((screen.size - size) / 2.).max(Vec2::ZERO).floor();
        let place = |name: &str| self.window.place(name).unwrap_or_default().offset(corner);
        let words = |words: &Words| match *words {
            Words::Key(key) => texts.get(key).to_string(),
            Words::Ours(text) => text.to_string(),
        };
        self.window.draw(&screen, "Background", corner);
        for (name, key) in TITLES {
            fonts.title.draw_centered(&screen, texts.get(key), place(name), Ink::PLAIN);
        }

        for (box_place, text_place, text, key) in &SWITCHES {
            self.show_switch((place(box_place).point(), place(text_place)), &words(text), *key, options, fonts, covered, ui, orders);
        }
        // as far from its box as the game's words are
        let gap = place("Quick_Combat_Text").point() - place("Quick_Combat_Checkbox").point();
        for (at, text, key) in &OUR_SWITCHES {
            let at = *at + corner;
            let text_place = Rect::new(at.x + gap.x, at.y + gap.y, 180., place("Quick_Combat_Text").h);
            self.show_switch((at, text_place), &words(text), Some(*key), options, fonts, covered, ui, orders);
        }

        for (number, (name, text_place, text, key)) in BARS.into_iter().enumerate() {
            let (area, text_place) = (place(name), place(text_place));
            let value = options.now().get(key);
            let is_speed = matches!(key, Key::ArmySpeed | Key::EnemySpeed | Key::CombatSpeed);
            let range = if is_speed {
                Range { least: SPEED_STEPS.0, most: SPEED_STEPS.1, now: step_of_speed(value) }
            } else {
                Range { least: 0, most: 100, now: value.min(100) as i32 }
            };
            let forced = options.is_forced(key);
            if !covered && !forced {
                if let Some(new) = self.bar.ask_one(number, area, range, ui) {
                    let new = if is_speed { speed_of_step(new) } else { new.unsigned_abs() };
                    orders.push(SystemOrder::Set(key, new));
                }
            }
            self.bar.draw(&screen, area, range);
            let value = match (key, value) {
                // the game has a word of its own for this
                (Key::EnemySpeed, NOT_SHOWN..) => texts.get("speed_off.options").to_string(),
                _ => format!("{value}%"),
            };
            let ink = if forced { GRAY } else { Ink::PLAIN };
            fonts.text.draw_centered(&screen, &format!("{}: {value}", texts.get(text)), text_place, ink);
        }

        for (button, name, order) in [(&self.ok, "ok_button", SystemOrder::Confirm), (&self.cancel, "cancel_button", SystemOrder::Close)] {
            let at = place(name).point();
            let (look, clicked) = press(ui, name, button.area(at), true, covered);
            button.draw(&screen, at, look);
            if clicked {
                orders.push(order);
            }
        }
        // Enter presses what Tab has chosen, if anything
        if !covered && is_key_pressed(KeyCode::Enter) && ui.keys_are_free() {
            orders.push(SystemOrder::Confirm);
        }
    }

    /// `places`: the corner of the box, and the words, which can be clicked as well.
    #[allow(clippy::too_many_arguments)] // all of them only pass through
    fn show_switch(&self, places: (Vec2, Rect), text: &str, key: Option<Key>, options: &Options, fonts: &Fonts, covered: bool, ui: &mut Ui, orders: &mut Vec<SystemOrder>) {
        let (at, text_place) = places;
        let usable = key.filter(|&key| !options.is_forced(key));
        let on = key.is_some_and(|key| options.now().is_on(key));
        let area = Rect::new(at.x, at.y, text_place.right() - at.x, text_place.h.max(24.));
        // the setting's number tells the switches apart
        let (look, clicked) = press(ui, ("switch", key.map_or(0, |key| key as usize)), area, usable.is_some(), covered);
        let pointed = matches!(look, ButtonLook::Highlighted | ButtonLook::Pressed);
        let picture = match (on, pointed) {
            (true, true) => "Highlighted_Pressed",
            (true, false) => "Pressed",
            (false, _) if key.is_none() => "Disabled",
            (false, true) => "Highlighted",
            (false, false) => "Released",
        };
        self.checkbox.draw(&ui.screen, picture, at);
        let ink = if usable.is_some() { Ink::PLAIN } else { GRAY };
        draw_left(&ui.screen, fonts, text, text_place, ink);
        if let Some(key) = usable.filter(|_| clicked) {
            orders.push(SystemOrder::Set(key, (!on).into()));
        }
    }
}

/// One line, in the middle of the place's height.
fn draw_left(screen: &Screen, fonts: &Fonts, text: &str, place: Rect, ink: Ink) {
    let font = &fonts.text;
    font.draw(screen, text, vec2(place.x, (place.y + (place.h - font.line_height()) / 2.).floor()), ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every place, picture and text this file names is in the game's files.
    #[test]
    fn the_game_has_this_window() {
        let Ok(res) = Resources::open(h4_formats::archive::data_dir(None)) else {
            println!("skipped: no game data");
            return;
        };
        let window = Layers::load(&res, "dialog.options").unwrap();
        let checkbox = Layers::load(&res, "button.checkbox").unwrap();
        let texts = Texts::load(&res).unwrap();
        let known = |key: &str| assert_ne!(texts.get(key), key, "no text {key}");
        let has = |name: &str| assert!(window.place(name).is_some(), "no place {name}");
        ["Background", "ok_button", "cancel_button"].into_iter().for_each(has);
        TITLES.iter().for_each(|(name, key)| {
            has(name);
            known(key);
        });
        BARS.iter().for_each(|(bar, text, key, _)| {
            has(bar);
            has(text);
            known(key);
        });
        SWITCHES.iter().for_each(|(at, text, ..)| {
            has(at);
            has(text);
        });
        for words in SWITCHES.iter().map(|s| &s.2).chain(OUR_SWITCHES.iter().map(|s| &s.1)) {
            if let Words::Key(key) = words {
                known(key);
            }
        }
        for picture in ["Released", "Highlighted", "Pressed", "Highlighted_Pressed", "Disabled"] {
            assert!(checkbox.place(picture).is_some(), "{picture}");
        }
        known("speed_off.options");
    }
}
