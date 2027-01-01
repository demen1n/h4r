//! Whole battles with the game's own creatures and spells, where both sides summon, raise and
//! resurrect, guard their units and rob the enemy, move units about, or drive
//! them mad. Skips itself without the game.

use h4_formats::archive::{data_dir, Resources};
use h4_formats::combat_actor::CombatActorModel;
use h4_formats::table::Table;
use h4_rules::battle::action::ActionReport;
use h4_rules::battle::start::BattleFiles;
use h4_rules::battle::state::CombatEvent;
use h4_rules::battle::BattleState;
use h4_rules::creatures::{self, KEYWORDS};
use h4_rules::map_battle::MapBattle;
use h4_rules::random::GlobalRandom;
use h4_rules::spells::{self, SpellTable};
use h4_rules::tables::Tables;
use h4_state::army::{Army, Hero, Slot, Stack};
use h4_state::map::AdventureMap;
use h4_state::{GameState, Pos};

const LIFE_SPELLS: [&str; 11] = [
    "animate dead",
    "banish",
    "clone",
    "death call",
    "dispel",
    "illusionary ally",
    "raise ghost",
    "raise skeletons",
    "raise vampires",
    "resurrection",
    "sacrifice",
];

const GUARDING_SPELLS: [&str; 10] = [
    "bless",
    "bloodlust",
    "cowardice",
    "divine intervention",
    "guardian angel",
    "magic arrow",
    "sanctuary",
    "steal all enchantments",
    "steal enchantment",
    "stoneskin",
];

const MADDENING_SPELLS: [&str; 5] = ["berserk", "cowardice", "hypnotize", "magic arrow", "weakness"];

const MOVING_SPELLS: [&str; 5] = ["displacement", "quicksand", "raise skeletons", "sacred ground", "teleport"];

#[test]
fn battles_of_summoners_end_and_can_be_saved_at_any_moment() {
    let Some((cast, reborn, vanished)) = fight(&LIFE_SPELLS, true) else { return };
    assert!(reborn > 0 && vanished > 0);
    let sacrifice = spells::KEYWORDS.iter().position(|k| *k == "sacrifice").unwrap();
    assert!(cast[sacrifice] > 0, "nobody was sacrificed");
}

#[test]
fn battles_of_movers_end_and_can_be_saved_at_any_moment() {
    let Some((cast, ..)) = fight(&MOVING_SPELLS, false) else { return };
    // Not sacred ground: both sides raise the dead here, so it's no better for either. And
    // whoever can teleport hardly needs displacement.
    for name in ["quicksand", "teleport"] {
        let id = spells::KEYWORDS.iter().position(|k| *k == name).unwrap();
        assert!(cast[id] > 0, "nobody cast {name}");
    }
}

#[test]
fn battles_of_guardians_end_and_can_be_saved_at_any_moment() {
    let Some((cast, ..)) = fight(&GUARDING_SPELLS, false) else { return };
    for name in ["guardian angel", "sanctuary", "steal all enchantments"] {
        let id = spells::KEYWORDS.iter().position(|k| *k == name).unwrap();
        assert!(cast[id] > 0, "nobody cast {name}");
    }
}

#[test]
fn battles_of_the_berserk_and_hypnotized_end_and_can_be_saved_at_any_moment() {
    let Some((cast, ..)) = fight(&MADDENING_SPELLS, false) else { return };
    for name in ["berserk", "hypnotize"] {
        let id = spells::KEYWORDS.iter().position(|k| *k == name).unwrap();
        assert!(cast[id] > 0, "nobody cast {name}");
    }
}

/// Play 16 battles between heroes with these spells. Returns how many times each spell was
/// cast, how many units came back from the dead and how many vanished; `None` without the game.
fn fight(known: &[&str], summoners: bool) -> Option<([usize; 256], usize, usize)> {
    let Ok(res) = Resources::open(data_dir(None)) else {
        eprintln!("skipped: no game data");
        return None;
    };
    let table = |name: &str| Table::read(&res.read(&format!("table.{name}.h4d")).unwrap(), name).unwrap();
    let stats = creatures::in_enum_order(&creatures::from_table(&table("creatures")).unwrap()).unwrap();
    let spells = SpellTable::from_table(&table("Spells")).unwrap();
    let footprint = |name: &str| {
        let data = res.read(&format!("combat_actor.{name}.h4d")).map_err(|e| e.to_string())?;
        CombatActorModel::read(&data).map(|m| m.footprint_size()).map_err(|e| e.to_string())
    };
    let files = BattleFiles { spells: Some(&spells), scenery: None, footprint: &footprint, castle: None };

    // Every spell that summons creatures knows which; the boat is not one of them.
    let summons: Vec<u8> = (0..spells::KEYWORDS.len() as u8)
        .filter(|&id| spells::KEYWORDS[usize::from(id)].starts_with("summon"))
        .filter(|&id| spells.get(id).is_some_and(|s| s.creature.is_some()))
        .collect();
    eprintln!("{} summoning spells: {:?}", summons.len(), summons.iter().map(|&i| spells::KEYWORDS[usize::from(i)]).collect::<Vec<_>>());

    let number = |name: &str| KEYWORDS.iter().position(|k| *k == name).unwrap();
    let (mut cast, mut reborn, mut vanished) = ([0usize; 256], 0, 0);
    for n in 0..16 {
        // Everybody knows all these spells; summoners two of the summons besides.
        let hero = |n: usize| {
            let mut hero = Hero::new(n % 6, true);
            hero.level = 15;
            hero.spells = known.iter().map(|s| spells::KEYWORDS.iter().position(|k| k == s).unwrap() as u8).collect();
            if summoners {
                hero.spells.extend([summons[n % summons.len()], summons[(n * 7 + 1) % summons.len()]]);
            }
            hero.spell_points = 100;
            hero.skills = (4..9).map(|school| (school, 4)).collect();
            hero
        };
        let army = |n: usize, creature: &str| {
            let stack = |creature, count| Stack { creature, count };
            let mut army = Army::of(&[stack(number(creature), 3), stack(n * 5 % stats.len(), 8), stack(number("squire"), 25)]);
            army.slots[6] = Some(Slot::Hero(hero(n)));
            army
        };
        let mut game = GameState::new(AdventureMap::new(12, 1), Vec::new());
        let (from, to) = (Pos { level: 0, row: 2, col: 2 }, Pos { level: 0, row: 2, col: 7 });
        let ours = game.add_army(Some(0), from, army(n, "archangel"));
        let theirs = game.add_army(Some(1), to, army(n + 11, "phoenix"));
        let mut battle = MapBattle::begin(&game, ours, theirs, &Tables { creatures: stats.clone(), ..Tables::default() }, &files, &mut GlobalRandom::new(n as u32)).unwrap();
        if !summoners {
            // Something to steal from the start.
            for unit in battle.battle.units().iter().map(|u| u.id).collect::<Vec<_>>() {
                for name in ["bless", "guardian angel"] {
                    let id = spells::KEYWORDS.iter().position(|k| *k == name).unwrap() as u8;
                    battle.battle.add_effect(unit, id, 2).unwrap();
                }
            }
        }
        while let Some(done) = battle.play_turn().unwrap_or_else(|e| panic!("battle {n}: {e}")) {
            if let ActionReport::Cast(report) = &done.report {
                cast[usize::from(report.spell)] += 1;
            }
            reborn += done.reborn.len();
            let loaded = BattleState::from_json(&battle.battle.to_json().unwrap());
            assert!(loaded.unwrap_or_else(|e| panic!("battle {n}: {e}")) == battle.battle, "battle {n} is not the same");
        }
        vanished += battle.battle.events().iter().filter(|e| matches!(e, CombatEvent::Vanished { .. })).count();
        assert!(battle.battle.result().is_some());
    }
    for (id, times) in cast.iter().enumerate().filter(|(_, &n)| n > 0) {
        eprintln!("{} cast {times} times", spells::KEYWORDS[id]);
    }
    eprintln!("{reborn} reborn, {vanished} vanished");
    Some((cast, reborn, vanished))
}
