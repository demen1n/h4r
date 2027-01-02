//! The main menu, the choice of a map, and who plays it. Here is only what is open and what an
//! order does to it; the pictures and the mouse are in [`crate::main_menu_window`]. The small
//! menu under "new game" and the list of saved games are those of [`crate::system`].
//!
//! Every click and key becomes a [`MenuOrder`], the same as one from a script. What ends the
//! menu comes out as an [`Outcome`], and the main loop does it. See `decomp/main_menu.md`.

use std::path::PathBuf;

use h4_state::Color;

use crate::map_list::{self, Column, MapEntry};
use crate::system::{Menu, Purpose, System, SystemOrder};

/// "Intermediate" (see `GameState::difficulty`), until a person chooses another.
pub const DIFFICULTY: usize = 1;
/// How many difficulties there are.
const DIFFICULTIES: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuPage {
    Title,
    Maps,
    /// Who plays the chosen map, and how hard it is.
    Setup,
}

/// A game to begin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewGame {
    pub map: PathBuf,
    /// The colors that people play; the computer plays the others.
    pub humans: Vec<Color>,
    pub difficulty: usize,
    pub guards_stay: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Begin(NewGame),
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuOrder {
    /// The buttons of the main menu.
    NewGame,
    LoadGame,
    Options,
    Quit,
    /// A line of the list of maps, from 0.
    Choose(usize),
    /// The map with this file name, or else the first whose name begins so.
    Find(String),
    Sort(Column),
    /// From the list to the chosen map.
    Next,
    Back,
    /// A person plays this color, or the computer again.
    Human(Color),
    Difficulty(usize),
    /// Whether neutral guards leave their places to attack.
    Guards,
    Begin,
}

impl MenuOrder {
    /// `newgame`, `loadgame`, `options`, `quitgame` (the buttons); in the list `map N` or `map NAME` and
    /// `sort COLUMN` (see [`Column::parse`]), `next`; for the chosen map `human COLOR`,
    /// `difficulty N`, `guards`, `begin`; `back` in both.
    pub fn parse(s: &str) -> Option<MenuOrder> {
        let (word, rest) = s.trim().split_once(' ').unwrap_or((s.trim(), ""));
        let rest = rest.trim();
        Some(match word {
            "newgame" => MenuOrder::NewGame,
            "loadgame" => MenuOrder::LoadGame,
            "options" => MenuOrder::Options,
            "quitgame" => MenuOrder::Quit,
            "map" => rest.parse().map_or_else(|_| MenuOrder::Find(rest.into()), MenuOrder::Choose),
            "sort" => MenuOrder::Sort(Column::parse(rest)?),
            "next" => MenuOrder::Next,
            "back" => MenuOrder::Back,
            "human" => MenuOrder::Human(rest.parse().ok()?),
            "difficulty" => MenuOrder::Difficulty(rest.parse().ok()?),
            "guards" => MenuOrder::Guards,
            "begin" => MenuOrder::Begin,
            _ => return None,
        })
    }
}

pub struct MainMenu {
    /// Where the maps are.
    folder: PathBuf,
    page: MenuPage,
    maps: Vec<MapEntry>,
    /// A line of the list.
    chosen: Option<usize>,
    sorted: (Column, bool),
    humans: Vec<Color>,
    difficulty: usize,
    guards_stay: bool,
}

impl MainMenu {
    pub fn new(folder: PathBuf, guards_stay: bool) -> MainMenu {
        MainMenu {
            folder,
            page: MenuPage::Title,
            maps: Vec::new(),
            chosen: None,
            sorted: (Column::Name, false),
            humans: Vec::new(),
            difficulty: DIFFICULTY,
            guards_stay,
        }
    }

    pub fn page(&self) -> MenuPage {
        self.page
    }

    pub fn maps(&self) -> &[MapEntry] {
        &self.maps
    }

    pub fn chosen(&self) -> Option<usize> {
        self.chosen
    }

    pub fn map(&self) -> Option<&MapEntry> {
        self.maps.get(self.chosen?)
    }

    pub fn humans(&self) -> &[Color] {
        &self.humans
    }

    pub fn difficulty(&self) -> usize {
        self.difficulty
    }

    pub fn guards_stay(&self) -> bool {
        self.guards_stay
    }

    /// Whether the harder (or easier) difficulty exists.
    pub fn harder(&self) -> Option<usize> {
        Some(self.difficulty + 1).filter(|&d| d < DIFFICULTIES)
    }

    pub fn easier(&self) -> Option<usize> {
        self.difficulty.checked_sub(1)
    }

    pub fn open_title(&mut self) {
        self.page = MenuPage::Title;
    }

    /// The list is read anew every time: somebody may have put a map there.
    pub fn open_maps(&mut self) {
        let before = self.map().map(|map| map.path.clone());
        self.maps = map_list::read(&self.folder);
        self.sort(before);
        self.page = MenuPage::Maps;
    }

    /// Put the list in order; `chosen` stays chosen wherever it goes.
    fn sort(&mut self, chosen: Option<PathBuf>) {
        let (column, backwards) = self.sorted;
        map_list::sort(&mut self.maps, column, backwards);
        // something is always chosen, so that the description isn't empty
        let at = chosen.and_then(|path| self.maps.iter().position(|map| map.path == path)).unwrap_or(0);
        self.chosen = Some(at).filter(|&at| at < self.maps.len());
    }

    /// An order changes what is open, here or in the windows of `system`.
    pub fn carry_out(&mut self, order: MenuOrder, system: &mut System) -> Option<Outcome> {
        match (self.page, order) {
            (MenuPage::Title, MenuOrder::NewGame) => {
                system.carry_out(SystemOrder::Open(Menu::New));
            }
            (MenuPage::Title, MenuOrder::LoadGame) => system.open_files(Purpose::Load),
            (MenuPage::Title, MenuOrder::Options) => system.open_options(),
            (MenuPage::Title, MenuOrder::Quit) => return Some(Outcome::Quit),
            // the second click on a line is like the button
            (MenuPage::Maps, MenuOrder::Choose(index)) if self.chosen == Some(index) => self.open_setup(),
            (MenuPage::Maps, MenuOrder::Choose(index)) if index < self.maps.len() => self.chosen = Some(index),
            (MenuPage::Maps, MenuOrder::Find(name)) => match self.find(&name) {
                Some(index) => self.chosen = Some(index),
                None => log::warn!("there is no map {name:?}"),
            },
            (MenuPage::Maps, MenuOrder::Sort(column)) => {
                // a second click turns the order around
                let (before, backwards) = self.sorted;
                self.sorted = (column, before == column && !backwards);
                self.sort(self.map().map(|map| map.path.clone()));
            }
            (MenuPage::Maps, MenuOrder::Next) => self.open_setup(),
            (MenuPage::Maps, MenuOrder::Back) => self.page = MenuPage::Title,
            (MenuPage::Setup, MenuOrder::Back) => self.page = MenuPage::Maps,
            (MenuPage::Setup, MenuOrder::Human(color)) => self.change_player(color),
            (MenuPage::Setup, MenuOrder::Difficulty(d)) if d < DIFFICULTIES => self.difficulty = d,
            (MenuPage::Setup, MenuOrder::Guards) => self.guards_stay = !self.guards_stay,
            (MenuPage::Setup, MenuOrder::Begin) if self.is_ready() => return self.new_game().map(Outcome::Begin),
            (page, order) => log::warn!("order {order:?} skipped: not possible in {page:?}"),
        }
        None
    }

    fn find(&self, name: &str) -> Option<usize> {
        let wanted = name.to_lowercase();
        let file = |map: &MapEntry| map.path.file_stem().map(|stem| stem.to_string_lossy().to_lowercase());
        let by_file = self.maps.iter().position(|map| file(map).as_deref() == Some(wanted.as_str()));
        by_file.or_else(|| self.maps.iter().position(|map| map.title.to_lowercase().starts_with(&wanted)))
    }

    /// At first one person plays, the first color possible, as in the game.
    fn open_setup(&mut self) {
        let Some(map) = self.map() else { return };
        self.humans = map.header.players.iter().filter(|p| p.playable).map(|p| p.color).take(1).collect();
        self.page = MenuPage::Setup;
    }

    fn change_player(&mut self, color: Color) {
        if self.humans.contains(&color) {
            self.humans.retain(|&c| c != color);
        } else if self.map().is_some_and(|map| map.header.players.iter().any(|p| p.color == color && p.playable)) {
            self.humans.push(color);
            self.humans.sort_unstable();
        } else {
            log::warn!("people can't play color {color} here");
        }
    }

    /// Without a single person nobody could even leave the game.
    pub fn is_ready(&self) -> bool {
        !self.humans.is_empty()
    }

    fn new_game(&self) -> Option<NewGame> {
        let map = self.map()?.path.clone();
        Some(NewGame { map, humans: self.humans.clone(), difficulty: self.difficulty, guards_stay: self.guards_stay })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Options;
    use crate::map_list::tests::entry;
    use crate::saves::tests::saves_for;

    /// The list of maps is open.
    fn menu() -> MainMenu {
        let mut menu = MainMenu::new("no such folder".into(), false);
        menu.open_maps();
        menu.maps = vec![entry("За озером", 76, &[false, true, true], &[1, 2, 4]), entry("Арена", 304, &[true, true], &[1, 2])];
        menu.sort(None);
        menu
    }

    fn orders(menu: &mut MainMenu, script: &str) -> Option<Outcome> {
        let mut system = System::new(saves_for("main-menu"), Options::for_test());
        script.split(';').map(|s| menu.carry_out(MenuOrder::parse(s).unwrap(), &mut system)).last().flatten()
    }

    #[test]
    fn a_game_begins_with_one_person_on_the_first_color_possible() {
        let mut menu = menu();
        assert_eq!(menu.map().map(|map| map.title.as_str()), Some("Арена"));
        let begun = orders(&mut menu, "map за оз;next;begin");
        let game = NewGame { map: "За озером.h4c".into(), humans: vec![1], difficulty: DIFFICULTY, guards_stay: false };
        assert_eq!(begun, Some(Outcome::Begin(game.clone())));
        let begun = orders(&mut menu, "human 2;difficulty 4;guards;begin");
        assert_eq!(begun, Some(Outcome::Begin(NewGame { humans: vec![1, 2], difficulty: 4, guards_stay: true, ..game })));
        assert_eq!((menu.harder(), menu.easier()), (None, Some(3)));
    }

    #[test]
    fn somebody_has_to_play() {
        let mut menu = menu();
        orders(&mut menu, "map За озером;next;human 1");
        assert!(!menu.is_ready());
        // the map leaves color 0 to the computer, and there is no color 5
        assert_eq!(orders(&mut menu, "human 0;human 5;difficulty 9;begin"), None);
        assert_eq!((menu.humans(), menu.difficulty()), (&[][..], DIFFICULTY));
        // another visit begins as the first
        orders(&mut menu, "back;next");
        assert_eq!(menu.humans(), [1]);
    }

    #[test]
    fn the_chosen_map_stays_chosen() {
        let mut menu = menu();
        orders(&mut menu, "map 1;sort size");
        assert_eq!((menu.chosen(), menu.map().unwrap().header.size), (Some(0), 76));
        orders(&mut menu, "sort size");
        assert_eq!((menu.chosen(), menu.map().unwrap().header.size), (Some(1), 76));
        // clicked twice
        orders(&mut menu, "map 0;map 0");
        assert_eq!(menu.page(), MenuPage::Setup);
        orders(&mut menu, "back;back");
        assert_eq!(menu.page(), MenuPage::Title);
    }

    #[test]
    fn an_empty_folder_is_not_an_error() {
        let mut menu = MainMenu::new("no such folder".into(), false);
        menu.open_maps();
        assert_eq!((menu.chosen(), orders(&mut menu, "map 0;next")), (None, None));
        assert_eq!(menu.page(), MenuPage::Maps);
    }

    #[test]
    fn the_buttons_open_the_windows_of_the_system() {
        let mut menu = MainMenu::new("no such folder".into(), false);
        let mut system = System::new(saves_for("main-menu-buttons"), Options::for_test());
        assert_eq!(menu.carry_out(MenuOrder::NewGame, &mut system), None);
        assert!(system.is_open());
        menu.carry_out(MenuOrder::LoadGame, &mut system);
        assert!(system.is_open());
        assert_eq!(menu.carry_out(MenuOrder::Quit, &mut system), Some(Outcome::Quit));
    }
}
