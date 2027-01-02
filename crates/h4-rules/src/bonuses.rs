//! What the members of an army have for a while (`decomp/bonuses.md`): luck and morale until
//! the next battle, movement for some days, and spells for heroes that wait for the battle.
//! Fountains, stables and such on the map give them, and three buildings of towns.
//!
//! Every member of an army has its own ([`h4_state::army::Bonuses`]): they go with it to
//! another army, and both parts of a stack that is split keep them all. Dead heroes get
//! them too: in the game any member that isn't an empty stack counts.

use h4_state::army::{Army, ArmyId, Bonus, BonusSource, Bonuses, Boost, MapArmy, Slot, SLOTS};
use h4_state::map::Content;
use h4_state::GameState;

use crate::abilities::{self, MECHANICAL, UNDEAD};
use crate::battle::morale::alignment_relation;
use crate::creatures::CreatureStats;
use crate::effects::effect;
use crate::heroes::BASE_CLASSES;
use crate::map_magic;
use crate::objects::VisitEvent;
use crate::random::GlobalRandom;

/// What a source gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gives {
    /// These until the next battle, only to who has nothing from this source yet.
    UntilBattle(&'static [(Boost, i32)]),
    /// Movement points every day for so many days, today included.
    Movement { amount: i32, days: u32 },
    /// One point of luck or of morale, by chance.
    LuckOrMorale,
    /// This terrain is like the native one for so many days.
    NativeLand { terrain: u8, days: u32 },
    /// Morale until the next battle, to those of the temple's alignment and its neighbours.
    Faith { alignment: u8 },
}

/// What each source gives (`35d600`..`35d770` and `35e3d0` for luck and morale, `48620` for
/// movement, `495b30` for the buildings of towns).
pub fn gives(source: BonusSource) -> Gives {
    use BonusSource::*;
    use Boost::{Luck, Morale};
    match source {
        Oyster | CloverField | FaerieRing | FountainOfFortune => Gives::UntilBattle(&[(Luck, 1)]),
        DolphinSchool | Rainbow => Gives::UntilBattle(&[(Luck, 2)]),
        Buoy | FountainOfYouth => Gives::UntilBattle(&[(Morale, 1)]),
        Abbey => Gives::UntilBattle(&[(Morale, 2)]),
        BlattnerStone => Gives::UntilBattle(&[(Morale, 1), (Luck, 1)]),
        IdolOfFortune => Gives::LuckOrMorale,
        Stables => Gives::Movement { amount: 500, days: 7 },
        Oasis => Gives::Movement { amount: 1000, days: 1 },
        WateringHole => Gives::Movement { amount: 750, days: 1 },
        RallyFlag => Gives::Movement { amount: 100, days: 28 },
        Temple { alignment } => Gives::Faith { alignment },
        // `488e0`
        Pathfinders { terrain } => Gives::NativeLand { terrain, days: 7 },
    }
}

/// Who lends horses, and for which terrain (`488e0`): volcanic, snow, sand, rough and swamp.
pub const PATHFINDERS: [(&str, u8); 5] =
    [("brimstone_lodge", 4), ("winter_lodge", 5), ("desert_hut", 6), ("barbarians_camp", 2), ("wet_log_inn", 3)];

/// The alignments that have temples.
pub const TEMPLES: [&str; 5] = ["life", "order", "death", "chaos", "nature"];

/// What an object of the map with this type and subtype gives to those who come, if it is one
/// of the sources of bonuses.
pub fn content_of(type_name: &str, major: &str) -> Option<Content> {
    use BonusSource::*;
    let fountain = |spells: &[u8]| Some(Content::HeroFountain { spells: spells.to_vec() });
    let source = match (type_name, major) {
        ("oyster", _) => Oyster,
        ("clover_field", _) => CloverField,
        ("dolphin_school", _) => DolphinSchool,
        ("faerie_ring", _) => FaerieRing,
        ("rainbow", _) => Rainbow,
        ("temple", _) => Temple { alignment: TEMPLES.iter().position(|t| *t == major)? as u8 },
        ("pathfinder", _) => Pathfinders { terrain: PATHFINDERS.iter().find(|(name, _)| *name == major)?.1 },
        ("buoy", _) => Buoy,
        ("blattner_stone", _) => BlattnerStone,
        ("idol_of_fortune", _) => IdolOfFortune,
        ("movement_booster", "stables") => Stables,
        ("movement_booster", "oasis") => Oasis,
        ("movement_booster", "watering_hole") => WateringHole,
        ("movement_booster", "rally_flag") => RallyFlag,
        ("fountain", "fountain_of_fortune") => FountainOfFortune,
        ("fountain", "fountain_of_youth") => FountainOfYouth,
        // the other four are for heroes (`41420`)
        ("fountain", "fountain_of_strength") => return fountain(&[effect::STRENGTH]),
        ("fountain", "spring_of_speed") => return fountain(&[effect::SPEED]),
        ("fountain", "fountain_of_vigor") => return fountain(&[effect::HEALTH_BOOST]),
        ("fountain", "pool_of_power") => return fountain(&[effect::HEALTH_BOOST, effect::STRENGTH]),
        _ => return None,
    };
    Some(Content::Bonus(source))
}

/// Give a member luck or morale until its next battle. `false` if it has some from this source
/// already (`251e30`, `251520`).
pub fn add_until_battle(member: &mut Bonuses, source: BonusSource, gives: &[(Boost, i32)]) -> bool {
    if member.has_from(source) {
        return false;
    }
    member.list.extend(gives.iter().map(|&(boost, amount)| Bonus { source, boost, amount, days_left: None }));
    true
}

/// Give a member movement for some days, and add it to what is `left` for today (`241af0`,
/// `251ac0`). If it still has this bonus, only its days start anew, so coming to the stables
/// every day doesn't help to walk further. `false` if nothing changed at all.
pub fn add_movement(member: &mut Bonuses, left: &mut f32, source: BonusSource, amount: i32, days: u32) -> bool {
    match member.list.iter_mut().find(|b| b.source == source && b.boost == Boost::Movement) {
        Some(old) if old.days_left < Some(days) => {
            old.days_left = Some(days);
            true
        }
        Some(_) => false,
        None => {
            *left = (*left + amount as f32).max(0.);
            member.list.push(Bonus { source, boost: Boost::Movement, amount, days_left: Some(days) });
            true
        }
    }
}

/// Make a terrain like the native one of a member for so many days (`251ac0`). `false` if
/// nothing changed.
fn add_native_land(member: &mut Bonuses, source: BonusSource, terrain: u8, days: u32) -> bool {
    match member.list.iter_mut().find(|b| b.source == source) {
        Some(old) => old.days_left.replace(days) < Some(days),
        None => {
            member.list.push(Bonus { source, boost: Boost::NativeLand(terrain), amount: 1, days_left: Some(days) });
            true
        }
    }
}

/// A day has passed: some bonuses end (`250ca0`). The movement for the new day is worked out
/// after this.
pub fn new_day(army: &mut Army) {
    for member in &mut army.bonuses {
        member.list.retain_mut(|bonus| match &mut bonus.days_left {
            Some(days) => {
                *days = days.saturating_sub(1);
                *days > 0
            }
            None => true,
        });
    }
}

/// A battle has ended for this army (`251da0`; the spells go when the battle begins, `1eb050`,
/// which here can't be told apart: the game sees a battle only when it is over). Spells that only
/// work on the map stay: they have no flag for battles.
pub fn after_battle(army: &mut Army) {
    for member in &mut army.bonuses {
        member.list.retain(|bonus| bonus.days_left.is_some());
        member.spells.retain(|spell| map_magic::ON_THE_MAP.contains(spell));
    }
}

/// Creatures join a stack of their kind: it keeps only what both had, for the shorter of the
/// two times (`23ce30`). So recruits take the luck away from a stack that has drunk from a
/// fountain.
pub fn merge(stack: &mut Bonuses, joining: &Bonuses) {
    stack.list.retain_mut(|bonus| {
        let same = |b: &&Bonus| (b.source, b.boost, b.amount) == (bonus.source, bonus.boost, bonus.amount);
        let Some(other) = joining.list.iter().find(same) else { return false };
        bonus.days_left = bonus.days_left.min(other.days_left);
        true
    });
    stack.spells.retain(|spell| joining.spells.contains(spell));
}

/// Slots of an army that somebody is in, dead heroes too.
pub(crate) fn members(army: &Army) -> impl Iterator<Item = usize> + '_ {
    (0..SLOTS).filter(|&slot| match &army.slots[slot] {
        Some(Slot::Creatures(stack)) => stack.count > 0,
        Some(Slot::Hero(_)) => true,
        None => false,
    })
}

/// What a prayer in a temple does for a member (`72370`): 2 morale for the temple's own, 1 for
/// its neighbours. `None`: it doesn't pray in such a temple at all.
fn faith(member: &Slot, temple: u8, creatures: &[CreatureStats]) -> Option<i32> {
    let alignment = match member {
        Slot::Hero(hero) if hero.dead => return None,
        Slot::Hero(hero) => BASE_CLASSES.get(hero.class)?.alignment,
        Slot::Creatures(stack) => creatures.get(stack.creature)?.alignment,
    };
    match alignment_relation(alignment, usize::from(temple)) {
        0 => Some(2),
        1 => Some(1),
        _ => None,
    }
}

/// The undead and the mechanical have no morale to raise, though they don't mind the temple.
fn is_soulless(member: &Slot) -> bool {
    matches!(member, Slot::Creatures(s) if abilities::of_creature(s.creature).iter().any(|a| [UNDEAD, MECHANICAL].contains(a)))
}

/// An army prays in a temple (`72370`). `Err(true)`: nobody here could get morale, but there is
/// somebody who prays in such temples. `Err(false)`: nobody does.
fn prayers(army: &Army, source: BonusSource, temple: u8, creatures: &[CreatureStats]) -> Result<Vec<(usize, i32)>, bool> {
    let believers: Vec<(usize, i32)> = members(army)
        .filter_map(|slot| Some((slot, faith(army.slots[slot].as_ref()?, temple, creatures)?)))
        .collect();
    let gains = |&(slot, _): &(usize, i32)| {
        !army.bonuses[slot].has_from(source) && !army.slots[slot].as_ref().is_some_and(is_soulless)
    };
    let raised: Vec<(usize, i32)> = believers.iter().copied().filter(gains).collect();
    if raised.is_empty() { Err(!believers.is_empty()) } else { Ok(raised) }
}

/// The members that would get something from `source` now.
pub fn takers(army: &Army, source: BonusSource, creatures: &[CreatureStats]) -> Vec<usize> {
    if let Gives::Faith { alignment } = gives(source) {
        let raised = prayers(army, source, alignment, creatures).unwrap_or_default();
        return raised.into_iter().map(|(slot, _)| slot).collect();
    }
    let gains = |&slot: &usize| {
        let has = army.bonuses[slot].list.iter().find(|b| b.source == source);
        match (gives(source), has) {
            (_, None) => true,
            (Gives::Movement { days, .. } | Gives::NativeLand { days, .. }, Some(bonus)) => bonus.days_left < Some(days),
            (_, Some(_)) => false,
        }
    };
    members(army).filter(gains).collect()
}

/// Everybody in an army takes what `source` gives: `gifts` until the next battle, or movement.
/// Tells the slots of those who got something.
fn give_all(army: &mut MapArmy, source: BonusSource, gives: Gives, gifts: &[(Boost, i32)]) -> Vec<usize> {
    let mut slots: Vec<usize> = members(&army.army).collect();
    slots.retain(|&slot| {
        let member = &mut army.army.bonuses[slot];
        match gives {
            Gives::Movement { amount, days } => add_movement(member, &mut army.movement_left[slot], source, amount, days),
            Gives::NativeLand { terrain, days } => add_native_land(member, source, terrain, days),
            _ => add_until_battle(member, source, gifts),
        }
    });
    slots
}

/// A town gives its guests what its building has: stables, abbey or rainbow. The first slot
/// that got something, if any did.
pub fn from_town(army: &mut MapArmy, source: BonusSource) -> Option<usize> {
    let gives = gives(source);
    let gifts = if let Gives::UntilBattle(gifts) = gives { gifts } else { &[] };
    give_all(army, source, gives, gifts).first().copied()
}

/// What an army has found in a temple.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prayer {
    /// Somebody has more morale until the next battle.
    Heard,
    /// Nobody gets anything by praying once more.
    Enough,
    /// Nobody here believes in what the temple is for.
    Strange,
}

fn pray(army: &mut Army, source: BonusSource, temple: u8, creatures: &[CreatureStats]) -> Prayer {
    match prayers(army, source, temple, creatures) {
        Ok(raised) => {
            for (slot, morale) in raised {
                add_until_battle(&mut army.bonuses[slot], source, &[(Boost::Morale, morale)]);
            }
            Prayer::Heard
        }
        Err(true) => Prayer::Enough,
        Err(false) => Prayer::Strange,
    }
}

/// An army has come to a place that gives bonuses (`35da50`, `48390`, `488e0`, `72370`).
pub fn visit(
    state: &mut GameState,
    army: ArmyId,
    source: BonusSource,
    creatures: &[CreatureStats],
    rng: &mut GlobalRandom,
) -> VisitEvent {
    let gives = gives(source);
    let luck_or_morale;
    let gifts: &[(Boost, i32)] = match gives {
        Gives::UntilBattle(gifts) => gifts,
        Gives::Movement { .. } | Gives::NativeLand { .. } => &[],
        Gives::Faith { alignment } => {
            let army = state.army_mut(army);
            return army.map_or(VisitEvent::Nothing, |a| VisitEvent::Prayed(pray(&mut a.army, source, alignment, creatures)));
        }
        Gives::LuckOrMorale => {
            // The idol rolls every time, even if nobody can have more from it (`35e480`).
            luck_or_morale = [(if rng.next() % 2 == 1 { Boost::Luck } else { Boost::Morale }, 1)];
            &luck_or_morale
        }
    };
    let Some(army) = state.army_mut(army) else { return VisitEvent::Nothing };
    if give_all(army, source, gives, gifts).is_empty() {
        return VisitEvent::NothingMore;
    }
    match gives {
        Gives::Movement { amount, days } => VisitEvent::Bonus { gifts: vec![(Boost::Movement, amount)], days: Some(days) },
        Gives::NativeLand { terrain, days } => VisitEvent::Bonus { gifts: vec![(Boost::NativeLand(terrain), 1)], days: Some(days) },
        _ => VisitEvent::Bonus { gifts: gifts.to_vec(), days: None },
    }
}

/// The living heroes of an army whom a fountain with these spells would help.
pub fn drinkers(army: &Army, spells: &[u8]) -> Vec<usize> {
    let helps = |slot: &usize| {
        matches!(&army.slots[*slot], Some(Slot::Hero(h)) if !h.dead)
            && spells.iter().any(|s| !army.bonuses[*slot].spells.contains(s))
    };
    (0..SLOTS).filter(helps).collect()
}

/// An army has come to a fountain that puts spells on heroes (`41420`).
pub fn drink(state: &mut GameState, army: ArmyId, spells: &[u8]) -> VisitEvent {
    let Some(army) = state.army_mut(army).map(|a| &mut a.army) else { return VisitEvent::Nothing };
    if !army.heroes().any(|h| !h.dead) {
        return VisitEvent::NeedsHero;
    }
    let drinkers = drinkers(army, spells);
    for &slot in &drinkers {
        army.bonuses[slot].spells.extend(spells);
    }
    if drinkers.is_empty() { VisitEvent::NothingMore } else { VisitEvent::Enchanted { spells: spells.to_vec() } }
}
