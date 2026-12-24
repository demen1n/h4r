//! The ground of the battlefield compared with answers recorded from the original exe
//! (`tools/testbench/battle_ground.py`, `22bae0`). Runs without the game.
use h4_rules::battle::ground::{row_bounds, BattleGround, BattlePlace, ROWS};
use h4_rules::battle::ground_heights::vertex_bounds;
use h4_state::map::AdventureMap;
use h4_state::Pos;

/// `start:tiles`: the first column and a letter per tile, `a` + terrain id.
fn row(text: &str) -> (i32, &str) {
    let (start, tiles) = text.split_once(':').unwrap();
    (start.parse().unwrap(), tiles)
}

fn map(text: &str) -> AdventureMap {
    let rows: Vec<_> = text.split('/').map(row).collect();
    let mut map = AdventureMap::new(rows.len() as i32, 1);
    for (r, &(start, tiles)) in rows.iter().enumerate() {
        for c in 0..rows.len() as i32 {
            let tile = map.tile_mut(Pos { level: 0, row: r as i32, col: c }).unwrap();
            match usize::try_from(c - start).ok().and_then(|i| tiles.as_bytes().get(i)) {
                Some(letter) => tile.terrain = letter - b'a',
                None => tile.inside = false,
            }
        }
    }
    map
}

#[test]
fn ground_matches_the_original() {
    let (mut scenarios, mut rivers, mut mixed, mut hills) = (0, 0, 0, 0);
    for line in include_str!("battle_ground_vectors.tsv").lines().filter(|line| !line.starts_with('#')) {
        let f: Vec<&str> = line.split(' ').collect();
        let place = BattlePlace {
            at: Pos { level: 0, row: f[3].parse().unwrap(), col: f[4].parse().unwrap() },
            on_bridge: f[2] == "1",
            siege: f[1] == "1",
        };
        let ground = BattleGround::from_map(&map(f[5]), place, f[0].parse().unwrap());

        let expected: Vec<_> = f[6].split('/').map(row).collect();
        assert_eq!(expected.len() as i32, ROWS);
        for (r, &(start, tiles)) in expected.iter().enumerate() {
            let r = r as i32;
            assert_eq!(row_bounds(r), (start, start + tiles.len() as i32), "row {r}");
            let got: String = (start..start + tiles.len() as i32)
                .map(|c| {
                    let tile = ground.tile(r, c).unwrap();
                    let letter = char::from(b'a' + tile.terrain);
                    if tile.second_kind { letter.to_ascii_uppercase() } else { letter }
                })
                .collect();
            assert_eq!(got, tiles, "row {r} of seed {} at {:?}", f[0], place);
        }
        for (r, text) in f[7].split('/').enumerate() {
            let r = r as i32;
            let (start, digits) = row(text);
            let expected: Vec<i32> =
                (0..digits.len() / 2).map(|i| i32::from_str_radix(&digits[2 * i..2 * i + 2], 16).unwrap()).collect();
            assert_eq!(vertex_bounds(r), (start, start + expected.len() as i32), "vertex row {r}");
            let got: Vec<i32> =
                (start..start + expected.len() as i32).map(|c| ground.heights.vertex(r, c).unwrap()).collect();
            assert_eq!(got, expected, "heights of row {r}, seed {} at {:?}", f[0], place);
            hills += usize::from(expected.iter().any(|h| *h > 60));
        }
        scenarios += 1;
        rivers += usize::from(f[6].contains('j'));
        let grounds: std::collections::HashSet<char> = f[6].to_ascii_lowercase().chars().filter(|c| ('c'..='i').contains(c)).collect();
        mixed += usize::from(grounds.len() > 1);
    }
    // Enough of the special cases are among them.
    assert_eq!(scenarios, 60);
    assert!(rivers >= 5 && mixed >= 10, "{rivers} rivers, {mixed} mixed fields");
    assert!(hills > 100, "{hills} rows with hills");
}
