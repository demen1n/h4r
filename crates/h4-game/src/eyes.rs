//! What the person at the screen may see. The rules know what each team sees
//! (`h4_rules::vision`); this says whose eyes the screen has now, and lets the land open up
//! with the figure on screen, which lags behind its army in the state.

use h4_rules::creatures::CreatureStats;
use h4_rules::vision;
use h4_state::army::{ArmyId, MapArmy};
use h4_state::fog::Sight;
use h4_state::{Color, GameState, Pos};

pub struct Eyes {
    /// `false`: everything is shown, as if there were no fog (`H4_FOG=0`).
    pub fog: bool,
    /// The team that looks at the screen; `None`: nobody who may see anything.
    team: Option<u8>,
    sight: Sight,
}

impl Eyes {
    /// Nothing is seen until the first [`Eyes::update`].
    pub fn new(state: &GameState) -> Eyes {
        Eyes { fog: true, team: None, sight: Sight::new(&state.map) }
    }

    /// Another game begins.
    pub fn forget(&mut self, state: &GameState) {
        *self = Eyes { fog: self.fog, ..Eyes::new(state) };
    }

    /// Look again. `walking`: the figure under way and the tile it is on. `covered`: the map is
    /// hidden until the next person sits down.
    pub fn update(&mut self, state: &GameState, creatures: &[CreatureStats], walking: Option<(ArmyId, Pos)>, covered: bool) {
        let team = viewer(state).filter(|_| !covered);
        let own = walking.filter(|(id, _)| team.is_some() && state.team_of(state.army(*id).and_then(|a| a.owner)) == team);
        match team {
            // The land opens up around the figure. What it saw on its way stays known, so this
            // goes on from the last frame.
            Some(team) if own.is_some() && self.team == Some(team) => {
                vision::look_around(state, team, creatures, own, &mut self.sight)
            }
            _ => match team.and_then(|team| state.sight.get(&team)) {
                Some(sight) if *sight == self.sight => {}
                Some(sight) => self.sight = sight.clone(),
                None if self.team.is_some() || team.is_some() => self.sight = Sight::new(&state.map),
                None => {}
            },
        }
        self.team = team;
    }

    /// What is known, or `None` if there is no fog.
    pub fn sight(&self) -> Option<&Sight> {
        self.fog.then_some(&self.sight)
    }

    pub fn explored(&self, at: Pos) -> bool {
        self.sight().is_none_or(|s| s.explored(at))
    }

    pub fn visible(&self, at: Pos) -> bool {
        self.sight().is_none_or(|s| s.visible(at))
    }

    /// Whether an army shows when it is at `at`: where it stands, or where its figure is.
    pub fn see(&self, state: &GameState, army: &MapArmy, at: Pos) -> bool {
        let own = || self.team.is_some() && state.team_of(army.owner) == self.team;
        self.sight().is_none_or(|sight| own() || vision::notices(sight, at, &army.army))
    }
}

/// Whose purse and armies the screen may tell about: the person whose turn it is, or in the
/// computer's turn the only person there is.
pub fn person(state: &GameState) -> Option<Color> {
    let current = state.players.get(state.current_player)?;
    if current.human {
        return Some(current.color);
    }
    let mut people = state.players.iter().filter(|p| p.human);
    people.next().filter(|_| people.next().is_none()).map(|p| p.color)
}

/// The team that may look now: that of the person whose turn it is. In the computer's turn
/// people watch if they are all of one team; otherwise one would see what only another may.
fn viewer(state: &GameState) -> Option<u8> {
    let current = state.players.get(state.current_player)?;
    if current.human {
        return Some(current.team);
    }
    let mut teams = state.players.iter().filter(|p| p.human).map(|p| p.team);
    let first = teams.next()?;
    teams.all(|team| team == first).then_some(first)
}

/// Whether people play against each other at this screen.
pub fn people_are_rivals(state: &GameState) -> bool {
    let mut teams = state.players.iter().filter(|p| p.human && p.alive).map(|p| p.team);
    let first = teams.next();
    teams.any(|team| Some(team) != first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use h4_state::army::Army;
    use h4_state::map::AdventureMap;
    use h4_state::Player;

    fn game(humans: [bool; 3]) -> GameState {
        let player = |(color, human)| Player { color, team: color, human, resources: [0; 7], gold_fraction: 0, alive: true };
        let players = (0..).zip(humans).map(player).collect();
        GameState::new(AdventureMap::new(8, 1), players)
    }

    #[test]
    fn nobody_looks_over_anothers_shoulder() {
        // one person: they watch the computer from where they stand
        let mut g = game([true, false, false]);
        assert_eq!((viewer(&g), person(&g)), (Some(0), Some(0)));
        g.current_player = 1;
        assert_eq!((viewer(&g), person(&g)), (Some(0), Some(0)));
        // two: each sees their own turn, and the computer's nobody
        let mut g = game([true, true, false]);
        assert!(people_are_rivals(&g));
        for (player, sees) in [(0, Some(0)), (1, Some(1)), (2, None)] {
            g.current_player = player;
            assert_eq!((viewer(&g), person(&g)), (sees, sees));
        }
    }

    #[test]
    fn the_map_is_covered_between_two_people() {
        let mut g = game([true, true, false]);
        let at = Pos { level: 0, row: 4, col: 4 };
        let army = g.add_army(Some(0), at, Army::default());
        let mut sight = Sight::new(&g.map);
        sight.see(at, 0);
        g.sight.insert(0, sight);
        let mut eyes = Eyes::new(&g);
        eyes.update(&g, &[], None, false);
        let army = g.army(army).unwrap();
        assert!(eyes.visible(at) && eyes.see(&g, army, at));
        eyes.update(&g, &[], None, true);
        assert!(!eyes.explored(at) && !eyes.see(&g, army, at));
        eyes.fog = false;
        assert!(eyes.explored(at) && eyes.see(&g, army, at));
    }
}
