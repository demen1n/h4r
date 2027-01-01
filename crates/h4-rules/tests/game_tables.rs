//! Checks on the real game tables. Skipped when the game isn't installed.

use h4_formats::archive::{data_dir, Resources};
use h4_formats::sprite::read_bitmap_group;
use h4_formats::table::Table;
use h4_rules::creatures::{self, CreatureStats, KEYWORDS};
use h4_rules::portraits::portrait_picture;

fn resources() -> Option<Resources> {
    let dir = data_dir(None);
    if !dir.is_dir() {
        println!("skipped: no game data at {}", dir.display());
        return None;
    }
    Some(Resources::open(&dir).unwrap_or_else(|e| panic!("open {}: {e}", dir.display())))
}

/// Rows in `table.creatures` of the Russian 3.0 release, header rows included.
const CREATURE_TABLE_ROWS: usize = 80;

#[test]
fn creature_table() {
    let Some(res) = resources() else { return };
    let data = res.read("table.creatures.h4d").expect("read table.creatures");
    let table = Table::read(&data, "table.creatures").expect("parse table.creatures");
    assert_eq!(table.rows.len(), CREATURE_TABLE_ROWS);
    let all = creatures::from_table(&table).expect("creature stats");
    // minus two header rows and four section titles before the expansions' creatures
    // ("Version 1.3", "Expansion 1 Creatures below", "Version 1.4", "Expansion 2 ...")
    assert_eq!(all.len(), CREATURE_TABLE_ROWS - 6);

    let find = |k: &str| -> &CreatureStats {
        all.iter().find(|c| c.keyword == k).unwrap_or_else(|| panic!("no {k}"))
    };
    // values as in the table (and in the game's creature window)
    let orc = find("orc");
    assert_eq!((orc.level, orc.hit_points, orc.damage_low, orc.damage_high), (1, 12, 1, 3));
    assert_eq!((orc.attack, orc.defense, orc.speed, orc.movement, orc.shots), (11, 9, 4, 18, 6));
    assert_eq!(orc.name, "Орк");

    for c in &all {
        assert!((1..=4).contains(&c.level), "{}: level {}", c.keyword, c.level);
        assert!(c.hit_points > 0, "{}: {} hit points", c.keyword, c.hit_points);
        assert!(0 < c.damage_low && c.damage_low <= c.damage_high, "{}: damage {}-{}", c.keyword, c.damage_low, c.damage_high);
        assert!(c.attack > 0 && c.defense > 0, "{}: attack {} defense {}", c.keyword, c.attack, c.defense);
        assert!(c.experience > 0, "{}: experience {}", c.keyword, c.experience);
    }

    // every creature of the game's enum has a row, and the table has nothing else
    let by_id = creatures::in_enum_order(&all).expect("creatures in enum order");
    assert_eq!(by_id.len(), all.len());
    assert_eq!((by_id[47].keyword.as_str(), by_id[47].experience), ("peasant", 4));
    assert_eq!(creatures::TOWN_TYPES[by_id[46].alignment], "asylum", "orcs are chaos");
}

/// Every artifact of the enum has a table row, every model exists in the archives, and
/// every artifact allowed by default and not disabled has one. (Two without a model,
/// `bow_of_the_white_stag` and `nomad_blackbow`, are not allowed by default, and every
/// installed map that lists its artifacts turns them off.)
#[test]
fn artifact_table_and_models() {
    let Some(res) = resources() else { return };
    let data = res.read("table.artifacts.h4d").expect("read table.Artifacts");
    let table = Table::read(&data, "table.Artifacts").expect("parse table.Artifacts");
    let info = h4_rules::artifacts::from_table(&table).expect("artifacts");
    assert_eq!(info.len(), 248);
    let potions = info.iter().filter(|a| a.slot == h4_rules::artifacts::POTION_SLOT).count();
    assert!(potions > 10, "{potions} potions");
    for (id, a) in info.iter().enumerate() {
        match h4_rules::artifacts::model(id) {
            Some(model) => assert!(res.entry(&format!("adv_object.{model}.h4d")).is_some(), "no adv_object.{model}"),
            None => assert!(
                h4_rules::artifacts::DISABLED.contains(&id) || !a.allowed_by_default,
                "{} has no model",
                h4_rules::artifacts::KEYWORDS[id]
            ),
        }
    }
}

#[test]
fn every_hero_class_has_its_combat_model() {
    let Some(res) = resources() else { return };
    for class in 0..h4_rules::heroes::BASE_CLASSES.len() {
        for (male, shoots) in [(true, true), (true, false), (false, true), (false, false)] {
            let name = h4_rules::heroes::combat_model_name(class, male, shoots).expect("a base class");
            let data = res.read(&format!("combat_actor.{name}.h4d")).unwrap_or_else(|e| panic!("{name}: {e}"));
            h4_formats::combat_actor::CombatActorModel::read(&data).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }
}

#[test]
fn every_portrait_and_creature_has_a_picture() {
    let Some(res) = resources() else { return };
    let layers = |group: &str| -> Vec<String> {
        let data = res.read(&format!("layers.{group}.h4d")).unwrap();
        read_bitmap_group(&data).unwrap().into_iter().map(|l| l.name.to_lowercase()).collect()
    };
    for size in [52, 82] {
        let creatures = layers(&format!("icons.creatures.{size}"));
        for name in KEYWORDS {
            assert!(creatures.iter().any(|l| l == name), "{name} {size}");
        }
        let mut count = 0;
        while let Some((group, name)) = portrait_picture(count) {
            assert!(layers(&format!("{group}.{size}")).iter().any(|l| l == name), "{group} {name} {size}");
            count += 1;
        }
        assert_eq!(count, 312);
    }
}

/// The exe lists the spells that each artifact makes stronger or cheaper; ours are found by what
/// the table says of them.
#[test]
fn artifacts_know_the_spells_of_the_exe() {
    use h4_rules::artifact_effects::{effects_of, Does};
    let Some(res) = resources() else { return };
    let data = res.read("table.Spells.h4d").expect("read table.Spells");
    let table = Table::read(&data, "table.Spells").expect("parse table.Spells");
    let records = h4_rules::spells::SpellTable::from_table(&table).expect("spells");
    /// Heroes cast only these; what comes after them are effects and potions.
    const SPELLS: u8 = 0xbc;
    let mut seen = 0;
    for (artifact, effects) in exe_lists() {
        // the list of each effect, in the order of the artifact's effects
        let ours = effects_of(artifact).iter().filter_map(|&(_, does)| match does {
            Does::SpellPower(_, spells) | Does::SpellCost { spells, .. } => Some(spells),
            _ => None,
        });
        let ours: Vec<Vec<u8>> = ours
            .map(|group| (0..SPELLS).filter(|&s| records.get(s).is_some_and(|r| group.include(s, r))).collect())
            .collect();
        assert_eq!(ours, effects, "artifact {artifact}");
        seen += effects.len();
    }
    assert_eq!(seen, 29);
}

/// Artifact and the lists of spells of its kinds 0x2d (power) and 0x2f (cost).
fn exe_lists() -> std::collections::BTreeMap<usize, Vec<Vec<u8>>> {
    let mut lists = std::collections::BTreeMap::<usize, Vec<Vec<u8>>>::new();
    for line in include_str!("artifact_effects.tsv").lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = line.split('\t').collect();
        // the first number of a cost is its percent
        let skipped = match f[2] {
            "2d" => 0,
            "2f" => 1,
            _ => continue,
        };
        let spells = f[5].split(' ').skip(skipped).map(|n| n.parse().unwrap()).collect();
        lists.entry(f[0].parse().unwrap()).or_default().push(spells);
    }
    lists
}
