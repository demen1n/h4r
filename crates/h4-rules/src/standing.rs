//! Who is out of the game and who has won (`c4c30`, `3e2f30`, `decomp/economy.md`).
//!
//! These are the standard conditions. A map's own ones are part of its scripts, which
//! don't run yet. A map can turn the countdown off (`GameState::standard_victory`); in the game
//! the last team left doesn't win there either, only the scripts decide. Ours lets it win, as
//! nothing else could end such a game yet (#355).

use h4_state::army::{Army, Slot};
use h4_state::map::Content;
use h4_state::{Color, GameState, Standing};

/// Days a team must stay the only one with towns.
pub const DAYS_TO_HOLD: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandingEvent {
    /// The player has no towns and no armies left.
    Eliminated { color: Color },
    /// Only this team has towns now.
    AloneWithTowns { team: u8, days_left: u32 },
    /// Somebody else has a town again.
    Interrupted { team: u8 },
    Won { team: u8 },
    /// Nobody is left, so nobody has won.
    NobodyLeft,
}

fn is_alive(army: &Army) -> bool {
    army.slots.iter().flatten().any(|s| match s {
        Slot::Creatures(c) => c.count > 0,
        Slot::Hero(h) => !h.dead,
    })
}

fn has_town(state: &GameState, color: Color) -> bool {
    state.objects.iter().any(|o| o.owner == Some(color) && matches!(o.content, Content::Town(_)))
}

/// Look at the game after a battle, a capture or a new day: take the players with nothing
/// left out, and see whether one team remains or is the only one with towns.
pub fn update(state: &mut GameState) -> Vec<StandingEvent> {
    let mut events = Vec::new();
    if state.standing.is_over() {
        return events;
    }
    for i in 0..state.players.len() {
        let color = state.players[i].color;
        let army_left = state.armies.iter().any(|a| a.owner == Some(color) && is_alive(&a.army));
        if state.players[i].alive && !army_left && !has_town(state, color) {
            state.players[i].alive = false;
            events.push(StandingEvent::Eliminated { color });
        }
    }
    // `c4c30` ends such a game as lost, with no winner
    if !state.players.is_empty() && state.players.iter().all(|p| !p.alive) {
        state.standing = Standing::NobodyLeft;
        events.push(StandingEvent::NobodyLeft);
        return events;
    }
    // a game somebody plays alone from the start has nobody to beat
    if state.players.iter().all(|p| p.team == state.players[0].team) {
        return events;
    }
    let mut alive: Vec<u8> = state.players.iter().filter(|p| p.alive).map(|p| p.team).collect();
    alive.dedup();
    if let Some(&team) = alive.first().filter(|&&t| alive.iter().all(|&other| other == t)) {
        state.standing = Standing::Won { team };
        events.push(StandingEvent::Won { team });
        return events;
    }
    if !state.standard_victory {
        return events;
    }
    let mut with_towns = state.players.iter().filter(|p| p.alive && has_town(state, p.color)).map(|p| p.team);
    let alone = with_towns.next().filter(|&t| with_towns.all(|other| other == t));
    match (state.standing, alone) {
        (Standing::Winning { team, .. }, Some(now)) if team == now => {}
        (before, now) => {
            if let Standing::Winning { team, .. } = before {
                events.push(StandingEvent::Interrupted { team });
            }
            state.standing = match now {
                Some(team) => {
                    events.push(StandingEvent::AloneWithTowns { team, days_left: DAYS_TO_HOLD });
                    Standing::Winning { team, days_left: DAYS_TO_HOLD }
                }
                None => Standing::Open,
            };
        }
    }
    events
}

/// A day has passed: the team that holds all towns is a day nearer to its victory.
pub fn new_day(state: &mut GameState) -> Vec<StandingEvent> {
    if let Standing::Winning { team, days_left } = state.standing {
        let days_left = days_left.saturating_sub(1);
        if days_left == 0 {
            state.standing = Standing::Won { team };
            return vec![StandingEvent::Won { team }];
        }
        state.standing = Standing::Winning { team, days_left };
        return vec![StandingEvent::AloneWithTowns { team, days_left }];
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use h4_state::army::Stack;
    use h4_state::map::{AdventureMap, MapObject, ObjectId};
    use h4_state::town::{BuildingSet, Town};
    use h4_state::{Player, Pos};

    const AT: Pos = Pos { level: 0, row: 1, col: 1 };

    fn player(color: u8) -> Player {
        Player { color, team: color, human: true, resources: [0; 7], gold_fraction: 0, alive: true }
    }

    fn town(owner: Option<u8>) -> MapObject {
        MapObject {
            id: ObjectId(0),
            model: String::new(),
            type_name: "town".into(),
            at: AT,
            size: (1, 1),
            owner,
            map_index: None,
            blocks: Vec::new(),
            doors: Vec::new(),
            sworn: false,
            content: Content::Town(Town {
                name: String::new(),
                town_type: 0,
                built: BuildingSet::default(),
                forbidden: BuildingSet::default(),
                built_today: false,
                days_to_hero: 0,
                days_to_vortex: 0,
                population: [0; 8],
                guild: Vec::new(),
            }),
        }
    }

    #[test]
    fn the_only_team_with_towns_wins_in_three_days() {
        let mut g = GameState::new(AdventureMap::new(8, 1), vec![player(0), player(1)]);
        g.add_object(town(Some(0)));
        let second = g.add_object(town(Some(1)));
        g.add_army(Some(1), AT, Army::of(&[Stack { creature: 0, count: 5 }]));
        assert_eq!(update(&mut g), []);

        let alone = |days_left| StandingEvent::AloneWithTowns { team: 0, days_left };
        g.object_mut(second).unwrap().owner = Some(0);
        assert_eq!(update(&mut g), [alone(3)]);
        assert_eq!(update(&mut g), []);
        assert_eq!(new_day(&mut g), [alone(2)]);
        // the town is taken back: the count starts anew
        g.object_mut(second).unwrap().owner = Some(1);
        assert_eq!(update(&mut g), [StandingEvent::Interrupted { team: 0 }]);
        assert_eq!(new_day(&mut g), []);
        g.object_mut(second).unwrap().owner = Some(0);
        assert_eq!(update(&mut g), [alone(3)]);
        assert_eq!(new_day(&mut g), [alone(2)]);
        assert_eq!(new_day(&mut g), [alone(1)]);
        assert_eq!(new_day(&mut g), [StandingEvent::Won { team: 0 }]);
        assert_eq!(g.standing, Standing::Won { team: 0 });
    }

    #[test]
    fn nothing_left_is_the_end() {
        let mut g = GameState::new(AdventureMap::new(8, 1), vec![player(0), player(1)]);
        g.add_object(town(Some(0)));
        let last = g.add_army(Some(1), AT, Army::of(&[Stack { creature: 0, count: 5 }]));
        update(&mut g);
        g.remove_army(last);
        assert_eq!(update(&mut g), [StandingEvent::Eliminated { color: 1 }, StandingEvent::Won { team: 0 }]);
        assert_eq!(update(&mut g), []);
    }

    #[test]
    fn the_last_two_can_fall_together() {
        let mut g = GameState::new(AdventureMap::new(8, 1), vec![player(0), player(1)]);
        let last = [0, 1].map(|color| g.add_army(Some(color), AT, Army::of(&[Stack { creature: 0, count: 5 }])));
        assert_eq!(update(&mut g), []);
        for army in last {
            g.remove_army(army);
        }
        let out = |color| StandingEvent::Eliminated { color };
        assert_eq!(update(&mut g), [out(0), out(1), StandingEvent::NobodyLeft]);
        assert!(g.standing.is_over());
        assert_eq!(update(&mut g), []);
    }

    #[test]
    fn towns_alone_do_not_win_a_map_with_its_own_victory() {
        let mut g = GameState::new(AdventureMap::new(8, 1), vec![player(0), player(1)]);
        g.standard_victory = false;
        g.add_object(town(Some(0)));
        let army = g.add_army(Some(1), AT, Army::of(&[Stack { creature: 0, count: 5 }]));
        assert_eq!(update(&mut g), []);
        assert_eq!(new_day(&mut g), []);
        assert_eq!(g.standing, Standing::Open);
        // but somebody has to be there to play against
        g.remove_army(army);
        assert_eq!(update(&mut g).last(), Some(&StandingEvent::Won { team: 0 }));
    }
}
