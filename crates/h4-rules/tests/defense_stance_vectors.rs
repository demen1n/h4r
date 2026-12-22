//! The defense of a unit in the defensive stance, compared bit for bit with answers
//! recorded from the original exe (`tools/testbench/defense_stance.py`). Runs without the
//! game.
use h4_rules::battle::initiative::defending_defense;

#[test]
fn the_stance_matches_the_original() {
    let mut cases = 0;
    for line in include_str!("defense_stance_vectors.tsv").lines().filter(|l| !l.starts_with('#')) {
        let (input, answer) = line.split_once(" -> ").unwrap();
        let f: Vec<u32> = input.split(' ').map(|x| u32::from_str_radix(x, 16).unwrap()).collect();
        let defense = f32::from_bits(if f[2] == 1 { f[1] } else { f[0] });
        let ours = if f[3] == 1 { defending_defense(defense, f[4] == 1) } else { defense };
        assert_eq!(format!("{:08x}", ours.to_bits()), answer, "{line}");
        cases += 1;
    }
    assert_eq!(cases, 400);
}
