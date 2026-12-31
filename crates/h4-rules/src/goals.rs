//! Where a person has told an army to go. The army remembers it: the first click on a tile shows
//! the way there, a second one on the same tile sends the army, and what is left of the way
//! tomorrow waits to be gone on (`f6080`, `bb4a0`; `decomp/movement.md`).

use h4_state::army::ArmyId;
use h4_state::{GameState, Pos};

use crate::movement::MoveEvent;

/// What a click on the map means for the army.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    /// Only the way is shown: another click on the same tile will send the army.
    Shown,
    /// The army goes.
    Send,
    /// There is no way, or the army stands there. What it remembered stays.
    Nothing,
}

/// A click on `to`, whatever is there: an empty tile, an enemy or a door. `way` is the way
/// there without the tile the army stands on, if there is one. `two_clicks`: the first click
/// only shows the way.
pub fn click(state: &mut GameState, id: ArmyId, to: Pos, way: Option<&[Pos]>, two_clicks: bool) -> Click {
    let Some(army) = state.army(id) else { return Click::Nothing };
    // The game compares with what the army remembers, not with the last click: one click on
    // yesterday's goal is enough.
    if two_clicks && army.goal == Some(to) {
        return Click::Send;
    }
    if way.is_none_or(|way| way.is_empty()) {
        return Click::Nothing;
    }
    set(state, id, Some(to));
    if two_clicks { Click::Shown } else { Click::Send }
}

/// The army remembers this goal, or none.
pub fn set(state: &mut GameState, id: ArmyId, goal: Option<Pos>) {
    if let Some(army) = state.army_mut(id) {
        army.goal = goal;
    }
}

/// After a walk: the goal is forgotten if the army stands on it, or has attacked somebody or
/// entered something. The game forgets it before the battle or the visit begins (`d7a39`), even if
/// that was somebody who hid on the way there.
pub fn walked(state: &mut GameState, id: ArmyId, events: &[MoveEvent]) {
    let Some(army) = state.army(id) else { return };
    let acted = matches!(events.last(), Some(MoveEvent::Attack { .. } | MoveEvent::Entered { .. }));
    if acted || army.goal == Some(army.at) {
        set(state, id, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use h4_state::army::Army;
    use h4_state::map::AdventureMap;

    fn at(col: i32) -> Pos {
        Pos { level: 0, row: 5, col }
    }

    /// An army on column 5 and the way three tiles to the right.
    fn game() -> (GameState, ArmyId, [Pos; 3]) {
        let mut state = GameState::new(AdventureMap::new(20, 1), Vec::new());
        let id = state.add_army(Some(0), at(5), Army::default());
        (state, id, [at(6), at(7), at(8)])
    }

    fn goal(state: &GameState, id: ArmyId) -> Option<Pos> {
        state.army(id).unwrap().goal
    }

    /// The army makes the first steps of the way, as `move_army` would report it.
    fn go(state: &mut GameState, id: ArmyId, steps: &[Pos]) -> Vec<MoveEvent> {
        state.army_mut(id).unwrap().at = *steps.last().unwrap();
        steps.iter().map(|&to| MoveEvent::Stepped { to, cost: 100 }).collect()
    }

    #[test]
    fn the_second_click_on_the_same_tile_sends() {
        let (mut state, id, way) = game();
        assert_eq!(click(&mut state, id, at(8), Some(&way), true), Click::Shown);
        assert_eq!(click(&mut state, id, at(7), Some(&way[..2]), true), Click::Shown, "another tile");
        assert_eq!(click(&mut state, id, at(8), Some(&way), true), Click::Shown, "it was forgotten");
        assert_eq!(click(&mut state, id, at(8), Some(&way), true), Click::Send);
        assert_eq!(goal(&state, id), Some(at(8)));
    }

    #[test]
    fn one_click_sends_without_the_option() {
        let (mut state, id, way) = game();
        assert_eq!(click(&mut state, id, at(8), Some(&way), false), Click::Send);
        assert_eq!(goal(&state, id), Some(at(8)), "to be gone on to tomorrow");
    }

    #[test]
    fn a_click_that_leads_nowhere_changes_nothing() {
        let (mut state, id, way) = game();
        click(&mut state, id, at(8), Some(&way), true);
        assert_eq!(click(&mut state, id, at(15), None, true), Click::Nothing);
        assert_eq!(click(&mut state, id, at(5), Some(&[]), true), Click::Nothing, "where it stands");
        assert_eq!(goal(&state, id), Some(at(8)));
    }

    #[test]
    fn the_goal_is_kept_until_it_is_reached() {
        let (mut state, id, way) = game();
        set(&mut state, id, Some(at(8)));
        let mut events = go(&mut state, id, &way[..2]);
        events.push(MoveEvent::OutOfMovement { at: at(8) });
        walked(&mut state, id, &events);
        assert_eq!(goal(&state, id), Some(at(8)));
        let events = go(&mut state, id, &way[2..]);
        walked(&mut state, id, &events);
        assert_eq!(goal(&state, id), None);
    }

    #[test]
    fn a_door_or_an_enemy_ends_it_wherever_it_is() {
        let enemy = MoveEvent::Attack { defender: ArmyId(7) };
        let door = MoveEvent::Entered { object: h4_state::map::ObjectId(3) };
        for (steps, last) in [(2, enemy.clone()), (2, door), (1, enemy)] {
            let (mut state, id, way) = game();
            set(&mut state, id, Some(at(8)));
            let mut events = go(&mut state, id, &way[..steps]);
            events.push(last.clone());
            walked(&mut state, id, &events);
            assert_eq!(goal(&state, id), None, "{last:?} after {steps} steps");
        }
    }
}
