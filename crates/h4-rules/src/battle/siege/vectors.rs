//! The rules of a siege against the original code (`tools/testbench/castle_*.py`,
//! `decomp/siege.md`). Inside the crate, because most of them are steps of bigger commands that
//! nobody outside calls one by one.

use h4_state::army::{Army, ArmyId, MapArmy, Stack, SLOTS};
use h4_state::Pos;

use super::*;
use crate::battle::ground::BattleGround;
use crate::battle::melee_command::gate_defender;
use crate::battle::move_command::{needs_open, MoveRules};
use crate::battlefield::{BattlefieldGrid, CellOccupant};
use crate::creatures::{CreatureStats, KEYWORDS};
use crate::damage::{modify_damage, Attacker, School};

/// The lines of a file of vectors that begin with this word, without it.
fn cases<'a>(vectors: &'a str, kind: &'a str) -> impl Iterator<Item = &'a str> {
    vectors.lines().filter_map(move |line| line.strip_prefix(kind)?.strip_prefix(' '))
}

fn numbers(text: &str) -> Vec<i32> {
    text.split([',', ' ']).filter(|n| !n.is_empty()).map(|n| n.parse().unwrap()).collect()
}

fn pair(text: &str) -> (i32, i32) {
    let n = numbers(text);
    (n[0], n[1])
}

/// A part of a castle as the benches make them: square pieces as big as they can be, a flat
/// one and a tower without blocking pieces.
fn part(kind: i32, position: (i32, i32), size: (i32, i32), height: u8, blocks: bool) -> CastlePart {
    let (mut side, mut rest) = size;
    while rest != 0 {
        (side, rest) = (rest, side % rest);
    }
    if !blocks && kind != obstacle_types::TOWER {
        side = 1;
    }
    let piece = |x: i32, y: i32| PlacedObstacle {
        at: (x * side, y * side),
        footprint: CombatFootprint { size: side as u8 },
        occupant: CellOccupant {
            id: 0,
            skip_blocking: false,
            blocks,
            rough: false,
            half_movement: false,
            obstructs_shots: blocks,
            obstacle_type: Some(kind as u16),
        },
    };
    let pieces = (0..size.0 / side).flat_map(|x| (0..size.1 / side).map(move |y| (x, y))).map(|(x, y)| piece(x, y));
    CastlePart { model: String::new(), position, size: [size.0 as u8, size.1 as u8], height, pieces: pieces.collect() }
}

fn castle_gate(level: i32, corner: (i32, i32), width: i32) -> Castle {
    let gate = part(obstacle_types::GATE, (corner.0 * UNITS, corner.1 * UNITS), (2, width), 0, true);
    Castle { level: level as u8, parts: vec![gate] }
}

/// A battle on grass with one attacker and up to seven defenders, nobody on the field yet.
fn battle(defenders: usize) -> BattleState {
    battle_on(defenders, BattleGround::plain(1).field())
}

fn stats() -> CreatureStats {
    CreatureStats {
        keyword: "fixture".into(),
        name: String::new(),
        level: 1,
        hit_points: 10,
        damage_low: 1,
        damage_high: 1,
        attack: 10,
        defense: 10,
        speed: 5,
        movement: 24,
        shots: 0,
        spell_points: 0,
        spell_power: 0,
        weekly_growth: 10,
        alignment: 0,
        experience: 10,
    }
}

/// An army of so many stacks of squires.
fn map_army_of(id: u32, count: usize) -> MapArmy {
    let squire = KEYWORDS.iter().position(|k| *k == "squire").unwrap();
    MapArmy {
        id: ArmyId(id),
        owner: Some(id as u8),
        at: Pos { level: 0, row: 0, col: 0 },
        army: Army::of(&vec![Stack { creature: squire, count: 5 }; count]),
        movement_left: [0.; SLOTS],
        growth_remainder: [0; SLOTS],
        garrison_of: None,
        goal: None, ship: None,
    }
}

fn battle_on(defenders: usize, field: BattlefieldGrid) -> BattleState {
    let creatures = vec![stats(); KEYWORDS.len()];
    BattleState::from_armies(&map_army_of(0, 1), &map_army_of(1, defenders), &creatures, field, 1).unwrap()
}

fn gate_of(state: &mut BattleState) -> &mut Gate {
    state.siege_state_mut().as_mut().unwrap().gate.as_mut().unwrap()
}

/// Put a unit into its cells, a body if it is dead.
fn stand(state: &mut BattleState, id: UnitId, at: (i32, i32), size: i32, alive: bool) {
    if !alive {
        state.unit_mut(id).unwrap().body.count = 0;
    }
    let position = UnitPosition { at, size: size as u8 };
    assert_eq!(state.deploy(id, position), Ok(()), "{position:?}");
}

mod gate {
    use super::*;

    const VECTORS: &str = include_str!("../../../tests/castle_gate_vectors.tsv");

    #[test]
    fn it_takes_blows_as_in_the_original() {
        let mut blows = 0;
        for case in cases(VECTORS, "hits") {
            let mut words = case.split(' ');
            let level = words.next().unwrap().parse().unwrap();
            let hits: i32 = words.next().unwrap().parse().unwrap();
            let mut state = battle(1);
            state.place_castle(&castle_gate(level, (48, 46), 10)).unwrap();
            assert_eq!(gate_of(&mut state).hits, hits, "{case}");
            for blow in words {
                let n: Vec<&str> = blow.split(':').collect();
                let before = gate_of(&mut state).look();
                state.damage_gate(UnitId(1), n[0].parse().unwrap());
                let gate = gate_of(&mut state);
                assert_eq!(gate.lost.to_string(), n[2], "{blow} of {case}");
                let look = gate.look();
                let changed = if look == before { "-".to_string() } else { (look as u8).to_string() };
                assert_eq!(changed, n[3], "{blow} of {case}");
                // Animation 3 is the fall.
                assert_eq!(n[4] == "3", look == GateLook::Destroyed && look != before, "{blow} of {case}");
                blows += 1;
            }
        }
        assert_eq!(blows, 1093);
    }

    #[test]
    fn blows_at_it_lose_strength_as_in_the_original() {
        const SCHOOLS: [School; 6] =
            [School::Life, School::Order, School::Death, School::Chaos, School::Nature, School::Might];
        let mut count = 0;
        for case in cases(VECTORS, "damage") {
            let (input, expected) = case.split_once(" -> ").unwrap();
            let n: Vec<&str> = input.split(' ').collect();
            let number = |i: usize| n[i].parse::<i32>().unwrap();
            let abilities = n[4].split(',').filter(|a| *a != "-").map(|a| u8::from_str_radix(a, 16).unwrap());
            let attacker = Attacker {
                id: 1,
                number: 1,
                damage_low: 1,
                damage_high: 1,
                offense: n[2].parse().unwrap(),
                defense_reduction: 1.,
                school: SCHOOLS[number(3) as usize],
                abilities: abilities.collect(),
                giant_bonus_effect: false,
            };
            let across = [AcrossWall::No, AcrossWall::TowardGreaterX, AcrossWall::TowardSmallerX][number(5) as usize];
            let strength = WALL_MULTIPLIERS[number(0) as usize];
            let gate = gate_defender(2, 50);
            let damage = modify_damage(number(1), &attacker, &gate, false, 0, across, strength, &mut Vec::new());
            assert_eq!(damage.to_string(), expected, "{case}");
            count += 1;
        }
        assert_eq!(count, 300);
    }

    #[test]
    fn the_same_piece_of_it_is_struck() {
        let mut count = 0;
        for case in cases(VECTORS, "middle") {
            let (input, expected) = case.split_once(" -> ").unwrap();
            let (corner, width) = input.split_once(' ').unwrap();
            let corner = pair(corner);
            let mut state = battle(1);
            state.place_castle(&castle_gate(1, corner, width.parse().unwrap())).unwrap();
            let piece: i32 = expected.parse().unwrap();
            let middle = (corner.0 * UNITS + UNITS, (corner.1 + 2 * piece) * UNITS + UNITS);
            assert_eq!(gate_of(&mut state).middle(), middle, "{case}");
            count += 1;
        }
        assert_eq!(count, 14);
    }

    /// The cells over which the open gate lies, as the vectors write them.
    fn bridge(state: &BattleState) -> (String, usize) {
        let mut cells = Vec::new();
        for x in 0..state.field().row_count() as i32 {
            let (start, end) = state.field().row_bounds(x).unwrap();
            let open = |y: &i32| state.field().cell(x, *y).unwrap().surface.flags & CELL_AS_GRASS != 0;
            cells.extend((start..end).filter(open).map(|y| (x, y)));
        }
        let (Some(first), Some(last)) = (cells.first(), cells.last()) else { return ("-".into(), 0) };
        assert_eq!(cells.len() as i32, (last.0 + 1 - first.0) * (last.1 + 1 - first.1), "a rectangle");
        (format!("{},{},{},{}", first.0, first.1, last.0 + 1, last.1 + 1), cells.len())
    }

    #[test]
    fn it_opens_and_closes_as_in_the_original() {
        let (mut count, mut opened, mut closed, mut held) = (0, 0, 0, 0);
        for case in cases(VECTORS, "scene") {
            let (input, expected) = case.split_once(" -> ").unwrap();
            let (choice, closing) = expected.split_once(" -> ").unwrap();
            let input: Vec<&str> = input.split(" | ").map(str::trim).collect();
            let gate = numbers(input[0]);
            let walk = numbers(input[2]);
            let (corner, width, lost, open) = ((gate[1], gate[2]), gate[3], gate[4], gate[5] != 0);
            let mut state = battle(5);
            state.place_castle(&castle_gate(gate[0], corner, width)).unwrap();
            gate_of(&mut state).lost = lost;
            state.swing_gate(open);
            let defenders: Vec<UnitId> = state.units().iter().filter(|u| u.side == Side::Defender).map(|u| u.id).collect();
            for (creature, &id) in input[1].split(' ').filter(|c| !c.is_empty()).zip(&defenders) {
                let c = numbers(creature);
                stand(&mut state, id, (c[0], c[1]), c[2], c[3] != 0);
            }
            let mover = defenders[4];
            stand(&mut state, mover, (20, 51), walk[0], true);

            let asked = |state: &BattleState| {
                let gate = state.gate_for_paths();
                format!("{} {}", u8::from(gate.state_177990), u8::from(gate.state_1778c0))
            };
            assert_eq!(asked(&state), input[3], "{case}");
            let path: Vec<(i32, i32)> = walk[2..].chunks(2).map(|c| (c[0], c[1])).collect();
            let rules = MoveRules { flies: walk[1] == 0, ..MoveRules::plain(1000) };
            let opens = state.open_gate_for(mover, needs_open(&path, &rules));
            let after = format!("{} {} | {}", if opens { "opens" } else { "goes" }, bridge(&state).0, asked(&state));
            assert_eq!(after, choice, "{case}");

            let events = state.events().len();
            state.close_empty_gate();
            let closes = state.events()[events..].contains(&CombatEvent::GateClosed);
            assert_eq!(format!("{} {}", if closes { "closes" } else { "stays" }, bridge(&state).1), closing, "{case}");
            count += 1;
            opened += usize::from(opens);
            closed += usize::from(closes);
            held += usize::from(bridge(&state).1 > 0);
        }
        assert_eq!(count, 500);
        assert!(opened > 50 && closed > 100 && held > 30, "{opened} {closed} {held}");
    }

    #[test]
    fn a_closed_gate_is_a_wall_for_blows_as_in_the_original() {
        let mut count = 0;
        for case in cases(VECTORS, "line") {
            let (input, expected) = case.split_once(" -> ").unwrap();
            let words: Vec<&str> = input.split(' ').collect();
            let (corner, width) = (pair(words[1]), words[2].parse::<i32>().unwrap());
            let mut castle = castle_gate(words[0].parse().unwrap(), corner, width);
            let wall = |y: i32| part(obstacle_types::WALL, (corner.0 * UNITS, y * UNITS), (2, 16), 0, true);
            castle.parts.extend([wall(corner.1 - 16), wall(corner.1 + width)]);
            let mut state = battle(1);
            state.place_castle(&castle).unwrap();
            if words[3] == "1" {
                state.swing_gate(true);
            }
            let (end, answer) = expected.split_once(' ').unwrap();
            assert_eq!(gate_of(&mut state).middle(), pair(end), "{case}");
            let (across, strength) = state.across_wall(pair(words[4]), pair(end));
            assert_eq!((across as u8).to_string(), answer, "{case}");
            assert_eq!(strength, WALL_MULTIPLIERS[usize::from(castle.level)]);
            count += 1;
        }
        assert_eq!(count, 300);
    }
}

mod towers {
    use super::*;

    const VECTORS: &str = include_str!("../../../tests/castle_towers_vectors.tsv");

    #[test]
    fn a_tower_gives_the_same_abilities() {
        let expected: Vec<Vec<i32>> = cases(VECTORS, "abilities").map(numbers).collect();
        assert_eq!(expected, [ABILITIES_IN_TOWER.map(i32::from)]);
    }

    #[test]
    fn units_get_in_and_out_as_in_the_original() {
        let (mut count, mut inside) = (0, 0);
        for case in cases(VECTORS, "stand") {
            let (input, expected) = case.split_once(" -> ").unwrap();
            let input: Vec<Vec<i32>> = input.split(" | ").map(numbers).collect();
            let [tower, wall, unit, away, places] = &input[..] else { panic!("{case}") };
            let (exact, free) = expected.split_once(" | ").unwrap();
            let in_sixteenths = |p: &[i32]| (p[0] * UNITS, p[1] * UNITS);
            let castle = Castle {
                level: 3,
                parts: vec![
                    part(obstacle_types::TOWER, in_sixteenths(tower), (tower[2], tower[2]), tower[3] as u8, false),
                    part(obstacle_types::WALL, in_sixteenths(wall), (wall[2], wall[2]), 0, true),
                ],
            };
            let mut state = battle(2);
            state.place_castle(&castle).unwrap();
            let ids: Vec<UnitId> = state.units().iter().filter(|u| u.side == Side::Defender).map(|u| u.id).collect();
            let (who, other) = (ids[0], ids[1]);
            let free_places = |state: &BattleState| {
                let place = |p: &[i32]| UnitPosition { at: (p[0], p[1]), size: p[2] as u8 };
                let marks = places.chunks(3).map(|p| if state.can_deploy(other, place(p)) { '1' } else { '0' });
                marks.collect::<String>()
            };

            stand(&mut state, who, (unit[0], unit[1]), unit[2], true);
            let stands = state.unit(who).unwrap().position.unwrap();
            let in_tower = state.tower_of(who);
            let corner = state.exact_corner(stands);
            let height = in_tower.map_or(0, |t| t.height);
            assert_eq!(format!("{} {},{},{height}", u8::from(in_tower.is_some()), corner.0, corner.1), exact, "{case}");
            inside += usize::from(in_tower.is_some());

            let taken = free_places(&state);
            stand(&mut state, who, (away[0], away[1]), unit[2], true);
            assert_eq!(format!("{taken} {}", free_places(&state)), free, "{case}");
            count += 1;
        }
        assert_eq!((count, inside), (400, 125));
    }
}

mod strikes {
    use super::*;
    use crate::battle::attack_angles::{attack_positions, attack_positions_at, AngleAttacker, AttackPosition};
    use crate::battle::gate_strike::gate_parts;
    use crate::battle::move_command::sides_of_a_strike;
    use crate::battle::path::{flags, PathMap};

    const VECTORS: &str = include_str!("../../../tests/castle_strikes_vectors.tsv");

    /// The searched map of the bench (its `path_cell`).
    fn searched_from(start: (i32, i32)) -> PathMap {
        let rows: Vec<(i32, i32)> =
            h4_formats::battlefield::row_bounds().map(|(start, end)| (start as i32, end as i32)).collect();
        let mut map = PathMap::new(&rows);
        for (x, row) in (0..).zip(rows) {
            for y in row.0..row.1 {
                let cell = map.cell_mut((x, y)).unwrap();
                cell.flags = if (5 * x + 3 * y) % 17 == 0 { 0 } else { flags::REACHED };
                if (11 * x + 7 * y) % 9 == 0 {
                    cell.flags |= flags::OCCUPIED;
                }
                let far = (x - start.0).abs().max((y - start.1).abs());
                cell.cost = if far == 0 { 0 } else { (100 * far + (7 * x + 13 * y) % 50) as u32 };
            }
        }
        map
    }

    fn write(places: &[AttackPosition]) -> String {
        let place = |p: &AttackPosition| format!("{}:{}:{}:{}:{}", p.angle, p.at.0, p.at.1, p.distance, p.cost);
        if places.is_empty() { "-".into() } else { places.iter().map(place).collect::<Vec<_>>().join(";") }
    }

    #[test]
    fn units_in_towers_strike_and_are_struck_as_in_the_original() {
        let (mut count, mut from_inside) = (0, 0);
        for case in cases(VECTORS, "unit") {
            let (input, expected) = case.split_once(" -> ").unwrap();
            let words: Vec<&str> = input.split(' ').collect();
            let towers = words[..2].iter().filter(|w| **w != "-").map(|w| {
                let n = numbers(w);
                part(obstacle_types::TOWER, (n[0] * UNITS, n[1] * UNITS), (n[2], n[2]), 0, false)
            });
            let mut state = battle(1);
            state.place_castle(&Castle { level: 3, parts: towers.collect() }).unwrap();
            let n = numbers(&words[2..].join(" "));
            let ids: Vec<UnitId> = state.units().iter().map(|u| u.id).collect();
            stand(&mut state, ids[0], (n[0], n[1]), n[2], true);
            stand(&mut state, ids[1], (n[3], n[4]), n[5], true);
            let start = state.unit(ids[0]).unwrap().position.unwrap().at;
            let rules = MoveRules { long_weapon: n[6] == 1, ..MoveRules::plain(n[7]) };
            let (attacker, target) = sides_of_a_strike(&state, ids[0], ids[1], &rules).unwrap();
            let places = attack_positions(&searched_from(start), attacker, target);
            assert_eq!(write(&places), expected, "{case}");
            count += 1;
            from_inside += usize::from(words[0] != "-" && places.iter().any(|p| p.at == start));
        }
        assert_eq!(count, 200);
        assert!(from_inside > 15, "{from_inside}");
    }

    #[test]
    fn a_gate_is_struck_from_the_same_places_as_in_the_original() {
        let mut count = 0;
        for case in cases(VECTORS, "gate") {
            let (input, expected) = case.split_once(" -> ").unwrap();
            let n = numbers(input);
            let mut state = battle(1);
            state.place_castle(&castle_gate(3, (n[0], n[1]), n[2])).unwrap();
            let attacker =
                AngleAttacker { size: n[5], movement: n[7], long_weapon: n[6] == 1, effect_90: false, tower: None };
            let places = attack_positions_at(&searched_from((n[3], n[4])), attacker, &gate_parts(gate_of(&mut state)));
            assert_eq!(write(&places), expected, "{case}");
            count += 1;
        }
        assert_eq!(count, 200);
    }
}

mod field {
    use super::*;
    use h4_state::town::BuildingSet;

    use crate::battle::ground::GroundTile;
    use crate::battle::ground_heights::{vertex_bounds, VERTEX_ROWS};

    const VECTORS: &str = include_str!("../../../tests/castle_field_vectors.tsv");

    /// The ground of the bench before the castle (its `ground_of`).
    fn ground() -> BattleGround {
        let tile = |row: i32, col: i32| GroundTile {
            terrain: (1 + (row / 4 * 3 + col / 5 * 2) % 8) as u8,
            second_kind: (3 * row + 5 * col) % 7 == 0,
        };
        BattleGround::formed(tile, |row, col| 100 + (row * row + 3 * col) % 23 * 2)
    }

    fn heights(ground: &BattleGround) -> String {
        let row = |row: i32| {
            let (start, end) = vertex_bounds(row);
            let heights = (start..end).map(|col| format!("{:02x}", ground.heights.vertex(row, col).unwrap()));
            format!("{start}:{}", heights.collect::<String>())
        };
        (0..VERTEX_ROWS).map(row).collect::<Vec<_>>().join("/")
    }

    /// The cells as the bench writes them.
    fn cells(state: &BattleState) -> String {
        let field = state.field();
        let row = |x: i32| {
            let (start, end) = field.row_bounds(x).unwrap();
            let mut runs: Vec<(String, i32)> = Vec::new();
            for y in start..end {
                let terrain = field.cell(x, y).unwrap().surface.terrain;
                let mut look = char::from(b'a' + (terrain & 0x1f)).to_string();
                if terrain & 0x20 != 0 {
                    look.make_ascii_uppercase();
                }
                if field.is_blocked(x, y, None) {
                    look.push('*');
                }
                match runs.last_mut() {
                    Some((last, count)) if *last == look => *count += 1,
                    _ => runs.push((look, 1)),
                }
            }
            runs.iter().map(|(look, count)| format!("{look}{count}")).collect::<String>()
        };
        (0..field.row_count() as i32).map(row).collect::<Vec<_>>().join("/")
    }

    fn town(town_type: usize, built: &[usize]) -> Town {
        let mut set = BuildingSet::default();
        for number in built {
            set.insert(*number);
        }
        Town {
            name: String::new(),
            town_type,
            built: set,
            forbidden: BuildingSet::default(),
            built_today: false,
            days_to_hero: 0,
            days_to_vortex: 0,
            population: Default::default(),
            guild: Vec::new(),
        }
    }

    #[test]
    fn a_town_has_the_same_castle_as_in_the_original() {
        let (mut levels, mut names) = (0, 0);
        for case in cases(VECTORS, "level") {
            let (built, level) = case.split_once(" -> ").unwrap();
            let built = u32::from_str_radix(built, 16).unwrap();
            let numbers: Vec<usize> = (0..32).filter(|n| built >> n & 1 == 1).collect();
            assert_eq!(level_of(&town(0, &numbers)).to_string(), level, "{case}");
            levels += 1;
        }
        for case in cases(VECTORS, "name") {
            let (input, name) = case.split_once(" -> ").unwrap();
            let (kind, level) = pair(input);
            let built = [building::FORT, building::CITADEL, building::CASTLE];
            let found = castle_name(&town(kind as usize, &built[..level as usize]));
            assert_eq!(found.as_deref().unwrap_or("-"), name, "{case}");
            names += 1;
        }
        assert_eq!((levels, names), (48, 24));
    }

    #[test]
    fn a_castle_is_put_on_the_field_as_in_the_original() {
        let mut count = 0;
        for case in cases(VECTORS, "field") {
            let (input, expected) = case.split_once(" -> ").unwrap();
            let (level, parts) = input.split_once(" | ").unwrap();
            let parts = parts.split(' ').map(numbers);
            let parts = parts.map(|n| part(n[0], (n[1], n[2]), (n[3], n[4]), n[5] as u8, n[6] == 1)).collect();
            let castle = Castle { level: level.parse().unwrap(), parts };
            let expected: Vec<&str> = expected.split(' ').collect();

            let mut ground = ground();
            ground.make_room_for(&castle);
            let mut field = ground.field();
            field.block_edges();
            let mut state = battle_on(1, field);
            state.place_castle(&castle).unwrap();

            let siege = state.siege().unwrap();
            let rows = [siege.inner_row, siege.outer_row, i32::from(siege.gate.is_some())];
            assert_eq!(rows.map(|n| n.to_string()), expected[..3], "{input}");
            for (what, ours, theirs) in [("height", heights(&ground), expected[3]), ("cell", cells(&state), expected[4])] {
                for (row, (ours, theirs)) in ours.split('/').zip(theirs.split('/')).enumerate() {
                    assert_eq!(ours, theirs, "{what} row {row} of {input}");
                }
            }
            count += 1;
        }
        assert_eq!(count, 60);
    }
}

mod shelter {
    use super::*;
    use crate::battle::area_shot::Blast;

    const VECTORS: &str = include_str!("../../../tests/castle_shelter_vectors.tsv");

    #[test]
    fn the_wall_shelters_as_in_the_original() {
        let (mut count, mut sheltered) = (0, 0);
        for case in VECTORS.lines().filter(|l| !l.starts_with('#')) {
            let (input, expected) = case.split_once(" -> ").unwrap();
            let (world, units) = input.split_once(" | ").unwrap();
            let (world, units) = (numbers(world), numbers(units));
            let mut state = battle(4);
            if world[0] > 0 {
                // A piece of wall off the field: only its row matters here.
                let wall = part(obstacle_types::WALL, (world[1] * UNITS, 200 * UNITS), (2, 2), 0, true);
                state.place_castle(&Castle { level: world[0] as u8, parts: vec![wall] }).unwrap();
            }
            let ids: Vec<UnitId> = state.units().iter().filter(|u| u.side == Side::Defender).map(|u| u.id).collect();
            for (id, n) in ids.iter().zip(units.chunks(3)) {
                stand(&mut state, *id, (n[0], n[1]), n[2], true);
            }
            let caught = |state: &BattleState| {
                let who = state.caught_in(Blast { radius: world[2], fiery: false }, (world[3], world[4]));
                let who = who.iter().map(|id| ids.iter().position(|i| i == id).unwrap().to_string());
                who.collect::<Vec<_>>().join(" ")
            };
            let who = caught(&state);
            assert_eq!(if who.is_empty() { "-" } else { &who }, expected, "{case}");
            *state.siege_state_mut() = None;
            sheltered += usize::from(caught(&state) != who);
            count += 1;
        }
        assert_eq!((count, sheltered), (400, 97));
    }
}

mod deployment {
    use super::*;
    use crate::battle::deployment::Formation;
    use crate::battle::state::BattleUnit;
    use crate::spells::SpellTable;
    use h4_formats::table::Table;
    use h4_state::army::{Hero, Slot};

    const VECTORS: &str = include_str!("../../../tests/castle_deployment_vectors.tsv");

    /// A table of spells like the bench's: which of them hurt, and who can be known for which.
    fn spells(hurting: &[i32]) -> SpellTable {
        let titles = ["Keyword", "Alignment", "Base", "Increase", "Per Level", "Level", "Cost", "Combat", "Summoned Creature"];
        let flags = [
            "Bodies", "Blessing", "Curse", "Damage", "Summoning", "Elementals", "Enemies", "Friends", "Mechanical",
            "Undead", "Can Be Default", "Cannot be dispelled", "Cold", "Fire", "Healing", "Teachable", "Fear",
            "Line of Sight", "Mind", "Resisted", "Resisted if Enemy",
        ];
        let titles: Vec<String> = titles.iter().chain(&flags).map(|t| t.to_string()).collect();
        let row = |(number, keyword): (usize, &&str)| {
            let cell = |title: &String| match title.as_str() {
                "Keyword" => keyword.to_string(),
                "Damage" if hurting.contains(&(number as i32)) => "x".into(),
                "Can Be Default" if number % 3 != 2 => "x".into(),
                _ => String::new(),
            };
            titles.iter().map(cell).collect()
        };
        let mut rows = vec![vec![], titles.clone()];
        rows.extend(crate::spells::KEYWORDS.iter().enumerate().map(row));
        SpellTable::from_table(&Table { rows }).unwrap()
    }

    #[test]
    fn creatures_are_known_for_the_same_spells() {
        let table = spells(&[]);
        let ours: Vec<String> = (0..KEYWORDS.len())
            .filter_map(|creature| Some(format!("{creature} -> {}", table.usual_spell_of(creature)?)))
            .collect();
        assert_eq!(ours, cases(VECTORS, "spell").collect::<Vec<_>>());
    }

    #[test]
    fn armies_start_where_they_do_in_the_original() {
        let (mut count, mut inside) = (0, 0);
        for case in cases(VECTORS, "place") {
            let (input, expected) = case.split_once(" -> ").unwrap();
            let input: Vec<&str> = input.split(" | ").collect();
            let [formation, level, parts, hurting, attackers, defenders] = input[..] else { panic!("{case}") };
            let parts = parts.split(' ').map(numbers);
            let parts = parts.map(|n| part(n[0], (n[1], n[2]), (n[3], n[4]), n[5] as u8, n[6] == 1)).collect();
            let castle = Castle { level: level.parse().unwrap(), parts };
            let armies = [attackers, defenders].map(|army| {
                army.split(' ').map(|m| if m == "-" { None } else { Some(pair(m)) }).collect::<Vec<_>>()
            });
            let map_army = |side: usize| {
                let mut army = Army::default();
                for (slot, member) in armies[side].iter().enumerate() {
                    army.slots[slot] = member.map(|(creature, _)| match usize::try_from(creature) {
                        Ok(creature) => Slot::Creatures(Stack { creature, count: 1 }),
                        Err(_) => Slot::Hero(Hero { level: 1, ..Hero::new(0, true) }),
                    });
                }
                MapArmy { id: ArmyId(side as u32), owner: Some(side as u8), army, ..map_army_of(0, 1) }
            };
            let mut field = BattleGround::plain(1).field();
            field.block_edges();
            let mut state =
                BattleState::from_armies(&map_army(0), &map_army(1), &vec![stats(); KEYWORDS.len()], field, 1).unwrap();
            state.set_spells(spells(&if hurting == "-" { vec![] } else { numbers(hurting) }));
            state.place_castle(&castle).unwrap();

            let size = |u: &BattleUnit| (u.id, armies[usize::from(u.side == Side::Defender)][u.slot.unwrap()].unwrap().1 as u8);
            let sizes: Vec<_> = state.units().iter().map(size).collect();
            let attackers = [Formation::Loose, Formation::Tight, Formation::Square][formation.parse::<usize>().unwrap()];
            state.deploy_initial([attackers, Formation::behind_walls_of(castle.level)], &sizes).expect(case);
            let places: Vec<String> = state
                .units()
                .iter()
                .map(|u| {
                    let corner = state.exact_corner(u.position.unwrap());
                    let in_tower = state.tower_of(u.id).is_some();
                    inside += usize::from(in_tower);
                    format!("{},{},{}", corner.0, corner.1, u8::from(in_tower))
                })
                .collect();
            assert_eq!(places.join(" "), expected, "{case}");
            count += 1;
        }
        assert_eq!((count, inside), (200, 165));
    }
}
