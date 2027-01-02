//! A battle between two armies of the adventure map, from the attack to its result.
//!
//! [`MapBattle::begin`] takes the armies from the game onto a battlefield,
//! [`MapBattle::finish`] writes the result back. What happens in between is up to the
//! caller: [`MapBattle::play_turn`] lets the computer ([`crate::combat_ai`], ours, not the
//! game's) act for whoever's turn it is, on both sides. A battle screen lets it act only
//! for the computer's side: it asks [`MapBattle::begin_turn`] whose turn it is and gives
//! the player's orders to [`MapBattle::battle`] itself ([`crate::battle::action`]).
//!
//! A side may also leave before the end ([`crate::leaving`]): a person's by
//! [`MapBattle::leave`], the computer's by itself in [`MapBattle::play_turn`].
//!
//! The turns are played one at a time so that a program can keep drawing in between.

use h4_state::army::{ArmyId, MapArmy, SLOTS};
use h4_state::map::Content;
use h4_state::{GameState, Pos};

use crate::battle::action::{next_turn, options, perform, ActionReport, Performed};
use crate::battle::berserk;
use crate::battle::ground::{BattleGround, BattlePlace};
use crate::battle::ground_beyond::Beyond;
use crate::battle::ground_heights::Heights;
use crate::battle::scenery::Scenery;
use crate::battle::siege::{self, Castle};
use crate::battle::start::{start, BattleFiles};
use crate::battle::state::UnitId;
use crate::battle::{settle, Aftermath, BattleResult, BattleState, Side};
use crate::combat_ai::{decide_with, is_hopeless};
use crate::leaving::{self, Escape, Leaving, Refusal, WayOut};
use crate::random::GlobalRandom;
use crate::special_buildings;
use crate::tables::Tables;
use crate::movement;
use crate::vision;

/// The purpose of the die that tells whether the computer leaves (`1e1bc0`).
const DESPAIR: u32 = 0xa;

/// A guard against two sides that can't reach each other: far more rounds than a real
/// battle takes.
const MAX_ROUNDS: u32 = 200;

pub struct MapBattle {
    pub battle: BattleState,
    /// What stands on the field, for drawing it.
    pub scenery: Scenery,
    /// How far the ground is raised, for drawing it.
    pub heights: Heights,
    /// The land beside the field, for the picture too.
    pub beyond: Beyond,
    pub attacker: ArmyId,
    pub defender: ArmyId,
    /// Where each side could go, the attacker's first.
    pub ways_out: [WayOut; 2],
    /// What the members of the armies cost in a surrender, by side and slot.
    costs: [[i32; SLOTS]; 2],
    /// The side that has left, and how.
    escape: Option<(Side, Escape)>,
    /// The sides whose surrender a person is asked about ([`MapBattle::offer`]). The others
    /// always take the money: so does the game's computer.
    pub answers: [bool; 2],
    /// The side that waits for the enemy's answer.
    offer: Option<Side>,
    /// The sides led by the computer that will leave a hopeless battle. Each tries it once.
    may_despair: [bool; 2],
    /// On the second difficulty it leaves only every other such battle.
    stubborn: bool,
    /// Those that try to get away when their offer is refused.
    led_by_computer: [bool; 2],
}

/// The tile whose surroundings the battle is fought on: the defender's. If somebody is at sea the
/// game fights on their decks, which we don't have yet (#197); for now they meet on dry land, that of
/// the army that stands there or else of the nearest shore.
fn field_of(state: &GameState, attacker: &MapArmy, defender: &MapArmy) -> Pos {
    if let Some(ashore) = [defender, attacker].into_iter().find(|army| !movement::is_at_sea(state, army)) {
        return ashore.at;
    }
    let sea = defender.at;
    let land = |at: &Pos| state.map.tile(*at).is_some_and(|t| t.inside && !t.is_water());
    // squares around the tile, each a little larger
    let around = |far: i32| {
        let tiles = (-far..=far).flat_map(move |row| (-far..=far).map(move |col| (row, col)));
        let edge = tiles.filter(move |(row, col)| row.abs().max(col.abs()) == far);
        edge.map(|(row, col)| Pos { row: sea.row + row, col: sea.col + col, ..sea })
    };
    (1..state.map.size).find_map(|far| around(far).find(land)).unwrap_or(sea)
}

impl MapBattle {
    /// Army `attacker` attacks army `defender`. If the owner of a zone fell upon somebody
    /// ([`crate::movement::who_attacks`]), it is the defender all the same. Changes nothing in the game yet; only the
    /// battle's seed is drawn from the game's global generator, as in the game.
    pub fn begin(
        state: &GameState,
        attacker: ArmyId,
        defender: ArmyId,
        tables: &Tables,
        files: &BattleFiles,
        rng: &mut GlobalRandom,
    ) -> Result<MapBattle, String> {
        let army = |id| state.army(id).ok_or("no such army on the map");
        let (a, d) = (army(attacker)?, army(defender)?);
        let seed = rng.next();
        // The battle is on the defender's tile (`122500`, `1473e0`); for a garrison that is our
        // reading. On a bridge the game fights on a deck over a river from a backdrop we don't use yet
        // (#222), so for now it's the ground of the banks.
        let castle = castle_of(state, d, files)?;
        let place = BattlePlace { at: field_of(state, a, d), on_bridge: false, siege: castle.is_some() };
        let mut ground = BattleGround::from_map(&state.map, place, seed);
        let (mut battle, scenery) = start(a, d, &tables.creatures, &mut ground, castle.as_ref(), seed, files)?;
        battle.set_dampening([a, d].map(|army| special_buildings::dampening(state, army)));
        // The easiest computer fights to the end (`1e1bc0`), and nobody leaves for a person.
        let led_by_computer =
            [a, d].map(|army| army.owner.and_then(|c| state.player(c)).is_some_and(|p| !p.human));
        Ok(MapBattle {
            battle,
            scenery,
            heights: ground.heights,
            beyond: ground.beyond,
            attacker,
            defender,
            ways_out: leaving::ways_out(state, a, d, &tables.creatures),
            costs: [a, d].map(|army| leaving::costs(army, tables)),
            escape: None,
            answers: [false; 2],
            offer: None,
            may_despair: led_by_computer.map(|computer| computer && state.difficulty > 0),
            stubborn: state.difficulty == 1,
            led_by_computer,
        })
    }

    pub fn is_over(&self) -> bool {
        self.result().is_some()
    }

    /// How the battle ended; `None` while it goes on.
    pub fn result(&self) -> Option<BattleResult> {
        match self.escape {
            Some((side, escape)) => {
                Some(BattleResult { winner: Some(side.other()), left: self.battle.left(), escape: Some(escape) })
            }
            None => self.battle.result(),
        }
    }

    /// What the surrender of this side costs now.
    pub fn price(&self, side: Side) -> i32 {
        leaving::price(&self.battle, side, &self.costs[index(side)])
    }

    /// Whether this side can leave now, and what comes of it (`17a470`, `17b0b0`).
    pub fn way_out(&self, side: Side, how: Leaving) -> Result<Escape, Refusal> {
        let way = &self.ways_out[index(side)];
        let refuge = way.by(how)?;
        if let Some(refusal) = leaving::forbidden(&self.battle, side, how) {
            return Err(refusal);
        }
        let price = if how == Leaving::Surrender { self.price(side) } else { 0 };
        if price > way.gold {
            return Err(Refusal::TooExpensive { price });
        }
        Ok(Escape { how, refuge, price })
    }

    /// This side leaves, and the battle is over. A surrender to somebody who [answers]
    /// waits for the answer, unless a charmer or a diplomat [leaves them no choice].
    ///
    /// [answers]: MapBattle::answers
    /// [leaves them no choice]: leaving::persuades
    pub fn leave(&mut self, side: Side, how: Leaving) -> Result<(), Refusal> {
        let escape = self.way_out(side, how)?;
        if how == Leaving::Surrender && self.answers[index(side.other())] && !leaving::persuades(&self.battle, side) {
            self.offer = Some(side);
        } else {
            self.escape = Some((side, escape));
        }
        Ok(())
    }

    /// The side that offers its surrender. The battle waits for [`MapBattle::answer`].
    pub fn offer(&self) -> Option<Side> {
        self.offer
    }

    /// Take the money or fight on. The computer refused may still retreat.
    pub fn answer(&mut self, accept: bool) {
        let Some(side) = self.offer.take() else { return };
        let how = if accept { Leaving::Surrender } else { Leaving::Retreat };
        if accept || self.led_by_computer[index(side)] {
            // It may be that only the surrender was open to it: then it fights on.
            self.escape = self.way_out(side, how).ok().map(|escape| (side, escape));
        }
    }

    /// The computer leaves a battle it can't win any more: it surrenders if it can pay, else
    /// retreats (`1e1bc0`). Whether it has left or made an offer.
    fn despairs(&mut self, side: Side) -> bool {
        if !self.may_despair[index(side)] || !is_hopeless(&self.battle, side) {
            return false;
        }
        self.may_despair[index(side)] = false;
        if self.stubborn && self.battle.roll(0, index(side) as u32, DESPAIR) % 100 >= 50 {
            return false;
        }
        self.leave(side, Leaving::Surrender).or_else(|_| self.leave(side, Leaving::Retreat)).is_ok()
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
    /// battle is over or waits for an [answer](MapBattle::answer). `None` also when the
    /// computer leaves the battle instead. Errors are as in [`MapBattle::begin_turn`].
    pub fn play_turn(&mut self) -> Result<Option<Performed>, String> {
        let Some(unit) = self.begin_turn()? else { return Ok(None) };
        if self.offer.is_some() {
            return Ok(None);
        }
        let side = self.battle.unit(unit).ok_or("unknown battle unit")?.controller();
        if self.despairs(side) {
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

    /// For a game that people play: [`MapBattle::play_turn`] failed because of a mistake in
    /// our rules, so the unit whose turn it was defends instead. One broken turn must not
    /// cost a person the whole battle. `play_turn` itself still fails, and so do the tests
    /// and measurements that call it. Gives the error back if the battle really can't go on.
    pub fn defend_after(&mut self, error: String) -> Result<Option<Performed>, String> {
        let active = self.battle.turns().active.and_then(|id| self.battle.unit(id));
        // Without the limit of rounds such a battle might never end.
        let Some(unit) = active.filter(|u| u.alive() && self.battle.turns().round <= MAX_ROUNDS) else {
            return Err(error);
        };
        log::error!("BUG in the battle rules, {} ({:?}) defends instead: {error}", unit.model_name()?, unit.id);
        // A failed action has left the battle as it was before it.
        self.battle.defend()?;
        Ok(Some(Performed { report: ActionReport::Defended, reborn: Vec::new() }))
    }

    /// Write the result of the finished battle into the game ([`settle`]).
    pub fn finish(&self, state: &mut GameState, tables: &Tables) -> Result<Aftermath, String> {
        let result = self.result().ok_or("the battle isn't over")?;
        let after = settle(state, self.attacker, self.defender, &result, tables)?;
        // Somebody is gone, or in another town now, or has learned to see farther.
        vision::refresh(state, &tables.creatures);
        Ok(after)
    }
}

/// The castle an army defends: that of the town whose garrison it is.
fn castle_of(state: &GameState, defender: &MapArmy, files: &BattleFiles) -> Result<Option<Castle>, String> {
    let Some(read) = files.castle else { return Ok(None) };
    let town = match defender.garrison_of.and_then(|id| state.object(id)).map(|object| &object.content) {
        Some(Content::Town(town)) => town,
        _ => return Ok(None),
    };
    let Some(name) = siege::castle_name(town) else { return Ok(None) };
    Ok(Some(Castle { level: siege::level_of(town), parts: read(&name)? }))
}

fn index(side: Side) -> usize {
    match side {
        Side::Attacker => 0,
        Side::Defender => 1,
    }
}
