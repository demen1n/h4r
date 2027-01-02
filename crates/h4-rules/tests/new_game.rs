//! Every installed map becomes a game state that makes sense. Skipped without the game.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use h4_formats::adv_object::ObjectModel;
use h4_formats::archive::{data_dir, Resources};
use h4_formats::map::MapFile;
use h4_formats::map_army::Stack;
use h4_formats::map_body::ObjectKind;
use h4_formats::table::Table;
use h4_rules::movement::{self, MoveEvent};
use h4_rules::neutral_turn::NeutralTurn;
use h4_rules::new_game::{self, Footprint, GameSetup, NewGameError};
use h4_rules::placement::{place_random_objects, Placements, Setup};
use h4_rules::random::GlobalRandom;
use h4_rules::standing::StandingEvent;
use h4_rules::tables::Tables;
use h4_rules::turns::{self, TurnEvent};
use h4_rules::towns::{building, building::GRAIL};
use h4_state::army::Errand;
use h4_state::map::Content;

/// Nobody builds a prison, but maps have them.
const PRISON: usize = 8;

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read maps dir").flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect(&p, out);
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("h4c")) {
            out.push(p);
        }
    }
}

#[test]
fn a_map_without_its_objects_is_not_a_game() {
    let dir = data_dir(None);
    if !dir.is_dir() {
        println!("skipped: no game data at {}", dir.display());
        return;
    }
    let mut files = Vec::new();
    collect(&dir.parent().unwrap().join("maps"), &mut files);
    let mut map = MapFile::read(&std::fs::read(&files[0]).unwrap(), "map").unwrap();
    map.body = Err("a new object type".into());
    let error = new_game::from_map(&map, &Placements::default(), &GameSetup::default(), &Tables::default(), &mut GlobalRandom::new(1), |_| None).unwrap_err();
    assert_eq!(error, NewGameError::UnreadObjects("a new object type".into()));
}

#[test]
fn states_of_all_maps() {
    let dir = data_dir(None);
    if !dir.is_dir() {
        println!("skipped: no game data at {}", dir.display());
        return;
    }
    let res = Resources::open(&dir).expect("open resources");
    let table = |name: &str| Table::read(&res.read(&format!("table.{name}.h4d")).unwrap(), name).unwrap();
    let tables = Tables::load(|name| Ok(table(name))).unwrap();
    let stats = &tables.creatures;

    // models are shared by many maps: read each once
    let mut models: HashMap<String, Option<ObjectModel>> = HashMap::new();
    let mut files = Vec::new();
    collect(&dir.parent().unwrap().join("maps"), &mut files);
    assert!(!files.is_empty());
    let mut failures = Vec::new();
    let (mut armies, mut blocked_tiles, mut towns, mut odd_towns) = (0, 0, 0, 0);
    let mut on_objects = Vec::new();
    let (mut heroes, mut with_spells) = (0, 0);
    let mut standard = 0;
    let mut academies: BTreeMap<(String, u8), i32> = BTreeMap::new();
    let (mut paths, mut unreachable_monsters) = (0, 0);
    let (mut grown, mut neutrals) = (0_i64, 0_i64);
    // without and with an attack at the end
    let mut neutral_walks = [0; 2];
    let mut slowest_week = std::time::Duration::ZERO;
    for path in &files {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let map = MapFile::read(&std::fs::read(path).unwrap(), &name).unwrap();
        let mut rng = GlobalRandom::new(1);
        let placements = place_random_objects(&map, &tables, &Setup::from_header(&map.header, 1), &mut rng);
        let setup = GameSetup { difficulty: 1, ..GameSetup::default() };
        let state = new_game::from_map(&map, &placements, &setup, &tables, &mut rng, |model| {
            let entry = models.entry(model.to_string()).or_insert_with(|| {
                let data = res.read(&format!("adv_object.{model}.h4d")).ok()?;
                ObjectModel::read(&data).ok()
            });
            entry.as_ref().map(Footprint::of)
        })
        .unwrap();

        // Every army of the file is there, plus the random monsters that got creatures.
        // 108 armies on the installed maps are empty (seven empty slots, neutral, no events);
        // they are left out. What the game does with them is still to be checked.
        let body = map.body.as_ref().unwrap();
        let stored = body
            .objects
            .iter()
            .filter(|o| matches!(&o.kind, ObjectKind::Army { army, .. } if army.stacks.iter().any(|s| !matches!(s, Stack::Empty))))
            .count();
        let monsters = placements.objects.iter().flatten().filter(|p| matches!(p, h4_rules::placement::Placement::Monster { .. })).count();
        let on_map = state.armies.iter().filter(|a| a.garrison_of.is_none()).count();
        if on_map != stored + monsters {
            failures.push(format!("{name}: {on_map} armies, the file has {stored} + {monsters} random"));
        }
        armies += on_map;

        // What the rules know about must be understood, and have a way in.
        const KNOWN: [&str; 28] = [
            "town", "random_town", "mine", "windmill", "campfire", "material_pile", "random_material_pile",
            "creature_dwelling", "random_creature_dwelling", "artifact", "medicine_wagon", "magic_gem",
            "fountain", "movement_booster", "oyster", "clover_field", "dolphin_school", "faerie_ring", "rainbow", "buoy",
            "blattner_stone", "idol_of_fortune",
            "school", "temple", "random_temple", "mana_recharger", "pathfinder", "tree_of_knowledge",
        ];
        for o in &state.objects {
            if let Content::Academy(academy) = &o.content {
                *academies.entry((o.model.clone(), academy.kind as u8)).or_insert(0) += 1;
                // the skills that the map has chosen come before all others
                let chosen = o.map_index.map(|i| &body.objects[i].kind).and_then(|kind| match kind {
                    ObjectKind::Placed(p) => p.school_skills,
                    _ => None,
                });
                let chosen = chosen.map_or(0, |[_, first]| first);
                let taken = academy.skills.iter().filter(|&&s| chosen >> s & 1 == 1).count();
                let different: BTreeSet<u8> = academy.skills.iter().copied().collect();
                if taken != academy.skills.len().min(chosen.count_ones() as usize) || different.len() != academy.skills.len() {
                    failures.push(format!("{name}: {} teaches {:?}, and was told {chosen:b}", o.model, academy.skills));
                }
            }
            if KNOWN.contains(&o.type_name.as_str()) && o.content == Content::Plain {
                failures.push(format!("{name}: nothing known about {} {} at {:?}", o.type_name, o.model, o.at));
            }
            // nobody enters an eye of the magi
            if !matches!(o.content, Content::Plain | Content::Eye { .. }) && o.doors.is_empty() {
                failures.push(format!("{name}: no door in {} {} at {:?}", o.type_name, o.model, o.at));
            }
            if let Content::Town(town) = &o.content {
                towns += 1;
                // a town made by the map maker may break the rules of building; count, don't fail
                let odd = town.built.iter().any(|b| building(town.town_type, b).is_none() && b != GRAIL && b != PRISON);
                odd_towns += usize::from(odd);
                // 11 spells of its own school and 8 of each of the two next to it; a
                // stronghold has no guild
                let different: BTreeSet<u8> = town.guild.iter().copied().collect();
                let expected = if town.town_type == 5 { 0 } else { 27 };
                if (town.guild.len(), different.len()) != (expected, expected) {
                    failures.push(format!("{name}: town {} has the spells {:?}", town.name, town.guild));
                }
            }
        }
        for hero in state.armies.iter().flat_map(|a| a.army.heroes()) {
            heroes += 1;
            with_spells += usize::from(!hero.spells.is_empty());
        }
        assert_eq!(state.players.len(), map.header.players.len());

        for a in state.armies.iter().filter(|a| a.garrison_of.is_none()) {
            match state.map.tile(a.at) {
                None => failures.push(format!("{name}: army {:?} off the map at {:?}", a.id, a.at)),
                Some(t) if !t.inside => failures.push(format!("{name}: army {:?} outside the diamond at {:?}", a.id, a.at)),
                // Some map makers put a monster right on a skeleton, a rock or a dwelling's
                // entrance: 54 armies of the installation (19 stored, the rest random
                // monsters). Counted, not failed.
                Some(t) if t.blocked => on_objects.push(format!("{name}: {:?}", a.at)),
                Some(_) => {}
            }
            if a.army.is_empty() {
                failures.push(format!("{name}: empty army {:?}", a.id));
            }
            if let Some(s) = a.army.stacks().find(|s| s.creature >= stats.len() || s.count <= 0) {
                failures.push(format!("{name}: bad stack {s:?}"));
            }
        }
        // Every player's army has a day's movement in the formula's range, and can find
        // a way to the nearest monster on its level if there is one; each step of the way
        // touches the one before and can be entered.
        let mut state = state;
        let standing = turns::begin_game(&mut state, stats);
        // where a team starts as the only one with towns, that is no victory
        if standing.iter().any(|e| matches!(e, TurnEvent::Standing(StandingEvent::AloneWithTowns { .. }))) {
            failures.push(format!("{name}: the countdown runs from the start"));
        }
        if standing.iter().any(|e| matches!(e, TurnEvent::Standing(_))) || (map.header.standard_victory && !state.standard_victory) {
            println!("{name}: standard victory {} -> {}, {standing:?}", map.header.standard_victory, state.standard_victory);
        }
        standard += usize::from(state.standard_victory);
        for a in state.armies.iter().filter(|a| a.owner.is_some() && a.garrison_of.is_none()) {
            let full = movement::max_movement(&a.army, stats);
            // twice as much with the best Pathfinding and boots
            if !(1200..=6000).contains(&full) || movement::movement_left(a, stats) != full {
                failures.push(format!("{name}: army {:?} has {full} movement", a.id));
            }
            let nearest = state
                .armies
                .iter()
                .filter(|m| m.owner.is_none() && m.garrison_of.is_none() && m.at.level == a.at.level)
                .min_by_key(|m| (m.at.row - a.at.row).abs().max((m.at.col - a.at.col).abs()));
            let Some(monster) = nearest else { continue };
            let Some(path) = movement::find_path(&state, a.id, monster.at, stats) else {
                unreachable_monsters += 1;
                continue;
            };
            paths += 1;
            let mut prev = a.at;
            for (n, &p) in path.iter().enumerate() {
                let touching = (p.row - prev.row).abs() <= 1 && (p.col - prev.col).abs() <= 1 && p != prev;
                let last = n + 1 == path.len();
                let ok = match movement::obstacle(&state, a, p) {
                    movement::Obstacle::None => !last || p == monster.at,
                    movement::Obstacle::Enemy(id) => last && id == monster.id,
                    _ => false,
                };
                if !touching || !ok {
                    failures.push(format!("{name}: bad step {n} {p:?} on the way of {:?} to {:?}", a.id, monster.at));
                    break;
                }
                prev = p;
            }
        }

        // A week of the neutral armies' turns, their battles left out: the guards are back at
        // their places afterwards and wanderers not too far from theirs.
        let mut wild = state.clone();
        let started = std::time::Instant::now();
        for _ in 0..7 {
            wild.armies.iter_mut().for_each(|a| movement::refresh_movement(a, stats));
            let mut turn = NeutralTurn::begin(&wild);
            while let Some(walk) = turn.next(&mut wild, &tables, &mut rng) {
                let attacks = matches!(walk.events.last(), Some(MoveEvent::Attack { .. }));
                neutral_walks[usize::from(attacks)] += 1;
            }
        }
        slowest_week = slowest_week.max(started.elapsed());
        for army in wild.armies.iter().filter(|a| a.owner.is_none() && a.garrison_of.is_none()) {
            let patrol = wild.patrols[&army.id];
            let far = (army.at.row - patrol.home.row).pow(2) + (army.at.col - patrol.home.col).pow(2);
            let most = match patrol.errand {
                Errand::Guard => 0,
                // it may stop a tile outside, beside somebody it attacks
                Errand::Wander { radius } => radius.map_or(i32::MAX, |r| (r + 1).pow(2)),
            };
            if far > most || !wild.map.tile(army.at).is_some_and(|t| t.inside) {
                failures.push(format!("{name}: {:?} of {patrol:?} is at {:?}", army.id, army.at));
            }
        }

        // a week of turns: everybody ends their turn seven times; neutral monsters grow,
        // nobody else does
        let before: i32 = state.armies.iter().filter(|a| a.owner.is_none()).flat_map(|a| a.army.stacks()).map(|s| s.count).sum();
        let owned: i32 = state.armies.iter().filter(|a| a.owner.is_some()).flat_map(|a| a.army.stacks()).map(|s| s.count).sum();
        let alive = state.players.iter().filter(|p| p.alive).count().max(1);
        for _ in 0..7 * alive {
            turns::end_turn(&mut state, &tables, &mut rng);
        }
        let after: i32 = state.armies.iter().filter(|a| a.owner.is_none()).flat_map(|a| a.army.stacks()).map(|s| s.count).sum();
        let owned_after: i32 = state.armies.iter().filter(|a| a.owner.is_some()).flat_map(|a| a.army.stacks()).map(|s| s.count).sum();
        if state.day != 8 || owned_after != owned || after < before {
            failures.push(format!("{name}: after a week day {}, neutrals {before} -> {after}, owned {owned} -> {owned_after}", state.day));
        }
        grown += (after - before) as i64;
        neutrals += before as i64;

        for level in 0..state.map.levels {
            for row in 0..state.map.size {
                for col in 0..state.map.size {
                    let t = state.map.tile(h4_state::Pos { level, row, col }).unwrap();
                    blocked_tiles += t.blocked as usize;
                }
            }
        }
    }
    println!("{heroes} heroes, {with_spells} know spells");
    println!("places that teach new skills: {academies:?}");
    println!("the only team with towns wins on {standard} maps");
    println!("{} maps, {armies} armies, {blocked_tiles} blocked tiles", files.len());
    println!("{towns} towns, {odd_towns} with a building of another town type");
    println!("{} armies stand on a blocking object: {on_objects:?}", on_objects.len());
    println!("{paths} paths to the nearest monster, {unreachable_monsters} monsters out of reach");
    println!("in a week of neutral turns: {} strolls, {} attacks, {slowest_week:?} on the slowest map", neutral_walks[0], neutral_walks[1]);
    println!("neutral creatures: {neutrals}, grew by {grown} in a week");
    assert!(armies > 5000, "only {armies} armies");
    // a few are the maps' own quirks, many would mean footprints are put down wrong
    assert!(on_objects.len() * 100 < armies, "{} armies on blocked tiles", on_objects.len());
    if !failures.is_empty() {
        failures.truncate(40);
        panic!("{} problems:\n  {}", failures.len(), failures.join("\n  "));
    }
}
