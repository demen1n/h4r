//! Cyclopes shoot at the area around a point (`decomp/area_shot.md`).

use h4_rules::battle::action::{next_turn, options, perform, Action, ActionReport};
use h4_rules::battle::melee::Striker;
use h4_rules::battle::melee_command::RangedReport;
use h4_rules::battle::state::{BattleState, UnitId, UnitPosition};
use h4_rules::battlefield::{BattlefieldGrid, CellSurface};
use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_state::army::{Army, ArmyId, MapArmy, Slot, Stack, SLOTS};
use h4_state::Pos;

/// Two armies, given as creature, corner and speed; the first unit is to act.
fn battle(attackers: &[(&str, (i32, i32))], defenders: &[(&str, (i32, i32))]) -> (BattleState, Vec<UnitId>) {
    let number = |keyword: &str| KEYWORDS.iter().position(|k| *k == keyword).unwrap();
    let stats: Vec<_> = KEYWORDS
        .iter()
        .map(|&keyword| CreatureStats {
            keyword: keyword.into(),
            name: String::new(),
            level: 1,
            hit_points: 10,
            damage_low: 2,
            damage_high: 2,
            attack: 10,
            defense: 10,
            speed: 3,
            movement: 20,
            shots: 8,
            spell_points: 0,
            spell_power: 0,
            weekly_growth: 10,
            alignment: 5,
            experience: 7,
        })
        .collect();
    let army = |id, units: &[(&str, (i32, i32))]| {
        let mut army = Army::default();
        for (slot, (keyword, _)) in army.slots.iter_mut().zip(units) {
            *slot = Some(Slot::Creatures(Stack { creature: number(keyword), count: 50 }));
        }
        MapArmy {
            id: ArmyId(id),
            owner: Some(id as u8),
            at: Pos { level: 0, row: 3, col: 4 },
            army,
            movement_left: [0.; SLOTS],
            growth_remainder: [0; SLOTS], garrison_of: None, goal: None, ship: None,
        }
    };
    let field = BattlefieldGrid::standard(CellSurface { terrain: 1, flags: 0 });
    let mut state = BattleState::from_armies(&army(1, attackers), &army(2, defenders), &stats, field, 1).unwrap();
    let ids: Vec<_> = state.units().iter().map(|u| u.id).collect();
    for (&id, (_, at)) in ids.iter().zip(attackers.iter().chain(defenders)) {
        state.deploy(id, UnitPosition { at: *at, size: 3 }).unwrap();
    }
    // Good morale can let somebody slower go before.
    while next_turn(&mut state).unwrap() != Some(ids[0]) {
        state.wait().unwrap();
    }
    (state, ids)
}

fn order(state: &mut BattleState, action: Action) -> Result<RangedReport, String> {
    let options = options(state)?;
    match perform(state, &options, action)?.report {
        ActionReport::Shot(report) => Ok(report),
        other => panic!("not a shot: {other:?}"),
    }
}

#[test]
fn everybody_near_the_point_is_hit_and_nobody_answers() {
    // Two crossbowmen, who would shoot back, and a pikeman of ours next to them.
    let ours = [("cyclops", (50, 30)), ("pikeman", (54, 52))];
    let theirs = [("crossbowman", (50, 50)), ("crossbowman", (46, 52)), ("crossbowman", (50, 65))];
    let (mut state, ids) = battle(&ours, &theirs);
    let report = order(&mut state, Action::ShootArea { at: (51, 51) }).unwrap();
    let [shot] = &report.shots[..] else { panic!("one shot: {report:?}") };
    let strike = &shot.strike;
    let mut hit = vec![strike.victim];
    hit.extend(strike.others.iter().map(|o| o.victim));
    assert_eq!(hit, [ids[1], ids[2], ids[3]], "a friend too, not the far one");
    assert_eq!(strike.fell_on, Some((51 * 16 + 8, 51 * 16 + 8)));
    assert!(strike.others.iter().all(|o| o.blocked || o.damage > 0));
    let shots = |id| state.unit(id).unwrap().body.shots;
    assert_eq!((shots(ids[0]), shots(ids[2])), (7, 8), "one shot spent for all of them");
}

#[test]
fn a_shot_needs_an_enemy_in_the_circle() {
    let (mut state, ids) = battle(&[("cyclops", (50, 30))], &[("pikeman", (50, 50))]);
    let missed = order(&mut state, Action::ShootArea { at: (30, 40) });
    assert_eq!(missed.unwrap_err(), "a shot there hits no enemy");
    assert_eq!(state.unit(ids[0]).unwrap().body.shots, 8, "nothing happened");
    // Aimed at a unit as any other shooter does.
    let report = order(&mut state, Action::Shoot { target: ids[1] }).unwrap();
    assert_eq!(report.shots[0].strike.victim, ids[1]);
}

#[test]
fn an_ordinary_shooter_cannot_aim_at_an_area() {
    let (mut state, _) = battle(&[("crossbowman", (50, 30))], &[("pikeman", (50, 50))]);
    assert!(!options(&state).unwrap().shoots_areas);
    assert!(order(&mut state, Action::ShootArea { at: (51, 51) }).is_err());
}

#[test]
fn a_cyclops_answers_a_shot_with_its_circle() {
    let ours = [("crossbowman", (50, 30)), ("pikeman", (54, 31))];
    let (mut state, ids) = battle(&ours, &[("cyclops", (50, 50))]);
    let report = order(&mut state, Action::Shoot { target: ids[2] }).unwrap();
    let back = &report.shots[1].strike;
    assert_eq!((back.by, back.retaliation, back.simultaneous), (Striker::Defender, true, true));
    assert_eq!(back.victim, ids[0]);
    assert_eq!(back.others.iter().map(|o| o.victim).collect::<Vec<_>>(), [ids[1]]);
    assert_eq!(state.unit(ids[2]).unwrap().body.shots, 7);
}
