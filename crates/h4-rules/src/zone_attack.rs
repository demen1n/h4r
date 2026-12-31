//! The owner of a zone falls upon an army that has come near: it walks up to it, they fight, and
//! if it is still there it goes back to its place (`f85e0`, `1473e0`, `1474c0`; see
//! `decomp/monster_zones.md`).
//!
//! The battle is for the caller to fight, and all of it takes place before anything else happens
//! in the game: a game can't be saved between [`come`] and [`go_home`].
//!
//! ```text
//! // after a walk of `army` and the battle or the visit it led to
//! if let Some(assault) = zone_attack::come(&mut state, army, &creatures) {
//!     // show how `assault.enemy` walks along `assault.way`, then let them fight:
//!     // `MapBattle::begin(&state, army, assault.enemy, ...)`
//!     let way_back = zone_attack::go_home(&mut state, &assault, &creatures);
//! }
//! ```

use h4_state::army::ArmyId;
use h4_state::{GameState, Pos};

use crate::creatures::CreatureStats;
use crate::movement::{self, who_attacks};
use crate::vision;

/// An enemy that has left its place to attack somebody.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assault {
    /// Who attacks. In the battle it is the defender all the same.
    pub enemy: ArmyId,
    /// The place it goes back to.
    pub home: Pos,
    /// The tiles it has stepped on, up to the one beside its prey. Empty if it stood there
    /// already.
    pub way: Vec<Pos>,
}

/// Whoever attacks `prey` where it stands ([`who_attacks`]) walks up to it. `None`: nobody does.
/// No zone stops the enemy, and its steps cost it nothing (`1471fe`).
///
/// To be asked once after a walk and what it led to, or after a march out of an object; not after
/// the battle with the enemy that came.
pub fn come(state: &mut GameState, prey: ArmyId, creatures: &[CreatureStats]) -> Option<Assault> {
    let enemy = who_attacks(state, prey, creatures)?;
    let home = state.army(enemy)?.at;
    let mut way = movement::way_past_zones(state, enemy, state.army(prey)?.at, creatures)?;
    // the last step would be onto the prey itself
    way.pop();
    // the way to the prey takes the place of the one it remembered
    state.army_mut(enemy)?.goal = None;
    walk(state, enemy, &way, creatures);
    Some(Assault { enemy, home, way })
}

/// After the battle: the enemy goes back to its place, if it has survived. Returns the tiles it
/// steps on. If there is no way any more it stays (`f8b40`).
pub fn go_home(state: &mut GameState, assault: &Assault, creatures: &[CreatureStats]) -> Vec<Pos> {
    let fought_at = assault.way.last().unwrap_or(&assault.home);
    // One that has fled is in its town, and stays there. (Ours: the game doesn't ask, it seems to
    // send it back from there.)
    let stands_there = state.army(assault.enemy).is_some_and(|a| a.at == *fought_at && a.garrison_of.is_none());
    if !stands_there || state.army_at(assault.home).is_some_and(|a| a.id != assault.enemy) {
        return Vec::new();
    }
    let way = movement::way_past_zones(state, assault.enemy, assault.home, creatures).unwrap_or_default();
    walk(state, assault.enemy, &way, creatures);
    way
}

/// The army steps along a way that was just found for it.
fn walk(state: &mut GameState, id: ArmyId, way: &[Pos], creatures: &[CreatureStats]) {
    for &at in way {
        if let Some(army) = state.army_mut(id) {
            army.at = at;
        }
        vision::pass_by(state, id, at);
    }
    if !way.is_empty() {
        vision::refresh(state, creatures);
    }
}
