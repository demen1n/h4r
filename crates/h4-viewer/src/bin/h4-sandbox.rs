//! "Pick two armies and fight": a battle sandbox on the combat rules of `h4-rules`
//! (`BattleState`), both sides played by hand. Not the game's battle screen.
//!
//! usage: h4-sandbox [data dir]
//!
//! - `H4_ARMIES="orc:30,troll:4 vs skeleton:40,ghost:8"` — the attacker's and the
//!   defender's stacks (creature keyword : count, up to 7 each). A hero is its class and
//!   level: `hero.archer:5`, a woman with `hero.archer.female:5`; it has the starting
//!   skills of the class, others are added as `+skill=mastery`, 0 basic .. 4 grandmaster:
//!   `hero.archer:5+archery=4+toughness=2`;
//! - `H4_SEED` — the battle's random seed (default 1); it also decides the obstacles;
//! - `H4_GROUND=grass` — the ground under the field: grass, rough, swamp, volcanic, snow,
//!   sand, dirt, subterranean (the game takes it from the map around the battle; that
//!   generator isn't ported, so the field has no backdrop picture; preset backdrops
//!   are sieges and bridges, which the battle state can't deploy yet);
//! - `H4_OBSTACLES=0` — no automatic obstacles;
//! - `H4_ORDERS="50,40;w;d;52,61"` — orders for the active unit, one after another: a
//!   cell (x,y) is a click, `w` waits, `d` defends; `H4_SCREENSHOT=out.png` saves a frame
//!   after the last order and quits (for checks without a person).
//!
//! Keys: click — move to the cell, or attack the enemy stack in it (shooters shoot);
//! W wait, D defend, G grid, Esc quit.
//!
//! What is the game's: the obstacles (the placer and the clearing of cut-off places, with
//! the battle's own dice), deployment, initiative and turn order, movement points, the
//! path search and the stop, terrain costs (shrubs are rough ground), zones of control,
//! the attack position and approach, damage, retaliation, shots with the range and
//! obstacle penalty, shooting back, facing, and each creature's abilities as the exe
//! lists them (`h4_rules::abilities`), wherever the ported rules ask: flying, teleport,
//! long weapon and hydra strike for moves, zones and threats; ranged for shooting; the
//! retaliation and damage abilities; undead and mechanical for morale.
//! What is not: no backdrop (#202), no sieges or bridges; abilities whose rules aren't
//! ported do nothing (breath, area attacks, poison, regeneration, spellcasting…); no
//! native terrain or hero skill in the terrain costs, heroes have no artifacts and give
//! their army nothing (tactics, offense, defense, leadership), no spells, no AI; the
//! draw order of units and scenery is our own (by the near corner), not the game's.

use std::collections::HashMap;

use h4_formats::adv_actor::DIRECTIONS;
use h4_formats::archive::{data_dir, Resources};
use h4_formats::combat_actor::CombatActorModel;
use h4_formats::sprite::{ActorSequence, Rect};
use h4_formats::combat_object::{CombatHeaderEntry, CombatHeaderTable};
use h4_formats::table::Table;
use h4_rules::battle::deployment::Formation;
use h4_rules::battle::initiative::InitiativeStats;
use h4_rules::battle::fire_field::ShotRules;
use h4_rules::battle::melee_command::{ranged_attack, MeleeContext, RangedContext, StackRules};
use h4_rules::abilities;
use h4_rules::damage::School;
use h4_rules::battle::move_command::{approach_and_attack, attack_positions_against, move_unit, AttackOrder, MoveRules};
use h4_rules::battle::move_points::MoveModifiers;
use h4_rules::battle::morale::StrengthEffects;
use h4_rules::battle::terrain_costs::{as_entry_costs, terrain_costs, TerrainCostInput};
use h4_rules::battle::state::{BattleState, BattleUnit, CombatEvent, MoraleSources, UnitId, UnitKind};
use h4_rules::battle::scenery::Scenery as PlacedScenery;
use h4_rules::battle::zone_of_control::{zones_for, ZoneTraits};
use h4_rules::battle::Side;
use h4_rules::battlefield::{BattlefieldGrid, CellSurface, CombatFootprint, FLAG_10, FLAG_ROUGH};
use h4_rules::creatures::{self, CreatureStats};
use h4_rules::hero_stats::{starting_skills, SKILLS};
use h4_rules::heroes::{combat_model_name, BASE_CLASSES};
use h4_rules::obstacle_placement::{ObstacleWeights, PlacerContext};
use h4_state::army::{Army, ArmyId, Hero, MapArmy, Slot, Stack, SLOTS};
use h4_state::Pos;
use macroquad::prelude::*;

#[path = "../scenery_view.rs"]
mod scenery_view;
use scenery_view::{draw_part, load_scenery, scenery_segments, Scenery};

const DEFAULT_ARMIES: &str = "orc:30,troll:4 vs skeleton:40,ghost:8";
/// Room for the text above the field.
const TOP: f32 = 150.;

/// `H4_GROUND` names: the terrain id of a battlefield cell (0..8, as in
/// `battle::terrain_costs`) and a color to paint the field without a backdrop.
const GROUNDS: [(&str, u8, [u8; 3]); 9] = [
    ("water", 0, [40, 70, 110]),
    ("grass", 1, [52, 70, 44]),
    ("rough", 2, [84, 72, 50]),
    ("swamp", 3, [46, 58, 48]),
    ("volcanic", 4, [56, 42, 40]),
    ("snow", 5, [150, 156, 166]),
    ("sand", 6, [150, 130, 90]),
    ("dirt", 7, [90, 70, 48]),
    ("subterranean", 8, [56, 50, 58]),
];

/// A point of the field in cells (x = row, y = column, continuous) on the 1180×1024
/// battlefield picture: the cell center formula of `164b40`, `decomp/battlefield.md`.
fn to_screen(x: f32, y: f32) -> Vec2 {
    vec2(590. + 16. * (y - x), 512. + 8. * (x + y - 102.))
}

/// The cell under a battlefield pixel (the inverse of [`to_screen`]).
fn to_cell(p: Vec2) -> (i32, i32) {
    let u = (p.x - 590.) / 16.; // y - x
    let v = (p.y - 512.) / 8. + 102.; // x + y
    (((v - u) / 2.).floor() as i32, ((v + u) / 2.).floor() as i32)
}

/// One loaded animation: frames with their placement relative to the feet.
struct Animation {
    frames: Vec<Texture2D>,
    area: Rect,
    offset: Vec2,
    fps: f32,
}

/// Combat models and animations, loaded on first use.
struct Sprites<'a> {
    res: &'a Resources,
    models: HashMap<String, Option<CombatActorModel>>,
    animations: HashMap<(String, String, usize), Option<Animation>>,
}

impl<'a> Sprites<'a> {
    fn model(&mut self, keyword: &str) -> Option<&CombatActorModel> {
        let res = self.res;
        self.models
            .entry(keyword.to_lowercase())
            .or_insert_with(|| {
                let data = res.read(&format!("combat_actor.{keyword}.h4d")).ok()?;
                CombatActorModel::read(&data).ok()
            })
            .as_ref()
    }

    /// The first of `actions` the model has, looking toward `facing`.
    fn animation(&mut self, keyword: &str, actions: &[&str], facing: usize) -> Option<&Animation> {
        let key = (keyword.to_lowercase(), actions.join("/"), facing);
        if !self.animations.contains_key(&key) {
            let loaded = self.load(keyword, actions, facing);
            self.animations.insert(key.clone(), loaded);
        }
        self.animations.get(&key).and_then(Option::as_ref)
    }

    fn load(&mut self, keyword: &str, actions: &[&str], facing: usize) -> Option<Animation> {
        let res = self.res;
        let model = self.model(keyword)?;
        let (name, fps) = actions.iter().find_map(|action| {
            let name = model.sequence(action, DIRECTIONS[facing % 8])?;
            let fps = model.action(action).map(|a| f32::from(a.frames_per_second.max(1)))?;
            Some((name, fps))
        })?;
        let sequence = res.read(&name).and_then(|d| ActorSequence::read(&d)).ok()?;
        let area = sequence.bounds()?;
        let (w, h) = (u16::try_from(area.width()).ok()?, u16::try_from(area.height()).ok()?);
        let frames = (0..sequence.frames.len().max(1))
            .map(|i| {
                let t = Texture2D::from_rgba8(w, h, &sequence.compose(i, area, true));
                t.set_filter(FilterMode::Nearest);
                t
            })
            .collect();
        Some(Animation { frames, area, offset: vec2(sequence.offset.0 as f32, sequence.offset.1 as f32), fps })
    }
}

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
    for item in parts {
        let (skill, mastery) = item.split_once('=').ok_or(format!("{item:?}: expected skill=mastery"))?;
        let number = SKILLS.iter().position(|s| *s == skill).ok_or(format!("unknown skill {skill:?}"))?;
        let number = u8::try_from(number).expect("there are 36 skills");
        skills.insert(number, mastery.parse().map_err(|_| format!("{item:?}: bad mastery"))?);
    }
    Ok(Hero { level, skills, ..Hero::new(class, male) })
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
        growth_remainder: [0; SLOTS],
    }
}

/// What the field looks like: the ground color and the scenery that was placed, with
/// the pictures of its models.
struct FieldView {
    ground: Color,
    scenery: PlacedScenery,
    /// Pictures of the placed models, by model index.
    pictures: HashMap<usize, Scenery>,
}

/// Cached obstacle headers and the weights table, for the obstacle placer.
fn placer_inputs(res: &Resources) -> Result<(Vec<CombatHeaderEntry>, ObstacleWeights), String> {
    let headers = res.read(CombatHeaderTable::RESOURCE).and_then(|b| CombatHeaderTable::read(&b)).map_err(|e| e.to_string())?;
    let table = res
        .read("table.combat_obstacles.h4d")
        .and_then(|b| Table::read(&b, "combat_obstacles"))
        .map_err(|e| e.to_string())?;
    Ok((headers.entries, ObstacleWeights::from_table(&table)))
}

fn object_name(entry: &CombatHeaderEntry) -> String {
    format!("combat_object.{}.h4d", entry.name)
}

/// The battle with its scenery placed and its stacks deployed as in a normal battle.
fn new_battle(res: &Resources, sprites: &mut Sprites, seed: u32) -> Result<(BattleState, FieldView), String> {
    let data = res.read("table.creatures.h4d").map_err(|e| e.to_string())?;
    let table = Table::read(&data, "creatures").map_err(|e| e.to_string())?;
    let creatures = creatures::in_enum_order(&creatures::from_table(&table)?)?;
    let spec = std::env::var("H4_ARMIES").unwrap_or_else(|_| DEFAULT_ARMIES.into());
    let (a, d) = spec.split_once(" vs ").ok_or("H4_ARMIES: expected \"<army> vs <army>\"")?;
    let (a, d) = (parse_army(a, &creatures)?, parse_army(d, &creatures)?);

    // The field: the ground, the edges blocked.
    let ground_name = std::env::var("H4_GROUND").unwrap_or_else(|_| "grass".into());
    let &(_, terrain, [r, g, b]) = GROUNDS
        .iter()
        .find(|(name, ..)| name.eq_ignore_ascii_case(&ground_name))
        .ok_or(format!("H4_GROUND: unknown ground {ground_name:?}"))?;
    let surface = CellSurface { terrain, flags: FLAG_10 };
    let mut field = BattlefieldGrid::standard(surface);
    field.block_edges();
    let mut battle = BattleState::from_armies(&map_army(1, 0, &a), &map_army(2, 1, &d), &creatures, field, seed)?;

    // The scenery, before anybody stands on the field (the placer keeps the start
    // places free). The rules ask for a model's segments; the pictures come after.
    let mut view = FieldView {
        ground: Color::from_rgba(r, g, b, 255),
        scenery: PlacedScenery::default(),
        pictures: HashMap::new(),
    };
    if std::env::var("H4_OBSTACLES").map_or(true, |v| v != "0") {
        let (models, weights) = placer_inputs(res)?;
        let segments = |model: usize| scenery_segments(res, &object_name(&models[model]));
        view.scenery = battle.place_scenery(&models, &weights, &PlacerContext::default(), &segments)?;
        for p in &view.scenery.placed {
            if let std::collections::hash_map::Entry::Vacant(slot) = view.pictures.entry(p.model) {
                slot.insert(load_scenery(res, &object_name(&models[p.model]), true)?);
            }
        }
    }

    // Each stack's footprint is its combat model's diameter.
    let mut sizes = Vec::new();
    for unit in battle.units() {
        let name = model_name(unit)?;
        let model = sprites.model(&name).ok_or(format!("no combat model for {name}"))?;
        sizes.push((unit.id, model.footprint_size()));
    }
    battle.deploy_initial([Formation::Loose, Formation::Loose], &sizes)?;
    Ok((battle, view))
}

/// Start the next turn, beginning a new round when the last one is over.
fn next_turn(battle: &mut BattleState) -> Result<Option<UnitId>, String> {
    if let Some(unit) = battle.begin_next_turn()? {
        return Ok(Some(unit));
    }
    // Morale as the game does it: the army's alignments (undead and mechanical
    // creatures by their abilities) and, from the second round, the loss penalty;
    // no spells, no heroes' auras.
    battle.update_loss_penalties(|_| StrengthEffects::default());
    let ability = |id: UnitId, a: u8| has(battle, id, a);
    let sources = MoraleSources {
        member_bonus: 0,
        member_morale_effect: false,
        influence: 0,
        has_ability: &ability,
        has_effect: &|_| false,
    };
    let stats = battle
        .units()
        .iter()
        .map(|u| {
            Ok((u.id, InitiativeStats { speed: u.speed(), morale: battle.morale(u.id, &sources)? }))
        })
        .collect::<Result<Vec<_>, String>>()?;
    battle.begin_initiative_round(&stats)?;
    battle.begin_next_turn()
}

/// The side that has lost every stack, if any.
fn loser(battle: &BattleState) -> Option<Side> {
    [Side::Attacker, Side::Defender]
        .into_iter()
        .find(|&side| !battle.units().iter().any(|u| u.side == side && u.alive()))
}

/// The name of a unit's `combat_actor` resource.
fn model_name(unit: &BattleUnit) -> Result<String, String> {
    match &unit.kind {
        UnitKind::Creature { stats, .. } => Ok(stats.keyword.clone()),
        UnitKind::Hero { hero, stats } => {
            let shoots = stats.abilities.contains(&abilities::RANGED);
            combat_model_name(hero.class, hero.male, shoots).ok_or("unknown hero class".into())
        }
    }
}

/// The living unit whose footprint covers a cell.
fn unit_at(battle: &BattleState, cell: (i32, i32)) -> Option<UnitId> {
    battle.units().iter().find_map(|u| {
        let p = u.position?;
        (u.alive() && CombatFootprint { size: p.size }.contains(cell.0 - p.at.0, cell.1 - p.at.1)).then_some(u.id)
    })
}

/// A unit's own abilities (the creature's list from the exe; spells would add or take
/// some away, and there are none here).
fn abilities_of(battle: &BattleState, id: UnitId) -> Vec<u8> {
    battle.unit(id).map_or(Vec::new(), |u| u.abilities().to_vec())
}

fn has(battle: &BattleState, id: UnitId, ability: u8) -> bool {
    abilities_of(battle, id).contains(&ability)
}

/// What the attack rules need to know about a stack: its abilities and its school
/// (the creature's alignment, for wards). No effects: there are no spells here.
fn stack_rules(battle: &BattleState, id: UnitId) -> StackRules {
    let school = match battle.unit(id).map(|u| u.alignment()) {
        Some(0) => School::Life,
        Some(1) => School::Order,
        Some(2) => School::Death,
        Some(3) => School::Chaos,
        Some(4) => School::Nature,
        _ => School::Might,
    };
    StackRules { abilities: abilities_of(battle, id), effects: Vec::new(), school }
}

/// A shooter: the `ranged` ability and shots left.
fn shoots(battle: &BattleState, id: UnitId) -> bool {
    has(battle, id, abilities::RANGED) && shots(battle, id) > 0
}

fn shots(battle: &BattleState, id: UnitId) -> i32 {
    battle.unit(id).map_or(0, |u| u.body.shots)
}

/// Carry out a click of the active unit on `cell`: shoot or attack an enemy there,
/// otherwise walk. The turn ends when something happened.
fn click(battle: &mut BattleState, active: UnitId, cell: (i32, i32)) -> Result<String, String> {
    let movement = battle.movement_points(active, &MoveModifiers::default())?;
    // Terrain: rough ground (shrubs) and deep ground cost more. The cost list is the
    // creature's (no native terrain or hero skill here, #203); the terrain bits of every
    // corner are read before the move, which borrows the battle.
    let costs = as_entry_costs(&terrain_costs(&TerrainCostInput { movement, ..Default::default() }));
    let size = battle.unit(active).and_then(|u| u.position).ok_or("not on the field")?.size;
    let mut bits = HashMap::new();
    for x in 0..battle.field().row_count() as i32 {
        let Some((start, end)) = battle.field().row_bounds(x) else { continue };
        for y in start..end {
            if let Ok(b) = battle.terrain_bits((x, y), size, Some(active)) {
                bits.insert((x, y), b);
            }
        }
    }
    let terrain = |at: (i32, i32)| bits.get(&at).copied().unwrap_or(0);
    // Flying, teleporting and the long weapon are the creature's abilities (no spells
    // to give or take them here).
    let rules = MoveRules {
        flies: has(battle, active, abilities::FLYING),
        teleports: has(battle, active, abilities::TELEPORT),
        long_weapon: has(battle, active, abilities::LONG_WEAPON),
        terrain: &terrain,
        costs: &costs,
        ..MoveRules::plain(movement)
    };
    let side = battle.unit(active).ok_or("no active unit")?.side;
    // Every unit's zone traits, collected first: the zone closure must not hold on to
    // the battle, which the move changes.
    let traits: std::collections::BTreeMap<UnitId, ZoneTraits> = battle
        .units()
        .iter()
        .map(|u| {
            let has = |a| has(battle, u.id, a);
            let traits = ZoneTraits {
                long_weapon: has(abilities::LONG_WEAPON),
                hydra_strike: has(abilities::HYDRA_STRIKE),
                flies: has(abilities::FLYING),
                ignores_zones: has(abilities::IGNORE_ZONES_OF_CONTROL),
            };
            (u.id, traits)
        })
        .collect();
    let zones = || zones_for(battle, active, |id| traits.get(&id).copied().unwrap_or_default());
    let under = unit_at(battle, cell);
    if under == Some(active) {
        return Err("this is where the unit stands (W waits, D defends)".into());
    }
    let target = under.filter(|&t| battle.unit(t).is_some_and(|u| u.side != side));
    let text = if let Some(target) = target {
        // The range penalty, the line of fire and the enemies too close to shoot (the
        // threat list) come from the field; abilities from the creatures.
        let abilities = |id| abilities_of(battle, id);
        let no_effects = |_| Vec::new();
        let shot_rules = ShotRules { abilities: &abilities, effects: &no_effects };
        let penalty = battle.shot_penalty(active, target, &shot_rules)?;
        // A shooter with an enemy too close fights hand to hand, as in the game.
        if shoots(battle, active) && penalty == 0 && battle.threats_against(active, &abilities, &no_effects)?.is_empty() {
            return Err("no line of fire to this target".into());
        }
        if penalty > 0 {
            let ctx = RangedContext {
                attacker: stack_rules(battle, active),
                target: stack_rules(battle, target),
                penalty,
                return_penalty: battle.shot_penalty(target, active, &shot_rules)?,
                target_threats: i32::try_from(battle.threats_against(target, &abilities, &no_effects)?.len())
                    .map_err(|e| e.to_string())?,
                ..Default::default()
            };
            ranged_attack(battle, active, target, &ctx)?
                .shots
                .iter()
                .map(|s| {
                    let s = &s.strike;
                    format!("{:?} shot{} {} dmg, {} killed", s.by, if s.retaliation { " (answer)" } else { "" }, s.damage, s.losses.killed)
                })
                .collect::<Vec<_>>()
                .join("; ")
        } else {
            let zone = zones()?;
            let positions = attack_positions_against(battle, active, target, &rules, &zone)?;
            // The cheapest place to strike from; the interface would follow the mouse.
            let stand_at = positions.iter().min_by_key(|p| p.cost).ok_or("no place to strike from")?.at;
            let zone = zones()?;
            let ctx = MeleeContext {
                attacker: stack_rules(battle, active),
                target: stack_rules(battle, target),
                ..Default::default()
            };
            match approach_and_attack(battle, active, target, stand_at, &rules, zone, &ctx)? {
                AttackOrder::Attacked { melee, .. } => melee
                    .strikes
                    .iter()
                    .map(|s| format!("{:?}{} {} dmg, {} killed", s.by, if s.retaliation { " (answer)" } else { "" }, s.damage, s.losses.killed))
                    .collect::<Vec<_>>()
                    .join("; "),
                AttackOrder::Approached(report) => format!("approached to {:?}", report.to),
            }
        }
    } else {
        // The click is the center the unit should stand on: its corner is half a size back.
        let half = i32::from(size) / 2;
        let zone = zones()?;
        let report = move_unit(battle, active, (cell.0 - half, cell.1 - half), &rules, zone)?;
        format!("moved to {:?}, cost {}", report.to, report.cost)
    };
    battle.finish_turn()?;
    Ok(text)
}

fn name(battle: &BattleState, id: UnitId) -> String {
    let Some(unit) = battle.unit(id) else { return format!("unit {}", id.0) };
    match &unit.kind {
        UnitKind::Creature { stats, .. } => format!("{} ×{}", stats.keyword, unit.body.count),
        UnitKind::Hero { hero, stats } => {
            let class = BASE_CLASSES[hero.class].keyword;
            format!("{class} level {} ({}/{} hp)", hero.level, unit.top_hit_points(), stats.hit_points)
        }
    }
}

fn config() -> Conf {
    Conf { window_title: "Heroes IV — battle sandbox".into(), window_width: 1180, window_height: 900, ..Default::default() }
}

#[macroquad::main(config)]
async fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let res = match Resources::open(data_dir(std::env::args().nth(1))) {
        Ok(res) => res,
        Err(e) => return log::error!("{e}"),
    };
    let mut sprites = Sprites { res: &res, models: HashMap::new(), animations: HashMap::new() };
    let seed = std::env::var("H4_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let (mut battle, view) = match new_battle(&res, &mut sprites, seed) {
        Ok(b) => b,
        Err(e) => return log::error!("{e}"),
    };
    // How the scenery changed the ground, for checking the terrain costs.
    let field = battle.field();
    let rough = (0..field.row_count() as i32)
        .flat_map(|x| {
            let (start, end) = field.row_bounds(x).unwrap_or((0, 0));
            (start..end).map(move |y| (x, y))
        })
        .filter(|&(x, y)| field.cell(x, y).is_some_and(|c| c.surface.flags & FLAG_ROUGH != 0))
        .count();
    println!(
        "{} obstacles, {} segments cleared away, {rough} cells of rough ground",
        view.scenery.placed.len(),
        view.scenery.removed.len()
    );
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
    let mut grid = false;
    let mut log_lines: Vec<String> = Vec::new();
    let mut seen_events = 0;
    let mut clock = 0.;
    let mut frames_after_orders = 0;
    loop {
        if is_key_pressed(KeyCode::Escape) {
            break;
        }
        if is_key_pressed(KeyCode::G) {
            grid = !grid;
        }
        clock += get_frame_time();
        let scale = (screen_width() / 1180.).min((screen_height() - TOP) / 1024.).max(0.01);
        let origin = vec2((screen_width() - 1180. * scale) / 2., TOP);
        let over = loser(&battle);
        // Make sure someone is acting.
        if over.is_none() && battle.turns().active.is_none() {
            if let Err(e) = next_turn(&mut battle) {
                log_lines.push(format!("error: {e}"));
            }
        }
        let active = battle.turns().active;
        // One order per frame: from H4_ORDERS, the keyboard or the mouse.
        let order = if let Some(order) = orders.pop() {
            Some(order)
        } else if is_key_pressed(KeyCode::W) {
            Some("w".into())
        } else if is_key_pressed(KeyCode::D) {
            Some("d".into())
        } else if is_mouse_button_pressed(MouseButton::Left) && mouse_position().1 >= TOP {
            let (mx, my) = mouse_position();
            let (x, y) = to_cell((vec2(mx, my) - origin) / scale);
            Some(format!("{x},{y}"))
        } else {
            None
        };
        if let (Some(order), Some(active), None) = (order, active, over) {
            let who = name(&battle, active);
            let result = match order.as_str() {
                "w" => battle.wait().map(|_| "waits".to_string()),
                "d" => battle.defend().map(|_| "defends".to_string()),
                cell => match cell.split_once(',').map(|(x, y)| (x.parse::<i32>(), y.parse::<i32>())) {
                    Some((Ok(x), Ok(y))) => click(&mut battle, active, (x, y)),
                    _ => Err(format!("unknown order {cell:?}")),
                },
            };
            let line = match result {
                Ok(text) => format!("{who}: {text}"),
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

        clear_background(view.ground);
        // The field: the diamond of cells, lighter where the active unit could walk.
        let field = battle.field();
        for x in 0..field.row_count() as i32 {
            let Some((start, end)) = field.row_bounds(x) else { continue };
            for y in start..end {
                let blocked = field.is_blocked(x, y, None);
                // Without the grid, show only the blocked ground (the field's edges);
                // cells under scenery are shown with the grid, the pictures cover them.
                let under_scenery = field.cell(x, y).is_some_and(|c| !c.occupants.is_empty());
                if !grid && (!blocked || under_scenery) {
                    continue;
                }
                let c = origin + to_screen(x as f32 + 0.5, y as f32 + 0.5) * scale;
                let color = if blocked { Color::new(0., 0., 0., 0.35) } else { Color::new(1., 1., 1., 0.12) };
                let corners = [vec2(-16., 0.), vec2(0., -8.), vec2(16., 0.), vec2(0., 8.)].map(|v| c + v * scale);
                if blocked {
                    draw_triangle(corners[0], corners[1], corners[2], color);
                    draw_triangle(corners[0], corners[2], corners[3], color);
                } else {
                    for i in 0..4 {
                        let (a, b) = (corners[i], corners[(i + 1) % 4]);
                        draw_line(a.x, a.y, b.x, b.y, 1., color);
                    }
                }
            }
        }
        // Footprints on the ground, colored by side, under every picture.
        let units: Vec<_> = battle.units().iter().filter(|u| u.alive() && u.position.is_some()).collect();
        for unit in &units {
            let p = unit.position.expect("filtered above");
            let alpha = if Some(unit.id) == active { 0.55 } else { 0.25 };
            let tint = match unit.side {
                Side::Attacker => Color::new(0.9, 0.3, 0.2, alpha),
                Side::Defender => Color::new(0.2, 0.4, 0.9, alpha),
            };
            for (dx, dy) in (CombatFootprint { size: p.size }).cells() {
                let c = origin + to_screen((p.at.0 + dx) as f32 + 0.5, (p.at.1 + dy) as f32 + 0.5) * scale;
                let corners = [vec2(-16., 0.), vec2(0., -8.), vec2(16., 0.), vec2(0., 8.)].map(|v| c + v * scale);
                draw_triangle(corners[0], corners[1], corners[2], tint);
                draw_triangle(corners[0], corners[2], corners[3], tint);
            }
        }
        // Units and scenery pieces far to near, by the screen y of their near corner
        // (our own order, the game's depth sort isn't recovered).
        enum Picture<'p> {
            Unit(&'p BattleUnit),
            Part(&'p scenery_view::SceneryPart, Vec2),
        }
        let mut pictures: Vec<(f32, Picture)> = Vec::new();
        for &unit in &units {
            let p = unit.position.expect("filtered above");
            let size = i32::from(p.size);
            pictures.push((to_screen((p.at.0 + size) as f32, (p.at.1 + size) as f32).y, Picture::Unit(unit)));
        }
        for (k, placed) in view.scenery.placed.iter().enumerate() {
            let Some(model) = view.pictures.get(&placed.model) else { continue };
            let at = scenery_view::cell_corner(placed.at.0, placed.at.1);
            for part in &model.parts {
                // Segments cleared away for a passage are gone from the field.
                let id = view.scenery.segments[k].get(part.segment);
                if id.is_some_and(|&id| view.scenery.is_removed(id)) {
                    continue;
                }
                pictures.push((at.y + part.depth, Picture::Part(part, at)));
            }
        }
        pictures.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, picture) in &pictures {
            match picture {
                Picture::Part(part, at) => draw_part(part, *at, origin, scale, clock),
                Picture::Unit(unit) => {
                    let (Ok(model), Some(p)) = (model_name(unit), unit.position) else { continue };
                    let half = f32::from(p.size) / 2.;
                    let feet = to_screen(p.at.0 as f32 + half, p.at.1 as f32 + half);
                    if let Some(anim) = sprites.animation(&model, &["wait", "fidget", "melee"], usize::from(unit.facing)) {
                        let frame = (clock * anim.fps) as usize % anim.frames.len();
                        let top_left = feet + anim.offset + vec2(anim.area.left as f32, anim.area.top as f32);
                        let at = origin + top_left * scale;
                        draw_texture_ex(&anim.frames[frame], at.x, at.y, WHITE, DrawTextureParams {
                            dest_size: Some(vec2(anim.area.width() as f32, anim.area.height() as f32) * scale),
                            ..Default::default()
                        });
                    }
                }
            }
        }
        // Stack sizes on top, so trees don't hide them.
        for unit in &units {
            let Some(p) = unit.position else { continue };
            // How many creatures, or how many hit points the hero has left.
            let count = match unit.kind {
                UnitKind::Creature { .. } => unit.body.count,
                UnitKind::Hero { .. } => unit.top_hit_points(),
            };
            let half = f32::from(p.size) / 2.;
            let center = origin + to_screen(p.at.0 as f32 + half, p.at.1 as f32 + half) * scale;
            draw_rectangle(center.x - 14., center.y + 4., 28., 16., Color::new(0., 0., 0., 0.7));
            draw_text(count.to_string(), center.x - 11., center.y + 17., 18., WHITE);
        }
        // Text.
        let headline = match (over, active) {
            (Some(side), _) => format!("Battle over: the {side:?} side lost every stack."),
            (None, Some(a)) => format!(
                "Round {} - {} ({:?}): click a cell to move, an enemy to attack{}; W wait, D defend, G grid",
                battle.turns().round,
                name(&battle, a),
                battle.unit(a).map(|u| u.side).unwrap_or(Side::Attacker),
                if shoots(&battle, a) { " (shoots)" } else { "" }
            ),
            (None, None) => "No one can act.".into(),
        };
        draw_text(&headline, 10., 22., 20., WHITE);
        for (i, line) in log_lines.iter().rev().take(5).enumerate() {
            draw_text(line, 10., 48. + 20. * i as f32, 18., LIGHTGRAY);
        }
        if orders.is_empty() {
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
