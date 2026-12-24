//! A creature's attack and defense bonus compared with answers recorded from the original
//! exe (`tools/testbench/creature_getters.py`). Runs without the game.
use h4_rules::damage::{creature_defense_bonus, creature_offense};

#[test]
fn creature_getters_match_the_original() {
    let mut cases = 0;
    for line in include_str!("creature_getters_vectors.tsv").lines() {
        if line.starts_with('#') {
            continue;
        }
        let (input, answer) = line.split_once(" -> ").unwrap();
        let f: Vec<&str> = input.split(' ').collect();
        let abilities: Vec<u8> =
            f[2].split(',').filter(|a| *a != "-").map(|a| u8::from_str_radix(a, 16).unwrap()).collect();
        let (attack, ranged) = (f[0].parse().unwrap(), f[1] == "1");
        let ours = format!(
            "{:08x} {:08x}",
            creature_offense(attack, ranged, &abilities).to_bits(),
            creature_defense_bonus(ranged, &abilities).to_bits()
        );
        assert_eq!(ours, answer, "{input}");
        cases += 1;
    }
    assert_eq!(cases, 192);
}
