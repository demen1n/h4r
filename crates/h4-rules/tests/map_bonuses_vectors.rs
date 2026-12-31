//! Bonuses of army members and the income of heroes against the original exe
//! (`tools/testbench/{map_bonuses,hero_income}.py`).

use h4_rules::bonuses::{add_movement, add_until_battle, after_battle, merge, new_day};
use h4_rules::hero_stats::skill;
use h4_rules::objects::hero_income;
use h4_state::army::{Army, BonusSource, Boost, Hero};

fn source(word: &str) -> BonusSource {
    match word {
        "rainbow" => BonusSource::Rainbow,
        "oyster" => BonusSource::Oyster,
        "buoy" => BonusSource::Buoy,
        "abbey" => BonusSource::Abbey,
        "blattner" => BonusSource::BlattnerStone,
        "stables" => BonusSource::Stables,
        "oasis" => BonusSource::Oasis,
        "watering_hole" => BonusSource::WateringHole,
        "rally_flag" => BonusSource::RallyFlag,
        other => panic!("unknown source {other}"),
    }
}

fn boost(word: &str) -> Boost {
    match word {
        "luck" => Boost::Luck,
        "morale" => Boost::Morale,
        "movement" => Boost::Movement,
        other => panic!("unknown stat {other}"),
    }
}

fn number<T: std::str::FromStr>(word: &str) -> T {
    word.parse().unwrap_or_else(|_| panic!("not a number: {word}"))
}

/// The state of a member as the fixture writes it.
fn state(army: &Army, left: &[f32; 2], i: usize) -> String {
    let member = &army.bonuses[i];
    let sums = [Boost::Luck, Boost::Morale, Boost::Movement].map(|b| member.sum(b).to_string()).join(",");
    // the exe keeps two lists: those until the battle, then the others
    let mut list = member.list.clone();
    list.sort_by_key(|b| b.days_left.is_some());
    let list: Vec<String> =
        list.iter().map(|b| format!("{:?}/{:?}/{}/{:?}", b.source, b.boost, b.amount, b.days_left)).collect();
    let spells: Vec<String> = member.spells.iter().map(|s| format!("{s:x}")).collect();
    format!("{sums} {} {} {}", left[i], list.join(","), spells.join(","))
}

/// The same from the words of the fixture.
fn expected(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let list: Vec<String> = words[2]
        .split(',')
        .filter(|w| *w != "-")
        .map(|bonus| {
            let part: Vec<&str> = bonus.split('/').collect();
            let days: Option<u32> = (part[3] != "-").then(|| number(part[3]));
            format!("{:?}/{:?}/{}/{days:?}", source(part[0]), boost(part[1]), part[2])
        })
        .collect();
    let spells = if words[3] == "-" { "" } else { words[3] };
    format!("{} {} {} {spells}", words[0], number::<f32>(words[1]), list.join(","))
}

#[test]
fn bonuses_as_in_the_exe() {
    let mut checked = 0;
    for line in include_str!("map_bonuses_vectors.tsv").lines().filter(|l| !l.starts_with('#')) {
        let (input, output) = line.split_once(" -> ").unwrap();
        let mut steps = input.split("; ");
        let moves: Vec<i32> = steps.next().unwrap().split(',').map(number).collect();
        // what `movement::raw_movement` makes of the Move of a creature
        let raw = |i: usize| (moves[i] * 100 * 11 / 25 + 1200).min(3000);
        let mut army = Army::default();
        let mut left = [raw(0) as f32, raw(1) as f32];
        let mut answers = String::new();
        for step in steps {
            let words: Vec<&str> = step.split_whitespace().collect();
            let who = usize::from(words.get(1) == Some(&"b"));
            match words[0] {
                "day" => {
                    new_day(&mut army);
                    left = [0, 1].map(|i| (raw(i) + army.bonuses[i].sum(Boost::Movement)) as f32);
                }
                "merge" => {
                    let joining = army.bonuses[1].clone();
                    merge(&mut army.bonuses[0], &joining);
                    left[0] = left[0].min(left[1]);
                }
                "battle" => {
                    let mut alone = Army::default();
                    alone.bonuses[who].list = std::mem::take(&mut army.bonuses[who].list);
                    after_battle(&mut alone);
                    army.bonuses[who].list = std::mem::take(&mut alone.bonuses[who].list);
                }
                "spell" => {
                    army.bonuses[who].spells.insert(u8::from_str_radix(words[2], 16).unwrap());
                }
                "spend" => left[who] = (left[who] - number::<f32>(words[2])).max(0.),
                "until" => {
                    let gives: Vec<(Boost, i32)> =
                        words[3].split(',').map(|g| g.split_once(':').unwrap()).map(|(b, n)| (boost(b), number(n))).collect();
                    let new = add_until_battle(&mut army.bonuses[who], source(words[2]), &gives);
                    answers.push(if new { '1' } else { '0' });
                }
                "days" => {
                    let member = &mut army.bonuses[who];
                    let new = add_movement(member, &mut left[who], source(words[2]), number(words[3]), number(words[4]));
                    answers.push(if new { '1' } else { '0' });
                }
                other => panic!("unknown step {other}"),
            }
        }
        let output: Vec<&str> = output.split(" | ").collect();
        assert_eq!(answers, output[0].replace('-', ""), "{line}");
        for i in 0..2 {
            assert_eq!(state(&army, &left, i), expected(output[i + 1]), "member {i} of {line}");
        }
        checked += 1;
    }
    assert_eq!(checked, 600);
}

#[test]
fn income_of_heroes_as_in_the_exe() {
    let mut checked = 0;
    for line in include_str!("hero_income_vectors.tsv").lines().filter(|l| !l.starts_with('#')) {
        let (input, output) = line.split_once(" -> ").unwrap();
        let input: Vec<i32> = input.split(' ').map(number).collect();
        let output: Vec<i32> = output.split(' ').map(number).collect();
        let [dead, level, estates, mining, day] = input[..] else { panic!("{line}") };
        if dead == 1 {
            // `objects::income` leaves the dead out, tested in `map_bonuses.rs`
            assert_eq!(output, [0; 7]);
        } else {
            let mut hero = Hero { level: level as u32, ..Hero::new(0, true) };
            for (skill, mastery) in [(skill::ESTATES, estates), (skill::MINING, mining)] {
                if let Ok(mastery) = u8::try_from(mastery) {
                    hero.skills.insert(skill, mastery);
                }
            }
            assert_eq!(hero_income(&hero, day), output[..], "{line}");
        }
        checked += 1;
    }
    assert_eq!(checked, 1200);
}
