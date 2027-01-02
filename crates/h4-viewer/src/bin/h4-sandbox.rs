//! "Pick two armies and fight": a battle sandbox on the combat rules of `h4-rules`
//! (`BattleState`), played by hand on both sides or against the computer. Not the game's battle screen.
//!
//! usage: h4-sandbox [data dir]
//!
//! - `H4_ARMIES="orc:30,troll:4 vs skeleton:40,ghost:8"` — the attacker's and the
//!   defender's stacks (creature keyword : count, up to 7 each). A hero is its class and
//!   level: `hero.archer:5`, a woman with `hero.archer.female:5`; it has the starting
//!   skills of the class, others are added as `+skill=mastery`, 0 basic .. 4 grandmaster:
//!   `hero.archer:5+archery=4+toughness=2`, and so are spells: `+chaos=1+magic arrow`
//!   (there is no spell book here: a person casts them with `H4_ORDERS`);
//! - `H4_SEED` — the battle's random seed (default 1); it also decides the obstacles;
//! - `H4_GROUND=grass` — the ground under the field: grass, rough, swamp, volcanic, snow,
//!   sand, dirt, subterranean. Several joined by `+` make a small map with a battle where
//!   they meet, also with a river: `grass+snow`, `sand+river+dirt`;
//! - `H4_CASTLE=life.castle` — the defender is in a castle: life, order, death, chaos, nature or
//!   might, with a fort, citadel or castle;
//! - `H4_AI=defender` (or `attacker`, `both`) — the sides the computer plays; a simple AI
//!   of ours (`h4_rules::combat_ai`), not the game's. `H4_AI_LOG=1` prints its choices;
//! - `H4_OBSTACLES=0` — no automatic obstacles;
//! - `H4_ORDERS="50,40;w;d;52,61"` — orders for the active unit, one after another: a
//!   cell (x,y) is a click, `x,y,melee` a click with Shift, `w` waits, `d` defends,
//!   `cast summon wolf` or `cast resurrection at 50,40` casts a spell, one that needs more
//!   clicks has them all: `cast teleport at 50,40 to 30,50`; `H4_SCREENSHOT=out.png` saves a frame
//!   after the last order and quits (for checks without a person); `H4_SCREENSHOT_AT=0.8`
//!   takes it that many seconds into the last order's animation;
//! - `H4_SOUND_VOLUME=0..100`, `H4_MUTE=1` — how loud it is; silent with `H4_SCREENSHOT`.
//!
//! Keys: click — move to the cell, or attack the enemy stack in it from the side the mouse points
//! at (shooters shoot, with Shift they strike);
//! W wait, D defend, G grid, Space skip the animation, Esc quit.
//!
//! What is the game's: the obstacles (the placer and the clearing of cut-off places, with
//! the battle's own dice), deployment, initiative and turn order, movement points, the
//! path search and the stop, terrain costs (shrubs are rough ground), zones of control,
//! the attack position and approach, damage, retaliation, shots with the range and
//! obstacle penalty, shooting back, facing, and each creature's abilities as the exe
//! lists them (`h4_rules::abilities`), wherever the ported rules ask: flying, teleport,
//! long weapon and hydra strike for moves, zones and threats; ranged for shooting; the
//! retaliation and damage abilities; undead and mechanical for morale.
//! What is not: no backdrop (#202), no bridges; abilities whose rules aren't
//! ported do nothing; heroes have no artifacts; the
//! draw order of units and scenery is our own (by the near corner), not the game's.

use h4_audio::{Audio, Settings};
use h4_battle_view::files::BattleData;
use h4_battle_view::cursors::Cursors;
use h4_battle_view::orders::{action_at, describe, idle_pointer, name, preview, spell_name, turn_news, Aimed, Click, Pointer};
use h4_battle_view::view::{BattleView, Layout, Marks};
use h4_formats::archive::{data_dir, Resources};
use h4_formats::table::Table;
use h4_rules::abilities;
use h4_rules::battle::action::{next_turn, options, perform, ActionReport, Performed, Options};
use h4_rules::battle::berserk;
use h4_rules::battle::ground::{BattleGround, BattlePlace, RIVER};
use h4_rules::battle::scenery::Scenery;
use h4_rules::battle::siege::Castle;
use h4_rules::battle::start::{start, BattleFiles};
use h4_rules::battle::state::{BattleState, CombatEvent};
use h4_rules::battle::Side;
use h4_rules::battlefield::FLAG_ROUGH;
use h4_rules::combat_ai::decide_with;
use h4_rules::creatures::{self, CreatureStats};
use h4_rules::hero_stats::{starting_skills, SKILLS};
use h4_rules::heroes::BASE_CLASSES;
use h4_rules::magic::most_points;
use h4_rules::spells::KEYWORDS;
use h4_state::army::{Army, ArmyId, Hero, MapArmy, Slot, Stack, SLOTS};
use h4_state::map::AdventureMap;
use h4_state::Pos;
use macroquad::prelude::*;

const DEFAULT_ARMIES: &str = "orc:30,troll:4 vs skeleton:40,ghost:8";
/// Seconds between one action's end and the computer's next one.
const AI_PAUSE: f32 = 0.3;
/// Room for the text above the field.
const TOP: f32 = 150.;

/// `H4_GROUND` names, in the order of the terrain ids of battlefield cells (0..=8, as in
/// `battle::terrain_costs`).
const GROUNDS: [&str; 9] = ["water", "grass", "rough", "swamp", "volcanic", "snow", "sand", "dirt", "subterranean"];

/// `archer.female:5+archery=4`, the part after `hero.`.
fn parse_hero(text: &str) -> Result<Hero, String> {
    let mut parts = text.split('+').map(str::trim);
    let who = parts.next().unwrap_or("");
    let (name, level) = who.split_once(':').ok_or(format!("hero {text:?}: expected class:level"))?;
    let (class_name, male) = match name.strip_suffix(".female") {
        Some(class) => (class, false),
        None => (name, true),
    };
    let class = BASE_CLASSES
        .iter()
        .position(|c| c.keyword.eq_ignore_ascii_case(class_name))
        .ok_or(format!("unknown hero class {class_name:?}"))?;
    let level = level.trim().parse().map_err(|_| format!("hero {text:?}: bad level"))?;
    let mut skills = starting_skills(class);
    let mut spells = Vec::new();
    for item in parts {
        if let Some(spell) = KEYWORDS.iter().position(|spell| *spell == item) {
            spells.push(u8::try_from(spell).expect("there are 218 spells"));
            continue;
        }
        let (skill, mastery) = item.split_once('=').ok_or(format!("{item:?}: expected skill=mastery or a spell"))?;
        let number = SKILLS.iter().position(|s| *s == skill).ok_or(format!("unknown skill {skill:?}"))?;
        let number = u8::try_from(number).expect("there are 36 skills");
        skills.insert(number, mastery.parse().map_err(|_| format!("{item:?}: bad mastery"))?);
    }
    let mut hero = Hero { level, skills, ..Hero::new(class, male) };
    hero.spells.extend(spells);
    hero.spell_points = most_points(&hero);
    Ok(hero)
}

/// `"orc:30,hero.archer:5"` → stacks by creature keyword, and heroes.
fn parse_army(text: &str, creatures: &[CreatureStats]) -> Result<Vec<Slot>, String> {
    let mut stacks = Vec::new();
    for item in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(hero) = item.strip_prefix("hero.") {
            stacks.push(Slot::Hero(parse_hero(hero)?));
            continue;
        }
        let (name, count) = item.rsplit_once(':').ok_or(format!("{item:?}: expected keyword:count"))?;
        let creature = creatures
            .iter()
            .position(|c| c.keyword.eq_ignore_ascii_case(name.trim()))
            .ok_or(format!("unknown creature {name:?}"))?;
        let count: i32 = count.trim().parse().map_err(|_| format!("{item:?}: bad count"))?;
        if count <= 0 {
            return Err(format!("{item:?}: the count must be positive"));
        }
        stacks.push(Slot::Creatures(Stack { creature, count }));
    }
    if stacks.is_empty() || stacks.len() > SLOTS {
        return Err(format!("an army has 1..={SLOTS} stacks"));
    }
    Ok(stacks)
}

fn map_army(id: u32, owner: u8, stacks: &[Slot]) -> MapArmy {
    let mut army = Army::default();
    for (slot, member) in army.slots.iter_mut().zip(stacks) {
        *slot = Some(member.clone());
    }
    MapArmy {
        id: ArmyId(id),
        owner: Some(owner),
        at: Pos { level: 0, row: 0, col: 0 },
        army,
        movement_left: [0.; SLOTS],
        growth_remainder: [0; SLOTS], garrison_of: None, goal: None, ship: None,
    }
}

/// `H4_CASTLE`: the castle of this name from the game's files.
fn parse_castle(files: &BattleFiles) -> Result<Option<Castle>, String> {
    let Ok(name) = std::env::var("H4_CASTLE") else { return Ok(None) };
    let level = ["fort", "citadel", "castle"].iter().zip(1..).find(|(kind, _)| name.ends_with(*kind));
    let (_, level) = level.ok_or("H4_CASTLE: expected a name like life.fort, life.citadel or life.castle")?;
    let read = files.castle.ok_or("no castles in the files")?;
    Ok(Some(Castle { level, parts: read(&name)? }))
}

/// The ground of `H4_GROUND`: one name for the whole field, or several joined by `+` for a
/// battle at a place of the map where they meet (`grass+snow`, `sand+river+dirt`).
fn parse_ground(names: &str, seed: u32) -> Result<BattleGround, String> {
    let mut lands = Vec::new();
    let mut river = false;
    for name in names.split('+') {
        match GROUNDS.iter().position(|known| known.eq_ignore_ascii_case(name)) {
            Some(terrain) => lands.push(terrain as u8),
            None if name.eq_ignore_ascii_case("river") => river = true,
            None => return Err(format!("H4_GROUND: unknown ground {name:?}")),
        }
    }
    if lands.is_empty() {
        return Err("H4_GROUND: a river needs land around it".into());
    }
    // A small map with the grounds side by side, the battle in the middle of it.
    const SIZE: i32 = 9;
    const MIDDLE: i32 = SIZE / 2;
    let mut map = AdventureMap::new(SIZE, 1);
    for (row, col) in (0..SIZE).flat_map(|row| (0..SIZE).map(move |col| (row, col))) {
        let terrain = if river && col == MIDDLE { RIVER } else { lands[col as usize * lands.len() / SIZE as usize] };
        if let Some(tile) = map.tile_mut(Pos { level: 0, row, col }) {
            tile.terrain = terrain;
        }
    }
    let at = Pos { level: 0, row: MIDDLE, col: MIDDLE };
    Ok(BattleGround::from_map(&map, BattlePlace { at, on_bridge: false, siege: std::env::var("H4_CASTLE").is_ok() }, seed))
}

/// The battle with its scenery placed and its stacks deployed as in a normal battle.
fn new_battle(res: &Resources, files: &BattleData, seed: u32) -> Result<(BattleState, Scenery, BattleGround), String> {
    let data = res.read("table.creatures.h4d").map_err(|e| e.to_string())?;
    let table = Table::read(&data, "creatures").map_err(|e| e.to_string())?;
    let creatures = creatures::in_enum_order(&creatures::from_table(&table)?)?;
    let spec = std::env::var("H4_ARMIES").unwrap_or_else(|_| DEFAULT_ARMIES.into());
    let (a, d) = spec.split_once(" vs ").ok_or("H4_ARMIES: expected \"<army> vs <army>\"")?;
    let (a, d) = (parse_army(a, &creatures)?, parse_army(d, &creatures)?);

    let mut ground = parse_ground(&std::env::var("H4_GROUND").unwrap_or_else(|_| "grass".into()), seed)?;

    let with_scenery = std::env::var("H4_OBSTACLES").map_or(true, |v| v != "0");
    files.with_files(res, |files| {
        let files = BattleFiles { scenery: files.scenery.clone().filter(|_| with_scenery), ..*files };
        let castle = parse_castle(&files)?;
        start(&map_army(1, 0, &a), &map_army(2, 1, &d), &creatures, &mut ground, castle.as_ref(), seed, &files)
    })
    .map(|(battle, scenery)| (battle, scenery, ground))
}

/// What a click would be now. `None` over the text above the field.
fn click_under_mouse(view: &BattleView, battle: &BattleState, layout: &Layout) -> Option<Click> {
    let mouse = Vec2::from(mouse_position());
    let melee = is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
    (mouse.y >= TOP).then(|| view.click_at(battle, layout, mouse, melee))
}

/// Carry out a click of the active unit. The turn ends when something happened.
fn click(battle: &mut BattleState, click: Click) -> Result<Performed, String> {
    let options = options(battle)?;
    let action = action_at(battle, &options, click)?;
    perform(battle, &options, action)
}

/// Carry out `cast SPELL`, `cast SPELL at X,Y` or `cast SPELL at X,Y to X,Y to ...`.
fn cast(battle: &mut BattleState, order: &str) -> Result<Performed, String> {
    let (wanted, cells) = order.split_once(" at ").unwrap_or((order, "0,0"));
    let options = options(battle)?;
    let spell = options.spells.iter().find(|s| spell_name(s.spell) == wanted);
    let spell = spell.ok_or_else(|| format!("{wanted} can't be cast now"))?;
    let mut aimed = Aimed::new(spell.clone());
    for cell in cells.split(" to ") {
        let click = Click::parse(cell).ok_or_else(|| format!("not a cell: {cell:?}"))?;
        if let Some(action) = aimed.click(battle, &options, click)? {
            return perform(battle, &options, action);
        }
    }
    Err(format!("{wanted} needs another place"))
}

/// Let the AI act for the active unit.
fn ai_turn(battle: &mut BattleState) -> Result<Performed, String> {
    let options = options(battle)?;
    if let Some(done) = berserk::take_turn(battle, &options)? {
        return Ok(done);
    }
    let decision = decide_with(battle, &options)?;
    // What it chose from, to see why: `H4_AI_LOG=1`.
    if std::env::var("H4_AI_LOG").is_ok() {
        for c in &decision.considered {
            println!("    {:?} {:.1} {:?}", c.rank, c.score, c.action);
        }
    }
    perform(battle, &options, decision.action)
}

/// `H4_AI`: which sides the computer plays.
fn ai_sides() -> Result<Vec<Side>, String> {
    match std::env::var("H4_AI").as_deref() {
        Err(_) | Ok("none") => Ok(vec![]),
        Ok("attacker") => Ok(vec![Side::Attacker]),
        Ok("defender") => Ok(vec![Side::Defender]),
        Ok("both") => Ok(vec![Side::Attacker, Side::Defender]),
        Ok(other) => Err(format!("H4_AI: {other:?} is not attacker, defender, both or none")),
    }
}

fn config() -> Conf {
    Conf { window_title: "Heroes IV — battle sandbox".into(), window_width: 1180, window_height: 900, ..Default::default() }
}

#[macroquad::main(config)]
async fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let dir = data_dir(std::env::args().nth(1));
    let res = match Resources::open(&dir) {
        Ok(res) => res,
        Err(e) => return log::error!("{e}"),
    };
    let ai_sides = match ai_sides() {
        Ok(sides) => sides,
        Err(e) => return log::error!("{e}"),
    };
    let seed = std::env::var("H4_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let started = BattleData::load(&res).and_then(|files| {
        let (battle, scenery, ground) = new_battle(&res, &files, seed)?;
        println!("{} obstacles, {} segments cleared away", scenery.placed.len(), scenery.removed.len());
        let view = BattleView::new(&res, &files, &battle, scenery, ground.heights, &ground.beyond, ["red", "blue"])?;
        Ok((battle, view, Cursors::load(&res)?))
    });
    let (mut battle, mut view, cursors) = match started {
        Ok(b) => b,
        Err(e) => return log::error!("{e}"),
    };
    let mut audio = Audio::start(&dir, Settings::from_env());
    // How the scenery changed the ground, for checking the terrain costs.
    let field = battle.field();
    let rough = (0..field.row_count() as i32)
        .flat_map(|x| {
            let (start, end) = field.row_bounds(x).unwrap_or((0, 0));
            (start..end).map(move |y| (x, y))
        })
        .filter(|&(x, y)| field.cell(x, y).is_some_and(|c| c.surface.flags & FLAG_ROUGH != 0))
        .count();
    println!("{rough} cells of rough ground");
    // Where everybody stands, for writing H4_ORDERS.
    for unit in battle.units() {
        if let Some(p) = unit.position {
            println!("{:?} {}: corner {:?}, size {}", unit.side, name(&battle, unit.id), p.at, p.size);
        }
    }
    let mut orders: Vec<String> = std::env::var("H4_ORDERS")
        .map(|s| s.split(';').map(|o| o.trim().to_string()).filter(|o| !o.is_empty()).collect())
        .unwrap_or_default();
    orders.reverse(); // popped from the end
    let screenshot = std::env::var("H4_SCREENSHOT").ok();
    let screenshot_at: Option<f32> = std::env::var("H4_SCREENSHOT_AT").ok().and_then(|v| v.parse().ok());
    // Seconds of animation shown so far.
    let mut played = 0.;
    let mut grid = false;
    let mut log_lines: Vec<String> = Vec::new();
    let mut seen_events = 0;
    let mut clock = 0.;
    let mut frames_after_orders = 0;
    let mut ai_clock = 0.;
    // What the active unit can do, for showing what a click would. Kept until something
    // happens, as it takes a path search.
    let mut can_do: Option<Options> = None;
    let mut reach = Vec::new();
    loop {
        if is_key_pressed(KeyCode::Escape) {
            break;
        }
        if is_key_pressed(KeyCode::G) {
            grid = !grid;
        }
        clock += get_frame_time();
        let layout = Layout::fit(Rect::new(0., TOP, screen_width(), screen_height() - TOP));
        let over = battle.result();
        // Make sure someone is acting.
        if over.is_none() && battle.turns().active.is_none() {
            let seen = battle.events().len();
            if let Err(e) = next_turn(&mut battle) {
                log_lines.push(format!("error: {e}"));
            }
            let news = turn_news(&battle, &battle.events()[seen..]);
            if !news.is_empty() {
                news.iter().for_each(|line| println!("{line}"));
                log_lines.extend(news);
                view.play_turn_start(&battle.events()[seen..]);
            }
        }
        let active = battle.turns().active;
        // The next turn waits until the last action has been shown.
        let playing = view.is_playing();
        if playing {
            view.update(&res, &battle, get_frame_time());
            played += get_frame_time();
            if is_key_pressed(KeyCode::Space) {
                view.skip(&battle);
            }
            view.play_sounds(&battle, &mut audio);
        }
        // One order per frame: from H4_ORDERS, the keyboard or the mouse.
        let ai_acts = over.is_none()
            && active.and_then(|a| battle.unit(a)).is_some_and(|u| u.acts_by_itself() || ai_sides.contains(&u.controller()));
        let mut clicked = None;
        let order = if playing {
            None
        } else if ai_acts {
            // A pause to see what it did; none when making a screenshot.
            ai_clock += get_frame_time();
            (screenshot.is_some() || ai_clock > AI_PAUSE).then(|| {
                ai_clock = 0.;
                "ai".to_string()
            })
        } else if let Some(order) = orders.pop() {
            Some(order)
        } else if is_key_pressed(KeyCode::W) {
            Some("w".into())
        } else if is_key_pressed(KeyCode::D) {
            Some("d".into())
        } else if is_mouse_button_pressed(MouseButton::Left) {
            clicked = click_under_mouse(&view, &battle, &layout);
            clicked.map(|_| "click".to_string())
        } else {
            None
        };
        if let (Some(order), Some(active), None) = (order, active, &over) {
            can_do = None;
            let who = name(&battle, active);
            let done = |report| Performed { report, reborn: Vec::new() };
            let result = match order.as_str() {
                "ai" => ai_turn(&mut battle),
                "w" => battle.wait().map(|_| done(ActionReport::Waited)),
                "d" => battle.defend().map(|_| done(ActionReport::Defended)),
                order if order.starts_with("cast ") => cast(&mut battle, &order["cast ".len()..]),
                order => match clicked.or_else(|| Click::parse(order)) {
                    Some(order) => click(&mut battle, order),
                    None => Err(format!("unknown order {order:?}")),
                },
            };
            let line = match result {
                Ok(report) => {
                    view.play(&report);
                    if screenshot.is_some() && (screenshot_at.is_none() || !orders.is_empty()) {
                        view.skip(&battle);
                    }
                    format!("{who}: {}", describe(&battle, &report))
                }
                Err(e) => format!("{who}: {e}"),
            };
            println!("{line}");
            log_lines.push(line);
        }
        for event in &battle.events()[seen_events..] {
            if !matches!(event, CombatEvent::Rolled { .. }) {
                log::debug!("{event:?}");
            }
        }
        seen_events = battle.events().len();

        // the turn may have ended above, but the picture still shows who just acted
        let marked = active.filter(|_| !view.is_playing());
        let by_hand = marked.filter(|_| !ai_acts && battle.result().is_none() && battle.turns().active == active);
        if by_hand.is_some() && can_do.is_none() {
            can_do = options(&battle).ok();
            reach = can_do.as_ref().map(|can_do| can_do.reach(&battle)).unwrap_or_default();
        }
        let pointed = click_under_mouse(&view, &battle, &layout);
        let under_mouse = can_do
            .as_ref()
            .filter(|_| by_hand.is_some())
            .and_then(|can_do| preview(&battle, can_do, pointed?));
        let place = under_mouse.as_ref().and_then(|p| p.place);
        let reach = if grid && by_hand.is_some() { reach.clone() } else { Vec::new() };
        let targets = under_mouse.as_ref().map(|p| p.targets.clone()).unwrap_or_default();
        // Spells are cast here only by scripted orders, so nothing is ever drawn.
        let marks = Marks { active: marked, targets, grid, place, reach, stroke: Vec::new() };
        view.draw(&res, &battle, &layout, &marks, clock);
        // Text.
        let headline = match (&over, active) {
            _ if playing => "Space: skip the animation".into(),
            (Some(result), _) => match result.winner {
                Some(side) => format!("Battle over: the {side:?} side won."),
                None => "Battle over: nobody is left.".into(),
            },
            (None, Some(a)) => format!(
                "Round {} - {} ({:?}): click a cell to move, an enemy to attack from that side{}; W wait, D defend, G grid",
                battle.turns().round,
                name(&battle, a),
                battle.unit(a).map(|u| u.controller()).unwrap_or(Side::Attacker),
                if battle.unit(a).is_some_and(|u| u.body.shots > 0 && u.abilities().contains(&abilities::RANGED)) { " (shoots, Shift: strikes)" } else { "" }
            ),
            (None, None) => "No one can act.".into(),
        };
        draw_text(&headline, 10., 22., 20., WHITE);
        if let Some(under_mouse) = &under_mouse {
            let mouse = mouse_position();
            draw_text(&under_mouse.text, mouse.0 + 16., mouse.1, 18., WHITE);
        }
        let pointer = match (&under_mouse, pointed) {
            (Some(preview), _) => preview.pointer,
            (None, Some(click)) if by_hand.is_some() => idle_pointer(&battle, click.cell),
            _ => Pointer::Normal,
        };
        cursors.draw(pointer);
        for (i, line) in log_lines.iter().rev().take(5).enumerate() {
            draw_text(line, 10., 48. + 20. * i as f32, 18., LIGHTGRAY);
        }
        if let (Some(path), Some(at)) = (&screenshot, screenshot_at) {
            if orders.is_empty() && playing && played >= at {
                get_screen_data().export_png(path);
                break;
            }
        }
        if orders.is_empty() && !ai_acts && !playing && !view.gate_moves() {
            frames_after_orders += 1;
            if frames_after_orders == 5 {
                if let Some(path) = &screenshot {
                    get_screen_data().export_png(path);
                    break;
                }
            }
        }
        next_frame().await;
    }
}
