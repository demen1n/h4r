//! What a finished battle does to the game: losses are written back to the armies on the
//! map, the winner gets experience, raised and resurrected creatures, the loser leaves.
//!
//! The order is the game's (`172e30`, `3fe720`, `3fe830`; `decomp/battle_outcome.md`).
//! The numbers come from [`super::rewards`]. How the battle was fought doesn't matter
//! here: it ends as a [`BattleResult`].

use h4_state::army::{ArmyId, Bonuses, Hero, MapArmy, Slot, Stack, SLOTS};
use h4_state::GameState;

use super::rewards::{
    hero_experience_value, level_for_experience, necromancy, necromancy_percent, resurrected, resurrection_percent, share_experience,
    Killed, Necromancer, RAISED, SKILL_NECROMANCY, SKILL_RESURRECTION,
};
use super::Side;
use crate::abilities::{self, ELEMENTAL, MECHANICAL, UNDEAD};
use crate::armies::{add_member, stand_beside};
use crate::artifact_effects::skill_power;
use crate::bonuses;
use crate::creatures::CreatureStats;
use crate::equipment;
use crate::hero_stats::{keep_health_share, stats_of_hero};
use crate::leaving::{Escape, Leaving};
use crate::magic;
use crate::movement;
use crate::placement::DIFFICULTY_STRENGTH;
use crate::special_buildings;
use crate::tables::Tables;

/// The town type whose grail helps necromancy ([`crate::creatures::TOWN_TYPES`]).
const DEATH: usize = 2;

/// What is left of one army member when the battle ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Left {
    /// Creatures still alive; 1 or 0 for a hero.
    pub count: i32,
    /// Damage a hero carries away. A creature's wounds are gone after the battle.
    pub wounds: i32,
    /// Spell points a hero has left. Those of creatures are full again in the next battle.
    pub spell_points: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BattleResult {
    /// The side with someone left; `None` if both were destroyed.
    pub winner: Option<Side>,
    /// By side and army slot; `None` for a slot that took no part (empty, a dead hero).
    pub left: [[Option<Left>; SLOTS]; 2],
    /// The army that lost wasn't destroyed, it left the battle.
    pub escape: Option<Escape>,
}

/// A hero who gained experience.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeroGain {
    pub slot: usize,
    pub experience: i32,
    /// The level after the battle and how many levels were gained.
    pub level: u32,
    pub levels_gained: u32,
}

/// What [`settle`] did, for messages and tests.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Aftermath {
    /// The army that won and stays on the map.
    pub winner: Option<ArmyId>,
    /// Armies taken off the map: the loser, or both.
    pub removed: Vec<ArmyId>,
    /// The loser left the battle and is at a town now.
    pub escaped: Option<(ArmyId, Escape)>,
    /// Creatures lost per slot (1 for a dead hero): attacker, defender.
    pub losses: [[i32; SLOTS]; 2],
    /// Experience the winner's heroes shared, already scaled by the difficulty.
    pub experience: i32,
    pub heroes: Vec<HeroGain>,
    /// Own creatures the resurrection skill brought back.
    pub resurrected: Vec<Stack>,
    /// Creatures raised by necromancy, also those who found no room.
    pub raised: Option<Stack>,
    /// The raised had no room in a person's army, and stand beside it as a new one. The person
    /// may choose who does: [`crate::exchange::Exchange::full_army`].
    pub new_army: Option<ArmyId>,
    /// The raised had no room, and no place either.
    pub homeless: Option<Stack>,
    /// Heroes of the army that lost. The game makes them prisoners in the winner's
    /// nearest town; our state has no prisons yet, so they only stand here.
    pub fallen_heroes: Vec<Hero>,
    /// Artifacts taken from them.
    pub loot: Vec<usize>,
}

fn index(side: Side) -> usize {
    match side {
        Side::Attacker => 0,
        Side::Defender => 1,
    }
}

/// Write the result of the battle between two armies of the map into the game.
///
/// An error means the armies or the result don't fit together (an unknown creature, no
/// such army); the game is then left as it was.
pub fn settle(
    state: &mut GameState,
    attacker: ArmyId,
    defender: ArmyId,
    result: &BattleResult,
    tables: &Tables,
) -> Result<Aftermath, String> {
    let creatures = tables.creatures.as_slice();
    if attacker == defender {
        return Err("an army cannot battle itself".into());
    }
    let mut out = Aftermath::default();
    // Work on copies, so that an error halfway changes nothing.
    let mut armies = [attacker, defender].map(|id| state.army(id).cloned());
    let mut lost: [Vec<Slot>; 2] = Default::default();
    for (side, army) in armies.iter_mut().enumerate() {
        let army = army.as_mut().ok_or("no such army on the map")?;
        lost[side] = write_back(army, &result.left[side], &mut out.losses[side])?;
    }
    let [Some(a), Some(d)] = armies else { return Err("no such army on the map".into()) };

    let Some(side) = result.winner else {
        // Nobody left on either side: both armies are gone.
        state.remove_army(attacker);
        state.remove_army(defender);
        out.fallen_heroes = a.army.heroes().chain(d.army.heroes()).cloned().collect();
        out.removed = vec![attacker, defender];
        return Ok(out);
    };
    let (mut won, mut beaten) = match side {
        Side::Attacker => (a, d),
        Side::Defender => (d, a),
    };
    if result.escape.is_some() {
        // The heroes who died come back to life at once, in the town (`3fcd40`): the winner
        // gets nothing for them.
        lost[1 - index(side)].retain(|slot| matches!(slot, Slot::Creatures(_)));
        for (slot, member) in beaten.army.slots.iter().enumerate() {
            if matches!(member, Some(Slot::Hero(_))) {
                out.losses[1 - index(side)][slot] = 0;
            }
        }
    }
    let own_losses = &lost[index(side)];
    let killed = &lost[1 - index(side)];

    // First the skills, then the experience: a level gained now doesn't help them.
    if let Some(hero) = best_hero(&won, SKILL_RESURRECTION)? {
        let percent = skill_percent(&hero, SKILL_RESURRECTION).unwrap_or(0);
        for slot in own_losses {
            let Slot::Creatures(s) = slot else { continue };
            let back = Stack { count: if has_soul(s.creature) { resurrected(percent, s.count) } else { 0 }, ..*s };
            if back.count > 0 && add_creatures(&mut won, back, creatures) {
                out.resurrected.push(back);
            }
        }
    }
    if let Some(hero) = best_hero(&won, SKILL_NECROMANCY)? {
        let hero = Necromancer {
            mastery: hero.skills[&SKILL_NECROMANCY],
            level: hero.level,
            artifacts_percent: skill_power(&hero, SKILL_NECROMANCY),
            towns_percent: won.owner.map_or(0, |color| special_buildings::necromancy_bonus(state, color)),
            death_grail: won.owner.is_some_and(|color| special_buildings::has_grail(state, color, DEATH)),
        };
        let mut bodies = Vec::new();
        for slot in killed {
            let Slot::Creatures(s) = slot else { continue };
            bodies.push(Killed {
                count: s.count,
                experience: stats_of(creatures, s.creature)?.experience,
                raisable: has_soul(s.creature),
            });
        }
        let mut worth = [0; 3];
        for (worth, creature) in worth.iter_mut().zip(RAISED) {
            *worth = stats_of(creatures, creature)?.experience;
        }
        if let Some((kind, count)) = necromancy(&hero, &bodies, worth) {
            let raised = Stack { creature: RAISED[kind], count };
            out.raised = Some(raised);
            if !add_creatures(&mut won, raised, creatures) {
                out.homeless = Some(raised);
            }
        }
    }

    let human = won.owner.is_some_and(|c| state.players.iter().any(|p| p.color == c && p.human));
    out.experience = experience_for(killed, creatures, human.then_some(state.difficulty))?;
    out.heroes = give_experience(&mut won, out.experience)?;

    if result.escape.is_none() {
        out.fallen_heroes = beaten.army.heroes().cloned().collect();
    }
    out.loot = equipment::plunder(&mut won.army, &mut out.fallen_heroes, &tables.artifacts);
    bonuses::after_battle(&mut won.army);
    let winner = won.id;
    out.winner = Some(winner);
    // Whoever takes a mine or a gate holds it as they like (`421e0`).
    if let Some(object) = beaten.garrison_of.filter(|_| side == Side::Attacker).and_then(|id| state.object_mut(id)) {
        object.sworn = false;
    }
    let paid = won.owner;
    let place = state.army_mut(winner).expect("copied from the state above");
    *place = won;
    // Whoever leaves when all its creatures have fallen, and only summoned ones still stand, has
    // nobody to go to the town.
    let escape = result.escape.filter(|escape| {
        get_away(&mut beaten, escape);
        !beaten.army.is_empty()
    });
    let Some(escape) = escape else {
        out.removed.push(beaten.id);
        state.remove_army(beaten.id);
        raised_stand_beside(state, winner, human, &mut out, creatures);
        return Ok(out);
    };
    for (color, gold) in [(beaten.owner, -escape.price), (paid, escape.price)] {
        if let Some(player) = color.and_then(|c| state.player_mut(c)) {
            player.resources[0] = (player.resources[0] + gold).max(0);
        }
    }
    let id = beaten.id;
    let place = state.army_mut(id).expect("copied from the state above");
    *place = beaten;
    // It has come to the town like any other guest (`496360`).
    let guests = magic::pupils(state, escape.refuge.town, Some(id));
    special_buildings::welcome(state, escape.refuge.town, &guests, tables);
    out.escaped = Some((id, escape));
    raised_stand_beside(state, winner, human, &mut out, creatures);
    Ok(out)
}

/// The raised who found no room begin an army of their own, if there is a place for it. Only a
/// person's: those of the computer are lost (`3fe830`).
fn raised_stand_beside(state: &mut GameState, winner: ArmyId, human: bool, out: &mut Aftermath, creatures: &[CreatureStats]) {
    let Some(raised) = out.homeless.filter(|_| human) else { return };
    out.new_army = stand_beside(state, winner, &[raised], creatures);
    if out.new_army.is_some() {
        out.homeless = None;
    }
}

/// An army leaves the battle for a town (`3fe690`, `3fe550`). It keeps what movement it has.
///
/// In a retreat the game leaves the heroes one hit point each, but heals them in the next
/// moment, as every hero who comes to a town (`403600`); so there is nothing to see of it.
fn get_away(army: &mut MapArmy, escape: &Escape) {
    army.garrison_of = None;
    army.at = escape.refuge.at;
    // it has gone by land, and its ship is lost (`3fe550`)
    army.ship = None;
    bonuses::after_battle(&mut army.army);
    for slot in 0..SLOTS {
        match &mut army.army.slots[slot] {
            Some(Slot::Hero(hero)) => {
                hero.dead = false;
                hero.wounds = 0;
            }
            Some(Slot::Creatures(_)) if escape.how == Leaving::Retreat => empty_slot(army, slot),
            _ => {}
        }
    }
}

/// Nobody is left of this member of the army.
fn empty_slot(army: &mut MapArmy, slot: usize) {
    army.army.slots[slot] = None;
    army.army.bonuses[slot] = Bonuses::default();
    army.movement_left[slot] = 0.;
    army.growth_remainder[slot] = 0;
}

/// Take the losses out of an army (`cea0`, `d010`) and return them: the creatures each
/// stack lost and the heroes who died.
fn write_back(army: &mut MapArmy, left: &[Option<Left>; SLOTS], losses: &mut [i32; SLOTS]) -> Result<Vec<Slot>, String> {
    let mut lost = Vec::new();
    for (i, left) in left.iter().enumerate() {
        let Some(left) = left else { continue };
        match &mut army.army.slots[i] {
            Some(Slot::Creatures(s)) => {
                if !(0..=s.count).contains(&left.count) {
                    return Err(format!("{} of {} creatures left after the battle", left.count, s.count));
                }
                losses[i] = s.count - left.count;
                if losses[i] > 0 {
                    lost.push(Slot::Creatures(Stack { count: losses[i], ..*s }));
                }
                s.count = left.count;
                if s.count == 0 {
                    empty_slot(army, i);
                }
            }
            Some(Slot::Hero(h)) => {
                let full = hit_points(h)?;
                // the game writes the points back before it looks who died (`d010`)
                h.spell_points = left.spell_points;
                if left.count <= 0 {
                    losses[i] = 1;
                    lost.push(Slot::Hero(h.clone()));
                    h.dead = true;
                    h.wounds = full;
                } else if (0..full).contains(&left.wounds) {
                    h.wounds = left.wounds;
                } else {
                    return Err(format!("a living hero with {} wounds of {full}", left.wounds));
                }
            }
            None => return Err(format!("slot {i} fought but is empty on the map")),
        }
    }
    Ok(lost)
}

fn stats_of(creatures: &[CreatureStats], creature: usize) -> Result<&CreatureStats, String> {
    creatures.get(creature).ok_or_else(|| format!("missing creature stats for {creature}"))
}

fn hit_points(hero: &Hero) -> Result<i32, String> {
    Ok(stats_of_hero(hero)?.hit_points)
}

/// Creatures that necromancy and resurrection work on.
fn has_soul(creature: usize) -> bool {
    !abilities::of_creature(creature).iter().any(|a| [UNDEAD, MECHANICAL, ELEMENTAL].contains(a))
}

/// The power of a skill that works after a battle, with artifacts; `None` without the skill.
fn skill_percent(hero: &Hero, skill: u8) -> Option<i32> {
    let mastery = *hero.skills.get(&skill)?;
    let artifacts = skill_power(hero, skill);
    Some(match skill {
        SKILL_RESURRECTION => resurrection_percent(mastery, artifacts),
        _ => necromancy_percent(mastery, artifacts),
    })
}

/// The living hero best at `skill` by its power, the first of equals (`241700`).
fn best_hero(army: &MapArmy, skill: u8) -> Result<Option<Hero>, String> {
    let mut best: Option<(i32, &Hero)> = None;
    for hero in army.army.heroes().filter(|h| !h.dead) {
        let Some(power) = skill_percent(hero, skill) else { continue };
        if hero.wounds < hit_points(hero)? && best.is_none_or(|(p, _)| power > p) {
            best = Some((power, hero));
        }
    }
    Ok(best.map(|(_, h)| h.clone()))
}

/// Add creatures to an army (`240c00`, `23f5d0`): to the first stack of the same kind,
/// otherwise to the first empty slot. False if there is no room; they are then lost.
fn add_creatures(army: &mut MapArmy, new: Stack, creatures: &[CreatureStats]) -> bool {
    // New creatures come rested, but without any bonus, and a stack they join loses its own.
    let new = Slot::Creatures(new);
    let rested = movement::raw_movement(&new, creatures) as f32;
    add_member(&mut army.army, &mut army.movement_left, new, rested, &Bonuses::default())
}

/// Experience for everyone killed. For a person's army it depends on the difficulty
/// (`3fe830`): the harder the game, the less; the computer always gets all of it.
fn experience_for(killed: &[Slot], creatures: &[CreatureStats], difficulty: Option<usize>) -> Result<i32, String> {
    let mut total = 0i64;
    for slot in killed {
        total += match slot {
            Slot::Creatures(s) => i64::from(stats_of(creatures, s.creature)?.experience) * i64::from(s.count),
            Slot::Hero(h) => hero_experience_value(h.level),
        };
    }
    if let Some(difficulty) = difficulty {
        let divisor = DIFFICULTY_STRENGTH.get(difficulty).ok_or("unknown difficulty")?;
        total = (total as f64 / divisor + 0.5) as i64;
    }
    i32::try_from(total).map_err(|_| "battle experience overflow".into())
}

/// Share the experience among the living heroes and raise their levels (`240e40`,
/// `32bc30`).
pub(crate) fn give_experience(army: &mut MapArmy, amount: i32) -> Result<Vec<HeroGain>, String> {
    let levels = std::array::from_fn(|i| match &army.army.slots[i] {
        Some(Slot::Hero(h)) if !h.dead => Some(h.level),
        _ => None,
    });
    let shares = share_experience(amount, levels);
    let mut gains = Vec::new();
    for (slot, (member, share)) in army.army.slots.iter_mut().zip(shares).enumerate() {
        let Some(Slot::Hero(hero)) = member else { continue };
        if hero.dead || share <= 0 {
            continue;
        }
        hero.experience = hero.experience.saturating_add(share.unsigned_abs());
        let gained = raise_level(hero);
        gains.push(HeroGain { slot, experience: share, level: hero.level, levels_gained: gained });
    }
    Ok(gains)
}

/// Bring the hero's level up to its experience; returns the levels gained. Each level
/// also gives a skill to choose: here they are only counted, see [`crate::skills`].
pub(crate) fn raise_level(hero: &mut Hero) -> u32 {
    let reached = level_for_experience(hero.experience);
    let mut gained = 0;
    while hero.level < reached {
        keep_health_share(hero, |hero| hero.level += 1);
        hero.skill_choices += 1;
        gained += 1;
    }
    gained
}
