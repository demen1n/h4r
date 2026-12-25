//! Experience, necromancy and resurrection after a battle, compared with answers recorded
//! from the original exe (`tools/testbench/battle_rewards.py`). Runs without the game.
use h4_rules::battle::rewards::*;

fn number<T: std::str::FromStr>(text: &str) -> T {
    text.parse().unwrap_or_else(|_| panic!("bad number {text:?}"))
}

/// Undead, mechanical, elemental: nothing to raise.
fn raisable(ability: &str) -> bool {
    !matches!(ability, "4d" | "2a" | "11")
}

#[test]
fn rewards_match_the_original() {
    let mut cases = 0;
    for line in include_str!("battle_rewards_vectors.tsv").lines().filter(|l| !l.starts_with('#')) {
        let (input, answer) = line.split_once(" -> ").unwrap();
        let f: Vec<&str> = input.split(' ').collect();
        let ours = match f[0] {
            "level" => experience_for_level(number(f[1])).to_string(),
            "share" => {
                let mut levels = [None; 7];
                for (level, text) in levels.iter_mut().zip(f[2].split(',')) {
                    // "-" is no hero, "-5" a dead one of level 5
                    *level = (!text.starts_with('-')).then(|| number(text));
                }
                share_experience(number(f[1]), levels).map(|s| s.to_string()).join(",")
            }
            "necromancy" => {
                let hero = Necromancer {
                    artifacts_percent: 0,
                    mastery: number(f[1]),
                    level: number(f[2]),
                    towns_percent: number(f[3]),
                    death_grail: f[4] == "1",
                };
                let worth: Vec<i32> = f[5].split(',').map(number).collect();
                let killed: Vec<Killed> = f[6]
                    .split(',')
                    .map(|k| {
                        let k: Vec<&str> = k.split(':').collect();
                        Killed { count: number(k[0]), experience: number(k[1]), raisable: raisable(k[2]) }
                    })
                    .collect();
                match necromancy(&hero, &killed, [worth[0], worth[1], worth[2]]) {
                    Some((kind, n)) => format!("{} {n}", RAISED[kind]),
                    None => "-".into(),
                }
            }
            "resurrection" => {
                let back = f[2].split(',').map(|lost| {
                    let (count, ability) = lost.split_once(':').unwrap();
                    if raisable(ability) { resurrected(resurrection_percent(number(f[1]), 0), number(count)) } else { 0 }.to_string()
                });
                back.collect::<Vec<_>>().join(",")
            }
            other => panic!("unknown case {other}"),
        };
        assert_eq!(answer, ours, "{line}");
        cases += 1;
    }
    assert_eq!(cases, 1275);
}

#[test]
fn a_level_is_reached_with_exactly_its_experience() {
    for (experience, level) in [(0, 1), (999, 1), (1000, 2), (1999, 2), (2000, 3), (3199, 3), (3200, 4), (u32::MAX, 70)] {
        assert_eq!(level_for_experience(experience), level, "{experience}");
    }
}
