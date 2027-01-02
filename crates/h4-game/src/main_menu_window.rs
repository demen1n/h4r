//! The pictures of [`crate::main_menu`]: the main menu (`menu.main.*`), the list of maps
//! (`dialog.new_game`) and the players of the chosen one (`dialog.new_game_options`). What was
//! clicked or typed is returned as orders. See `decomp/main_menu.md`.

use h4_formats::archive::Resources;
use h4_formats::bitmap_raw::BitmapRaw;
use h4_formats::map::PlayerSlot;
use h4_ui::{font_for_height, Align, ButtonLook, Ink, Layers, Screen, TextFont, Ui};
use macroquad::prelude::*;

use crate::fonts::Fonts;
use crate::main_menu::{MainMenu, MenuOrder, MenuPage};
use crate::map_list::{Column, MapEntry};
use crate::map_panel::scrolled_to;
use crate::system_window::{press, shortened, LargeButton, DIFFICULTIES, GRAY, POINTED};
use crate::texts::Texts;
use crate::town_list::{ends_of_scrollbar, Scrollbar};
use crate::windows::COLORS;

/// The main menu is painted for three sizes of the screen.
const SETS: [(&str, Vec2); 3] = [("0800", vec2(800., 600.)), ("1024", vec2(1024., 768.)), ("1280", vec2(1280., 1024.))];
/// The buttons: their pictures, the key of their text, and what they do if they do anything.
/// The game over a network doesn't exist yet.
const BUTTONS: [(&str, &str, Option<MenuOrder>); 5] = [
    ("New_Game", "new_game.main_menu", Some(MenuOrder::NewGame)),
    ("Load_Game", "load_game.main_menu", Some(MenuOrder::LoadGame)),
    ("Options", "options.main_menu", Some(MenuOrder::Options)),
    ("Network", "multiplayer.main_menu", None),
    ("Quit", "quit.main_menu", Some(MenuOrder::Quit)),
];
/// Lines in the list of maps (`Map_1` to `Map_10`).
const LINES: usize = 10;
/// The icons over the columns of the list.
const COLUMNS: [(&str, Column); 6] = [
    ("Size", Column::Size),
    ("Difficulty", Column::Difficulty),
    ("Players", Column::Players),
    ("Humans", Column::Humans),
    ("Allies", Column::Allies),
    ("Map_Type", Column::Kind),
];
/// The signs of the town types in `icons.flags.38`, in the order of the game (`TOWN_TYPES`).
const ALIGNMENTS: [&str; 6] = ["Life", "Order", "Death", "Chaos", "Nature", "Might"];

/// Which of the three sets of buttons goes into a screen: the largest that does.
fn set_for(screen: Vec2) -> usize {
    SETS.iter().rposition(|(_, size)| size.x <= screen.x && size.y <= screen.y).unwrap_or(0)
}

/// Which picture lies behind them: the smallest that needn't be enlarged, in real pixels.
fn picture_for(pixels: Vec2) -> usize {
    SETS.iter().position(|(_, size)| size.x >= pixels.x && size.y >= pixels.y).unwrap_or(SETS.len() - 1)
}

/// The part of a picture that fills a window of other proportions. (Ours: the game has only
/// its three sizes.) What is too much is cut off below, because the title is above, or else
/// evenly from both sides.
fn part_shown(picture: Vec2, window: Vec2) -> Rect {
    let scale = (window.x / picture.x).max(window.y / picture.y);
    let size = (window / scale).min(picture);
    Rect::new((picture.x - size.x) / 2., 0., size.x, size.y)
}

/// Where the buttons of a set go on a larger screen: to the right edge, in the middle of its
/// height. (Ours too.)
fn corner_of_buttons(set: usize, screen: Vec2) -> Vec2 {
    let free = (screen - SETS[set].1).max(Vec2::ZERO);
    vec2(free.x, free.y / 2.).floor()
}

/// One size of the main menu.
struct TitleSet {
    layers: Layers,
    font: TextFont,
}

pub struct MainMenuWindow {
    sets: Vec<TitleSet>,
    /// The picture of the last size that was needed.
    picture: Option<(usize, Texture2D)>,
    list: Layers,
    setup: Layers,
    large: LargeButton,
    small: TextFont,
    bar: Scrollbar,
    /// By `GameState::difficulty`, for a line of the list and for the chosen map.
    difficulty_icons: Layers,
    difficulties: Layers,
    kinds: Layers,
    flags: Layers,
    checkbox: Layers,
    texts: Texts,
    /// The first line of the list on screen, and what was chosen in the last frame.
    first: usize,
    chosen: Option<usize>,
}

impl MainMenuWindow {
    pub fn load(res: &Resources) -> Result<MainMenuWindow, String> {
        let set = |&(name, _): &(&str, Vec2)| {
            let layers = Layers::load(res, &format!("menu.main.{name}"))?;
            let height = layers.place("New_Game_Text").map_or(0., |place| place.h);
            let font = TextFont::load(res, font_for_height(height as u32))?;
            Ok::<_, String>(TitleSet { layers, font })
        };
        Ok(MainMenuWindow {
            sets: SETS.iter().map(set).collect::<Result<_, _>>()?,
            picture: None,
            list: Layers::load(res, "dialog.new_game")?,
            setup: Layers::load(res, "dialog.new_game_options")?,
            large: LargeButton::load(res)?,
            small: TextFont::load(res, "prose_antique.12")?,
            bar: Scrollbar::load(res)?,
            difficulty_icons: Layers::load(res, "icons.difficulty")?,
            difficulties: Layers::load(res, "icons.difficulty_60")?,
            kinds: Layers::load(res, "icons.map_type")?,
            flags: Layers::load(res, "icons.flags.38")?,
            checkbox: Layers::load(res, "button.checkbox")?,
            texts: Texts::load(res)?,
            first: 0,
            chosen: None,
        })
    }

    /// Where the button "new game" is: its menu unrolls beside it.
    pub fn new_game_button(&self, screen: &Screen) -> Option<Rect> {
        let set = set_for(screen.size);
        Some(self.sets[set].layers.place("New_Game_Released")?.offset(corner_of_buttons(set, screen.size)))
    }

    /// Draw the open page, and tell what was clicked and typed. `covered`: a window lies over
    /// it and takes the mouse and the keys.
    pub fn show(&mut self, res: &Resources, menu: &MainMenu, fonts: &Fonts, covered: bool, ui: &mut Ui) -> Vec<MenuOrder> {
        let mut orders = Vec::new();
        self.draw_background(res);
        match menu.page() {
            MenuPage::Title => self.show_title(covered, ui, &mut orders),
            MenuPage::Maps => self.show_maps(menu, fonts, covered, ui, &mut orders),
            MenuPage::Setup => self.show_setup(menu, fonts, covered, ui, &mut orders),
        }
        if menu.page() != MenuPage::Title && !covered {
            if is_key_pressed(KeyCode::Escape) {
                orders.push(MenuOrder::Back);
            }
            // Enter presses what Tab has chosen, if anything
            if is_key_pressed(KeyCode::Enter) && ui.keys_are_free() {
                orders.push(if menu.page() == MenuPage::Maps { MenuOrder::Next } else { MenuOrder::Begin });
            }
        }
        orders
    }

    fn draw_background(&mut self, res: &Resources) {
        clear_background(BLACK);
        let window = vec2(screen_width(), screen_height());
        let wanted = picture_for(window * screen_dpi_scale());
        if self.picture.as_ref().is_none_or(|&(loaded, _)| loaded != wanted) {
            let name = format!("bitmap_raw.menu.main.{}.h4d", SETS[wanted].0);
            let picture = res.read(&name).and_then(|data| BitmapRaw::read(&data, &name));
            let texture = match picture {
                Ok(picture) => Texture2D::from_rgba8(picture.width as u16, picture.height as u16, &picture.to_rgba()),
                // the menu works without it; say so once
                Err(e) => {
                    log::error!("{e}");
                    Texture2D::empty()
                }
            };
            self.picture = Some((wanted, texture));
        }
        if let Some((_, texture)) = &self.picture {
            let source = part_shown(texture.size(), window);
            draw_texture_ex(texture, 0., 0., WHITE, DrawTextureParams { dest_size: Some(window), source: Some(source), ..Default::default() });
        }
    }

    fn show_title(&self, covered: bool, ui: &mut Ui, orders: &mut Vec<MenuOrder>) {
        let screen = ui.screen;
        let number = set_for(screen.size);
        let (TitleSet { layers, font }, corner) = (&self.sets[number], corner_of_buttons(number, screen.size));
        for (name, key, order) in &BUTTONS {
            let place = |part: &str| layers.place(&format!("{name}_{part}")).unwrap_or_default().offset(corner);
            let (look, clicked) = press(ui, *name, place("Released"), order.is_some(), covered);
            let picture = match look {
                ButtonLook::Pressed => "Pressed",
                ButtonLook::Highlighted => "Highlighted",
                // the game has no picture for a button that can't be used
                ButtonLook::Released | ButtonLook::Disabled => "Released",
            };
            layers.draw(&screen, &format!("{name}_{picture}"), corner);
            let ink = if order.is_some() { Ink::RAISED } else { GRAY };
            font.draw_centered(&screen, self.texts.get(key), place("Text"), ink);
            if let Some(order) = order.as_ref().filter(|_| clicked) {
                orders.push(order.clone());
            }
        }
        // whose game it is; in the lower left corner whatever the window
        if let Some(place) = layers.place("Copywright_Text") {
            let text = self.texts.get("x2_copyright.main_menu");
            // the Russian text is a line longer than its place, and grows upwards
            let height = (self.small.lines(text, place.w) as f32 * self.small.line_height()).max(place.h);
            let bottom = screen.size.y - (SETS[number].1.y - place.bottom());
            self.small.draw_in(&screen, text, Rect::new(place.x, bottom - height, place.w, height), Align::Left, Ink::light(WHITE));
        }
    }

    fn show_maps(&mut self, menu: &MainMenu, fonts: &Fonts, covered: bool, ui: &mut Ui, orders: &mut Vec<MenuOrder>) {
        let window = &self.list;
        let screen = ui.screen;
        let corner = middle_of(window, &screen);
        let place = |name: &str| window.place(name).unwrap_or_default().offset(corner);
        window.draw(&screen, "Background", corner);
        window.draw(&screen, "Choose_File_Grid", corner);
        window.draw(&screen, "Vertical_Line", corner);
        window.draw(&screen, "Description_Box", corner);

        // the heads of the columns sort the list
        let title = place("Map_Title");
        let (look, clicked) = press(ui, "sort_name", title, true, covered);
        if clicked {
            orders.push(MenuOrder::Sort(Column::Name));
        }
        let ink = if look == ButtonLook::Released { Ink::PLAIN } else { Ink { color: POINTED_TEXT, shadow: None } };
        fonts.title.draw_centered(&screen, self.help("scenarios"), title, ink);
        for (i, (name, column)) in COLUMNS.iter().enumerate() {
            let (look, clicked) = press(ui, ("sort", i), place(&format!("{name}_Released")), true, covered);
            let picture = match (look, name) {
                (ButtonLook::Pressed, _) => "Pressed",
                (ButtonLook::Highlighted, &"Map_Type") => "Highlighted's Outer Glow",
                (ButtonLook::Highlighted, _) => "Highlighted",
                _ => "Released",
            };
            window.draw(&screen, &format!("{name}_{picture}"), corner);
            if clicked {
                orders.push(MenuOrder::Sort(*column));
            }
        }

        // the list follows a line chosen by a script or a key, or moved by sorting
        let maps = menu.maps();
        if let Some(chosen) = menu.chosen().filter(|_| menu.chosen() != self.chosen) {
            self.first = scrolled_to(self.first, chosen, LINES);
        }
        self.chosen = menu.chosen();
        let last = maps.len().saturating_sub(LINES);
        let bar = place("Scrollbar");
        if last > 0 {
            if !covered {
                let (up, down) = ends_of_scrollbar(bar);
                let wheel = mouse_wheel().1;
                if ui.clickable("maps_up", up).clicked || wheel > 0. {
                    self.first = self.first.saturating_sub(1);
                }
                if ui.clickable("maps_down", down).clicked || wheel < 0. {
                    self.first += 1;
                }
                // between the arrows one goes by pages
                let way = Rect::new(bar.x, up.bottom(), up.w, down.y - up.bottom());
                if ui.clickable("maps_way", way).clicked {
                    let share = (ui.pointer().y - way.y) / way.h;
                    self.first = (share * (last + 1) as f32) as usize;
                }
            }
            self.first = self.first.min(last);
            self.bar.draw(&screen, bar, self.first as f32 / last as f32);
        } else {
            self.first = 0;
        }
        for (row, (index, map)) in maps.iter().enumerate().skip(self.first).take(LINES).enumerate() {
            let name = place(&format!("Map_{}", row + 1));
            let line = Rect::new(name.x, name.y, place("line_width").right() - name.x, name.h);
            let (look, clicked) = press(ui, ("map", index), line, true, covered);
            if clicked {
                orders.push(MenuOrder::Choose(index));
            }
            let chosen = menu.chosen() == Some(index);
            if chosen || look != ButtonLook::Released {
                let strength = if chosen { 1.4 } else { 0.7 };
                screen.fill(line, Color { a: POINTED.a * strength, ..POINTED });
            }
            let ink = Ink { color: if chosen { WHITE } else { BLACK }, shadow: None };
            self.draw_line(map, name, corner, fonts, &screen, ink);
        }

        if let Some(map) = menu.map() {
            self.draw_fitting(&map.header.description, place("Description"), fonts, &screen);
        } else {
            fonts.text.draw_in(&screen, "There are no maps: is the folder \"maps\" beside the game's \"data\"?", place("Description"), Align::Left, Ink::PLAIN);
        }
        let mut button = |name: &'static str, text: &str, order: MenuOrder, enabled: bool| {
            self.large_button(place(name).point(), name, text, enabled, covered, fonts, ui, || orders.push(order));
        };
        button("Back_Button", self.help("cancel"), MenuOrder::Back, true);
        button("Begin_Button", self.texts.get("new_map_next.misc"), MenuOrder::Next, menu.map().is_some());
        if covered || maps.is_empty() {
            return;
        }
        let steps = [(KeyCode::Down, 1), (KeyCode::Up, -1), (KeyCode::PageDown, LINES as isize), (KeyCode::PageUp, -(LINES as isize))];
        let step: isize = steps.into_iter().filter(|&(key, _)| is_key_pressed(key)).map(|(_, step)| step).sum();
        if let Some(chosen) = menu.chosen().filter(|_| step != 0) {
            let next = chosen.saturating_add_signed(step).min(maps.len() - 1);
            if next != chosen {
                orders.push(MenuOrder::Choose(next));
            }
        }
    }

    /// What the list tells about a map, each thing under its icon.
    fn draw_line(&self, map: &MapEntry, name: Rect, corner: Vec2, fonts: &Fonts, screen: &Screen, ink: Ink) {
        let font = &fonts.text;
        let text = shortened(&map.title, name.w - 8., |text| font.width(text));
        font.draw(screen, &text, vec2(name.x + 4., name.y + (name.h - font.line_height()) / 2.), ink);
        for (head, column) in &COLUMNS {
            let Some(head) = self.list.place(&format!("{head}_Released")) else { continue };
            let middle = corner.x + head.center().x;
            let cell = Rect::new(middle - 30., name.y, 60., name.h);
            let text = match column {
                Column::Size => map.size_name().to_string(),
                Column::Players => map.players().to_string(),
                Column::Humans => map.humans().to_string(),
                Column::Allies => map.teams().to_string(),
                Column::Difficulty => {
                    if let Some((picture, _)) = DIFFICULTIES.get(usize::from(map.header.difficulty)) {
                        draw_icon(&self.difficulty_icons, screen, picture, cell);
                    }
                    continue;
                }
                Column::Kind => {
                    let picture = ["original", "expansion", "expansion_2"].get(usize::from(map.header.expansion)).unwrap_or(&"original");
                    let end = if map.header.multiplayer { "_multiplayer" } else { "" };
                    draw_icon(&self.kinds, screen, &format!("{picture}{end}"), cell);
                    continue;
                }
                Column::Name => continue,
            };
            font.draw_centered(screen, &text, cell, ink);
        }
    }

    fn show_setup(&self, menu: &MainMenu, fonts: &Fonts, covered: bool, ui: &mut Ui, orders: &mut Vec<MenuOrder>) {
        let window = &self.setup;
        let screen = ui.screen;
        let corner = middle_of(window, &screen);
        let place = |name: &str| window.place(name).unwrap_or_default().offset(corner);
        window.draw(&screen, "background", corner);
        for (name, key) in [("Color_Title", "color.new_game"), ("Alignment_Title", "alignment.new_game"), ("Name_Title", "name.new_game"), ("Team_Title", "new_map_team.misc")] {
            self.small.draw_centered(&screen, self.texts.get(key), place(name), Ink::PLAIN);
        }
        let Some(map) = menu.map() else { return };
        for (row, player) in map.header.players.iter().enumerate() {
            self.show_player(row, player, menu, map, corner, fonts, covered, ui, orders);
        }

        let header = &map.header;
        let victory = header.victory_text.as_deref().unwrap_or(self.texts.get("default_victory_condition"));
        let loss = header.loss_text.as_deref().unwrap_or(self.texts.get("default_loss_condition"));
        let conditions = format!(
            "{}{victory}\n\n{}{loss}",
            self.texts.get("new_map_win_condition.misc"),
            self.texts.get("new_map_loss_condition.misc"),
        );
        self.draw_fitting(&conditions, place("victory_loss_Condition"), fonts, &screen);
        // the game has no place for the name here; it is above the description
        self.draw_fitting(&format!("{}\n\n{}", map.title, header.description), place("Map_Description"), fonts, &screen);

        // neutral guards: pressed while they may leave their places
        let (look, clicked) = press(ui, "guards", place("Creature_Guard_Released"), true, covered);
        let pointed = matches!(look, ButtonLook::Highlighted | ButtonLook::Pressed);
        let picture = match (menu.guards_stay(), pointed) {
            (true, false) => "Creature_Guard_Released",
            (true, true) => "Creature_Guard_Highlighted",
            (false, false) => "Creature_Guard_Pressed",
            (false, true) => "Creature_Guard_Highlighted_Pressed",
        };
        window.draw(&screen, picture, corner);
        if clicked {
            orders.push(MenuOrder::Guards);
        }
        self.small.draw_centered(&screen, self.texts.get("new_map_guards_move.misc"), place("creature_guard_text"), Ink::PLAIN);

        window.draw(&screen, "Player_Difficulty_Box", corner);
        if let Some((picture, key)) = DIFFICULTIES.get(menu.difficulty()) {
            self.difficulties.draw(&screen, picture, place("Player_Difficulty").point());
            fonts.text.draw_centered(&screen, self.texts.get(key), place("Difficulty_Text"), Ink::PLAIN);
        }
        for (side, to) in [("Left", menu.easier()), ("Right", menu.harder())] {
            let (look, clicked) = press(ui, side, place(&format!("{side}_Released")), to.is_some(), covered);
            let picture = match look {
                ButtonLook::Released => "Released",
                ButtonLook::Highlighted => "Highlighted",
                ButtonLook::Pressed => "Pressed",
                ButtonLook::Disabled => "Disabled",
            };
            window.draw(&screen, &format!("{side}_{picture}"), corner);
            if let Some(difficulty) = to.filter(|_| clicked) {
                orders.push(MenuOrder::Difficulty(difficulty));
            }
        }
        // turns can't be limited yet
        fonts.text.draw_centered(&screen, self.texts.get("new_map_turn_length_11.misc"), place("Turn_Duration"), Ink::PLAIN);
        let mut button = |name: &'static str, text: &str, order: MenuOrder, enabled: bool| {
            self.large_button(place(name).point(), name, text, enabled, covered, fonts, ui, || orders.push(order));
        };
        button("Back_Button", self.help("cancel"), MenuOrder::Back, true);
        button("Begin_Button", self.help("begin"), MenuOrder::Begin, menu.is_ready());
    }

    /// One color: its flag with the sign of its towns, who plays it, and its team.
    #[allow(clippy::too_many_arguments)] // all of them only pass through
    fn show_player(&self, row: usize, player: &PlayerSlot, menu: &MainMenu, map: &MapEntry, corner: Vec2, fonts: &Fonts, covered: bool, ui: &mut Ui, orders: &mut Vec<MenuOrder>) {
        let window = &self.setup;
        let screen = ui.screen;
        let y = |row: usize| window.place(&format!("Player_{}", row + 1)).map_or(0., |place| place.y);
        // everything is painted in the first line
        let corner = corner + vec2(0., y(row) - y(0));
        let place = |name: &str| window.place(name).unwrap_or_default().offset(corner);
        // (only the upper half of this picture is the frame of a line)
        window.draw(&screen, "Player_Background", corner);
        let flag = place("Player_Flag").point();
        if let Some(color) = COLORS.get(usize::from(player.color)) {
            self.flags.draw(&screen, color, flag);
        }
        // several kinds of towns: the game picks one at the beginning
        let only = (0..ALIGNMENTS.len()).find(|&i| player.town_types == 1 << i);
        self.flags.draw(&screen, only.map_or("Random", |i| ALIGNMENTS[i]), flag);

        let person = menu.humans().iter().position(|&color| color == player.color);
        let who = match person {
            Some(number) => format!("{} {}", self.texts.get("player.new_game"), number + 1),
            None => self.texts.get("computer.new_game").to_string(),
        };
        fonts.title.draw_centered(&screen, &who, place("Player_Name"), Ink::PLAIN);
        let (look, clicked) = press(ui, ("human", row), place("human_checkbox"), player.playable, covered);
        let pointed = matches!(look, ButtonLook::Highlighted | ButtonLook::Pressed);
        let picture = match (person.is_some(), pointed) {
            _ if !player.playable => "Disabled",
            (true, true) => "Highlighted_Pressed",
            (true, false) => "Pressed",
            (false, true) => "Highlighted",
            (false, false) => "Released",
        };
        self.checkbox.draw(&screen, picture, place("human_checkbox").point());
        if clicked {
            orders.push(MenuOrder::Human(player.color));
        }
        if let Some(team) = map.header.teams.iter().position(|team| team & (1 << player.color) != 0) {
            self.flags.draw(&screen, &format!("team_{}", team + 1), place("Team_Flag").point());
        }
    }

    /// The game's wide button; `act` is called when it was clicked.
    #[allow(clippy::too_many_arguments)] // all of them only pass through
    fn large_button(&self, at: Vec2, id: &'static str, text: &str, enabled: bool, covered: bool, fonts: &Fonts, ui: &mut Ui, act: impl FnOnce()) {
        let (look, clicked) = press(ui, id, self.large.area(at), enabled, covered);
        self.large.draw(&ui.screen, fonts, at, text, look);
        if clicked {
            act();
        }
    }

    /// What the game calls an element of these windows.
    fn help(&self, element: &'static str) -> &str {
        self.texts.help("file_open", element).map_or(element, |help| &help.name)
    }

    /// A text in the usual font, or in a smaller one if it is long.
    fn draw_fitting(&self, text: &str, area: Rect, fonts: &Fonts, screen: &Screen) {
        let fits = |font: &TextFont| font.lines(text, area.w) as f32 * font.line_height() <= area.h;
        let font = if fits(&fonts.text) { &fonts.text } else { &self.small };
        font.draw_in(screen, text, area, Align::Left, Ink::PLAIN);
    }
}

/// The head of a column under the mouse.
const POINTED_TEXT: Color = Color::new(0., 0., 200. / 255., 1.);

/// Where a window of 800x600 goes.
fn middle_of(window: &Layers, screen: &Screen) -> Vec2 {
    let size = window.place("background").unwrap_or_default().size();
    ((screen.size - size) / 2.).max(Vec2::ZERO).floor()
}

/// A picture in the middle of a cell of the list.
fn draw_icon(icons: &Layers, screen: &Screen, name: &str, cell: Rect) {
    if let Some(place) = icons.place(name) {
        icons.draw(screen, name, (cell.center() - place.center()).round());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_fits_any_window() {
        let sets = [(vec2(800., 600.), 0), (vec2(1023., 900.), 0), (vec2(1600., 800.), 1), (vec2(1280., 1024.), 2)];
        for (screen, set) in sets {
            assert_eq!(set_for(screen), set, "{screen}");
            assert!((corner_of_buttons(set, screen) + SETS[set].1).cmple(screen).all());
        }
        assert_eq!([800., 1000., 2000.].map(|x| picture_for(vec2(x, 600.))), [0, 1, 2]);
    }

    #[test]
    fn the_picture_fills_the_window_and_keeps_its_title() {
        let picture = vec2(1280., 1024.);
        assert_eq!(part_shown(picture, vec2(640., 512.)), Rect::new(0., 0., 1280., 1024.));
        assert_eq!(part_shown(picture, vec2(2560., 1024.)), Rect::new(0., 0., 1280., 512.));
        assert_eq!(part_shown(picture, vec2(512., 1024.)), Rect::new(384., 0., 512., 1024.));
    }

    /// Every picture, place and text this file names is in the game's files.
    #[test]
    fn the_game_has_these_windows() {
        let Ok(res) = Resources::open(h4_formats::archive::data_dir(None)) else {
            println!("skipped: no game data");
            return;
        };
        let texts = Texts::load(&res).unwrap();
        let has = |resource: &str, names: &[&str]| {
            let layers = Layers::load(&res, resource).unwrap();
            names.iter().for_each(|name| assert!(layers.place(name).is_some(), "{resource}: {name}"));
        };
        for (set, _) in SETS {
            for (button, _, _) in &BUTTONS {
                for part in ["Released", "Highlighted", "Pressed", "Text"] {
                    has(&format!("menu.main.{set}"), &[&format!("{button}_{part}")]);
                }
            }
            has(&format!("menu.main.{set}"), &["Copywright_Text"]);
            let name = format!("bitmap_raw.menu.main.{set}.h4d");
            BitmapRaw::read(&res.read(&name).unwrap(), &name).unwrap();
        }
        let list = ["Background", "Choose_File_Grid", "Vertical_Line", "Description_Box", "Description", "Map_Title", "Scrollbar", "line_width", "Back_Button", "Begin_Button", "Map_Type_Highlighted's Outer Glow"];
        has("dialog.new_game", &list);
        for (column, _) in COLUMNS {
            has("dialog.new_game", &[&format!("{column}_Released"), &format!("{column}_Pressed")]);
        }
        for line in 1..=LINES {
            has("dialog.new_game", &[&format!("Map_{line}")]);
        }
        let setup = [
            "background", "Color_Title", "Alignment_Title", "Name_Title", "Team_Title", "Player_1", "Player_6", "Player_Background", "Player_Flag", "Player_Name",
            "human_checkbox", "Team_Flag", "victory_loss_Condition", "Map_Description", "Creature_Guard_Released", "Creature_Guard_Highlighted_Pressed",
            "creature_guard_text", "Player_Difficulty", "Player_Difficulty_Box", "Difficulty_Text", "Left_Released", "Right_Disabled", "Turn_Duration", "Back_Button", "Begin_Button",
        ];
        has("dialog.new_game_options", &setup);
        has("icons.difficulty", &DIFFICULTIES.map(|(picture, _)| picture));
        has("icons.map_type", &["original", "expansion", "expansion_2", "original_multiplayer", "expansion_multiplayer", "expansion_2_multiplayer"]);
        has("icons.flags.38", &COLORS);
        has("icons.flags.38", &ALIGNMENTS);
        has("icons.flags.38", &["Random", "team_1", "team_6"]);
        has("button.checkbox", &["Released", "Highlighted", "Pressed", "Highlighted_Pressed", "Disabled"]);
        let keys = [
            "x2_copyright.main_menu", "color.new_game", "alignment.new_game", "name.new_game", "player.new_game", "computer.new_game", "new_map_team.misc", "new_map_next.misc",
            "new_map_win_condition.misc", "new_map_loss_condition.misc", "new_map_guards_move.misc", "new_map_turn_length_11.misc", 
        ];
        for key in keys.into_iter().chain(BUTTONS.iter().map(|&(_, key, _)| key)) {
            assert_ne!(texts.get(key), key, "no text {key}");
        }
        for element in ["scenarios", "begin", "cancel"] {
            assert!(texts.help("file_open", element).is_some(), "{element}");
        }
    }
}
