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

use h4_state::army::ArmyId;
use h4_state::GameState;

use crate::battle::action::{next_turn, options, perform, Performed};
use crate::battle::berserk;
use crate::battle::ground::{BattleGround, BattlePlace};
use crate::battle::ground_heights::Heights;
use crate::battle::scenery::Scenery;
use crate::battle::start::{start, BattleFiles};
use crate::battle::state::UnitId;
use crate::battle::{settle, Aftermath, BattleState};
use crate::combat_ai::decide_with;
use crate::creatures::CreatureStats;
use crate::random::GlobalRandom;
use crate::special_buildings;
use crate::tables::Tables;

/// A guard against two sides that can't reach each other: far more rounds than a real
/// battle takes.
const MAX_ROUNDS: u32 = 200;

pub struct MapBattle {
    pub battle: BattleState,
    /// What stands on the field, for drawing it.
    pub scenery: Scenery,
    /// How far the ground is raised, for drawing it.
    pub heights: Heights,
    pub attacker: ArmyId,
    pub defender: ArmyId,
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
        let seed = rng.next();
        // That the battle is on the defender's tile is our reading, not found in the exe. On
        // a bridge the game fights on a deck over a river from a backdrop we don't use yet
        // (#222), so for now it's the ground of the banks.
        let place = BattlePlace { at: d.at, on_bridge: false, siege: false };
        let ground = BattleGround::from_map(&state.map, place, seed);
        let (mut battle, scenery) = start(a, d, creatures, &ground, seed, files)?;
        battle.set_dampening([a, d].map(|army| special_buildings::dampening(state, army)));
        Ok(MapBattle { battle, scenery, heights: ground.heights, attacker, defender })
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
            // Nobody is right if poison has just killed the last one of a side.
            if next_turn(&mut self.battle)?.is_none() && !self.is_over() {
                return Err("nobody can act".into());
            }
        }
        Ok(self.battle.turns().active)
    }

    /// Play one unit's turn by the computer and tell what it did. Does nothing when the
    /// battle is over. Errors are as in [`MapBattle::begin_turn`].
    pub fn play_turn(&mut self) -> Result<Option<Performed>, String> {
        if self.begin_turn()?.is_none() {
            return Ok(None);
        }
        if self.battle.turns().round > MAX_ROUNDS {
            return Err(format!("no winner after {MAX_ROUNDS} rounds"));
        }
        let options = options(&self.battle)?;
        if let Some(done) = berserk::take_turn(&mut self.battle, &options)? {
            return Ok(Some(done));
        }
        let decision = decide_with(&self.battle, &options)?;
        perform(&mut self.battle, &options, decision.action).map(Some)
    }

    /// Write the result of the finished battle into the game ([`settle`]).
    pub fn finish(&self, state: &mut GameState, tables: &Tables) -> Result<Aftermath, String> {
        let result = self.battle.result().ok_or("the battle isn't over")?;
        settle(state, self.attacker, self.defender, &result, tables)
    }
}
