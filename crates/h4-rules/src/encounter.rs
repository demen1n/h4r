//! Two armies of the map have met, and before they fight a hero may win over some of the enemy's
//! creatures by charm or diplomacy, and a much weaker enemy may run away.
//!
//! The rules are the game's (`122540`, `121760`, `409fe0`; `decomp/monster_join.md`). There is
//! no chance in them, and monsters have no temper of their own: only strength and skills count.
//! They are the same whoever wanted the battle, the army that came or the owner of a zone; what
//! matters is who came, which is the attacker of the battle.
//!
//! Whoever runs the game asks before every battle between two armies that stand on the map, in
//! this order:
//!
//! ```text
//! if let Some(offers) = encounter::offers(&state, attacker, defender, &tables) {
//!     // a person chooses in a window, the computer with `map_ai::choose_offer`; then
//!     // perhaps: encounter::accept(&mut state, attacker, defender, approach, &tables)
//! }
//! // nobody may be left of the defender now
//! if encounter::wants_to_run(&state, attacker, defender, &tables) {
//!     // the person decides: encounter::let_run(&mut state, attacker, defender, &tables)
//! }
//! // otherwise the battle
//! ```

use h4_state::army::{Army, ArmyId, Bonuses, Hero, MapArmy, Slot, Stack, SLOTS};
use h4_state::{GameState, Pos};

use crate::abilities::{self, MECHANICAL, UNDEAD};
use crate::armies::add_member;
use crate::artifact_effects::skill_power;
use crate::battle::morale::alignment_relation;
use crate::battle::rewards::hero_experience_value;
use crate::creatures::CreatureStats;
use crate::equipment;
use crate::hero_stats::skill::{CHARM, DIPLOMACY};
use crate::hero_stats::stats_of_hero;
use crate::heroes::BASE_CLASSES;
use crate::movement::{self, hostile, living, obstacle, Obstacle, DIRECTIONS};
use crate::neutral_turn::value;
use crate::tables::Tables;
use crate::vision;

/// How a hero wins creatures over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Approach {
    /// They come for nothing.
    Charm,
    /// They come for half of what it costs to hire them.
    Diplomacy,
}

impl Approach {
    pub fn skill(self) -> u8 {
        match self {
            Approach::Charm => CHARM,
            Approach::Diplomacy => DIPLOMACY,
        }
    }
}

/// Who would come over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// The slot of the hero who has persuaded them.
    pub hero: usize,
    pub stacks: Vec<Stack>,
    /// In gold; nothing for charm.
    pub price: i32,
}

/// What an army can choose from. One of the two at most, never both.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Offers {
    pub charm: Option<Offer>,
    pub diplomacy: Option<Offer>,
}

impl Offers {
    pub fn by(&self, approach: Approach) -> Option<&Offer> {
        match approach {
            Approach::Charm => self.charm.as_ref(),
            Approach::Diplomacy => self.diplomacy.as_ref(),
        }
    }
}

/// Creatures have changed sides.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Joined {
    pub stacks: Vec<Stack>,
    pub price: i32,
    /// Those that found no room stand beside as an army of their own.
    pub new_army: Option<ArmyId>,
    /// Those for whom there was no place at all.
    pub lost: Vec<Stack>,
    /// Nobody is left of the enemy, and there is nobody to fight.
    pub nobody_left: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinError {
    /// There is no such offer (any more).
    NoOffer,
    TooExpensive,
}

impl std::fmt::Display for JoinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            JoinError::NoOffer => "nobody offers that",
            JoinError::TooExpensive => "not enough gold",
        })
    }
}

/// Only an army worth this many times the enemy, in experience, impresses anybody.
const IMPRESSIVE: i64 = 3;
/// An enemy this many times weaker runs (VA `0x97aca0`).
const HOPELESS: f64 = 5.;
/// A player with so many armies can't have another one (`3e1d60`).
const MOST_ARMIES: usize = 8;
/// The power of charm by mastery, in percent (VA `0x9891e8`). Diplomacy has twice as much.
const SKILL_POWER: [i32; 5] = [15, 20, 25, 30, 35];
/// How much experience an offer may be worth, by mastery (VA `0x97aa6c`, `0x97aa84`).
const CHARM_WORTH: [i32; 5] = [60, 120, 180, 240, 300];
const DIPLOMACY_WORTH: [i32; 5] = [120, 240, 360, 480, 600];
/// Creatures that never change sides: the mermaid and the sea monster.
const LOYAL: [usize; 2] = [0x26, 0x34];
/// What [`alignment_relation`] says about opposed alignments.
const OPPOSED: usize = 3;

/// How strong a hero's charm or diplomacy is, with artifacts (`3321e0`). They work without the
/// skill too.
fn power(hero: &Hero, approach: Approach) -> i32 {
    let skill = hero.skills.get(&approach.skill()).map_or(0, |&mastery| SKILL_POWER[usize::from(mastery).min(4)]);
    let skill = if approach == Approach::Diplomacy { 2 * skill } else { skill };
    skill + skill_power(hero, approach.skill())
}

/// The slot of the living hero who is best at it, the first of equals, and its power (`241700`).
fn best_hero(army: &Army, approach: Approach) -> Option<(usize, i32)> {
    let mut best: Option<(usize, i32)> = None;
    for (slot, member) in living(army) {
        let Slot::Hero(hero) = member else { continue };
        // a hero who has no hit points left doesn't speak
        let stands = stats_of_hero(hero).is_ok_and(|stats| hero.wounds < stats.hit_points);
        let power = power(hero, approach);
        if stands && power > best.map_or(0, |(_, power)| power) {
            best = Some((slot, power));
        }
    }
    best
}

/// What the enemy's own heroes take away from an offer, by the powers of their charm and
/// diplomacy.
fn resistance(approach: Approach, charm: i32, diplomacy: i32) -> i32 {
    let resistance = diplomacy.max(2 * charm);
    match approach {
        Approach::Charm => resistance / 2,
        Approach::Diplomacy => resistance,
    }
}

/// How much experience the creatures in an offer may be worth together: a tenth more for each
/// level of the hero.
fn most_worth(approach: Approach, mastery: Option<u8>, level: u32) -> i32 {
    let table = match approach {
        Approach::Charm => CHARM_WORTH,
        Approach::Diplomacy => DIPLOMACY_WORTH,
    };
    // only artifacts speak for a hero without the skill: that is as much as basic mastery
    let basic = table[usize::from(mastery.unwrap_or(0)).min(4)];
    let levels = i32::try_from(level).unwrap_or(i32::MAX).saturating_sub(1);
    basic + levels.saturating_mul(basic) / 10
}

/// How many creatures of a stack come over. What they are worth is taken from `worth_left`.
fn how_many(count: i32, experience: i32, percent: i32, worth_left: &mut i32) -> i32 {
    let wanted = i64::from(count) * i64::from(percent) / 100;
    // the game would divide by zero here; no creature is worth nothing
    let affordable = worth_left.checked_div(experience).unwrap_or(0);
    let number = i32::try_from(wanted).unwrap_or(i32::MAX).min(affordable).max(0);
    *worth_left -= number * experience;
    number
}

/// What an army is worth in experience (`240d00`). Dead heroes count as well.
fn worth(army: &Army, creatures: &[CreatureStats]) -> i64 {
    let worth = |member: &Slot| match member {
        Slot::Creatures(s) => i64::from(s.count) * i64::from(experience_of(s.creature, creatures)),
        Slot::Hero(h) => hero_experience_value(h.level),
    };
    army.slots.iter().flatten().map(worth).sum()
}

fn experience_of(creature: usize, creatures: &[CreatureStats]) -> i32 {
    creatures.get(creature).map_or(0, |c| c.experience)
}

/// The creatures of an army, each kind once, in the order of its slots: whoever makes an offer
/// speaks to the kind and not to the stack.
fn kinds(army: &Army) -> Vec<Stack> {
    let mut kinds: Vec<Stack> = Vec::new();
    for stack in army.stacks().filter(|s| s.count > 0) {
        match kinds.iter_mut().find(|k| k.creature == stack.creature) {
            Some(kind) => kind.count = kind.count.saturating_add(stack.count),
            None => kinds.push(*stack),
        }
    }
    kinds
}

/// Whether creatures listen to this at all.
fn listens(creature: usize, approach: Approach, company: &[usize], creatures: &[CreatureStats]) -> bool {
    if LOYAL.contains(&creature) {
        return false;
    }
    match approach {
        Approach::Charm => !abilities::of_creature(creature).iter().any(|a| [UNDEAD, MECHANICAL].contains(a)),
        // nobody takes money to serve beside the enemies of their kind
        Approach::Diplomacy => creatures
            .get(creature)
            .is_some_and(|c| company.iter().all(|&member| alignment_relation(member, c.alignment) != OPPOSED)),
    }
}

/// The alignments of everybody in an army, dead heroes too.
fn alignments(army: &Army, creatures: &[CreatureStats]) -> Vec<usize> {
    let alignment = |member: &Slot| match member {
        Slot::Creatures(s) => creatures.get(s.creature).map(|c| c.alignment),
        Slot::Hero(h) => BASE_CLASSES.get(h.class).map(|c| c.alignment),
    };
    army.slots.iter().flatten().filter_map(alignment).collect()
}

/// Two armies that stand on the map and are enemies. A garrison isn't spoken to.
fn who_meet(state: &GameState, came: ArmyId, met: ArmyId) -> Option<(&MapArmy, &MapArmy)> {
    let (came, met) = (state.army(came)?, state.army(met)?);
    let outside = came.garrison_of.is_none() && met.garrison_of.is_none();
    (outside && hostile(state, came.owner, met.owner)).then_some((came, met))
}

/// Who of the enemy `met` would change sides to the army that `came` to it (`121760`). The enemy
/// may be neutral or belong to a player. `None` if nobody would.
pub fn offers(state: &GameState, came: ArmyId, met: ArmyId, tables: &Tables) -> Option<Offers> {
    let (came, met) = who_meet(state, came, met)?;
    came.owner?;
    let creatures = tables.creatures.as_slice();
    if worth(&came.army, creatures) < IMPRESSIVE * worth(&met.army, creatures) {
        return None;
    }
    let [charm, diplomacy] =
        [Approach::Charm, Approach::Diplomacy].map(|approach| best_hero(&met.army, approach).map_or(0, |(_, power)| power));
    let company = alignments(&came.army, creatures);
    let offer = |approach| {
        let (slot, power) = best_hero(&came.army, approach)?;
        let percent = power - resistance(approach, charm, diplomacy);
        let Some(Slot::Hero(hero)) = &came.army.slots[slot] else { return None };
        if percent <= 0 {
            return None;
        }
        let mut worth_left = most_worth(approach, hero.skills.get(&approach.skill()).copied(), hero.level);
        let mut stacks = Vec::new();
        for kind in kinds(&met.army).into_iter().filter(|k| listens(k.creature, approach, &company, creatures)) {
            let count = how_many(kind.count, experience_of(kind.creature, creatures), percent, &mut worth_left);
            if count > 0 {
                stacks.push(Stack { count, ..kind });
            }
        }
        let price = match approach {
            Approach::Charm => 0,
            Approach::Diplomacy => stacks.iter().map(|s| tables.creature_cost(s.creature)[0].saturating_mul(s.count)).sum::<i32>() / 2,
        };
        (!stacks.is_empty()).then_some(Offer { hero: slot, stacks, price })
    };
    let offers = Offers { charm: offer(Approach::Charm), diplomacy: offer(Approach::Diplomacy) };
    (offers != Offers::default()).then_some(offers)
}

/// The creatures come over. They join their own kind or take an empty slot; for the rest there is
/// a new army beside, if there can be one.
///
/// (In the game a person first decides in a window who stays and who goes into the new army;
/// without that window we always send the newcomers.) Whoever runs the game looks at
/// [`crate::standing`] afterwards: the enemy may have lost its last army.
pub fn accept(state: &mut GameState, came: ArmyId, met: ArmyId, approach: Approach, tables: &Tables) -> Result<Joined, JoinError> {
    let offers = offers(state, came, met, tables).ok_or(JoinError::NoOffer)?;
    let offer = offers.by(approach).ok_or(JoinError::NoOffer)?;
    let owner = state.army(came).and_then(|a| a.owner).ok_or(JoinError::NoOffer)?;
    let player = state.player_mut(owner).ok_or(JoinError::NoOffer)?;
    if player.resources[0] < offer.price {
        return Err(JoinError::TooExpensive);
    }
    // nobody gets the gold
    player.resources[0] -= offer.price;

    let mut joined = Joined { stacks: offer.stacks.clone(), price: offer.price, ..Joined::default() };
    if let Some(enemy) = state.army_mut(met) {
        for stack in &joined.stacks {
            leave(enemy, *stack);
        }
        joined.nobody_left = living(&enemy.army).next().is_none();
    }
    let mut homeless = Vec::new();
    for &stack in &joined.stacks {
        let rested = rested(stack, &tables.creatures);
        let Some(army) = state.army_mut(came) else { continue };
        if !add_member(&mut army.army, &mut army.movement_left, Slot::Creatures(stack), rested, &Bonuses::default()) {
            homeless.push(stack);
        }
    }
    if joined.nobody_left {
        remove_beaten(state, came, met, tables);
    }
    if !homeless.is_empty() {
        joined.new_army = place_beside(state, came, &homeless, &tables.creatures);
        if joined.new_army.is_none() {
            joined.lost = homeless;
        }
    }
    vision::refresh(state, &tables.creatures);
    Ok(joined)
}

fn rested(stack: Stack, creatures: &[CreatureStats]) -> f32 {
    movement::raw_movement(&Slot::Creatures(stack), creatures) as f32
}

/// So many creatures of a kind leave an army, from its first stacks on (`122450`).
fn leave(army: &mut MapArmy, leaving: Stack) {
    let mut left = leaving.count;
    for slot in 0..SLOTS {
        let Some(Slot::Creatures(stack)) = &mut army.army.slots[slot] else { continue };
        if stack.creature != leaving.creature {
            continue;
        }
        let gone = left.min(stack.count);
        stack.count -= gone;
        left -= gone;
        if stack.count <= 0 {
            army.army.slots[slot] = None;
            army.army.bonuses[slot] = Bonuses::default();
            army.movement_left[slot] = 0.;
            army.growth_remainder[slot] = 0;
        }
    }
}

/// An army of these creatures on the first free tile around `beside` (`2b5670`). `None` if there
/// is no such tile or the player has too many armies.
fn place_beside(state: &mut GameState, beside: ArmyId, stacks: &[Stack], creatures: &[CreatureStats]) -> Option<ArmyId> {
    let army = state.army(beside)?;
    let owner = army.owner;
    let armies = state.armies.iter().filter(|a| a.owner == owner && a.garrison_of.is_none()).count();
    if armies >= MOST_ARMIES {
        return None;
    }
    let free = |at: &Pos| state.army_at(*at).is_none() && obstacle(state, army, *at) == Obstacle::None;
    let at = (0..DIRECTIONS.len()).map(|direction| movement::step(army.at, direction)).find(free)?;
    let id = state.add_army(owner, at, Army::of(stacks));
    let new = state.army_mut(id)?;
    for (left, stack) in new.movement_left.iter_mut().zip(stacks) {
        *left = rested(*stack, creatures);
    }
    Some(id)
}

/// The army is gone without a battle; the other one picks up what its heroes had.
fn remove_beaten(state: &mut GameState, winner: ArmyId, beaten: ArmyId, tables: &Tables) -> Vec<usize> {
    let mut heroes: Vec<Hero> = state.army(beaten).map_or(Vec::new(), |a| a.army.heroes().cloned().collect());
    state.remove_army(beaten);
    state.army_mut(winner).map_or(Vec::new(), |a| equipment::plunder(&mut a.army, &mut heroes, &tables.artifacts))
}

/// Whether the neutral army `met` is so much weaker that it would rather run than fight
/// (`122540`). Only people are asked whether they let it: before the computer nobody runs.
pub fn wants_to_run(state: &GameState, came: ArmyId, met: ArmyId, tables: &Tables) -> bool {
    let Some((came, met)) = who_meet(state, came, met) else { return false };
    let by_person = came.owner.and_then(|color| state.player(color)).is_some_and(|player| player.human);
    by_person && met.owner.is_none() && f64::from(value(&met.army, tables)) * HOPELESS <= f64::from(value(&came.army, tables))
}

/// The enemy runs and is never seen again (`409fe0`). Nobody learns anything from that: there is
/// no experience, and nobody to raise. Returns the artifacts its heroes have dropped.
pub fn let_run(state: &mut GameState, came: ArmyId, met: ArmyId, tables: &Tables) -> Vec<usize> {
    let loot = remove_beaten(state, came, met, tables);
    vision::refresh(state, &tables.creatures);
    loot
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::KEYWORDS;

    #[test]
    fn who_is_loyal() {
        assert_eq!(LOYAL.map(|creature| KEYWORDS[creature]), ["mermaid", "sea monster"]);
    }

    /// `tests/join_offer_vectors.tsv`: 1200 offers worked out by the original code.
    #[test]
    fn offers_are_as_large_as_in_the_exe() {
        let vectors = include_str!("../tests/join_offer_vectors.tsv");
        let mut checked = 0;
        for line in vectors.lines().filter(|l| !l.starts_with('#')) {
            let (given, expected) = line.split_once(" -> ").expect("a line has an answer");
            let (approach, given) = given.split_once(' ').expect("a line begins with the skill");
            let approach = if approach == "charm" { Approach::Charm } else { Approach::Diplomacy };
            let mut words = given.split(' ');
            let mut number = || words.next().and_then(|w| w.parse::<i32>().ok()).expect("a number");
            let (power, mastery, level, charm, diplomacy) = (number(), number(), number(), number(), number());
            let stacks: Vec<(i32, i32)> = words
                .map(|w| {
                    let (count, experience) = w.split_once(':').expect("number and experience");
                    (count.parse().expect("a number"), experience.parse().expect("a number"))
                })
                .collect();
            let resistance = resistance(approach, charm, diplomacy);
            let mut worth = most_worth(approach, u8::try_from(mastery).ok(), level.unsigned_abs());
            let mut answer = vec![resistance, worth];
            for (count, experience) in stacks {
                answer.push(how_many(count, experience, power - resistance, &mut worth));
            }
            answer.push(worth);
            let expected: Vec<i32> = expected.split(' ').map(|w| w.parse().expect("a number")).collect();
            assert_eq!(answer, expected, "{line}");
            checked += 1;
        }
        assert_eq!(checked, 1200);
    }
}
