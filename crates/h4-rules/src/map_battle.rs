//! A battle between two armies of the adventure map, from the attack to its result.
//!
//! [`MapBattle::begin`] takes the armies from the game onto a battlefield,
//! [`MapBattle::finish`] writes the result back. What happens in between is up to the
//! caller: [`MapBattle::play_turn`] lets the computer ([`crate::combat_ai`], ours, not the
//! game's) act for whoever's turn it is, on both sides. A battle screen lets it act only
//! for the computer's side: it asks [`MapBattle::begin_turn`] whose turn it is and gives
//! the player's orders to [`MapBattle::battle`] itself ([`crate::battle::action`]).
//!
//! The turns are played one at a time so that a program can keep drawing in between.

use h4_state::army::{ArmyId, MapArmy};
use h4_state::map::terrain;
use h4_state::GameState;

use crate::battle::action::{next_turn, options, perform, ActionReport};
use crate::battle::scenery::Scenery;
use crate::battle::start::{start, BattleFiles};
use crate::battle::state::UnitId;
use crate::battle::{settle, Aftermath, BattleState};
use crate::combat_ai::decide_with;
use crate::creatures::CreatureStats;
use crate::random::GlobalRandom;

/// A guard against two sides that can't reach each other: far more rounds than a real
/// battle takes.
const MAX_ROUNDS: u32 = 200;

/// The last ground of the map that a battlefield cell can have too (subterranean). Rivers,
/// lava, ice and the magic grounds come after it in the list.
const LAST_FIELD_TERRAIN: u8 = 8;
const GRASS: u8 = 1;

pub struct MapBattle {
    pub battle: BattleState,
    /// What stands on the field, for drawing it.
    pub scenery: Scenery,
    attacker: ArmyId,
    defender: ArmyId,
}

impl MapBattle {
    /// Army `attacker` attacks army `defender`. Changes nothing in the game yet; only the
    /// battle's seed is drawn from the game's global generator, as in the game.
    pub fn begin(
        state: &GameState,
        attacker: ArmyId,
        defender: ArmyId,
        creatures: &[CreatureStats],
        files: &BattleFiles,
        rng: &mut GlobalRandom,
    ) -> Result<MapBattle, String> {
        let army = |id| state.army(id).ok_or("no such army on the map");
        let (a, d) = (army(attacker)?, army(defender)?);
        let (battle, scenery) = start(a, d, creatures, ground(state, a, d), rng.next(), files)?;
        Ok(MapBattle { battle, scenery, attacker, defender })
    }

    pub fn is_over(&self) -> bool {
        self.battle.result().is_some()
    }

    /// Whose turn it is, starting the next turn (and round) if nobody's is under way.
    /// `None` when the battle is over.
    ///
    /// An error means the battle can't go on; the armies on the map are still as they
    /// were before it.
    pub fn begin_turn(&mut self) -> Result<Option<UnitId>, String> {
        if self.is_over() {
            return Ok(None);
        }
        if self.battle.turns().active.is_none() {
            next_turn(&mut self.battle)?.ok_or("nobody can act")?;
        }
        Ok(self.battle.turns().active)
    }

    /// Play one unit's turn by the computer and tell what it did. Does nothing when the
    /// battle is over. Errors are as in [`MapBattle::begin_turn`].
    pub fn play_turn(&mut self) -> Result<Option<ActionReport>, String> {
        if self.begin_turn()?.is_none() {
            return Ok(None);
        }
        if self.battle.turns().round > MAX_ROUNDS {
            return Err(format!("no winner after {MAX_ROUNDS} rounds"));
        }
        let options = options(&self.battle)?;
        let decision = decide_with(&self.battle, &options)?;
        perform(&mut self.battle, &options, decision.action).map(Some)
    }

    /// Write the result of the finished battle into the game ([`settle`]).
    pub fn finish(&self, state: &mut GameState, creatures: &[CreatureStats]) -> Result<Aftermath, String> {
        let result = self.battle.result().ok_or("the battle isn't over")?;
        settle(state, self.attacker, self.defender, &result, creatures)
    }
}

/// The ground of the field: that of the defender's tile, or of the attacker's if the
/// defender's is none a field can have (a bridge over water, magic ground). This is ours:
/// the game mixes the ground from the tiles around (#202).
fn ground(state: &GameState, attacker: &MapArmy, defender: &MapArmy) -> u8 {
    [defender, attacker]
        .iter()
        .filter_map(|army| state.map.tile(army.at))
        .map(|tile| tile.terrain)
        .find(|&t| t != terrain::WATER && t <= LAST_FIELD_TERRAIN)
        .unwrap_or(GRASS)
}
