//! The game: its main menu, where one chooses a map, and the map itself, drawn with the
//! original terrain and objects, played by the rules of `h4_rules` on a `GameState`: the
//! player's heroes walk where you click, fight the monsters they walk into, take mines and
//! treasures, build and hire in towns, until one side has won.
//!
//! The menu can be left out: `H4_MAP=path/to/map.h4c` begins a game on this map at once,
//! `H4_MAP=test` on the small generated map for trying things out, `H4_LOAD` goes on with a
//! saved game (see `start_at_once` for all variables that do so). Then one person plays against
//! the computer; `H4_HUMANS=0,1`: people play these colors, in turn; `H4_HUMANS=all`: all of them.
//!
//! usage: h4-game [data dir]
//! mouse: left click — show the way there with arrows (green as far as the army gets today, red
//! from there on), a second click on the same tile — walk there / attack / enter; right drag —
//! scroll; wheel — zoom. `H4_SHOW_PATH=0`: one click sends the army, and there are no arrows
//! the frame: a click on the minimap shows that place; one on an army or a town of the lists
//! selects it, a second one opens its hero or the town; the buttons do what the keys do
//! keys: arrows/WASD — scroll, -/= — zoom, Space — centre on the army, Tab — next army, U — surface/underground,
//! Enter — the army goes on to where it was told to go, E — end turn, T — next town, F5 — save, F9 — load,
//! F1 — the keys on screen
//! the two upper buttons of the frame open the menus: other saved games, beginning again, leaving
//! in a town: click a building to use it (right click — what it is for), a creature to hire some;
//! B — the troops, then the buildings, S — the guild, V — the tavern, O — the garrison marches
//! out, T — next town, Esc — from a window of the town back to it, then close
//! where armies are rearranged (H, a click on one's own army beside the selected one, towns): drag
//! a member to another place, or click the chosen one and then the place; with Shift, or after X,
//! the stack is divided; Up and Down — everybody goes to the other row, Space — the rows change
//! places, Delete — dismiss, Esc — back
//! in a battle: left click — move there / attack from the side the mouse points at, with Shift —
//! strike instead of shooting; W — wait, D — defend, A — let the computer
//! play (and back), G — grid, L — longer log. `H4_AUTO_BATTLE=1`: the computer plays all battles unseen.
//! These and other habits are also in the window of settings; `H4_SETTINGS=file` keeps them elsewhere
//! `H4_FOG=0`: no fog of war. `H4_GUARDS_STAY=1`: neutral guards of a new game never leave their
//! places to attack.

mod actor_view;
mod armies;
mod army_rows;
mod army_window;
mod battle_panel;
mod battle_results;
mod battle_screen;
mod creature_picture;
mod encounter_window;
mod eyes;
mod flags;
mod fog_view;
mod fonts;
mod hero_window;
mod hire_window;
mod leave_window;
mod magic_window;
mod main_menu;
mod main_menu_window;
mod map_list;
mod map_panel;
mod market_window;
mod minimap;
mod mover;
mod number_bar;
mod object_view;
mod path_arrows;
mod places_window;
mod play;
mod portraits;
mod relief;
mod rings;
mod saves;
mod settings;
mod settings_window;
mod sea_find_window;
mod ship_window;
mod skill_icons;
mod skill_window;
mod sounds;
mod stretch;
mod system;
mod system_window;
mod tavern_window;
mod terrain_view;
mod texts;
mod town_list;
mod town_view;
mod town_window;
mod windows;
mod world;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use h4_battle_view::files::BattleData;
use h4_battle_view::orders::Click;
use h4_audio::Audio;
use h4_formats::archive::{data_dir, Resources};
use h4_formats::adv_object::ObjectModel;
use h4_formats::map::{MapFile, MapHeader};
use h4_formats::table::Table;
use h4_formats::terrain::{TILE_HEIGHT, TILE_WIDTH};
use h4_rules::encounter::Approach;
use h4_rules::leaving::Leaving;
use h4_rules::new_game::{self, Footprint, GameSetup};
use h4_rules::placement::{place_random_objects, Setup};
use h4_rules::random::GlobalRandom;
use h4_rules::tables::Tables;
use h4_state::army::{Army, Hero, Slot, Stack, Errand, Patrol};
use h4_state::map::{Content, ObjectId};
use h4_state::{GameState, Player};
use h4_ui::{Align, Ink, Input, Screen, Ui};
use macroquad::prelude::*;

use actor_view::Actors;
use armies::ArmyLooks;
use battle_screen::BattleOrder;
use h4_rules::spells::KEYWORDS;
use flags::Flags;
use fog_view::FogView;
use fonts::{Fonts, BAND};
use main_menu::{MainMenu, MenuOrder, NewGame, Outcome, DIFFICULTY};
use main_menu_window::MainMenuWindow;
use market_window::parse_material;
use map_panel::{MapPanel, PanelOrder, PanelView};
use minimap::{Land, Minimap};
use mover::Mover;
use object_view::{ObjectKind, Placed, Strip};
use path_arrows::PathArrows;
use play::{view_pos, BattleSettings, Hover, Play};
use relief::Relief;
use saves::{Now, Saves};
use settings::Options;
use system::{Deed, System, SystemOrder};
use system_window::SystemWindow;
use terrain_view::{Iso, TerrainView};
use windows::{Scene, WindowArt, WindowOrder};
use world::{Pos, Terrain, World};

/// Space at both ends of the text over the map, in interface units: the dragons of the frame
/// reach so far into it.
const DRAGONS: f32 = 84.;

/// What part of the map is on screen: `pos` is the map pixel at the window's top-left.
pub struct Camera {
    pub pos: Vec2,
    pub zoom: f32,
    /// The part of the window where the map is seen, within the frame.
    pub view: Rect,
}

impl Camera {
    pub fn to_screen(&self, p: Vec2) -> Vec2 {
        (p - self.pos) * self.zoom
    }

    pub fn to_map(&self, s: Vec2) -> Vec2 {
        s / self.zoom + self.pos
    }

    /// The part of the map that is seen (map pixels).
    fn seen(&self) -> Rect {
        let corner = self.to_map(self.view.point());
        let size = self.view.size() / self.zoom;
        Rect::new(corner.x, corner.y, size.x, size.y)
    }

    fn center_on(&mut self, p: Vec2) {
        self.pos = p - self.view.center() / self.zoom;
    }
}

/// Outline of a tile's diamond, raised with the ground.
fn draw_diamond(camera: &Camera, iso: &Iso, relief: &Relief, p: Pos, color: Color) {
    let corners = relief.diamond(iso, p).map(|c| camera.to_screen(c));
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        draw_line(a.x, a.y, b.x, b.y, 1.5, color);
    }
}

/// Around the armies that the spell being aimed may hit.
const SPELL_TARGET: Color = Color::new(0.75, 0.45, 1.0, 0.95);

/// An order from `H4_ORDERS`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Order {
    /// Two numbers: the army goes to the tile (column, row) of the map, or during a battle a
    /// click on the cell (x, y) of the field.
    At(i32, i32),
    /// One click on a tile of the map, as with the mouse: the first only shows the way.
    ClickAt(i32, i32),
    /// The army goes on to its goal.
    SendOn,
    EndTurn,
    NextArmy,
    NextLevel,
    NextTown,
    Market,
    /// A click on an army or a town of the lists, counted from 0.
    ListArmy(usize),
    ListTown(usize),
    /// A click on the minimap where this tile is (column, row).
    LookAt(i32, i32),
    ShowHero,
    Save,
    Load,
    /// The button of the mouse goes down and up at this point of the interface, and the mouse
    /// stays there: to check what is really under it.
    Mouse(i32, i32),
    /// Only during a battle.
    Battle(BattleOrder),
    /// Only while a window is open.
    Window(WindowOrder),
    /// The menus, and the saved games; most only while they are open.
    System(SystemOrder),
    /// Only in the main menu.
    Menu(MenuOrder),
}

impl Order {
    /// `col,row` (go there), `click COL ROW`, `send`, `end`, `tab`, `town`, `inspect` (the army), `save`, `load` or `level`;
    /// in the frame `army N`, `townlist N` (from 0) and `look COL ROW`; in a battle `x,y`,
    /// `x,y,melee`, `w`, `d`, `melee`, `auto`, `book` or `cast SPELL` (its keyword; a click then aims it; on the map too: `click COL ROW` or `hero SLOT` aims it),
    /// `retreat` or `surrender`, then `yes` or `no`; in a window `build N`, `hire DWELLING [COUNT]`,
    /// `fort` (all dwellings), `most` (hire all there), `dwelling N` and then `amount N` and `agree`,
    /// `mouse X Y` (a real click there, in units of the interface), `give SLOT`, `take SLOT`, `out`, `page`, in a town also `buildings`, `troops` and
    /// `describe BUILDING`, `gold`, `learn`, `hero SLOT` (whoever is there), `lesson N` (of a school, from 0),
    /// what rearranges armies (see [`army_rows::parse_order`]),
    /// `skill N` (of the offered ones, from 0), `wear N` (of the backpack), `strip PLACE` `spells` (the book of a hero or a town), `bookmark N`, `turn PAGE`,
    /// `tavern`, `class N`, `gender`, `recruit` (the hero shown in the tavern), `exit N` (of a passage, from 0),
    /// `market` (also over a town), there `sell MATERIAL`, `buy MATERIAL` (its name or number), `amount STEPS` or `most`, and `agree`,
    /// `shipyard` (of the town shown), there and in one of the map `agree` buys a ship,
    /// `charm` or `diplomacy` (take the creatures a hero has persuaded so), `run`, `fight` or `quick` (an enemy wants to run) or `close`;
    /// the menus and their windows take the orders of [`SystemOrder::parse`], `yes`, `no` and `close`;
    /// the main menu takes those of [`MenuOrder::parse`], and `mainmenu` leads there when the game is over. Anything else is skipped.
    fn parse(s: &str) -> Option<Order> {
        let words: Vec<&str> = s.split_whitespace().collect();
        let number = |i: usize| words.get(i)?.parse::<usize>().ok();
        let window = match words.first().copied()? {
            "build" => Some(WindowOrder::Build(number(1)?)),
            "hire" => Some(WindowOrder::Hire { dwelling: number(1)?, count: number(2).and_then(|n| n.try_into().ok()) }),
            "fort" => Some(WindowOrder::HireAll),
            "dwelling" => Some(WindowOrder::OpenDwelling(number(1)?)),
            "most" => Some(WindowOrder::HireMost),
            "give" => Some(WindowOrder::Give { slot: number(1)? }),
            "take" => Some(WindowOrder::Take { slot: number(1)? }),
            "out" => Some(WindowOrder::MarchOut),
            "page" => Some(WindowOrder::OtherPage),
            "buildings" => Some(WindowOrder::Buildings),
            "troops" => Some(WindowOrder::Troops),
            "describe" => Some(WindowOrder::Describe(number(1)?)),
            "gold" => Some(WindowOrder::TakeGold),
            "hero" | "skill" | "exit" => Some(WindowOrder::Choose(number(1)?)),
            "learn" => Some(WindowOrder::Learn),
            "lesson" => Some(WindowOrder::TakeLesson(number(1)?)),
            "attack" => Some(WindowOrder::Attack),
            "charm" => Some(WindowOrder::Persuade(Approach::Charm)),
            "diplomacy" => Some(WindowOrder::Persuade(Approach::Diplomacy)),
            "run" => Some(WindowOrder::LetRun),
            "fight" => Some(WindowOrder::Fight { quick: false }),
            "quick" => Some(WindowOrder::Fight { quick: true }),
            "wear" => Some(WindowOrder::PutOn(number(1)?)),
            "strip" => Some(WindowOrder::TakeOff(number(1)?)),
            "spells" => Some(WindowOrder::Spells),
            "bookmark" => Some(WindowOrder::Choose(number(1)?)),
            "tavern" => Some(WindowOrder::Tavern),
            "sell" => Some(WindowOrder::Sell(parse_material(words.get(1)?)?)),
            "buy" => Some(WindowOrder::Buy(parse_material(words.get(1)?)?)),
            "vortex" => Some(WindowOrder::Vortex),
            "shipyard" => Some(WindowOrder::Shipyard),
            "class" => Some(WindowOrder::Choose(number(1)?)),
            "gender" => Some(WindowOrder::OtherGender),
            "recruit" => Some(WindowOrder::HireHero),
            "turn" => Some(WindowOrder::TurnTo(number(1)?)),
            "close" => Some(WindowOrder::Close),
            "mainmenu" => Some(WindowOrder::MainMenu),
            _ => None,
        };
        if let Some(order) = window.or_else(|| army_rows::parse_order(&words)) {
            return Some(Order::Window(order));
        }
        if let Some(order) = SystemOrder::parse(s) {
            return Some(Order::System(order));
        }
        if let Some(order) = MenuOrder::parse(s) {
            return Some(Order::Menu(order));
        }
        if words[0] == "mouse" {
            let number = |i: usize| words.get(i)?.parse().ok();
            return Some(Order::Mouse(number(1)?, number(2)?));
        }
        if words[0] == "click" {
            let number = |i: usize| words.get(i)?.parse().ok();
            return Some(Order::ClickAt(number(1)?, number(2)?));
        }
        match words[0] {
            "army" => return Some(Order::ListArmy(number(1)?)),
            "townlist" => return Some(Order::ListTown(number(1)?)),
            "look" => return Some(Order::LookAt(number(1)?.try_into().ok()?, number(2)?.try_into().ok()?)),
            _ => {}
        }
        match s.trim() {
            "town" => Some(Order::NextTown),
            "market" => Some(Order::Market),
            "inspect" => Some(Order::ShowHero),
            "save" => Some(Order::Save),
            "load" => Some(Order::Load),
            "end" => Some(Order::EndTurn),
            "send" => Some(Order::SendOn),
            "tab" => Some(Order::NextArmy),
            "level" => Some(Order::NextLevel),
            "w" => Some(Order::Battle(BattleOrder::Wait)),
            "d" => Some(Order::Battle(BattleOrder::Defend)),
            "book" => Some(Order::Battle(BattleOrder::ToggleBook)),
            cast if cast.starts_with("cast ") => {
                let spell = KEYWORDS.iter().position(|name| *name == cast[5..].trim())?;
                Some(Order::Battle(BattleOrder::ChooseSpell(spell.try_into().ok()?)))
            }
            "melee" => Some(Order::Battle(BattleOrder::ToggleMelee)),
            "auto" => Some(Order::Battle(BattleOrder::ToggleAuto)),
            "retreat" => Some(Order::Battle(BattleOrder::AskToLeave(Leaving::Retreat))),
            "surrender" => Some(Order::Battle(BattleOrder::AskToLeave(Leaving::Surrender))),
            "yes" => Some(Order::Battle(BattleOrder::Answer(true))),
            "no" => Some(Order::Battle(BattleOrder::Answer(false))),
            s => match Click::parse(s)? {
                Click { cell: (a, b), melee: false, .. } => Some(Order::At(a, b)),
                click => Some(Order::Battle(BattleOrder::Click(click))),
            },
        }
    }
}

impl Order {
    /// What the order is to an open menu or to what was opened from it.
    fn for_system(self) -> Option<SystemOrder> {
        match self {
            Order::System(order) => Some(order),
            Order::Battle(BattleOrder::Answer(yes)) => Some(SystemOrder::Answer(yes)),
            Order::Window(WindowOrder::Close) => Some(SystemOrder::Close),
            _ => None,
        }
    }
}

/// Something upright on the map, drawn in back-to-front order.
enum Upright<'a> {
    Mover(&'a Mover),
    /// A 32-pixel slice of an object image, and the time for its animation.
    Strip(&'a Placed, Strip, f32),
}

/// The objects of the game on `level`, ready to draw and lifted with the ground under them.
/// Each model is loaded once and shared by every copy on the map.
fn placed_objects(res: &Resources, state: &GameState, level: u8, relief: &Relief) -> Vec<Placed> {
    let mut kinds: HashMap<&str, Option<Rc<ObjectKind>>> = HashMap::new();
    let mut placed = Vec::new();
    for o in state.objects.iter().filter(|o| o.at.level == level) {
        let kind = kinds.entry(&o.model).or_insert_with(|| ObjectKind::load(res, &o.model).map(Rc::new));
        if let Some(kind) = kind {
            let at = view_pos(o.at);
            // the footprint's x runs along rows, y along columns
            let lift = relief.object_height(at, kind.model.width as i32, kind.model.height as i32) as f32;
            placed.push(Placed { id: Some(o.id), kind: kind.clone(), at, lift });
        }
    }
    placed
}

/// Footprints of object models for `new_game::from_map`, read from `adv_object.<model>`.
/// Models are shared by many objects: each is read once.
fn footprints(res: &Resources) -> impl FnMut(&str) -> Option<Footprint> + '_ {
    let mut models: HashMap<String, Option<Footprint>> = HashMap::new();
    move |model| {
        let entry = models.entry(model.to_string()).or_insert_with(|| {
            let data = res.read(&format!("adv_object.{model}.h4d")).ok()?;
            ObjectModel::read(&data).ok().map(|m| Footprint::of(&m))
        });
        entry.clone()
    }
}

/// The tables for the rules.
fn game_tables(res: &Resources) -> Result<Tables, String> {
    let table = |name: &str| -> Result<Table, String> {
        let data = res.read(&format!("table.{name}.h4d")).map_err(|e| e.to_string())?;
        Table::read(&data, name).map_err(|e| e.to_string())
    };
    Tables::load(table)
}

/// One level of the map as it is drawn.
struct MapView {
    level: u8,
    iso: Iso,
    relief: Relief,
    terrain: TerrainView,
    objects: Vec<Placed>,
}

impl MapView {
    /// A level of a real map (the last one if it has fewer), drawn by the transitions stored
    /// in it, with the objects of the game.
    fn of_map(res: &Resources, map: &MapFile, state: &GameState, level: u8) -> Result<MapView, String> {
        let level = level.min(map.header.levels.saturating_sub(1));
        let relief = Relief::from_map(map, level as usize);
        // room above the map for the highest raised ground
        let iso = Iso::new(state.map.size, state.map.size, relief.max());
        let terrain = TerrainView::build_map(res, map, level as usize, &iso, &relief).map_err(|e| e.to_string())?;
        let objects = placed_objects(res, state, level, &relief);
        Ok(MapView { level, iso, relief, terrain, objects })
    }

    /// Forget the objects that were taken since.
    fn drop_taken(&mut self, state: &GameState) {
        self.objects.retain(|o| o.id.is_none_or(|id| state.object(id).is_some()));
    }

    /// The rectangle that the diamond of tiles fills (map pixels, on flat ground). The minimap
    /// shows just that.
    fn land(&self, size: i32) -> Rect {
        let (x, y) = self.iso.tile_corner(Pos { col: 0, row: 0 });
        // the corners of the diamond are the middles of the edges of the square
        let (w, h) = (size * TILE_WIDTH as i32 / 2, size * TILE_HEIGHT as i32 / 2);
        Rect::new((x + (TILE_WIDTH as i32 - w) / 2) as f32, (y + h / 2) as f32, w as f32, h as f32)
    }

    /// Where a figure shows (map pixels): its feet on the raised ground.
    fn feet(&self, f: &Mover) -> Vec2 {
        let feet = f.feet(&self.iso);
        feet - vec2(0.0, self.relief.ground_at(&self.iso, feet))
    }
}

fn read_map(path: &str) -> Result<MapFile, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    MapFile::read(&bytes, path).map_err(|e| e.to_string())
}

/// A new game on a map.
fn new_state(map: &MapFile, setup: &GameSetup, tables: &Tables, rng: &mut GlobalRandom, res: &Resources) -> Result<GameState, String> {
    // what the random objects become, as the game decides at the start
    let placements = place_random_objects(map, tables, &Setup::from_header(&map.header, setup.difficulty), rng);
    new_game::from_map(map, &placements, setup, tables, rng, footprints(res)).map_err(|e| e.to_string())
}

/// A player gets an army near `around`, to try things out.
fn add_test_army(state: &mut GameState, level: u8, around: Pos) {
    let color = state.players.get(state.current_player).map(|p| p.color);
    if let (Some(at), Some(_)) = (free_tile_near(state, level, around), color) {
        state.add_army(color, at, test_army());
    }
}

/// Where the current player is to be found: at an army, or else at a town.
fn home(state: &GameState) -> Option<h4_state::Pos> {
    let color = Some(state.players.get(state.current_player)?.color);
    let army = state.armies.iter().find(|a| a.owner == color && a.garrison_of.is_none()).map(|a| a.at);
    let town = || state.objects.iter().find(|o| o.owner == color && matches!(o.content, Content::Town(_)));
    army.or_else(|| town().map(|o| h4_state::Pos { row: o.at.row + o.size.0 / 2, col: o.at.col + o.size.1 / 2, ..o.at }))
}

/// A game that can be played now, with the picture of its map.
struct Begun {
    /// Not loaded: its first day has yet to begin.
    fresh: bool,
    state: GameState,
    rng: GlobalRandom,
    /// The map and its file; the test map has none.
    map: Option<(MapFile, String)>,
    view: MapView,
}

/// What the minimap shows of the map itself.
fn lands(map: Option<&(MapFile, String)>, state: &GameState) -> Vec<Land> {
    match map {
        Some((map, _)) => Land::of_map(map, state),
        None => Land::flat(state),
    }
}

/// Begin a new game. The view is on `level`, or else where the player is. `start`: the place
/// for a test army.
fn new_game(res: &Resources, tables: &Tables, game: &NewGame, mut rng: GlobalRandom, level: Option<u8>, start: Option<Pos>) -> Result<Begun, String> {
    let path = game.map.to_string_lossy().into_owned();
    let map = read_map(&path)?;
    let setup = GameSetup { difficulty: game.difficulty, humans: Some(&game.humans), guards_stay: game.guards_stay };
    let mut state = new_state(&map, &setup, tables, &mut rng, res)?;
    // with a town one can hire; with nothing at all there would be no game
    let at_home = home(&state);
    if start.is_some() || at_home.is_none() {
        let around = start.unwrap_or(centre(&state));
        add_test_army(&mut state, level.unwrap_or(0), around);
    }
    let level = level.or(at_home.map(|at| at.level)).unwrap_or(0);
    let view = MapView::of_map(res, &map, &state, level)?;
    Ok(Begun { fresh: true, state, rng, map: Some((map, path)), view })
}

/// Go on with a saved game.
fn load_game(res: &Resources, file: &Path, level: Option<u8>) -> Result<Begun, String> {
    let saved = saves::read(file)?;
    let map = read_map(&saved.map)?;
    let rng = saved.rng();
    let level = level.or(home(&saved.state).map(|at| at.level)).unwrap_or(0);
    let view = MapView::of_map(res, &map, &saved.state, level)?;
    Ok(Begun { fresh: false, state: saved.state, rng, map: Some((map, saved.map)), view })
}

/// The small generated map.
fn begin_test_game(res: &Resources, rng: GlobalRandom, guards_stay: bool, start: Option<Pos>) -> Result<Begun, String> {
    let (mut state, world, objects) = test_game(res);
    state.guards_stay = guards_stay;
    if let Some(start) = start {
        add_test_army(&mut state, 0, start);
    }
    // the test map is flat, and works its transitions out
    let iso = Iso::new(world.width, world.height, 0);
    let terrain = TerrainView::build(res, &world, &iso).map_err(|e| e.to_string())?;
    let view = MapView { level: 0, relief: Relief::flat(world.width), iso, terrain, objects };
    Ok(Begun { fresh: true, state, rng, map: None, view })
}

/// The variables that say what to play or what to do: with one of them the game begins without
/// the main menu, on the test map if there is no `H4_MAP` or `H4_LOAD`.
const WITHOUT_MENU: [&str; 11] = [
    "H4_MAP", "H4_LOAD", "H4_ORDERS", "H4_SCREENSHOT", "H4_START", "H4_SEED", "H4_HUMANS", "H4_LEVEL", "H4_OVERVIEW", "H4_FOOTPRINTS", "H4_RESULTS",
];

/// Whether the main menu is left out. `H4_MENU=1` shows it in any case: to check it by a script.
fn starts_at_once(is_set: impl Fn(&str) -> bool, menu: Option<&str>) -> bool {
    menu != Some("1") && WITHOUT_MENU.iter().any(|name| is_set(name))
}

/// The game that the environment asks for. H4_LOAD=path (or 1 for the usual place): go on with a
/// saved game. H4_MAP=path/to/map.h4c: play this map; H4_MAP=test or nothing: the generated one.
/// H4_LEVEL=1: show the underground. H4_START=col,row puts a test hero of the current player
/// there (the nearest free tile).
fn start_at_once(res: &Resources, tables: &Tables, guards_stay: bool) -> Result<Begun, String> {
    let var = |name: &str| std::env::var(name).ok();
    let level: Option<u8> = var("H4_LEVEL").and_then(|l| l.parse().ok());
    let start = var("H4_START").and_then(|s| {
        let (col, row) = s.split_once(',')?;
        Some(Pos { col: col.trim().parse().ok()?, row: row.trim().parse().ok()? })
    });
    if let Some(path) = var("H4_LOAD") {
        let path = if path == "1" { Saves::usual().path(saves::QUICK) } else { path.into() };
        let mut begun = load_game(res, &path, level)?;
        if let Some(start) = start {
            add_test_army(&mut begun.state, begun.view.level, start);
        }
        return Ok(begun);
    }
    // without H4_SEED the same game every time
    let rng = GlobalRandom::new(chosen_seed().unwrap_or(1));
    match var("H4_MAP").filter(|map| map != "test") {
        Some(map) => {
            let file = std::fs::File::open(&map).map_err(|e| format!("{map}: {e}"))?;
            let header = MapHeader::read_file(file).map_err(|e| format!("{map}: {e}"))?;
            let humans = human_colors(&header, var("H4_HUMANS").as_deref())?;
            new_game(res, tables, &NewGame { map: map.into(), humans, difficulty: DIFFICULTY, guards_stay }, rng, level, start)
        }
        None => begin_test_game(res, rng, guards_stay, start),
    }
}

/// `H4_SEED`: the game's global generator begins with this number, and everything happens as it
/// did with the same number before.
fn chosen_seed() -> Option<u32> {
    std::env::var("H4_SEED").ok().and_then(|s| s.parse().ok())
}

/// Like the game, which seeds its generator with the clock.
fn new_seed() -> u32 {
    let clock = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |time| time.as_secs() as u32);
    chosen_seed().unwrap_or_else(clock)
}

/// The game's folder with the maps, beside the one with the data.
fn maps_folder(data: &Path) -> PathBuf {
    // the whole path: "data" alone would have no neighbours
    let data = data.canonicalize().unwrap_or(data.to_path_buf());
    data.with_file_name("maps")
}

/// What the main menu shares with the game.
struct Common<'a> {
    res: &'a Resources,
    tables: &'a Tables,
    fonts: &'a Fonts,
    audio: &'a mut Audio,
    ui: &'a mut Ui,
    system: &'a mut System,
    system_window: &'a mut SystemWindow,
    /// What is left of `H4_ORDERS`, the next one last.
    orders: &'a mut Vec<Order>,
    screenshot: Option<&'a str>,
}

/// Show the main menu until a game begins. `None`: the program ends.
async fn main_menu(menu: &mut MainMenu, art: &mut MainMenuWindow, common: Common<'_>) -> Option<Begun> {
    let Common { res, tables, fonts, audio, ui, system, system_window, orders, screenshot } = common;
    system.close();
    system.in_game = false;
    show_mouse(true); // a battle has its own
    let mut clicked: Vec<MenuOrder> = Vec::new();
    let mut clicked_in_system: Vec<SystemOrder> = Vec::new();
    let mut scripted_mouse: Option<Vec2> = None;
    // frames since the last order
    let mut idle = 0;
    loop {
        let screen = Screen::current();
        let mut input = Input::read();
        let mut menu_orders = std::mem::take(&mut clicked);
        let mut system_orders = std::mem::take(&mut clicked_in_system);
        // a script waits until the last click has done its work and shows
        let order = if menu_orders.is_empty() && system_orders.is_empty() { orders.pop() } else { None };
        idle = if orders.is_empty() && order.is_none() { idle + 1 } else { 0 };
        match order {
            Some(Order::Mouse(x, y)) => {
                scripted_mouse = Some(vec2(x as f32, y as f32));
                (input.pressed, input.released) = (true, true);
            }
            Some(Order::Menu(order)) if !system.is_open() => menu_orders.push(order),
            Some(order) => match order.clone().for_system() {
                Some(for_system) if system.is_open() => system_orders.push(for_system),
                _ => log::warn!("order {order:?} skipped: not possible in the menu now"),
            },
            None => {}
        }
        if let Some(at) = scripted_mouse {
            input.mouse = at * screen.scale;
        }
        ui.begin(screen, input);

        let mut begun = None;
        for order in system_orders {
            match system.carry_out(order) {
                Some(Deed::NewScenario) => {
                    system.close();
                    menu.open_maps();
                }
                Some(Deed::Load(path)) => begun = Some(load_game(res, &path, None).map_err(|e| format!("Not loaded: {e}"))),
                Some(deed) => log::warn!("{deed:?} is not possible in the main menu"),
                None => {}
            }
        }
        for order in menu_orders {
            match menu.carry_out(order, system) {
                Some(Outcome::Begin(game)) => begun = Some(new_game(res, tables, &game, GlobalRandom::new(new_seed()), None, None)),
                Some(Outcome::Quit) => return None,
                None => {}
            }
        }
        match begun {
            Some(Ok(begun)) => {
                system.close();
                system.in_game = true;
                return Some(begun);
            }
            Some(Err(e)) => system.tell(e),
            None => {}
        }

        audio.set_volumes(system.options.volumes());
        audio.set_music(Some("main_menu"));
        clicked = art.show(res, menu, fonts, system.is_open(), ui);
        if system.is_open() {
            let button = art.new_game_button(&ui.screen);
            clicked_in_system = system_window.show(system, fonts, None, |_| button, ui);
        }
        if let Some(path) = screenshot.filter(|_| idle == 30) {
            get_screen_data().export_png(path);
            return None;
        }
        next_frame().await;
    }
}

/// The middle of the map.
fn centre(state: &GameState) -> Pos {
    Pos { col: state.map.size / 2, row: state.map.size / 2 }
}

/// End the program over something it can't do without.
fn give_up<T>(what: &str) -> impl Fn(String) -> T + '_ {
    move |e| {
        log::error!("{what}: {e}");
        std::process::exit(1)
    }
}

/// The colors that people play; `wanted` is `H4_HUMANS`. Without it the first color that can be
/// played is a person, and the computer plays the others.
fn human_colors(map: &MapHeader, wanted: Option<&str>) -> Result<Vec<h4_state::Color>, String> {
    let playable: Vec<h4_state::Color> = map.players.iter().filter(|p| p.playable).map(|p| p.color).collect();
    let color = |text: &str| {
        let color = text.trim().parse().ok().filter(|c| playable.contains(c));
        color.ok_or(format!("H4_HUMANS: {text:?} is not a color people can play here; there are {playable:?}"))
    };
    match wanted {
        None => Ok(playable.into_iter().take(1).collect()),
        Some("all") => Ok(playable),
        Some(wanted) => wanted.split(',').map(color).collect(),
    }
}

/// Whose flag an object shows: `None` if it isn't something to own, `Some(None)` if nobody
/// owns it yet.
fn flag_color(state: &GameState, id: ObjectId) -> Option<Option<h4_state::Color>> {
    minimap::owner_shown(state.object(id)?)
}

/// A hero of the current player for trying things out, with some troops: a hero of the
/// first level doesn't win much alone.
fn test_army() -> Army {
    let mut army = Army::of(&[
        Stack { creature: creature("pikeman"), count: 30 },
        Stack { creature: creature("crossbowman"), count: 20 },
    ]);
    // somebody who can cast spells in battle
    army.slots[5] = Some(Slot::Creatures(Stack { creature: creature("mage"), count: 10 }));
    army.slots[6] = Some(Slot::Hero(Hero { portrait: 135, ..Hero::new(0, true) })); // Sir Mullich
    army
}

/// Creature id by keyword, for armies made up here.
fn creature(keyword: &str) -> usize {
    h4_rules::creatures::KEYWORDS.iter().position(|k| *k == keyword).expect("keyword from the game's list")
}

/// The free dry tile nearest to `around` on `level`, for a test hero.
fn free_tile_near(state: &GameState, level: u8, around: Pos) -> Option<h4_state::Pos> {
    let free = |p: h4_state::Pos| {
        let ok = state.map.tile(p).is_some_and(|t| t.is_walkable());
        ok && state.army_at(p).is_none()
    };
    (0..state.map.size).find_map(|r| {
        (-r..=r).flat_map(|dr| (-r..=r).map(move |dc| (dr, dc))).find_map(|(dr, dc)| {
            let p = h4_state::Pos { level, row: around.row + dr, col: around.col + dc };
            free(p).then_some(p)
        })
    })
}

/// The hand-made test map as a game: one human player with a hero, monsters standing
/// around, buildings and forests. Returns the state, the world (for the terrain picture)
/// and the objects to draw.
fn test_game(res: &Resources) -> (GameState, World, Vec<Placed>) {
    let mut world = World::generate(40, 40);
    // (model, column, row, how many)
    let monsters = [("Griffin", 18, 20, 4), ("Black Dragon", 33, 26, 2), ("Dwarf", 10, 22, 25), ("Cyclops", 30, 6, 4), ("White Tiger", 6, 12, 8)];
    let hero_at = Pos { col: 3, row: 36 };
    // keep objects off the tiles where someone stands
    world.take(hero_at, false);
    for &(_, col, row, _) in &monsters {
        world.take(Pos { col, row }, false);
    }
    let objects = place_objects(res, &mut world);

    let player = Player { color: 0, team: 0, human: true, resources: [0; 7], gold_fraction: 0, alive: true };
    let mut state = GameState::new(world.ground(), vec![player]);
    state.add_army(Some(0), h4_state::Pos { level: 0, row: hero_at.row, col: hero_at.col }, test_army());
    for (model, col, row, count) in monsters {
        let creature = ArmyLooks::creature_of(model).expect("test monsters have keywords");
        let at = h4_state::Pos { level: 0, row, col };
        let id = state.add_army(None, at, Army::of(&[Stack { creature, count }]));
        state.patrols.insert(id, Patrol { errand: Errand::Guard, ..Patrol::at(at) });
    }
    (state, world, objects)
}

/// Buildings placed by hand near the hero's start, then forests and mountains scattered
/// over the terrain they belong to. Objects that don't fit (water, road, another object)
/// are skipped.
fn place_objects(res: &Resources, world: &mut World) -> Vec<Placed> {
    // each model is loaded once and shared by every copy on the map
    let mut kinds: HashMap<&str, Option<Rc<ObjectKind>>> = HashMap::new();
    let mut placed = Vec::new();
    let mut put = |world: &mut World, name: &'static str, col: i32, row: i32| {
        let kind = kinds.entry(name).or_insert_with(|| ObjectKind::load(res, name).map(Rc::new));
        if let Some(k) = kind {
            if let Some(p) = object_view::place(world, k, Pos { col, row }) {
                placed.push(p);
            }
        }
    };

    // buildings around the start; the sawmill and its mirrored "R" twin check the footprint
    // orientation (2x3 vs 3x2)
    put(world, "creature generators.Hovel", 6, 31);
    put(world, "Skill Enhancer.Library", 9, 35);
    put(world, "movement modifiers.Stables", 1, 31);
    put(world, "Shroud Removers.Tower", 9, 31);
    put(world, "mine.Sawmill", 12, 32);
    put(world, "mine.Sawmill R", 4, 27);
    put(world, "mountains.Grass.31", 14, 36);
    put(world, "mountains.Grass.04", 0, 24);

    // scattered trees and mountains, picked by a fixed pseudo-random sequence so the map is
    // the same every run
    let grass_trees = [
        "trees.Grass.oak 1",
        "trees.Grass.oak 2",
        "trees.Grass.Oak 4",
        "trees.Grass.Cherry 2",
        "trees.Grass.willow 1",
        "trees.Grass.Plum 3",
        "trees.Grass.Magnolia 2",
    ];
    let snow_trees = ["trees.Snow.Picea01", "trees.Snow.Picea04", "trees.Snow.Cembra02", "trees.Snow.Dry4"];
    let grass_mountains = ["mountains.Grass.02", "mountains.Grass.05", "mountains.Grass.13", "mountains.Grass.26"];
    let snow_mountains = ["mountains.Snow.03", "mountains.Snow.05"];
    let mut seed: u32 = 12345;
    let mut next = move |n: usize| {
        seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
        (seed >> 16) as usize % n
    };
    for _ in 0..500 {
        let p = Pos { col: next(world.width as usize) as i32, row: next(world.height as usize) as i32 };
        let roll = next(100);
        let name = match world.tile(p).terrain {
            Terrain::Grass if roll < 6 => grass_mountains[next(grass_mountains.len())],
            Terrain::Grass => grass_trees[next(grass_trees.len())],
            Terrain::Snow if roll < 15 => snow_mountains[next(snow_mountains.len())],
            Terrain::Snow => snow_trees[next(snow_trees.len())],
            _ => continue,
        };
        // keep a clearing around the hero's start
        if (p.col - 3).abs() + (p.row - 36).abs() < 4 {
            continue;
        }
        put(world, name, p.col, p.row);
    }
    placed
}

/// Whether somebody looks at any tile of the object now.
fn is_seen(play: &Play, o: &Placed, level: u8) -> bool {
    let cells = o.kind.cells(o.at);
    cells.iter().any(|&(p, _)| play.eyes.visible(h4_state::Pos { level, row: p.row, col: p.col }))
}

fn draw_mover(res: &Resources, camera: &Camera, iso: &Iso, relief: &Relief, m: &Mover) {
    let Some((anim, i)) = m.frame(res) else { return };
    let frame = &anim.frames[i];
    // standing on the raised ground, and following it while walking
    let feet = m.feet(iso);
    let at = camera.to_screen(feet - vec2(0.0, relief.ground_at(iso, feet)) + anim.origin);
    let size = frame.size() * camera.zoom;
    draw_texture_ex(frame, at.x, at.y, WHITE, DrawTextureParams { dest_size: Some(size), ..Default::default() });
}

/// What happened also goes to the terminal, for runs without a person.
fn log_new_message(play: &Play, last: &mut String) {
    if play.message != *last {
        log::info!("{}", play.message);
        last.clone_from(&play.message);
    }
}

/// What is written over the map: what has just happened, and what is under the mouse or, on
/// demand, the keys.
fn screen_text(play: &Play, level: u8, hover: Pos, in_map: bool, hint: Option<String>, show_keys: bool, zoom: f32) -> Vec<(String, Color)> {
    let standing = windows::standing_line(&play.state);
    let message = if standing.is_empty() || play.message.contains(&standing) {
        play.message.clone()
    } else {
        format!("{}   [{standing}]", play.message)
    };
    let mut lines = vec![(message, YELLOW)];
    if let Some(hint) = hint {
        lines.push((hint, WHITE));
    } else if in_map {
        let under = play.what_is_at(hover).unwrap_or_default();
        lines.push((format!("{},{}   {under}", hover.col, hover.row), LIGHTGRAY));
    }
    if show_keys {
        let clicks = if play.two_clicks { "click: show the way, again: go there" } else { "click: go there" };
        let keys = format!(
            "{clicks}   enter: go on   tab: next army   T: town   H: hero   M: market   E: end turn   F5: save   F9: load   \
             U: level   space: centre   right drag / arrows: scroll   wheel / - =: zoom"
        );
        lines.push((keys, LIGHTGRAY));
        lines.push((format!("{}   level {level}   zoom x{zoom:.2}   {} fps", play.status(), get_fps()), LIGHTGRAY));
    }
    lines.retain(|(text, _)| !text.trim().is_empty());
    lines
}

/// Write lines over the upper edge of the map, on a dark band so they read over trees and snow.
fn draw_lines(screen: &Screen, fonts: &Fonts, map: Rect, lines: &[(String, Color)]) {
    let width = (map.w - 2. * DRAGONS).max(1.);
    let heights = lines.iter().map(|(text, _)| fonts.text.lines(text, width) as f32 * fonts.text.line_height());
    let heights: Vec<f32> = heights.collect();
    if lines.is_empty() {
        return;
    }
    screen.fill(Rect::new(map.x, map.y, map.w, heights.iter().sum::<f32>() + 18.), BAND);
    // below the tails of the dragons
    let mut y = map.y + 14.;
    for ((text, color), height) in lines.iter().zip(heights) {
        fonts.text.draw_in(screen, text, Rect::new(map.x + DRAGONS, y, width, height), Align::Left, Ink::light(*color));
        y += height;
    }
}

fn window_conf() -> Conf {
    // H4_WINDOW=1024x768: another size of the window, in points
    let size = std::env::var("H4_WINDOW").ok().and_then(|s| {
        let (width, height) = s.split_once('x')?;
        Some((width.trim().parse().ok()?, height.trim().parse().ok()?))
    });
    let (window_width, window_height) = size.unwrap_or((1280, 800));
    Conf {
        window_title: "Heroes IV".into(),
        window_width,
        window_height,
        high_dpi: true,
        ..Default::default()
    }
}

/// The tile in the middle of the screen, for what is heard there.
fn middle(view: &MapView, camera: &Camera) -> Pos {
    view.relief.pick(&view.iso, camera.to_map(camera.view.center()))
}

#[macroquad::main(window_conf)]
async fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let dir = data_dir(std::env::args().nth(1));
    let res = match Resources::open(&dir) {
        Ok(r) => r,
        Err(e) => {
            log::error!("cannot open game data in {}: {e}", dir.display());
            std::process::exit(1);
        }
    };
    // the rules need the creatures' numbers for everything: walking, fighting, growing
    let tables = game_tables(&res).unwrap_or_else(give_up("game tables"));
    let guards_stay = std::env::var("H4_GUARDS_STAY").is_ok_and(|v| v == "1");
    let mut panel = MapPanel::load(&res).unwrap_or_else(give_up("the frame of the map"));
    let battle_data = BattleData::load(&res).unwrap_or_else(give_up("battle data"));
    let fonts = Fonts::load(&res).unwrap_or_else(give_up("fonts"));
    let mut window_art = WindowArt::load(&res).unwrap_or_else(give_up("windows"));
    let flags = Flags::load(&res);
    let path_arrows = PathArrows::load(&res);
    let mut fog = FogView::load(&res).unwrap_or_else(give_up("fog of war"));
    let mut ui = Ui::new(Screen::current());
    // H4_SCREENSHOT=file.png: save one frame after things have loaded, then quit (for testing)
    let screenshot = std::env::var("H4_SCREENSHOT").ok();
    let unattended = screenshot.is_some() || std::env::var("H4_ORDERS").is_ok();
    // H4_SETTINGS=file: another place for the settings. Scripts use no file without it.
    let mut system = System::new(Saves::usual(), Options::usual(unattended));
    // the program that takes a picture by itself is silent
    let mut audio = if screenshot.is_some() { Audio::silent() } else { Audio::start(&dir, system.options.volumes()) };
    let mut system_window = SystemWindow::load(&res).unwrap_or_else(give_up("menus"));
    let mut menu = MainMenu::new(maps_folder(&dir), guards_stay);
    let mut menu_art = MainMenuWindow::load(&res).unwrap_or_else(give_up("main menu"));
    let actors = Actors::new(&res);
    let looks = ArmyLooks::new(&res);
    // H4_ORDERS="col,row;end;tab;level;town;build 3;close": orders given one by one, each once the
    // last one has been shown (see `Order::parse`). A battle takes its own
    // orders: "x,y" (a cell), "w", "d", "melee", "auto", "book", "cast bless",
    // "retreat", "surrender", then "yes" or "no". With H4_SCREENSHOT the picture is
    // taken after the last one, to check walks and battles without a person.
    let mut orders: Vec<Order> = std::env::var("H4_ORDERS").map_or(Vec::new(), |s| s.split(';').filter_map(Order::parse).collect());
    orders.reverse(); // taken from the back
    let at_once = starts_at_once(|name| std::env::var_os(name).is_some(), std::env::var("H4_MENU").ok().as_deref());
    let begun = if at_once {
        start_at_once(&res, &tables, guards_stay).unwrap_or_else(give_up("cannot begin"))
    } else {
        let common = Common {
            res: &res,
            tables: &tables,
            fonts: &fonts,
            audio: &mut audio,
            ui: &mut ui,
            system: &mut system,
            system_window: &mut system_window,
            orders: &mut orders,
            screenshot: screenshot.as_deref(),
        };
        let Some(begun) = main_menu(&mut menu, &mut menu_art, common).await else { return };
        next_frame().await; // the click that began the game is not one on its map
        begun
    };
    let Begun { fresh, state, rng, map: mut real_map, mut view } = begun;
    let mut minimap = Minimap::new(lands(real_map.as_ref(), &state));
    let mut play = Play::new(fresh, state, tables, rng, battle_data, view.level, &actors, &looks);
    // H4_RESULTS=1: scripted battles stop at the results window
    let show_results = std::env::var("H4_RESULTS").is_ok_and(|v| v != "0");
    play.battle_settings = BattleSettings { unattended, show_results, ..play.battle_settings };
    // a script must not push the automatic saves of a person away, unless it has its own folder
    let autosaves = !unattended || std::env::var_os("H4_SAVES").is_some_and(|v| !v.is_empty());
    // H4_FOG=0: the whole map is shown, and paths may lead through unknown land
    play.eyes.fog = std::env::var("H4_FOG").map_or(true, |v| v != "0");

    // H4_FOOTPRINTS=1: outline object cells (red: impassable) to check them against the art
    let show_footprints = std::env::var("H4_FOOTPRINTS").is_ok();
    let mut time = 0.0;

    // Start zoom picked by eye against the original running under Wine on a Retina Mac:
    // 1.28 looks closest; zoom 1 is too small, 2 too coarse.
    let map_view = |panel: &MapPanel, screen: &Screen| screen.to_window(panel.map_area(screen));
    let mut camera = Camera { pos: Vec2::ZERO, zoom: 1.28, view: map_view(&panel, &ui.screen) };
    let map_center = vec2(view.iso.width as f32, view.iso.height as f32) / 2.0;
    // without an army one begins at a town
    let town = home(&play.state).filter(|at| at.level == view.level).map(|at| view.iso.tile_center(view_pos(at)));
    camera.center_on(play.selected_figure().map_or(town.unwrap_or(map_center), |f| view.feet(f)));
    play.wants_focus = false;
    // H4_OVERVIEW=1: start zoomed out over the whole map (handy with H4_SCREENSHOT)
    if std::env::var("H4_OVERVIEW").is_ok() {
        camera.zoom = (camera.view.w / view.iso.width as f32).min(camera.view.h / view.iso.height as f32);
        camera.center_on(map_center);
    }
    let mut drag_from: Option<Vec2> = None;
    let mut frames = 0;
    // frames the battle has stood still after the last scripted order
    let mut idle_battle_frames = 0;
    let mut last_message = String::new();
    // a town the camera goes to, once its level is on screen
    let mut town_to_show: Option<h4_state::Pos> = None;
    let mut show_keys = false;
    // the window at the end of a game leads there; done in the next frame
    let mut to_main_menu = false;
    // what was clicked and typed in the menus; done in the next frame
    let mut clicked_in_system: Vec<SystemOrder> = Vec::new();
    // where a script has left the mouse
    let mut scripted_mouse: Option<Vec2> = None;

    loop {
        let dt = get_frame_time();
        time += dt;
        let mouse = Vec2::from(mouse_position());
        let screen = Screen::current();
        let mut input = Input::read();
        // a click of a script, as if by hand; other orders wait until it has done its work
        let by_script = !play.in_battle() && (!play.busy() || play.window.is_some());
        let mouse_order = match orders.last() {
            Some(&Order::Mouse(x, y)) if by_script => Some(vec2(x as f32, y as f32)),
            _ => None,
        };
        if let Some(at) = mouse_order {
            orders.pop();
            scripted_mouse = Some(at);
            (input.pressed, input.released) = (true, true);
        }
        if let Some(at) = scripted_mouse {
            input.mouse = at * screen.scale;
        }
        ui.begin(screen, input);
        camera.view = map_view(&panel, &ui.screen);

        system.options.keep_grid(play.battle_grid());
        play.use_settings(&system.options.now());
        audio.set_volumes(system.options.volumes());

        // an army of the player has gone to another level
        if let Some(level) = play.level_wanted {
            let next = real_map.as_ref().map(|(map, _)| MapView::of_map(&res, map, &play.state, level));
            match next {
                Some(Ok(next)) => {
                    view = next;
                    drag_from = None;
                }
                Some(Err(e)) => play.message = format!("cannot show level: {e}"),
                None => {}
            }
            // if it can't be shown the game goes on where it was
            play.follow(view.level, &actors, &looks);
        }

        // a battle takes the whole window and all orders until it is over
        if play.in_battle() {
            if play.battle_waits_for_order() {
                match orders.pop() {
                    Some(Order::At(x, y)) => play.battle_order(BattleOrder::Click(Click::on((x, y)))),
                    Some(Order::Battle(order)) => play.battle_order(order),
                    Some(order) => log::warn!("order {order:?} skipped: there is a battle"),
                    None => {}
                }
            }
            play.read_battle_input(&mut ui);
            play.update(&res, &actors, &looks, dt);
            play.play_sounds(middle(&view, &camera), &mut audio);
            log_new_message(&play, &mut last_message);
            play.draw_battle(&res, &mut ui, &fonts);
            frames += 1;
            let idle = orders.is_empty() && play.battle_waits_for_order() || play.results_shown();
            idle_battle_frames = if idle { idle_battle_frames + 1 } else { 0 };
            if let Some(path) = &screenshot {
                // the script is over, but the battle isn't: this is what was to be seen
                if idle_battle_frames == 5 {
                    get_screen_data().export_png(path);
                    break;
                }
            }
            next_frame().await;
            continue;
        }

        show_mouse(true); // a battle has its own

        // the frame lies over the map: a click on it is not a click on the map
        // a menu opens only when nothing else goes on, and then everything waits for it
        let system_open = system.is_open();
        let window_open = play.window.is_some() || system_open;
        let land = view.land(play.state.map.size);
        let seen = camera.seen();
        let (corner, size) = ((seen.point() - land.point()) / land.size(), seen.size() / land.size());
        let person = eyes::person(&play.state).filter(|_| !play.changes_seats());
        // in a computer's turn the selected army may be the computer's
        let own = |id: &h4_state::army::ArmyId| person.is_some() && play.state.army(*id).is_some_and(|a| a.owner == person);
        let panel_view = PanelView {
            person,
            selected: play.selected().filter(own),
            level: view.level,
            on_screen: Rect::new(corner.x, corner.y, size.x, size.y),
            can_order: !play.busy() && !play.is_over(),
            can_open_menus: !play.busy(),
        };
        // in the list of saved games the wheel scrolls it, and letters make up a name
        let wheel = if system_open { 0. } else { mouse_wheel().1 };
        let is_key_down = |code: KeyCode| !system_open && is_key_down(code);
        let is_key_pressed = |code: KeyCode| !system_open && is_key_pressed(code);
        let in_map = camera.view.contains(mouse);
        let mut panel_order = None;
        if window_open {
            panel.rest();
        } else {
            panel_order = panel.input(&mut ui, &play.state, &panel_view, wheel);
        }

        // scrolling and zoom
        let mut scroll = Vec2::ZERO;
        if is_key_down(KeyCode::Left) || is_key_down(KeyCode::A) {
            scroll.x -= 1.0;
        }
        if is_key_down(KeyCode::Right) || is_key_down(KeyCode::D) {
            scroll.x += 1.0;
        }
        if is_key_down(KeyCode::Up) || is_key_down(KeyCode::W) {
            scroll.y -= 1.0;
        }
        if is_key_down(KeyCode::Down) || is_key_down(KeyCode::S) {
            scroll.y += 1.0;
        }
        camera.pos += scroll * 700.0 * dt / camera.zoom;
        if is_mouse_button_pressed(MouseButton::Right) {
            drag_from = in_map.then_some(mouse);
        }
        if is_mouse_button_down(MouseButton::Right) {
            if let Some(from) = drag_from {
                camera.pos -= (mouse - from) / camera.zoom;
                drag_from = Some(mouse);
            }
        }
        // beside the map the wheel scrolls the lists
        let wheel = if in_map { wheel } else { 0. };
        let zoom_by = if is_key_pressed(KeyCode::Equal) || wheel > 0.0 {
            1.25
        } else if is_key_pressed(KeyCode::Minus) || wheel < 0.0 {
            0.8
        } else {
            1.0
        };
        if zoom_by != 1.0 {
            // keep the map point under the mouse in place
            let anchor = camera.to_map(mouse);
            camera.zoom = (camera.zoom * zoom_by).clamp(0.4, 4.0);
            camera.pos = anchor - mouse / camera.zoom;
        }

        // the key that uncovers the map does nothing else
        let was_covered = play.changes_seats();
        // orders
        // an open window may keep the rest waiting, but not the orders for itself
        let mut order = if mouse_order.is_some() || play.busy() && play.window.is_none() { None } else { orders.pop() };
        if let Some(order) = &order {
            log::debug!("order {order:?}");
        }
        // the orders for the menus, from the script, the panel and, in the last frame, the menus
        // themselves
        let mut system_orders = std::mem::take(&mut clicked_in_system);
        if system_open {
            match order.take().map(|order| (order.clone().for_system(), order)) {
                Some((Some(for_system), _)) => system_orders.push(for_system),
                Some((None, order)) => log::warn!("order {order:?} skipped: a menu is open"),
                None => {}
            }
        } else if let Some(Order::System(for_system)) = order.take_if(|order| matches!(order, Order::System(_))) {
            match for_system {
                SystemOrder::Open(menu) => panel_order = Some(PanelOrder::OpenMenu(menu)),
                other => log::warn!("order {other:?} skipped: no menu is open"),
            }
        }
        if let Some(PanelOrder::OpenMenu(menu)) = panel_order {
            if play.busy() || play.window.is_some() {
                log::warn!("the {menu:?} menu can't be opened now");
            } else {
                system_orders.push(SystemOrder::Open(menu));
            }
        }
        // a window takes the keys; it tells what was clicked in it while it is drawn, below
        let key = |code: KeyCode| is_key_pressed(code);
        if play.window.is_some() {
            let by_key = [
                (KeyCode::B, WindowOrder::OtherPage),
                (KeyCode::O, WindowOrder::MarchOut),
                (KeyCode::G, WindowOrder::TakeGold),
                (KeyCode::E, WindowOrder::Learn),
                (KeyCode::A, WindowOrder::Attack),
                (KeyCode::C, WindowOrder::Persuade(Approach::Charm)),
                (KeyCode::D, WindowOrder::Persuade(Approach::Diplomacy)),
                (KeyCode::R, WindowOrder::LetRun),
                (KeyCode::F, WindowOrder::Fight { quick: false }),
                (KeyCode::Q, WindowOrder::Fight { quick: true }),
                (KeyCode::S, WindowOrder::Spells),
                (KeyCode::V, WindowOrder::Tavern),
            ];
            if key(KeyCode::Escape) {
                play.step_back();
            }
            for (_, order) in by_key.into_iter().filter(|&(code, _)| key(code)) {
                play.window_order(order);
            }
        }
        let other_level = panel_order == Some(PanelOrder::OtherLevel);
        if (!window_open && key(KeyCode::U) || other_level || order == Some(Order::NextLevel)) && !play.busy() {
            if let Some((map, _)) = real_map.as_ref().filter(|(map, _)| map.header.levels > 1) {
                match MapView::of_map(&res, map, &play.state, (view.level + 1) % map.header.levels) {
                    Ok(next) => {
                        // Keep the same map location despite the new level's height margin.
                        let origin = Pos { col: 0, row: 0 };
                        camera.pos += next.iso.tile_center(origin) - view.iso.tile_center(origin);
                        view = next;
                        play.show_level(view.level, &actors, &looks);
                        play.wants_focus = false;
                        drag_from = None;
                    }
                    Err(e) => play.message = format!("cannot show level: {e}"),
                }
            }
        }
        let mut deeds: Vec<Deed> = Vec::new();
        if std::mem::take(&mut to_main_menu) {
            deeds.push(Deed::MainMenu);
        }
        if key(KeyCode::F5) || order == Some(Order::Save) {
            if play.busy() {
                play.message = "not now".into();
            } else {
                deeds.push(Deed::Save { name: saves::QUICK.into(), quit: false });
            }
        }
        if (key(KeyCode::F9) || order == Some(Order::Load)) && !play.busy() {
            deeds.push(Deed::Load(system.saves.path(saves::QUICK)));
        }
        for order in system_orders {
            let was_naming = system.is_naming();
            deeds.extend(system.carry_out(order));
            if system.is_naming() && !was_naming {
                clear_input_queue(); // the letter that opened the window is not a part of the name
            }
        }
        let (mut quit, mut was_in_menu) = (false, false);
        for deed in deeds {
            // what fails leaves the game as it is
            let done = match deed {
                Deed::Save { name, quit: then_quit } => {
                    let saved = match &real_map {
                        None => Err("the test map can't be saved".into()),
                        Some((map, path)) => system.saves.write(&name, &Now { map: path, map_name: &map.header.name, state: &play.state, rng: &play.rng }),
                    };
                    saved.map_err(|e| format!("not saved: {e}")).map(|()| {
                        quit = then_quit;
                        play.message = format!("saved to {}", system.saves.path(&name).display());
                        None
                    })
                }
                Deed::Load(path) => load_game(&res, &path, None).map_err(|e| format!("not loaded: {e}")).map(Some),
                Deed::Restart => match &real_map {
                    None => Err("the test map can't be restarted".into()),
                    Some((_, path)) => {
                        let humans = play.state.players.iter().filter(|p| p.human).map(|p| p.color).collect();
                        let game = NewGame { map: path.into(), humans, difficulty: play.state.difficulty, guards_stay: play.state.guards_stay };
                        // the random things of the map fall anew, as in any new game
                        new_game(&res, &play.tables, &game, play.rng.clone(), None, None).map(Some)
                    }
                },
                Deed::NewScenario | Deed::MainMenu => {
                    if deed == Deed::NewScenario {
                        menu.open_maps();
                    } else {
                        menu.open_title();
                    }
                    let common = Common {
                        res: &res,
                        tables: &play.tables,
                        fonts: &fonts,
                        audio: &mut audio,
                        ui: &mut ui,
                        system: &mut system,
                        system_window: &mut system_window,
                        orders: &mut orders,
                        screenshot: screenshot.as_deref(),
                    };
                    let begun = main_menu(&mut menu, &mut menu_art, common).await;
                    (quit, was_in_menu) = (begun.is_none(), true);
                    Ok(begun)
                }
                Deed::Marketplace => {
                    play.open_market();
                    Ok(None)
                }
                Deed::Quit => {
                    quit = true;
                    Ok(None)
                }
            };
            match done {
                Ok(begun) => {
                    system.close();
                    if let Some(begun) = begun {
                        view = begun.view;
                        real_map = begun.map;
                        minimap.restart(lands(real_map.as_ref(), &begun.state));
                        if begun.fresh {
                            play.restart(begun.state, begun.rng, view.level, &actors, &looks);
                        } else {
                            play.load(begun.state, begun.rng, view.level, &actors, &looks);
                        }
                        // without an army one begins at a town
                        town_to_show = home(&play.state).filter(|_| play.selected_figure().is_none());
                        drag_from = None;
                    }
                }
                // the window stays, to try another file
                Err(e) if system.is_open() => system.tell(e),
                Err(e) => play.message = e,
            }
        }
        if quit {
            break;
        }
        if was_in_menu {
            // what was pressed in the menu is not for the map
            next_frame().await;
            continue;
        }
        match order.clone() {
            Some(Order::At(col, row)) => play.send_to(Pos { col, row }),
            Some(Order::ClickAt(col, row)) => play.click(Pos { col, row }),
            Some(Order::SendOn) => play.send_on(),
            Some(Order::EndTurn) => play.end_turn(),
            Some(Order::NextArmy) => play.select_next_anywhere(),
            Some(Order::NextTown) => play.open_town(),
            Some(Order::Market) => play.open_market(),
            Some(Order::ListArmy(n)) => panel_order = play.own_armies_anywhere().nth(n).map(|id| panel.click_army(id)),
            Some(Order::ListTown(n)) => panel_order = play.own_towns().nth(n).map(|id| panel.click_town(id)),
            Some(Order::LookAt(col, row)) => {
                let at = h4_state::Pos { level: view.level, row, col };
                panel_order = Some(PanelOrder::LookAt(minimap::place_of(at, &play.state.map)));
            }
            Some(Order::ShowHero) => play.open_army(),
            Some(Order::Window(WindowOrder::MainMenu)) if play.is_over() => to_main_menu = true,
            Some(Order::Window(order)) => play.window_order(order),
            Some(Order::Battle(BattleOrder::ChooseSpell(spell))) => play.order_spell(spell),
            Some(Order::Battle(_)) => log::warn!("order {order:?} skipped: there is no battle"),
            // (the mouse was there at the beginning of the frame)
            Some(Order::Menu(_)) => log::warn!("order {order:?} skipped: this is not the main menu"),
            Some(Order::NextLevel | Order::Save | Order::Load | Order::Mouse(..) | Order::System(_)) | None => {}
        }
        match panel_order {
            Some(PanelOrder::LookAt(place)) => camera.center_on(land.point() + place * land.size()),
            Some(PanelOrder::SelectArmy(id)) => play.select(id),
            Some(PanelOrder::OpenArmy(_)) => play.open_army(),
            Some(PanelOrder::OpenMember { army, slot }) => play.open_member(army, slot),
            Some(PanelOrder::Rearrange { from, to }) => play.rearrange(from, to),
            Some(PanelOrder::ShowTown(id)) => {
                town_to_show = play.state.object(id).map(|o| h4_state::Pos { row: o.at.row + o.size.0 / 2, col: o.at.col + o.size.1 / 2, ..o.at });
                play.level_wanted = town_to_show.map(|at| at.level).filter(|&level| level != view.level);
            }
            Some(PanelOrder::OpenTown(id)) => play.open_this_town(id),
            Some(PanelOrder::Spells) => play.open_spells(),
            Some(PanelOrder::Market) => play.open_market(),
            Some(PanelOrder::SendOn) => play.send_on(),
            Some(PanelOrder::EndTurn) => play.end_turn(),
            // done above
            Some(PanelOrder::OtherLevel | PanelOrder::OpenMenu(_)) | None => {}
        }
        if key(KeyCode::F1) {
            show_keys = !show_keys;
        }
        let hover = view.relief.pick(&view.iso, camera.to_map(mouse));
        if key(KeyCode::T) {
            play.open_town();
        }
        // (over a town too, as in the game)
        if key(KeyCode::M) {
            play.open_market();
        }
        if !window_open {
            if play.changes_seats() {
                if is_mouse_button_pressed(MouseButton::Left) || key(KeyCode::Enter) || key(KeyCode::Space) {
                    play.sit_down();
                }
            } else if is_mouse_button_pressed(MouseButton::Left) && ui.pointer_is_free() {
                play.click(hover);
                play.wants_focus = false;
            }
            if key(KeyCode::Y) {
                play.accept_auto_battle();
            }
            if key(KeyCode::R) {
                play.retry_battle_screen(&res);
            }
            if key(KeyCode::H) {
                play.open_army();
            }
            if key(KeyCode::Tab) {
                play.select_next_anywhere();
            }
            // both keys as in the game
            if key(KeyCode::Enter) && !was_covered {
                play.send_on();
            }
            if key(KeyCode::E) {
                play.end_turn();
            }
            if key(KeyCode::Escape) {
                play.stop_aiming();
            }
            if key(KeyCode::Space) {
                play.wants_focus = true;
            }
        }
        // a script's camera follows the army it orders
        let looks_elsewhere = |o: &Order| matches!(o, Order::NextLevel | Order::LookAt(..) | Order::ListTown(_));
        if order.is_some_and(|o| !looks_elsewhere(&o)) {
            play.wants_focus = true;
        }
        play.update(&res, &actors, &looks, dt);
        if std::mem::take(&mut play.turn_began) && autosaves {
            if let Some((map, path)) = &real_map {
                let now = Now { map: path, map_name: &map.header.name, state: &play.state, rng: &play.rng };
                if let Err(e) = system.saves.write_turn(&now) {
                    log::error!("automatic save: {e}");
                    play.message = system_window.texts().get("auto_save_failed.misc").to_string();
                }
            }
        }
        play.play_sounds(middle(&view, &camera), &mut audio);
        log_new_message(&play, &mut last_message);
        view.drop_taken(&play.state);
        if std::mem::take(&mut play.wants_focus) {
            if let Some(f) = play.selected_figure() {
                camera.center_on(view.feet(f));
            }
        }
        if let Some(at) = town_to_show.take_if(|at| at.level == view.level) {
            camera.center_on(view.iso.tile_center(view_pos(at)));
        }

        // drawing: ground, object shadows, then everything upright from back to front
        clear_background(BLACK);
        let MapView { iso, relief, objects, terrain, level } = &view;
        terrain.draw(&camera);
        if let Some(sight) = play.eyes.sight() {
            fog.update(sight, &play.state.map, *level);
        }
        // What stands wholly in unknown land isn't drawn at all: the fog would cover it anyway,
        // except for the treetops at the upper edge of the map.
        let foggy = play.eyes.sight().is_some();
        let peeks_out = |o: &Placed| !foggy || o.picture(iso).is_none_or(|area| fog.shows(iso, relief, area));
        // the way the selected army remembers
        let arrows = play.route().map_or(Vec::new(), |route| path_arrows.along(route, relief));
        // each with its time: things move only where somebody looks (`37dde0`)
        let visible: Vec<(&Placed, f32)> = objects
            .iter()
            .chain(&arrows)
            .filter(|o| o.on_screen(&camera, iso) && peeks_out(o))
            .map(|o| (o, if is_seen(&play, o, *level) { time } else { 0. }))
            .collect();
        for (o, time) in &visible {
            o.draw_shadow(&camera, iso, *time);
        }

        // Whatever stands lower on screen is closer to the viewer and is drawn later. Objects
        // take part as 32-pixel strips, each sorted by the front of the footprint under it.
        let mut upright: Vec<(f32, Upright)> = Vec::new();
        for m in play.figures() {
            upright.push((m.feet(iso).y, Upright::Mover(m)));
        }
        for &(o, time) in &visible {
            for s in o.strips(iso) {
                upright.push((s.key, Upright::Strip(o, s, time)));
            }
        }
        // on a tie (a hero beside an object's front cell) the hero goes in front
        upright.sort_by(|a, b| {
            let is_mover = |u: &Upright| matches!(u, Upright::Mover(_));
            a.0.total_cmp(&b.0).then(is_mover(&a.1).cmp(&is_mover(&b.1)))
        });
        for (_, u) in &upright {
            match u {
                Upright::Mover(m) => draw_mover(&res, &camera, iso, relief, m),
                Upright::Strip(o, s, time) => o.draw_strip(&camera, iso, s, *time),
            }
        }
        // the flags wave over everything; the game may hide some behind what stands in front
        for (o, time) in &visible {
            let color = o.id.and_then(|id| flag_color(&play.state, id));
            if let (Some(color), Some(at)) = (color, o.flag(iso)) {
                flags.draw(&camera, color, at, *time);
            }
        }
        if foggy {
            fog.draw(&camera, iso, relief);
        }
        if show_footprints {
            for o in objects {
                for (p, blocked) in o.kind.cells(o.at) {
                    let color = if blocked { Color::new(1.0, 0.2, 0.2, 0.9) } else { Color::new(0.2, 1.0, 0.2, 0.9) };
                    draw_diamond(&camera, iso, relief, p, color);
                }
            }
        }

        // the selected army, and what a click on the tile under the mouse would do
        if let Some(f) = play.selected_figure().filter(|_| !play.changes_seats()) {
            draw_diamond(&camera, iso, relief, f.next_tile(), Color::new(1.0, 0.85, 0.2, 0.8));
        }
        let color = match play.hover(hover) {
            Hover::Walk => Color::new(1.0, 1.0, 1.0, 0.6),
            Hover::Enter | Hover::Embark | Hover::OwnArmy => Color::new(0.4, 1.0, 0.5, 0.9),
            Hover::Attack => Color::new(1.0, 0.6, 0.1, 0.9),
            Hover::Cast => SPELL_TARGET,
            Hover::Blocked => Color::new(1.0, 0.3, 0.3, 0.6),
        };
        for p in play.spell_targets() {
            draw_diamond(&camera, iso, relief, p, SPELL_TARGET);
        }
        if in_map {
            draw_diamond(&camera, iso, relief, hover, color);
        }

        // the frame, and over the upper edge of the map what has just happened
        let screen = &ui.screen;
        let scene = Scene { res: &res, fonts: &fonts, state: &play.state, tables: &play.tables, eyes: &play.eyes, find: play.find.as_ref() };
        let map_area = panel.map_area(screen);
        let lines = screen_text(&play, *level, hover, in_map, panel.hint(), show_keys, camera.zoom);
        draw_lines(screen, &fonts, map_area, &lines);
        let mut marks = minimap::marks_of_objects(&play.state);
        marks.extend(play.seen_armies());
        minimap.update(play.eyes.sight(), marks);
        panel.draw(screen, &scene, &panel_view, &mut minimap);

        if play.changes_seats() {
            let text = format!("{}, it is your turn: click or press Enter", play.whose_turn());
            let middle = Rect::new(map_area.x, screen.size.y / 2. - 20., map_area.w, 40.);
            screen.fill(middle, BAND);
            fonts.title.draw_in(screen, &text, middle, Align::Center, Ink::light(WHITE));
        }
        // (never together with a window of the game)
        if system.is_open() {
            let screen = ui.screen;
            let game = (&play.state, real_map.as_ref().map(|(map, _)| &map.header));
            clicked_in_system = system_window.show(&system, &fonts, Some(game), |menu| panel.menu_button(&screen, menu), &mut ui);
        }
        if let Some(window) = play.window {
            let clicked = window_art.show(window, &scene, &mut minimap, &mut ui);
            match clicked {
                Some(WindowOrder::Close) => play.step_back(),
                Some(WindowOrder::MainMenu) => to_main_menu = true,
                Some(order) => play.window_order(order),
                None => {}
            }
        }

        frames += 1;
        if let Some(path) = &screenshot {
            // an open window keeps the rest waiting, and is what is to be seen
            if frames >= 30 && orders.is_empty() && clicked_in_system.is_empty() && !to_main_menu && (!play.busy() || play.window.is_some()) {
                log::info!("{}", play.status());
                get_screen_data().export_png(path);
                break;
            }
        }
        next_frame().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_environment_asks_for_begins_without_the_menu() {
        let with = |set: &'static str, menu| starts_at_once(move |name| name == set, menu);
        assert!(!with("", None));
        assert!(!with("H4_FOG", None), "only says how the game looks");
        for name in ["H4_MAP", "H4_LOAD", "H4_ORDERS", "H4_SCREENSHOT", "H4_START", "H4_SEED", "H4_HUMANS"] {
            assert!(with(name, None), "{name}");
            assert!(!with(name, Some("1")), "{name}");
        }
    }

    #[test]
    fn people_play_the_colors_asked_for() {
        let map = map_list::tests::entry("map", 76, &[false, true, true], &[1, 2, 4]).header;
        assert_eq!(human_colors(&map, None), Ok(vec![1]));
        assert_eq!(human_colors(&map, Some("all")), Ok(vec![1, 2]));
        assert_eq!(human_colors(&map, Some("2")), Ok(vec![2]));
        assert!(human_colors(&map, Some("0")).is_err() && human_colors(&map, Some("")).is_err());
    }

    /// The words of the main menu don't hide those of the game, nor the other way round.
    #[test]
    fn orders_of_the_menu_are_understood() {
        let menu = ["newgame", "loadgame", "quitgame", "map 3", "map Beyond the lake", "sort size", "next", "back", "human 1", "difficulty 2", "guards", "begin"];
        for order in menu {
            assert!(matches!(Order::parse(order), Some(Order::Menu(_))), "{order}");
        }
        assert_eq!(Order::parse("mainmenu"), Some(Order::Window(WindowOrder::MainMenu)));
        assert_eq!(Order::parse("sort colour"), None);
        assert_eq!(Order::parse("lesson 2"), Some(Order::Window(WindowOrder::TakeLesson(2))));
    }
}
