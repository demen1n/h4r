//! A shooter's threat list compared with answers recorded from the original exe
//! (`tools/testbench/threats.py`, rva `1f64c0` with `1f6130`). Runs without the game.
use h4_rules::battle::threats::{threat_list, ThreatStack};

const EFFECTS: [u16; 4] = [0x06, 0x0b, 0xba, 0x9a];
const ABILITIES: [u8; 4] = [0x25, 0x1d, 0x33, 0x00];

fn pick<T: Copy>(mask: i32, values: &[T]) -> Vec<T> {
    values.iter().enumerate().filter(|(i, _)| mask >> i & 1 != 0).map(|(_, &v)| v).collect()
}

#[test]
fn threat_lists_match_the_original() {
    let mut total = 0;
    let mut by_count = [0; 8];
    for line in include_str!("threat_vectors.tsv").lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        // atx aty n {side alive effects abilities shots flag9bc size x y facing}*n -> count members
        let f: Vec<i32> = line.split(' ').map(|v| v.parse().unwrap()).collect();
        let n = f[2] as usize;
        let lists: Vec<(Vec<u16>, Vec<u8>)> =
            (0..n).map(|k| (pick(f[3 + 10 * k + 2], &EFFECTS), pick(f[3 + 10 * k + 3], &ABILITIES))).collect();
        let stacks: Vec<ThreatStack> = (0..n)
            .map(|k| {
                let c = &f[3 + 10 * k..3 + 10 * k + 10];
                ThreatStack {
                    side: c[0] != 0,
                    alive: c[1] != 0,
                    effects: &lists[k].0,
                    abilities: &lists[k].1,
                    shots: c[4],
                    flag_9bc: c[5] != 0,
                    size: c[6],
                    position: (c[7], c[8]),
                    facing: c[9] as u8,
                }
            })
            .collect();
        let members = threat_list(&stacks, 0, (f[0], f[1]));
        let mask: i32 = members.iter().map(|&m| 1 << m).sum();
        let (count, expected) = (f[3 + 10 * n], f[4 + 10 * n]);
        assert_eq!((members.len() as i32, mask), (count, expected), "{line}");
        by_count[members.len().min(7)] += 1;
        total += 1;
    }
    // The file must keep exercising empty lists and lists of several creatures.
    assert!(total >= 1000, "{total} cases");
    assert!(by_count[0] >= 100 && by_count[1] >= 100 && by_count[2] >= 30, "{by_count:?}");
}
