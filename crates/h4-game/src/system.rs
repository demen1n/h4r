//! The menus of the adventure map and what they lead to: saving, loading, beginning again and
//! leaving. Here is only what is open and what an order does to it; the pictures and the mouse
//! are in [`crate::system_window`].
//!
//! Every click and key becomes a [`SystemOrder`], the same as one from a script. What changes
//! the game itself comes out as a [`Deed`], and the main loop does it.

use std::path::PathBuf;

use macroquad::prelude::KeyCode;

use crate::settings::{Key, Options, Settings};
use crate::saves::{can_be_in_name, check_name, Entry, Saves, LONGEST_NAME};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    System,
    Game,
    /// Under "new game" of the main menu.
    New,
}

/// A line of a menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Item {
    /// Its text in `strings.Text`; scripts call it so too.
    pub key: &'static str,
    /// The letter in `strings.Text` (`<key>.hot_keys`).
    pub letter: Option<KeyCode>,
    /// `None`: what it is for doesn't exist here yet.
    pub choice: Option<Choice>,
}

/// What the lines of the menus do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Load,
    Save,
    Restart,
    Quit,
    /// What the map is about.
    Scenario,
    Marketplace,
    Options,
    /// To the list of maps.
    NewScenario,
    MainMenu,
}

const fn item(key: &'static str, letter: Option<KeyCode>, choice: Option<Choice>) -> Item {
    Item { key, letter, choice }
}

/// In the order of the exe (`a5ca0`). There is one more, "retire", only among several people.
const SYSTEM_ITEMS: [Item; 8] = [
    item("new_scenario", Some(KeyCode::N), Some(Choice::NewScenario)),
    item("new_campaign", Some(KeyCode::C), None),
    item("load_game", Some(KeyCode::L), Some(Choice::Load)),
    item("save_game", Some(KeyCode::S), Some(Choice::Save)),
    item("restart_game", Some(KeyCode::R), Some(Choice::Restart)),
    item("options", Some(KeyCode::O), Some(Choice::Options)),
    item("main_menu", Some(KeyCode::M), Some(Choice::MainMenu)),
    item("quit", Some(KeyCode::X), Some(Choice::Quit)),
];

/// The same for the game menu (`ba490`).
const GAME_ITEMS: [Item; 11] = [
    item("scenario_information", Some(KeyCode::I), Some(Choice::Scenario)),
    item("kingdom_overview", Some(KeyCode::K), None),
    item("quests", Some(KeyCode::Q), None),
    item("marketplace", Some(KeyCode::M), Some(Choice::Marketplace)),
    item("thieves_guild", Some(KeyCode::G), None),
    item("trade", Some(KeyCode::R), None),
    item("view_world", Some(KeyCode::V), None),
    item("view_puzzle", Some(KeyCode::P), None),
    item("dig_treasure", Some(KeyCode::D), None),
    item("view_caravans", Some(KeyCode::A), None),
    item("replay_turn", Some(KeyCode::L), None),
];

/// Of the main menu (`36e6d0`). There are two more, the campaigns of the expansions.
const NEW_ITEMS: [Item; 3] = [
    item("main_menu_scenario.misc", None, Some(Choice::NewScenario)),
    item("main_menu_campaign.misc", None, None),
    item("main_menu_tutorial.misc", None, None),
];

impl Menu {
    pub fn items(self) -> &'static [Item] {
        match self {
            Menu::System => &SYSTEM_ITEMS,
            Menu::Game => &GAME_ITEMS,
            Menu::New => &NEW_ITEMS,
        }
    }
}

/// What the list of saved games is open for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Load,
    Save,
    SaveAndQuit,
}

/// The window with the list of saved games.
#[derive(Debug, Clone, PartialEq)]
pub struct Files {
    pub purpose: Purpose,
    pub entries: Vec<Entry>,
    /// A line of the list.
    pub chosen: Option<usize>,
    /// The name to save under, as far as it is typed.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Page {
    Menu(Menu),
    Files(Files),
    /// What the map is about and how it is won.
    Scenario,
    /// The settings, and what they were when the window was opened.
    Options(Settings),
}

/// What has to be answered first. It lies over the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    /// There is a saved game with this name.
    Overwrite { name: String, quit: bool },
    Delete(String),
    /// The game that is being played will be lost.
    Load(String),
    Restart,
    /// The same, to begin another map or to go to the main menu.
    NewScenario,
    MainMenu,
    /// Besides yes and no one can save first.
    Quit,
    /// Nothing to answer: something has gone wrong.
    Notice(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemOrder {
    Open(Menu),
    /// A line of the open menu, by its key.
    Item(String),
    /// A line of the list of saved games, from 0.
    File(usize),
    /// The whole name to save under.
    Name(String),
    /// A letter is added to the name, or the last one goes.
    Type(char),
    Erase,
    /// A setting of the open window.
    Set(Key, u32),
    /// Save or load what is chosen, or keep the settings.
    Confirm,
    /// Ask whether to delete the chosen file.
    Delete,
    Answer(bool),
    /// Instead of an answer to [`Question::Quit`].
    SaveAndQuit,
    /// Away with the question, or else back to the game.
    Close,
}

impl SystemOrder {
    /// `system` and `gamemenu` (the two menus), `item KEY` (of the open one, such as
    /// `item save_game`), `file N`, `name TEXT`, `confirm`, `delete`, `savequit`; in the
    /// window of settings `set NAME VALUE`, with the names and values of its file, such as
    /// `set music_volume 40` or `set quick_combat on`, then `confirm`. `yes`, `no` and `close` are the same words as elsewhere, see [`System::answer`].
    pub fn parse(s: &str) -> Option<SystemOrder> {
        let (word, rest) = s.trim().split_once(' ').unwrap_or((s.trim(), ""));
        let rest = rest.trim();
        match word {
            "system" => Some(SystemOrder::Open(Menu::System)),
            "gamemenu" => Some(SystemOrder::Open(Menu::Game)),
            "item" => Some(SystemOrder::Item(rest.to_string())),
            "file" => rest.parse().ok().map(SystemOrder::File),
            "name" => Some(SystemOrder::Name(rest.to_string())),
            "set" => {
                let (name, value) = rest.split_once(' ')?;
                let key = Key::from_name(name)?;
                let value = key.parse(value.trim()).inspect_err(|e| log::warn!("{e}")).ok()?;
                Some(SystemOrder::Set(key, value))
            }
            "confirm" => Some(SystemOrder::Confirm),
            "delete" => Some(SystemOrder::Delete),
            "savequit" => Some(SystemOrder::SaveAndQuit),
            _ => None,
        }
    }
}

/// What is to be done with the game itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Deed {
    Save { name: String, quit: bool },
    Load(PathBuf),
    Restart,
    /// Away from this game, to the list of maps or to the main menu.
    NewScenario,
    MainMenu,
    /// Trade: a window of the game, not of the menus.
    Marketplace,
    Quit,
}

/// What is open over the map or the main menu, if anything.
pub struct System {
    pub saves: Saves,
    pub options: Options,
    /// A game is being played. Without one there is nothing to lose, and so nothing to ask.
    pub in_game: bool,
    page: Option<Page>,
    question: Option<Question>,
}

impl System {
    pub fn new(saves: Saves, options: Options) -> System {
        System { saves, options, in_game: true, page: None, question: None }
    }

    pub fn is_open(&self) -> bool {
        // in the main menu a notice may lie over nothing
        self.page.is_some() || self.question.is_some()
    }

    /// A name is being typed.
    pub fn is_naming(&self) -> bool {
        matches!(&self.page, Some(Page::Files(files)) if files.saves())
    }

    pub fn page(&self) -> Option<&Page> {
        self.page.as_ref()
    }

    pub fn question(&self) -> Option<&Question> {
        self.question.as_ref()
    }

    /// Back to the game.
    pub fn close(&mut self) {
        (self.page, self.question) = (None, None);
    }

    /// Say that something has gone wrong; what was open stays below.
    pub fn tell(&mut self, notice: String) {
        log::warn!("{notice}");
        self.question = Some(Question::Notice(notice));
    }

    /// An order changes what is open; what it does to the game is returned. A question has to
    /// be answered before anything else.
    pub fn carry_out(&mut self, order: SystemOrder) -> Option<Deed> {
        if let Some(question) = self.question.take() {
            return self.answer(question, order);
        }
        match order {
            SystemOrder::Open(menu) => self.page = Some(Page::Menu(menu)),
            SystemOrder::Close => {
                // like the game's button "cancel"
                if let Some(Page::Options(before)) = self.page {
                    self.options.back_to(before);
                }
                self.close();
            }
            SystemOrder::Item(key) => return self.choose(&key),
            order if matches!(self.page, Some(Page::Options(_))) => match order {
                SystemOrder::Set(key, value) => self.options.set(key, value),
                SystemOrder::Confirm => {
                    self.close();
                    if let Err(e) = self.options.write() {
                        // they hold all the same, until the program ends
                        self.tell(format!("The settings are not saved: {e}."));
                    }
                }
                _ => {}
            },
            order => {
                if let Some(Page::Files(files)) = &mut self.page {
                    self.question = files.carry_out(order);
                    // nothing to ask: a new name
                    if let Some(Question::Overwrite { name, quit }) = self.question.take_if(|q| q.is_needless(&self.saves)) {
                        return Some(Deed::Save { name, quit });
                    }
                    if let Some(Question::Load(name)) = self.question.take_if(|q| !self.in_game && matches!(q, Question::Load(_))) {
                        return Some(Deed::Load(self.saves.path(&name)));
                    }
                }
            }
        }
        None
    }

    fn answer(&mut self, question: Question, order: SystemOrder) -> Option<Deed> {
        let yes = match order {
            SystemOrder::Answer(yes) => yes,
            SystemOrder::Close => false,
            SystemOrder::SaveAndQuit if question == Question::Quit => {
                self.open_files(Purpose::SaveAndQuit);
                return None;
            }
            _ => {
                self.question = Some(question); // still open
                return None;
            }
        };
        if !yes {
            return None;
        }
        match question {
            Question::Overwrite { name, quit } => Some(Deed::Save { name, quit }),
            Question::Load(name) => Some(Deed::Load(self.saves.path(&name))),
            Question::Restart => Some(Deed::Restart),
            Question::NewScenario => Some(Deed::NewScenario),
            Question::MainMenu => Some(Deed::MainMenu),
            Question::Quit => Some(Deed::Quit),
            Question::Delete(name) => {
                let deleted = self.saves.delete(&name);
                if let Some(Page::Files(files)) = &mut self.page {
                    files.entries = self.saves.list();
                    files.chosen = None;
                }
                if let Err(e) = deleted {
                    self.tell(e);
                }
                None
            }
            Question::Notice(_) => None,
        }
    }

    /// A line of the open menu.
    fn choose(&mut self, key: &str) -> Option<Deed> {
        let Some(Page::Menu(menu)) = self.page else { return None };
        let Some(choice) = menu.items().iter().find(|item| item.key == key).and_then(|item| item.choice) else {
            log::warn!("{key:?} is not in this menu or doesn't work yet");
            return None;
        };
        match choice {
            Choice::Load => self.open_files(Purpose::Load),
            Choice::Save => self.open_files(Purpose::Save),
            Choice::Restart => self.question = Some(Question::Restart),
            Choice::Quit => self.question = Some(Question::Quit),
            Choice::Scenario => self.page = Some(Page::Scenario),
            Choice::Marketplace => {
                self.close();
                return Some(Deed::Marketplace);
            }
            Choice::Options => self.open_options(),
            Choice::NewScenario if !self.in_game => return Some(Deed::NewScenario),
            Choice::NewScenario => self.question = Some(Question::NewScenario),
            Choice::MainMenu => self.question = Some(Question::MainMenu),
        }
        None
    }

    pub fn open_options(&mut self) {
        self.page = Some(Page::Options(self.options.kept()));
    }

    pub fn open_files(&mut self, purpose: Purpose) {
        let entries = self.saves.list();
        self.page = Some(Page::Files(Files { purpose, entries, chosen: None, name: String::new() }));
    }
}

impl Question {
    /// There is nothing to overwrite after all.
    fn is_needless(&self, saves: &Saves) -> bool {
        matches!(self, Question::Overwrite { name, .. } if !saves.exists(name))
    }
}

impl Files {
    pub fn saves(&self) -> bool {
        self.purpose != Purpose::Load
    }

    /// Whether the button to save or to load does anything.
    pub fn is_ready(&self) -> bool {
        match self.purpose {
            Purpose::Load => self.chosen_entry().is_some_and(|entry| entry.about.is_ok()),
            Purpose::Save | Purpose::SaveAndQuit => check_name(&self.name).is_ok(),
        }
    }

    pub fn chosen_entry(&self) -> Option<&Entry> {
        self.entries.get(self.chosen?)
    }

    /// What has to be asked now.
    fn carry_out(&mut self, order: SystemOrder) -> Option<Question> {
        match order {
            // the second click on a line is like the button
            SystemOrder::File(index) if self.chosen == Some(index) => return self.confirm(),
            SystemOrder::File(index) => {
                self.chosen = Some(index).filter(|&i| i < self.entries.len());
                // the game's own saves are not for overwriting
                if let Some(entry) = self.chosen_entry().filter(|entry| check_name(&entry.name).is_ok()) {
                    self.name = entry.name.clone();
                }
            }
            SystemOrder::Name(name) if self.saves() => self.name = name,
            SystemOrder::Type(c) if self.saves() && can_be_in_name(c) && self.name.chars().count() < LONGEST_NAME => self.name.push(c),
            SystemOrder::Erase => {
                self.name.pop();
            }
            SystemOrder::Delete => return self.chosen_entry().map(|entry| Question::Delete(entry.name.clone())),
            SystemOrder::Confirm => return self.confirm(),
            _ => {}
        }
        None
    }

    fn confirm(&self) -> Option<Question> {
        if self.saves() {
            let quit = self.purpose == Purpose::SaveAndQuit;
            return Some(match check_name(&self.name) {
                Ok(()) => Question::Overwrite { name: self.name.clone(), quit },
                Err(e) => Question::Notice(format!("Not saved: {e}.")),
            });
        }
        let entry = self.chosen_entry()?;
        Some(match &entry.about {
            Ok(_) => Question::Load(entry.name.clone()),
            Err(e) => Question::Notice(format!("{}: {e}.", entry.name)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saves::tests::{saves_for, write};
    use crate::saves::THIS_TURN;

    /// A folder with one good game of day 7 and one file that isn't a game.
    fn system(test: &str) -> System {
        let saves = saves_for(test);
        write(&saves, "old", 7);
        std::fs::write(saves.path("broken"), "{").unwrap();
        System::new(saves, Options::for_test())
    }

    /// Orders as a script writes them; what the last one does to the game.
    fn orders(system: &mut System, script: &str) -> Option<Deed> {
        script.split(';').map(|s| {
            let order = match s {
                "yes" | "no" => SystemOrder::Answer(s == "yes"),
                "close" => SystemOrder::Close,
                s => SystemOrder::parse(s).unwrap(),
            };
            system.carry_out(order)
        }).last().flatten()
    }

    /// The line of the list with this name.
    fn line(system: &System, name: &str) -> usize {
        let Some(Page::Files(files)) = system.page() else { panic!("no list is open") };
        files.entries.iter().position(|e| e.name == name).unwrap()
    }

    #[test]
    fn saving_asks_only_before_overwriting() {
        let mut system = system("overwrite");
        let save = |name: &str, quit| Some(Deed::Save { name: name.into(), quit });
        assert_eq!(orders(&mut system, "system;item save_game;name new one;confirm"), save("new one", false));
        // the page stays until the game has been saved
        assert!(system.is_open());
        assert_eq!(orders(&mut system, "name old;confirm"), None);
        assert_eq!(system.question(), Some(&Question::Overwrite { name: "old".into(), quit: false }));
        assert_eq!(orders(&mut system, "no"), None);
        assert_eq!(orders(&mut system, "confirm;yes"), save("old", false));
        // a bad name and one of the game's own are refused
        for name in ["../old", "", THIS_TURN] {
            assert_eq!(orders(&mut system, &format!("name {name};confirm")), None);
            assert!(matches!(system.question(), Some(Question::Notice(_))), "{name}");
            orders(&mut system, "close");
        }
        assert!(system.is_open(), "only the notice was closed");
        orders(&mut system, "close");
        assert!(!system.is_open());
    }

    #[test]
    fn names_are_typed() {
        let mut system = system("typing");
        orders(&mut system, "system;item save_game");
        for c in "Бой/\u{8}1!".chars() {
            system.carry_out(SystemOrder::Type(c));
        }
        system.carry_out(SystemOrder::Erase);
        assert_eq!(system.carry_out(SystemOrder::Confirm), Some(Deed::Save { name: "Бой1".into(), quit: false }));
    }

    #[test]
    fn loading_asks_first_and_refuses_broken_files() {
        let mut system = system("load");
        assert_eq!(orders(&mut system, "system;item load_game;confirm"), None);
        assert_eq!(system.question(), None, "nothing is chosen");
        let (old, broken) = (line(&system, "old"), line(&system, "broken"));
        assert_eq!(orders(&mut system, &format!("file {broken};confirm")), None);
        assert!(matches!(system.question(), Some(Question::Notice(_))));
        assert_eq!(orders(&mut system, &format!("yes;file {old};confirm")), None);
        assert_eq!(orders(&mut system, "yes"), Some(Deed::Load(system.saves.path("old"))));
    }

    #[test]
    fn the_marketplace_closes_the_menu() {
        let mut system = system("market");
        assert_eq!(orders(&mut system, "gamemenu;item marketplace"), Some(Deed::Marketplace));
        assert!(!system.is_open());
    }

    #[test]
    fn files_are_deleted_after_a_question() {
        let mut system = system("delete");
        orders(&mut system, "system;item load_game");
        let broken = line(&system, "broken");
        orders(&mut system, &format!("file {broken};delete;no"));
        assert!(system.saves.exists("broken"));
        orders(&mut system, "delete;yes");
        assert!(!system.saves.exists("broken") && system.saves.exists("old"));
        assert_eq!(line(&system, "old"), 0);
    }

    #[test]
    fn leaving_and_beginning_again_are_asked_about() {
        let mut system = system("quit");
        assert_eq!(orders(&mut system, "system;item quit"), None);
        assert_eq!(orders(&mut system, "no"), None);
        assert_eq!(orders(&mut system, "item quit;yes"), Some(Deed::Quit));
        assert_eq!(orders(&mut system, "item quit;savequit;name last;confirm"), Some(Deed::Save { name: "last".into(), quit: true }));
        assert_eq!(orders(&mut system, "close;system;item restart_game"), None);
        assert_eq!(orders(&mut system, "yes"), Some(Deed::Restart));
        // what we don't have yet does nothing
        assert_eq!(orders(&mut system, "item new_campaign"), None);
        assert_eq!((system.page(), system.question()), (Some(&Page::Menu(Menu::System)), None));
    }

    #[test]
    fn settings_hold_at_once_and_are_kept_or_not() {
        let mut system = system("options");
        let volume = |system: &System| system.options.now().get(Key::MusicVolume);
        orders(&mut system, "system;item options;set music_volume 40;set quick_combat on");
        assert_eq!(volume(&system), 40);
        orders(&mut system, "close");
        assert!(!system.is_open() && system.options.now() == Settings::default());
        orders(&mut system, "system;item options;set music_volume 40;confirm");
        assert!(!system.is_open());
        assert_eq!(volume(&system), 40);
        // elsewhere there is nothing to set
        orders(&mut system, "system;set music_volume 70");
        assert_eq!(volume(&system), 40);
        assert_eq!(["set music_volume 400", "set weather 1", "set mute"].map(SystemOrder::parse), [None, None, None]);
    }

    #[test]
    fn going_to_the_main_menu_is_asked_about() {
        let mut system = system("main-menu-question");
        assert_eq!(orders(&mut system, "system;item new_scenario"), None);
        assert_eq!(orders(&mut system, "no"), None);
        assert_eq!(orders(&mut system, "item new_scenario;yes"), Some(Deed::NewScenario));
        assert_eq!(orders(&mut system, "item main_menu"), None);
        assert_eq!(orders(&mut system, "yes"), Some(Deed::MainMenu));
    }

    #[test]
    fn without_a_game_nothing_is_lost() {
        let mut system = system("no-game");
        system.in_game = false;
        system.carry_out(SystemOrder::Open(Menu::New));
        assert_eq!(orders(&mut system, "item main_menu_campaign.misc"), None);
        assert_eq!(orders(&mut system, "item main_menu_scenario.misc"), Some(Deed::NewScenario));
        system.open_files(Purpose::Load);
        let old = line(&system, "old");
        assert_eq!(orders(&mut system, &format!("file {old};confirm")), Some(Deed::Load(system.saves.path("old"))));
    }

    #[test]
    fn letters_of_a_menu_are_different() {
        for menu in [Menu::System, Menu::Game, Menu::New] {
            let letters: Vec<_> = menu.items().iter().filter_map(|item| item.letter).collect();
            assert!((1..letters.len()).all(|i| !letters[..i].contains(&letters[i])), "{menu:?}");
        }
    }
}
