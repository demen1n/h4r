//! The pictures of [`crate::system`]: the scroll with a menu (`dialog.scroll_menu`), the lists of
//! saved games (`dialog.save_game`, `dialog.load_game`), the information about the map
//! (`dialog.scenario_information`) and the questions in the game's common frame. What was
//! clicked or typed is returned as orders. See `decomp/system_menu.md`.

use chrono::{DateTime, Local};
use h4_formats::archive::Resources;
use h4_formats::map::MapHeader;
use h4_state::GameState;
use h4_ui::{Align, Button, ButtonLook, Ink, Layers, Screen, TextFont, Ui};
use macroquad::prelude::*;

use crate::leave_window::draw_frame;
use crate::map_panel::scrolled_to;
use crate::settings_window::SettingsWindow;
use crate::saves::{Entry, LAST_TURN, QUICK, THIS_TURN};
use crate::system::{Files, Item, Menu, Page, Purpose, Question, System, SystemOrder};
use crate::texts::Texts;
use crate::town_list::{ends_of_scrollbar, Scrollbar};
use crate::fonts::Fonts;
use crate::windows::{color_name, COLORS};

/// The line of a menu or a list under the mouse: half covered with blue (`438841`).
pub const POINTED: Color = Color::new(0., 0., 200. / 255., 0.5);
const UNREADABLE: Color = Color::new(0.55, 0.1, 0.05, 1.);
pub const GRAY: Ink = Ink { color: Color::new(0.5, 0.47, 0.4, 1.), shadow: None };

/// Lines in a list of saved games (`line 01` to `line 11`).
const LINES: usize = 11;
/// Above and below the text of a menu's line together (`438660`).
const ITEM_SPACE: f32 = 12.;
/// The size of a question, and the space inside its frame. (Ours.)
const QUESTION: Vec2 = vec2(600., 230.);
const PADDING: f32 = 30.;

/// Difficulties in the order of the game: the picture and the key of the name.
pub const DIFFICULTIES: [(&str, &str); 5] = [
    ("easy", "new_map_difficulty_balloon_help_easy.misc"),
    ("normal", "new_map_difficulty_balloon_help_normal.misc"),
    ("hard", "new_map_difficulty_balloon_help_hard.misc"),
    ("expert", "new_map_difficulty_balloon_help_expert.misc"),
    ("impossible", "new_map_difficulty_balloon_help_impossible.misc"),
];

pub struct SystemWindow {
    scroll: Layers,
    save: Layers,
    load: Layers,
    scenario: Layers,
    frame: Layers,
    large: LargeButton,
    ok: Button,
    cancel: Button,
    bar: Scrollbar,
    flags: Layers,
    difficulties: Layers,
    settings: SettingsWindow,
    texts: Texts,
    /// The first line of the list on screen.
    first: usize,
    /// The line chosen in the last frame: the list goes to a new one.
    chosen: Option<usize>,
}

/// The game's wide button for a text. It has no picture for the mouse being on it.
pub struct LargeButton {
    layers: Layers,
    /// For texts that are too long for the usual one.
    small: TextFont,
}

impl LargeButton {
    pub fn load(res: &Resources) -> Result<LargeButton, String> {
        Ok(LargeButton { layers: Layers::load(res, "button.large")?, small: TextFont::load(res, "prose_antique.12")? })
    }

    pub fn area(&self, corner: Vec2) -> Rect {
        let size = self.layers.place("released").map_or(Vec2::ZERO, |r| r.size());
        Rect::new(corner.x, corner.y, size.x, size.y)
    }

    pub fn draw(&self, screen: &Screen, fonts: &Fonts, corner: Vec2, text: &str, look: ButtonLook) {
        let (picture, place) = match look {
            ButtonLook::Pressed => ("pressed", "pressed_text"),
            ButtonLook::Disabled => ("disabled", "disabled_text"),
            ButtonLook::Released | ButtonLook::Highlighted => ("released", "released_text"),
        };
        self.layers.draw(screen, picture, corner);
        let ink = match look {
            ButtonLook::Disabled => GRAY,
            ButtonLook::Highlighted | ButtonLook::Pressed => Ink::light(WHITE),
            ButtonLook::Released => Ink::PLAIN,
        };
        if let Some(place) = self.layers.place(place) {
            let usual = &fonts.text;
            let font = if usual.width(text) <= place.w { usual } else { &self.small };
            font.draw_centered(screen, text, place.offset(corner), ink);
        }
    }
}

/// An element that reacts only if no question lies over it.
pub fn press(ui: &mut Ui, id: impl Into<h4_ui::WidgetId>, area: Rect, enabled: bool, covered: bool) -> (ButtonLook, bool) {
    if covered && enabled {
        return (ButtonLook::Released, false);
    }
    ui.button(id, area, enabled)
}

impl SystemWindow {
    pub fn load(res: &Resources) -> Result<SystemWindow, String> {
        Ok(SystemWindow {
            scroll: Layers::load(res, "dialog.scroll_menu")?,
            save: Layers::load(res, "dialog.save_game")?,
            load: Layers::load(res, "dialog.load_game")?,
            scenario: Layers::load(res, "dialog.scenario_information")?,
            frame: Layers::load(res, "dialog.generic")?,
            large: LargeButton::load(res)?,
            ok: Button::load(res, "ok")?,
            cancel: Button::load(res, "cancel")?,
            bar: Scrollbar::load(res)?,
            flags: Layers::load(res, "icons.flags.55")?,
            difficulties: Layers::load(res, "icons.difficulty_60")?,
            settings: SettingsWindow::load(res)?,
            texts: Texts::load(res)?,
            first: 0,
            chosen: None,
        })
    }

    pub fn texts(&self) -> &Texts {
        &self.texts
    }

    /// Name what can be clicked, draw what is open, and tell what was clicked and typed.
    /// `button`: where the button of a menu is. `game`: the one being played, and the header of
    /// its map if it has one.
    pub fn show(
        &mut self,
        system: &System,
        fonts: &Fonts,
        game: Option<(&GameState, Option<&MapHeader>)>,
        button: impl Fn(Menu) -> Option<Rect>,
        ui: &mut Ui,
    ) -> Vec<SystemOrder> {
        let mut orders = Vec::new();
        // the question is above: its buttons are named first, but it is drawn last
        let looks = system.question().map(|question| self.ask(question, ui, &mut orders));
        let covered = looks.is_some();
        match system.page() {
            Some(Page::Menu(menu)) => {
                self.show_menu(*menu, button(*menu), fonts, covered, ui, &mut orders);
            }
            Some(Page::Files(files)) => self.show_files(files, fonts, covered, ui, &mut orders),
            Some(Page::Options(_)) => self.settings.show(&system.options, &self.texts, fonts, covered, ui, &mut orders),
            Some(Page::Scenario) => self.show_scenario(game, fonts, covered, ui, &mut orders),
            None => {}
        }
        if !matches!(system.page(), Some(Page::Files(_))) {
            (self.first, self.chosen) = (0, None); // the next list begins at its top
        }
        if let (Some(question), Some(looks)) = (system.question(), looks) {
            self.draw_question(question, looks, fonts, &ui.screen);
        }
        ui.cover(ui.screen.top_band(ui.screen.size.y));
        if is_key_pressed(KeyCode::Escape) {
            orders.push(SystemOrder::Close);
        }
        orders
    }

    /// The menu unrolls to the left of its button, its top at the top of the button (`439100`).
    fn show_menu(&self, menu: Menu, button: Option<Rect>, fonts: &Fonts, covered: bool, ui: &mut Ui, orders: &mut Vec<SystemOrder>) {
        let place = |name: &str| self.scroll.place(name).unwrap_or_default();
        let (text, top, roller) = (place("text_size"), place("top_bar"), place("frame 010"));
        let font = &fonts.title;
        let heights: Vec<f32> = menu.items().iter().map(|item| {
            font.lines(self.texts.get(item.key), text.w) as f32 * font.line_height() + ITEM_SPACE
        }).collect();
        let paper = heights.iter().sum::<f32>() + place("bottom_border_size").h;
        // the roller covers the last few rows of the paper
        let paper_end = text.y + paper;
        let roller_at = vec2(roller.x, paper_end + roller.y - place("background").bottom());
        let size = vec2(top.w, roller_at.y + roller.h);
        let button = button.unwrap_or_default();
        let corner = vec2(button.x - size.x, button.y).min(ui.screen.size - size).max(Vec2::ZERO).floor();

        let screen = ui.screen;
        for name in ["background", "left", "right"] {
            let tile = place(name);
            let mut y = text.y;
            while y < paper_end {
                let part = Rect::new(0., 0., tile.w, tile.h.min(paper_end - y));
                self.scroll.draw_part(&screen, name, part, corner + vec2(tile.x, y));
                y += tile.h;
            }
        }
        let border = place("bottom_border");
        let part = Rect::new(0., 0., border.w, border.h);
        self.scroll.draw_part(&screen, "bottom_border", part, corner + vec2(border.x, paper_end - place("bottom_border_size").h));
        let mut y = text.y;
        for (item, height) in menu.items().iter().zip(heights) {
            let area = Rect::new(text.x, y, text.w, height).offset(corner);
            y += height;
            let (look, clicked) = press(ui, item.key, area, item.choice.is_some(), covered);
            let pointed = matches!(look, ButtonLook::Highlighted | ButtonLook::Pressed);
            if pointed {
                screen.fill(area, POINTED);
            }
            let ink = match (item.choice, pointed) {
                (None, _) => GRAY,
                (_, true) => Ink { color: WHITE, shadow: None },
                _ => Ink::PLAIN,
            };
            font.draw_centered(&screen, self.texts.get(item.key), area, ink);
            if clicked || !covered && by_letter(item) {
                orders.push(SystemOrder::Item(item.key.into()));
            }
        }
        self.scroll.draw(&screen, "top_bar", corner);
        self.scroll.draw_part(&screen, "frame 010", Rect::new(0., 0., roller.w, roller.h), corner + roller_at);
        // a click beside the menu closes it
        let menu_area = Rect::new(corner.x, corner.y, size.x, size.y);
        ui.cover(menu_area);
        if !covered && ui.clickable("beside_menu", screen.top_band(screen.size.y)).clicked {
            orders.push(SystemOrder::Close);
        }
    }

    fn show_files(&mut self, files: &Files, fonts: &Fonts, covered: bool, ui: &mut Ui, orders: &mut Vec<SystemOrder>) {
        let (window, title, confirm) = match files.purpose {
            Purpose::Load => (&self.load, "load_game.dialog", ("load_location", "load.dialog")),
            Purpose::Save | Purpose::SaveAndQuit => (&self.save, "save_game.dialog", ("save_location", "save.dialog")),
        };
        let size = window.place("background").unwrap_or_default().size();
        let screen = ui.screen;
        let corner = ((screen.size - size) / 2.).max(Vec2::ZERO).floor();
        let place = |name: &str| window.place(name).unwrap_or_default().offset(corner);
        window.draw(&screen, "background", corner);
        fonts.title.draw_centered(&screen, self.texts.get(title), place("title"), Ink::PLAIN);

        // the list follows a line chosen by a script or a key
        if let Some(chosen) = files.chosen.filter(|_| files.chosen != self.chosen) {
            self.first = scrolled_to(self.first, chosen, LINES);
        }
        self.chosen = files.chosen;
        let last = files.entries.len().saturating_sub(LINES);
        let bar = place("scrollbar_location");
        if last > 0 && !covered {
            let (up, down) = ends_of_scrollbar(bar);
            let wheel = mouse_wheel().1;
            if ui.clickable("files_up", up).clicked || wheel > 0. {
                self.first = self.first.saturating_sub(1);
            }
            if ui.clickable("files_down", down).clicked || wheel < 0. {
                self.first += 1;
            }
        }
        self.first = self.first.min(last); // also when the list has become shorter
        if last > 0 {
            self.bar.draw(&screen, bar, self.first as f32 / last as f32);
        }

        let (names, times) = (place("file_name"), place("file_time"));
        for (row, (index, entry)) in files.entries.iter().enumerate().skip(self.first).take(LINES).enumerate() {
            let line = place(&format!("line {:02}", row + 1));
            let whole = Rect::new(line.x, line.y, times.right() - line.x, line.h);
            let (look, clicked) = press(ui, ("file", index), whole, true, covered);
            if clicked {
                orders.push(SystemOrder::File(index));
            }
            let chosen = files.chosen == Some(index);
            if chosen || look != ButtonLook::Released {
                for cell in [names, times] {
                    let strength = if chosen { 1.4 } else { 0.7 };
                    screen.fill(Rect::new(cell.x, line.y, cell.w, line.h), Color { a: POINTED.a * strength, ..POINTED });
                }
            }
            let color = if entry.about.is_err() && !chosen { UNREADABLE } else if chosen { WHITE } else { BLACK };
            let cells = [Rect::new(names.x, line.y, names.w, line.h), Rect::new(times.x, line.y, times.w, line.h)];
            self.draw_entry(entry, cells, fonts, &screen, Ink { color, shadow: None });
        }

        if files.saves() {
            self.show_name(&files.name, place("edit_box"), fonts, covered, &screen, orders);
        }
        let mut button = |at: Vec2, id: &'static str, text: &str, enabled: bool, order: SystemOrder| {
            let (look, clicked) = press(ui, id, self.large.area(at), enabled, covered);
            self.large.draw(&screen, fonts, at, text, look);
            if clicked {
                orders.push(order);
            }
        };
        button(place(confirm.0).point(), "confirm", self.texts.get(confirm.1), files.is_ready(), SystemOrder::Confirm);
        button(place("cancel_location").point(), "cancel", self.texts.get("cancel"), true, SystemOrder::Close);
        if files.purpose == Purpose::Load {
            // ours: the game can't delete; there is room between its two buttons
            let middle = (place("cancel_location").x + place("load_location").x) / 2.;
            let at = vec2(middle, place("cancel_location").y).floor();
            button(at, "delete", "Delete (Del)", files.chosen.is_some(), SystemOrder::Delete);
        }
        if covered {
            return;
        }
        if is_key_pressed(KeyCode::Delete) {
            orders.push(SystemOrder::Delete);
        }
        let step = i32::from(is_key_pressed(KeyCode::Down)) - i32::from(is_key_pressed(KeyCode::Up));
        if step != 0 && !files.entries.is_empty() {
            let next = match files.chosen {
                Some(index) => index.saturating_add_signed(step as isize).min(files.entries.len() - 1),
                None => 0,
            };
            if files.chosen != Some(next) {
                orders.push(SystemOrder::File(next));
            }
        }
        // Enter presses what Tab has chosen, if anything
        if is_key_pressed(KeyCode::Enter) && ui.keys_are_free() {
            orders.push(SystemOrder::Confirm);
        }
    }

    /// What a saved game is called on screen: our own ones by the game's words.
    fn name_shown<'a>(&'a self, name: &'a str) -> &'a str {
        // there they end like the names of its files
        match name {
            THIS_TURN => self.texts.get("auto_save_this_turn.misc").trim_end_matches(".h4s"),
            LAST_TURN => self.texts.get("auto_save_last_turn.misc").trim_end_matches(".h4s"),
            QUICK => "Quick save (F5)",
            name => name,
        }
    }

    /// The name of a saved game on the left, the map, the day and the player behind it, and the
    /// time on the right.
    fn draw_entry(&self, entry: &Entry, [left, right]: [Rect; 2], fonts: &Fonts, screen: &Screen, ink: Ink) {
        let font = &fonts.text;
        let about = match &entry.about {
            Ok(heading) => {
                let player = heading.player.and_then(|color| COLORS.get(usize::from(color)));
                let player = player.map_or("?".into(), |name| self.texts.get(&format!("{}.color", name.to_lowercase())).to_string());
                let day = self.texts.get("day.text");
                format!("{}, {day} {}, {player}", heading.map_name, heading.day)
            }
            Err(e) => e.clone(),
        };
        let name = self.name_shown(&entry.name);
        let top = left.y + (left.h - font.line_height()) / 2.;
        let gap = 14.;
        // neither may take all the room from the other
        let about_width = font.width(&about).min((left.w - 2. * gap - font.width(name)).max(left.w * 0.5));
        let about = shortened(&about, about_width, |text| font.width(text));
        let name = shortened(name, left.w - 2. * gap - font.width(&about), |text| font.width(text));
        font.draw(screen, &name, vec2(left.x + 4., top), ink);
        font.draw(screen, &about, vec2(left.right() - 4. - font.width(&about), top), ink);
        if let Some(written) = entry.written {
            // as in the game, by the habits of the language: here the day comes first everywhere
            let time = DateTime::<Local>::from(written).format("%d.%m.%Y  %H:%M").to_string();
            font.draw(screen, &time, vec2(right.x + (right.w - font.width(&time)) / 2., top), ink);
        }
    }

    /// The name being typed.
    fn show_name(&self, name: &str, area: Rect, fonts: &Fonts, covered: bool, screen: &Screen, orders: &mut Vec<SystemOrder>) {
        let font = &fonts.title;
        let at = vec2(area.x + 6., area.y + (area.h - font.line_height()) / 2.);
        // the end of a long name is what one types at
        let mut shown = name;
        while font.width(shown) > area.w - 16. {
            let mut rest = shown.chars();
            rest.next();
            shown = rest.as_str();
        }
        font.draw(screen, shown, at, Ink::PLAIN);
        if covered {
            clear_input_queue(); // the letters that answer the question
            return;
        }
        // a caret that blinks once a second
        if get_time().fract() < 0.5 {
            screen.fill(Rect::new(at.x + font.width(shown) + 1., at.y, 2., font.line_height()), BLACK);
        }
        // with these a letter is a command
        let command = [KeyCode::LeftControl, KeyCode::RightControl, KeyCode::LeftSuper, KeyCode::RightSuper];
        let command = command.into_iter().any(is_key_down);
        while let Some(c) = get_char_pressed() {
            if !command {
                orders.push(SystemOrder::Type(c));
            }
        }
        if is_key_pressed(KeyCode::Backspace) {
            orders.push(SystemOrder::Erase);
        }
    }

    /// What the map is called, what it is about, and how it is won and lost.
    fn show_scenario(&self, game: Option<(&GameState, Option<&MapHeader>)>, fonts: &Fonts, covered: bool, ui: &mut Ui, orders: &mut Vec<SystemOrder>) {
        let window = &self.scenario;
        let screen = ui.screen;
        let size = window.place("background").unwrap_or_default().size();
        let corner = ((screen.size - size) / 2.).max(Vec2::ZERO).floor();
        let place = |name: &str| window.place(name).unwrap_or_default().offset(corner);
        window.draw(&screen, "background", corner);
        let (title, text) = (&fonts.title, &fonts.text);
        for (name, key) in [
            ("map_description_title", "scene_info_description_title.misc"),
            ("victory_title", "scene_info_victory_title.misc"),
            ("loss_title", "scene_info_loss_title.misc"),
            ("teams", "scene_info_teams.misc"),
            ("difficulty", "scene_info_difficulty.misc"),
            ("map_difficulty_text", "scene_info_map_difficulty.misc"),
            ("player_difficulty_text", "scene_info_player_difficulty.misc"),
        ] {
            text.draw_centered(&screen, self.texts.get(key), place(name), Ink::PLAIN);
        }
        if let Some(header) = game.and_then(|(_, header)| header) {
            title.draw_centered(&screen, &header.name, place("map_name"), Ink::PLAIN);
            // a map that says nothing about it is won and lost as usual
            let victory = header.victory_text.as_deref().unwrap_or(self.texts.get("default_victory_condition"));
            let loss = header.loss_text.as_deref().unwrap_or(self.texts.get("default_loss_condition"));
            text.draw_in(&screen, &header.description, place("map_description"), Align::Left, Ink::PLAIN);
            text.draw_in(&screen, victory, place("victory_condition"), Align::Left, Ink::PLAIN);
            text.draw_in(&screen, loss, place("loss_condition"), Align::Left, Ink::PLAIN);
            self.draw_difficulty(usize::from(header.difficulty), place("map_difficulty"), &screen);
        }
        if let Some((state, _)) = game {
            self.draw_difficulty(state.difficulty, place("player_difficulty"), &screen);
        }
        for (i, player) in game.map_or(&[][..], |(state, _)| &state.players).iter().enumerate() {
            let flag = color_name(player.color);
            if let Some(picture) = self.flags.place(flag) {
                let at = place(&format!("flag_{}", i + 1)).point();
                self.flags.draw_part(&screen, flag, Rect::new(0., 0., picture.w, picture.h), at);
            }
        }
        let back = place("back").point();
        let (look, clicked) = press(ui, "back", self.large.area(back), true, covered);
        self.large.draw(&screen, fonts, back, self.texts.get("scene_info_back.misc"), look);
        if clicked || !covered && is_key_pressed(KeyCode::Enter) && ui.keys_are_free() {
            orders.push(SystemOrder::Close);
        }
    }

    fn draw_difficulty(&self, difficulty: usize, at: Rect, screen: &Screen) {
        if let Some((picture, _)) = DIFFICULTIES.get(difficulty) {
            self.difficulties.draw(screen, picture, at.point());
        }
    }

    /// The buttons of a question: what they say, if not "ok" and "cancel", and do.
    fn answers(&self, question: &Question) -> Vec<(Option<String>, SystemOrder)> {
        let help = |key: &str| Some(self.texts.help("combat_options", key).map_or(key.to_string(), |help| help.name.clone()));
        match question {
            Question::Quit => vec![
                (help("quit_dialog_quit"), SystemOrder::Answer(true)),
                (help("quit_dialog_save_and_quit"), SystemOrder::SaveAndQuit),
                (help("quit_dialog_cancel"), SystemOrder::Answer(false)),
            ],
            Question::Notice(_) => vec![(None, SystemOrder::Answer(true))],
            _ => vec![(None, SystemOrder::Answer(true)), (None, SystemOrder::Answer(false))],
        }
    }

    fn question_area(screen: &Screen) -> Rect {
        let corner = ((screen.size - QUESTION) / 2.).floor();
        Rect::new(corner.x, corner.y, QUESTION.x, QUESTION.y)
    }

    /// The corner of each answer's button.
    fn answer_corners(&self, count: usize, size: Vec2, screen: &Screen) -> impl Iterator<Item = Vec2> {
        let window = Self::question_area(screen);
        let step = (window.w - 2. * PADDING) / count as f32;
        let y = window.bottom() - PADDING - size.y;
        (0..count).map(move |i| vec2(window.x + PADDING + step * (i as f32 + 0.5) - size.x / 2., y).floor())
    }

    /// The answer given in this frame, and how the buttons look.
    fn ask(&self, question: &Question, ui: &mut Ui, orders: &mut Vec<SystemOrder>) -> Vec<ButtonLook> {
        let answers = self.answers(question);
        let wide = answers.iter().any(|(text, _)| text.is_some());
        let size = if wide { self.large.area(Vec2::ZERO).size() } else { self.ok.area(Vec2::ZERO).size() };
        let corners: Vec<Vec2> = self.answer_corners(answers.len(), size, &ui.screen).collect();
        let mut looks = Vec::new();
        for (i, ((_, order), at)) in answers.into_iter().zip(corners).enumerate() {
            let (look, clicked) = ui.button(("answer", i), Rect::new(at.x, at.y, size.x, size.y), true);
            looks.push(look);
            if clicked {
                orders.push(order);
            }
        }
        ui.cover(ui.screen.top_band(ui.screen.size.y));
        if is_key_pressed(KeyCode::Y) || is_key_pressed(KeyCode::Enter) && ui.keys_are_free() {
            orders.push(SystemOrder::Answer(true));
        }
        if is_key_pressed(KeyCode::N) {
            orders.push(SystemOrder::Answer(false));
        }
        looks
    }

    fn draw_question(&self, question: &Question, looks: Vec<ButtonLook>, fonts: &Fonts, screen: &Screen) {
        let text = match question {
            Question::Overwrite { name, .. } => self.texts.fill("overwrite.dialog", &[("file_name", name)]),
            Question::Delete(name) => format!("Delete \"{}\"?", self.name_shown(name)),
            // the game has no such question: it loads at once
            Question::Load(name) => format!("Load \"{}\"? The current game will be lost.", self.name_shown(name)),
            Question::Restart => self.texts.get("restart_game.misc").to_string(),
            Question::NewScenario | Question::MainMenu => self.texts.get("confirm_exit.adventure_frame").to_string(),
            Question::Quit => self.texts.get("ask_quit").to_string(),
            Question::Notice(text) => text.clone(),
        };
        let window = Self::question_area(screen);
        draw_frame(&self.frame, screen, window);
        let answers = self.answers(question);
        let wide = answers.iter().any(|(text, _)| text.is_some());
        let size = if wide { self.large.area(Vec2::ZERO).size() } else { self.ok.area(Vec2::ZERO).size() };
        let inside = Rect::new(window.x + PADDING, window.y + PADDING, window.w - 2. * PADDING, window.h - 3. * PADDING - size.y);
        fonts.title.draw_centered(screen, &text, inside, Ink::RAISED);
        for (((text, order), at), look) in answers.iter().zip(self.answer_corners(answers.len(), size, screen)).zip(looks) {
            match (text, order) {
                (Some(text), _) => self.large.draw(screen, fonts, at, text, look),
                (None, SystemOrder::Answer(false)) => self.cancel.draw(screen, at, look),
                (None, _) => self.ok.draw(screen, at, look),
            }
        }
    }
}

fn by_letter(item: &Item) -> bool {
    item.choice.is_some() && item.letter.is_some_and(is_key_pressed)
}

/// A text with its end cut off so that it is not wider than `width`.
pub fn shortened(text: &str, width: f32, measure: impl Fn(&str) -> f32) -> String {
    if measure(text) <= width {
        return text.to_string();
    }
    let mut cut = text.to_string();
    while cut.pop().is_some() && measure(&format!("{cut}...")) > width {}
    format!("{cut}...")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_are_cut() {
        let measure = |text: &str| text.chars().count() as f32;
        assert_eq!(shortened("озеро", 5., measure), "озеро");
        assert_eq!(shortened("За озером", 6., measure), "За ...");
        assert_eq!(shortened("abcd", 0., measure), "...");
    }

    /// Every picture, place and text this file names is in the game's files.
    #[test]
    fn the_game_has_these_windows() {
        let Ok(res) = Resources::open(h4_formats::archive::data_dir(None)) else {
            println!("skipped: no game data");
            return;
        };
        // not the whole window: its fonts need a screen
        let load = |name: &str| Layers::load(&res, name).unwrap();
        let texts = Texts::load(&res).unwrap();
        let has = |layers: &Layers, names: &[&str]| names.iter().for_each(|name| assert!(layers.place(name).is_some(), "{name}"));
        has(&load("dialog.scroll_menu"), &["text_size", "top_bar", "frame 010", "background", "left", "right", "bottom_border", "bottom_border_size"]);
        let common = ["background", "title", "file_name", "file_time", "cancel_location", "scrollbar_location"];
        let (save, open) = (load("dialog.save_game"), load("dialog.load_game"));
        has(&save, &common);
        has(&open, &common);
        has(&save, &["edit_box", "save_location"]);
        has(&open, &["load_location"]);
        for line in 1..=LINES {
            has(&save, &[&format!("line {line:02}")]);
            has(&open, &[&format!("line {line:02}")]);
        }
        let places = ["background", "map_name", "map_description", "map_description_title", "victory_condition", "victory_title", "loss_condition", "loss_title"];
        let scenario = load("dialog.scenario_information");
        has(&scenario, &places);
        has(&scenario, &["teams", "flag_1", "flag_6", "difficulty", "map_difficulty", "map_difficulty_text", "player_difficulty", "player_difficulty_text", "back"]);
        has(&load("button.large"), &["released", "released_text", "pressed", "pressed_text", "disabled", "disabled_text"]);
        has(&load("icons.flags.55"), &COLORS);
        has(&load("icons.difficulty_60"), &DIFFICULTIES.map(|(picture, _)| picture));
        let known = |key: &str| assert_ne!(texts.get(key), key, "no text {key}");
        for menu in [Menu::System, Menu::Game, Menu::New] {
            menu.items().iter().for_each(|item| known(item.key));
        }
        for key in ["save_game.dialog", "load_game.dialog", "save.dialog", "load.dialog", "cancel", "overwrite.dialog", "restart_game.misc", "confirm_exit.adventure_frame", "ask_quit", "default_victory_condition", "default_loss_condition"] {
            known(key);
        }
        for key in ["auto_save_this_turn.misc", "auto_save_last_turn.misc", "auto_save_failed.misc", "day.text", "red.color", "teal.color"] {
            known(key);
        }
        for key in ["quit_dialog_quit", "quit_dialog_save_and_quit", "quit_dialog_cancel"] {
            assert!(texts.help("combat_options", key).is_some(), "{key}");
        }
    }
}
