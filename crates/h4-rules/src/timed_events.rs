//! Events of the map that come on a certain day and give resources or tell something, for
//! example the gold that a map gives to the computer alone so that it plays better.
//!
//! From the exe (`decomp/h4c.md`, by reading its code): every player gets what is planned for
//! the day at the beginning of their own turn (`ddf10`), on day 1 too. An event comes on its
//! first day and then again every so many days, or only once (`48c7f0`); it has a mask of colors
//! and says whether it is for people, for the computer or for both (`3268f0`).
//!
//! Not here yet (#133): events with a script, and those of a single town, hero or army.

use h4_formats::map_script::Event;
use h4_state::{GameState, Player, Resources, TimedEvent};

/// What an event has brought to the player whose turn begins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gift {
    pub message: String,
    /// What the map gives or, below zero, takes.
    pub resources: Resources,
}

/// An event of the map file for the state. `None` if it has a script, which we can't run: half
/// of an event could be worse than none.
pub fn from_map(event: &Event) -> Option<TimedEvent> {
    // what does nothing is an empty sequence of actions
    let script = &event.script;
    if script.kind != "seq" || !script.children.is_empty() {
        return None;
    }
    Some(TimedEvent {
        message: event.message.clone(),
        resources: event.resources,
        first_day: event.first_day.into(),
        repeat: event.repeat.into(),
        colors: event.players,
        for_people: event.flags & 1 != 0,
        for_computer: event.flags & 2 != 0,
    })
}

/// The turn of the current player begins: whatever the map has planned for them today.
pub fn begin_turn(state: &mut GameState) -> Vec<Gift> {
    let day = state.day;
    let Some(player) = state.players.get_mut(state.current_player) else { return Vec::new() };
    let mut gifts = Vec::new();
    for event in &state.timed_events {
        if !comes_on(event, day) || !is_for(event, player) {
            continue;
        }
        for (purse, amount) in player.resources.iter_mut().zip(event.resources) {
            // nobody can owe anything (`3e40f0`)
            *purse = purse.saturating_add(amount).max(0);
        }
        gifts.push(Gift { message: event.message.clone(), resources: event.resources });
    }
    gifts
}

fn comes_on(event: &TimedEvent, day: u32) -> bool {
    match day.checked_sub(event.first_day) {
        None => false,
        Some(0) => true,
        Some(since) => event.repeat != 0 && since % event.repeat == 0,
    }
}

fn is_for(event: &TimedEvent, player: &Player) -> bool {
    let who = if player.human { event.for_people } else { event.for_computer };
    who && event.colors >> player.color & 1 == 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use h4_state::map::AdventureMap;

    /// A person plays color 0, the computer color 1.
    fn game(event: TimedEvent) -> GameState {
        let player = |color| Player {
            color,
            team: color,
            human: color == 0,
            resources: [100, 5, 0, 0, 0, 0, 0],
            gold_fraction: 0,
            alive: true,
        };
        let mut g = GameState::new(AdventureMap::new(8, 1), vec![player(0), player(1)]);
        g.timed_events = vec![event];
        g
    }

    /// The days of the first thirty on which this player gets something.
    fn days(event: &TimedEvent, player: usize) -> Vec<u32> {
        let mut g = game(event.clone());
        g.current_player = player;
        (1..=30)
            .filter(|&day| {
                g.day = day;
                !begin_turn(&mut g).is_empty()
            })
            .collect()
    }

    #[test]
    fn comes_on_its_days_to_those_it_is_for() {
        let once = TimedEvent { first_day: 1, colors: 0b11_1111, for_computer: true, ..TimedEvent::default() };
        assert_eq!(days(&once, 1), [1]);
        assert!(days(&once, 0).is_empty(), "not for people");
        let weekly = TimedEvent { first_day: 7, repeat: 7, for_people: true, ..once.clone() };
        assert_eq!(days(&weekly, 0), [7, 14, 21, 28]);
        assert_eq!(days(&weekly, 1), [7, 14, 21, 28]);
        assert!(days(&TimedEvent { colors: 0b01, ..once }, 1).is_empty(), "for another color");
    }

    #[test]
    fn gives_and_takes() {
        let event = TimedEvent {
            message: "a storm".into(),
            resources: [50, -10, 0, 0, 0, 0, 3],
            first_day: 1,
            colors: 1,
            for_people: true,
            ..TimedEvent::default()
        };
        let mut g = game(event);
        let gifts = begin_turn(&mut g);
        assert_eq!(gifts, [Gift { message: "a storm".into(), resources: [50, -10, 0, 0, 0, 0, 3] }]);
        assert_eq!(g.players[0].resources, [150, 0, 0, 0, 0, 0, 3]);
        assert_eq!(g.players[1].resources, [100, 5, 0, 0, 0, 0, 0]);
    }
}
