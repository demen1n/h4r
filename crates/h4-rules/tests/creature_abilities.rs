//! Each creature's abilities against the list read from the exe
//! (`tools/testbench/creature_abilities.py`; no game data needed).
use h4_rules::abilities::{self, by_keyword, of_creature, KEYWORDS};
use h4_rules::creatures;

#[test]
fn creature_abilities_match_the_exe_initializer() {
    let mut seen = 0;
    for line in include_str!("creature_abilities.tsv").lines().filter(|l| !l.starts_with('#')) {
        let mut fields = line.split('\t');
        let creature: usize = fields.next().unwrap().parse().unwrap();
        let expected: Vec<u8> = fields.map(|f| u8::from_str_radix(f, 16).unwrap()).collect();
        assert_eq!(of_creature(creature), expected.as_slice(), "{}", creatures::KEYWORDS[creature]);
        seen += 1;
    }
    assert_eq!(seen, creatures::KEYWORDS.len());
    assert!(of_creature(creatures::KEYWORDS.len()).is_empty());
}

#[test]
fn a_few_creatures_read_as_expected() {
    let id = |keyword: &str| creatures::KEYWORDS.iter().position(|k| *k == keyword).unwrap();
    assert!(of_creature(id("ghost")).contains(&abilities::FLYING));
    assert!(of_creature(id("orc")).contains(&abilities::RANGED));
    assert_eq!(of_creature(id("troll")), &[abilities::REGENERATION]);
    assert_eq!(by_keyword("Flying"), Some(abilities::FLYING));
    assert_eq!(KEYWORDS[usize::from(abilities::THREE_HEADED_ATTACK)], "3_headed_attack");
}

#[test]
fn other_modules_use_the_same_numbers() {
    use h4_rules::battle::retaliation::abilities as retaliation;
    use h4_rules::damage::ability as damage;
    assert_eq!(retaliation::RANGED, abilities::RANGED);
    assert_eq!(retaliation::LONG_WEAPON, abilities::LONG_WEAPON);
    assert_eq!(retaliation::NO_RETALIATION, abilities::NO_RETALIATION);
    assert_eq!(damage::UNDEAD, abilities::UNDEAD);
    assert_eq!(damage::MECHANICAL, abilities::MECHANICAL);
    assert_eq!(damage::STONE_GAZE, abilities::STONE_GAZE);
    assert_eq!(damage::ARC_BREATH_ATTACK, abilities::ARC_BREATH_ATTACK);
}
