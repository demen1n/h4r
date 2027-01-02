//! Visiting the objects of the adventure map: taking what lies there, making mines, mills,
//! dwellings and towns one's own, and what they give every day. From the exe, see
//! `decomp/economy.md`.
//!
//! An army visits an object by stepping through one of its doors
//! ([`crate::movement::MoveEvent::Entered`]). If somebody hostile guards it, there is a
//! battle first; the winner calls [`visit`] again.
//!
//! Those that teach are in [`crate::teachers`] and [`crate::academies`], those that help for a
//! while in [`crate::bonuses`], those that give back spell points in [`crate::mana`], what floats in
//! the sea in [`crate::sea_finds`]. Not here yet: everything else one can visit (the sphinx, quests...).

use h4_state::army::{Army, ArmyId, Boost, Hero, Skill, Slot};
use h4_state::map::{Content, Gem, ObjectId, SeaFind};
use h4_state::{Color, GameState, Pos, Resources};

use crate::academies;
use crate::magic;
use crate::mana;
use crate::artifact_effects::{worn_effects, Does};
use crate::banks;
use crate::bonuses::{self, Prayer};
use crate::battle::outcome::{give_experience, HeroGain};
use crate::equipment;
use crate::hero_stats::skill;
use crate::passages;
use crate::placement::{weekly_gift, windmill_gift};
use crate::random::GlobalRandom;
use crate::sea_finds;
use crate::ships;
use crate::special_buildings::{self, Gift};
use crate::tables::Tables;
use crate::teachers;
use crate::towns::{self, TownError};
use crate::vision;

/// What a mine gives its owner every day, by material (VA `0x98cbb8`).
pub const MINE_PRODUCTION: Resources = [1000, 2, 2, 1, 1, 1, 1];

/// A dwelling's stock counts creatures in this many parts (`879c0`).
pub const STOCK_UNIT: i32 = 14;

/// What visiting an object did.
#[derive(Debug, Clone, PartialEq)]
pub enum VisitEvent {
    /// The player got this much of a material.
    Received { material: usize, amount: i32 },
    /// A hero has an artifact now, worn if its place was free.
    Found { artifact: usize, hero_slot: usize },
    /// This floated in the sea, and the army has it now. A bottle only tells its message.
    FromTheSea(SeaFind),
    /// The heroes learned.
    Learned { heroes: Vec<HeroGain> },
    /// The object belongs to the army's player now; to nobody if the army is neutral.
    Captured { object: ObjectId, from: Option<Color> },
    /// A chest: [`open_chest`] with the player's choice.
    ChestChoice { object: ObjectId, gold: i32, experience: i32 },
    /// A gem and several heroes: [`use_gem`] with the player's choice.
    GemChoice { object: ObjectId, gem: Gem },
    /// A gem made a hero better.
    Improved { gem: Gem, hero_slot: usize },
    /// A town taught a hero something.
    TownGave { army: ArmyId, slot: usize, gift: Gift },
    /// A town, a dwelling or a mine of the player: its window can be opened.
    Opened { object: ObjectId },
    /// An altar: [`teachers::use_altar`] with the hero the player chooses.
    AltarChoice { object: ObjectId },
    /// A library or a veterans' guild: [`teachers::attend_school`] with each hero the player
    /// pays for.
    SchoolChoice { object: ObjectId },
    /// A place that teaches new skills: [`academies::take_lesson`].
    AcademyChoice { object: ObjectId },
    /// A tree of knowledge: [`academies::use_tree`] with each hero the player pays for.
    TreeChoice { object: ObjectId },
    /// A mana vortex: [`mana::use_vortex`] with the hero the player chooses.
    VortexChoice { object: ObjectId },
    /// A well has given spell points to the heroes in these slots.
    Recharged { heroes: Vec<usize> },
    /// The army has prayed in a temple.
    Prayed(Prayer),
    /// A hero knows a skill, or knows it better.
    SkillLearned { hero_slot: usize, skill: Skill },
    /// A shrine taught a hero its spell.
    SpellLearned { hero_slot: usize, spell: u8 },
    /// There is a teacher but nobody here it could teach. A shrine still tells its spell.
    NobodyLearns { spell: Option<u8> },
    /// A creature bank that somebody has emptied, and nobody has settled in it again.
    BankEmpty,
    /// The army got this for so many days (today is the first), or until its next battle.
    Bonus { gifts: Vec<(Boost, i32)>, days: Option<u32> },
    /// These spells will be on the heroes in the next battle.
    Enchanted { spells: Vec<u8> },
    /// More of the map is known now.
    Revealed,
    /// A passage asks where to go: [`passages::travel`] to one of [`passages::exits`]. It asks
    /// even if there is only one.
    ExitChoice { object: ObjectId },
    /// A passage has brought the army here. It stands there now, and an enemy near by may
    /// attack it.
    Carried { to: Pos },
    /// This army stands at the only places where one could come out: the visitor attacks it.
    /// It hasn't moved.
    ExitHeld { defender: ArmyId },
    /// The same with an own army: they can exchange troops through the passage.
    ExitShared { with: ArmyId },
    /// An own or an ally's army has to go away from the exit first.
    ExitBlocked { by: ArmyId },
    /// There is no place to stand at the other end.
    NoRoomAtExit,
    /// The other end of the passage doesn't exist (any more), or this is only an exit.
    LeadsNowhere,
    /// A trading post lets its guest exchange materials ([`crate::marketplace::trade`]).
    TradingPost { object: ObjectId },
    /// A shipyard of the player's team sells ships: [`ships::buy`].
    Shipyard { object: ObjectId },
    /// Everybody already has what this place gives.
    NothingMore,
    /// Only a hero can take this.
    NeedsHero,
    /// An ally's, or nothing to do here.
    Nothing,
}

/// What a chest's gold is worth in experience (`74f90`).
pub fn chest_experience(gold: i32) -> i32 {
    gold - 500
}

/// Give a player some of a material (`3e40c0`: a debt never goes below nothing).
pub(crate) fn give(state: &mut GameState, color: Color, material: usize, amount: i32) {
    if let Some(have) = state.player_mut(color).and_then(|p| p.resources.get_mut(material)) {
        *have = (*have + amount).max(0);
    }
}

/// Army `army` has come through a door of `object`, and nobody hostile guards it.
pub fn visit(state: &mut GameState, army: ArmyId, object: ObjectId, tables: &Tables, rng: &mut GlobalRandom) -> Vec<VisitEvent> {
    let mut events = enter(state, army, object, tables, rng);
    // Only a town does something for its guests.
    if events.contains(&VisitEvent::Opened { object }) {
        let pupils = magic::pupils(state, object, Some(army));
        let gifts = special_buildings::welcome(state, object, &pupils, tables);
        events.extend(gifts.into_iter().map(|(army, slot, gift)| VisitEvent::TownGave { army, slot, gift }));
    }
    // something has a new owner, or a hero has learned to scout
    vision::refresh(state, &tables.creatures);
    events
}

fn enter(state: &mut GameState, army: ArmyId, object: ObjectId, tables: &Tables, rng: &mut GlobalRandom) -> Vec<VisitEvent> {
    let visitor = state.army(army);
    if visitor.is_some_and(|a| a.owner.is_none()) {
        return disown(state, army, object);
    }
    let Some(color) = visitor.and_then(|a| a.owner) else { return Vec::new() };
    let Some(o) = state.object(object) else { return Vec::new() };
    let owner = o.owner;
    // It has nothing that changes in a game, so there is no [`Content`] of its own: its type is enough.
    if o.type_name == "trading_post" {
        return vec![VisitEvent::TradingPost { object }];
    }
    let content = o.content.clone();
    let hero = state.army(army).and_then(|a| equipment::finder(&a.army));
    let received = |material, amount| VisitEvent::Received { material, amount };
    match content {
        Content::Plain | Content::Eye { .. } => vec![VisitEvent::Nothing],
        Content::Lookout(lookout) => {
            let Some(team) = state.team_of(Some(color)) else { return Vec::new() };
            let before = state.sight.get(&team).cloned();
            vision::look_out(state, team, object, lookout);
            let news = state.sight.get(&team) != before.as_ref();
            vec![if news { VisitEvent::Revealed } else { VisitEvent::NothingMore }]
        }
        Content::Pile { material, amount } => {
            state.remove_object(object);
            give(state, color, material, amount);
            vec![received(material, amount)]
        }
        Content::Campfire { gold, material, amount } => {
            state.remove_object(object);
            give(state, color, 0, gold);
            give(state, color, material, amount);
            vec![received(0, gold), received(material, amount)]
        }
        // creatures alone just take the gold
        Content::Chest { .. } if hero.is_none() => open_chest(state, army, object, false),
        Content::Chest { gold } => vec![VisitEvent::ChestChoice { object, gold, experience: chest_experience(gold) }],
        Content::Artifact { artifact } => {
            let Some(hero_slot) = hero else { return vec![VisitEvent::NeedsHero] };
            state.remove_object(object);
            if let Some(Some(Slot::Hero(h))) = state.army_mut(army).map(|a| &mut a.army.slots[hero_slot]) {
                equipment::give(h, artifact, &tables.artifacts);
            }
            vec![VisitEvent::Found { artifact, hero_slot }]
        }
        // in the game the army shares the potions out in a window of its own
        Content::Wagon { potions } => {
            let Some(hero_slot) = hero else { return vec![VisitEvent::NeedsHero] };
            state.remove_object(object);
            if let Some(Some(Slot::Hero(h))) = state.army_mut(army).map(|a| &mut a.army.slots[hero_slot]) {
                h.backpack.extend(&potions);
            }
            potions.into_iter().map(|artifact| VisitEvent::Found { artifact, hero_slot }).collect()
        }
        Content::SeaFind(_) => vec![sea_finds::take(state, army, object, tables)],
        Content::Gem(gem) => {
            let slots = &state.army(army).expect("found above").army.slots;
            let heroes: Vec<usize> =
                (0..slots.len()).filter(|&i| matches!(&slots[i], Some(Slot::Hero(h)) if !h.dead)).collect();
            match heroes[..] {
                [] => vec![VisitEvent::NeedsHero],
                [only] => use_gem(state, army, object, only),
                _ => vec![VisitEvent::GemChoice { object, gem }],
            }
        }
        Content::Bonus(source) => vec![bonuses::visit(state, army, source, &tables.creatures, rng)],
        Content::HeroFountain { spells } => vec![bonuses::drink(state, army, &spells)],
        Content::Passage { passage, .. } => vec![passages::enter(state, army, object, passage)],
        // its guards are beaten
        Content::Bank(mut bank) => {
            let (materials, found) = banks::plunder(&mut bank, hero.is_some());
            let waiting = !bank.artifacts.is_empty();
            if let Some(o) = state.object_mut(object) {
                o.content = Content::Bank(bank);
            }
            let mut events = Vec::new();
            for (material, amount) in materials.into_iter().enumerate().filter(|&(_, amount)| amount > 0) {
                give(state, color, material, amount);
                events.push(received(material, amount));
            }
            if let Some(hero_slot) = hero {
                for artifact in found {
                    if let Some(Some(Slot::Hero(h))) = state.army_mut(army).map(|a| &mut a.army.slots[hero_slot]) {
                        equipment::give(h, artifact, &tables.artifacts);
                    }
                    events.push(VisitEvent::Found { artifact, hero_slot });
                }
            }
            // In the game creatures carry artifacts too (#302); here those wait for a hero.
            if waiting {
                events.push(VisitEvent::NeedsHero);
            }
            if events.is_empty() {
                events.push(VisitEvent::BankEmpty);
            }
            events
        }
        Content::Teacher { .. } | Content::Shrine { .. } | Content::School { .. } => {
            if hero.is_none() {
                return vec![VisitEvent::NeedsHero];
            }
            teachers::visit(state, army, object, tables)
        }
        Content::Academy(_) | Content::KnowledgeTree { .. } | Content::ManaWell { .. } | Content::ManaVortex { .. } if hero.is_none() => {
            vec![VisitEvent::NeedsHero]
        }
        Content::Academy(_) | Content::KnowledgeTree { .. } => vec![academies::visit(state, army, object)],
        Content::ManaWell { .. } | Content::ManaVortex { .. } => vec![mana::visit(state, army, object)],
        Content::Shipyard | Content::Lighthouse => take_harbor(state, color, object, hero.is_some()),
        Content::Mine { .. } | Content::Town(_) | Content::Dwelling { .. } | Content::Weekly { .. } => {
            if owner == Some(color) {
                return match content {
                    Content::Weekly { .. } => vec![VisitEvent::Nothing],
                    _ => vec![VisitEvent::Opened { object }],
                };
            }
            let team = |c: Color| state.player(c).map(|p| p.team);
            if owner.is_some_and(|c| team(c) == team(color)) {
                return vec![VisitEvent::Nothing];
            }
            // creatures take towns and mines alone, but the miller only talks to heroes
            if hero.is_none() && matches!(content, Content::Weekly { .. }) {
                return vec![VisitEvent::NeedsHero];
            }
            let mut events = vec![VisitEvent::Captured { object, from: owner }];
            // nobody alive guards it, but a dead hero may lie there (prisons: not yet)
            towns::set_garrison(state, object, Army::default());
            if let Some(o) = state.object_mut(object) {
                o.owner = Some(color);
            }
            if let Content::Weekly { days_left: 0, .. } = content {
                events.extend(pay_weekly(state, object, rng));
            }
            if matches!(content, Content::Town(_) | Content::Dwelling { .. }) {
                events.push(VisitEvent::Opened { object });
            }
            events
        }
    }
}

/// An army comes to a shipyard (`69f60`) or a lighthouse (`35bdd0`). A hero makes it its
/// player's if it isn't the team's already, and a shipyard opens its window to the whole team.
fn take_harbor(state: &mut GameState, color: Color, object: ObjectId, has_hero: bool) -> Vec<VisitEvent> {
    let Some(o) = state.object(object) else { return Vec::new() };
    let (from, sells) = (o.owner, matches!(o.content, Content::Shipyard));
    let ours = from.is_some() && state.team_of(from) == state.team_of(Some(color));
    if !ours && !has_hero {
        return vec![VisitEvent::NeedsHero];
    }
    let mut events = Vec::new();
    if !ours {
        if let Some(o) = state.object_mut(object) {
            o.owner = Some(color);
        }
        ships::look_for_lights(state);
        events.push(VisitEvent::Captured { object, from });
    }
    if sells {
        events.push(VisitEvent::Shipyard { object });
    } else if ours {
        events.push(VisitEvent::Nothing);
    }
    events
}

/// A neutral army comes into somebody's building: it becomes nobody's, if a living hero leads
/// the army. Read for mines (`39d3d0`); that the others go the same way is a guess.
fn disown(state: &mut GameState, army: ArmyId, object: ObjectId) -> Vec<VisitEvent> {
    let led = state.army(army).is_some_and(|a| equipment::finder(&a.army).is_some());
    let from = state.object(object).and_then(|o| o.owner);
    if !led || from.is_none() {
        return Vec::new();
    }
    towns::set_garrison(state, object, Army::default());
    if let Some(o) = state.object_mut(object) {
        o.owner = None;
    }
    ships::look_for_lights(state);
    vec![VisitEvent::Captured { object, from }]
}

/// Take the gold of a chest, or let the heroes learn from giving it away.
pub fn open_chest(state: &mut GameState, army: ArmyId, object: ObjectId, learn: bool) -> Vec<VisitEvent> {
    let Some(Content::Chest { gold }) = state.object(object).map(|o| o.content.clone()) else { return Vec::new() };
    let Some(color) = state.army(army).and_then(|a| a.owner) else { return Vec::new() };
    if learn && state.army(army).is_some_and(|a| equipment::finder(&a.army).is_some()) {
        let gains = state.army_mut(army).map(|a| give_experience(a, chest_experience(gold)));
        match gains {
            Some(Ok(heroes)) => {
                state.remove_object(object);
                return vec![VisitEvent::Learned { heroes }];
            }
            Some(Err(e)) => log::warn!("the heroes can't learn: {e}"),
            None => {}
        }
    }
    state.remove_object(object);
    give(state, color, 0, gold);
    vec![VisitEvent::Received { material: 0, amount: gold }]
}

/// A hero takes the power of a gem (`2bfd90`), and the gem is gone. Empty if that slot has no
/// living hero.
pub fn use_gem(state: &mut GameState, army: ArmyId, object: ObjectId, hero_slot: usize) -> Vec<VisitEvent> {
    let Some(&Content::Gem(gem)) = state.object(object).map(|o| &o.content) else { return Vec::new() };
    let slot = state.army_mut(army).and_then(|a| a.army.slots.get_mut(hero_slot));
    let Some(Some(Slot::Hero(hero))) = slot else { return Vec::new() };
    if hero.dead {
        return Vec::new();
    }
    match gem {
        Gem::Opal => magic::raise_most_points(hero, 6),
        Gem::Sapphire => hero.bonuses.defense += 6,
        Gem::Ruby => hero.bonuses.attack += 6,
        Gem::Emerald => hero.bonuses.speed += 2,
    }
    state.remove_object(object);
    vec![VisitEvent::Improved { gem, hero_slot }]
}

/// The week's gift of a mill to its owner, and what it will give in a week (`783e0`, `4ccaf0`).
fn pay_weekly(state: &mut GameState, id: ObjectId, rng: &mut GlobalRandom) -> Option<VisitEvent> {
    let object = state.object_mut(id)?;
    let color = object.owner?;
    let Content::Weekly { source, material, amount, days_left } = &mut object.content else { return None };
    let gift = (*material, *amount);
    (*material, *amount) = match *source {
        Some(source) => weekly_gift(source, rng),
        None => windmill_gift(rng),
    };
    *days_left = 7;
    give(state, color, gift.0, gift.1);
    Some(VisitEvent::Received { material: gift.0, amount: gift.1 })
}

/// The new day of every object (`d8c00`): mines and mills pay, dwellings and towns fill up.
pub fn new_day(state: &mut GameState, tables: &Tables, rng: &mut GlobalRandom) {
    let earned = state.players.iter().map(|p| (p.color, income(state, p.color))).collect::<Vec<_>>();
    special_buildings::pay_interest(state);
    for id in state.objects.iter().map(|o| o.id).collect::<Vec<_>>() {
        let Some(object) = state.object_mut(id) else { continue };
        let owned = object.owner.is_some();
        match &mut object.content {
            Content::Town(_) => towns::new_day(state, id, tables),
            Content::Dwelling { creature, stock } if owned => {
                *stock += tables.creatures.get(*creature).map_or(0, |c| c.weekly_growth);
            }
            Content::Bank(_) => banks::new_day(state, id, tables, rng),
            Content::ManaVortex { days_left } => *days_left = days_left.saturating_sub(1),
            Content::Weekly { days_left, .. } => {
                *days_left = days_left.saturating_sub(1);
                if *days_left == 0 {
                    pay_weekly(state, id, rng);
                }
            }
            _ => {}
        }
    }
    let day = state.day as i32 - 1;
    for (color, mut earned) in earned {
        if state.player(color).is_some_and(|p| !p.human) {
            let bonus = computer_bonus(earned, state.difficulty, day);
            earned.iter_mut().zip(bonus).for_each(|(e, b)| *e += b);
        }
        for (material, amount) in earned.into_iter().enumerate() {
            give(state, color, material, amount);
        }
    }
}

/// What the player's towns, mines and living heroes, in the field and in garrisons, bring for
/// the day that has begun (`3e13e0`).
pub fn income(state: &GameState, color: Color) -> Resources {
    let mut sum = Resources::default();
    for o in state.objects.iter().filter(|o| o.owner == Some(color)) {
        match &o.content {
            Content::Town(town) => sum[0] += towns::income(town),
            Content::Mine { material } => sum[*material] += MINE_PRODUCTION[*material],
            _ => {}
        }
    }
    for army in state.armies.iter().filter(|a| a.owner == Some(color)) {
        for hero in army.army.heroes().filter(|h| !h.dead) {
            let brought = hero_income(hero, state.day as i32 - 1);
            sum.iter_mut().zip(brought).for_each(|(sum, more)| *sum += more);
        }
    }
    sum
}

/// Gold a day for estates by mastery, for a hero of level 1 (VA `0x98902c`).
const ESTATES: [i32; 5] = [100, 200, 300, 400, 500];

/// What mining brings by material and mastery, in twentieths a day for a hero of level 1
/// (VA `0x98905c`).
const MINING: [[i32; 5]; 7] = [
    [0; 5], // gold: that is estates
    [8, 8, 8, 12, 16],
    [8, 8, 8, 12, 16],
    [0, 2, 4, 5, 6],
    [0, 2, 4, 5, 6],
    [0, 2, 4, 5, 6],
    [0, 2, 4, 5, 6],
];

/// What a living hero brings on a day: its artifacts, estates and mining (`32d680`). `day`
/// counts from 0. Each level is worth a tenth of the first more.
pub fn hero_income(hero: &Hero, day: i32) -> Resources {
    let mut sum = Resources::default();
    for (_, does) in worn_effects(hero) {
        if let Does::Income(more) = does {
            sum.iter_mut().zip(more).for_each(|(sum, more)| *sum += more);
        }
    }
    let mastery = |skill| hero.skills.get(&skill).map(|&m| usize::from(m.min(4)));
    let level = hero.level as i32 + 9;
    if let Some(mastery) = mastery(skill::ESTATES) {
        sum[0] += ESTATES[mastery] * level / 10;
    }
    if let Some(mastery) = mastery(skill::MINING) {
        for (material, sum) in sum.iter_mut().enumerate().skip(1) {
            *sum += mined(MINING[material][mastery] * level, material as i32, day);
        }
    }
    sum
}

/// What `rate` / 200 of a material a day comes to on this day. What doesn't make a whole one
/// is spread: with 50 there is one every fourth day. The materials take turns, so that they
/// don't all come on the same day: ore half a period after wood, the other four a quarter
/// apart.
fn mined(rate: i32, material: i32, day: i32) -> i32 {
    let (whole, rest) = (rate / 200, rate % 200);
    if rest == 0 {
        return whole;
    }
    let period = 200 / rest;
    let shift = if material <= 2 { (material - 1) * period / 2 } else { (material - 3) * period / 4 };
    let by = |day: i32| (shift + day) * rest / 200;
    whole + i32::from(by(day) > by(day - 1))
}

/// A computer player's income is multiplied by this at each difficulty (VA `0x979acc`).
const COMPUTER_INCOME: [f64; 5] = [0.75, 1.0, 1.25, 1.5, 2.0];

/// What comes on top of a computer's income on a day (`d8e5d`): below 1 it pays instead. The
/// parts that don't make a whole are spread over the week, a different day for each material.
fn computer_bonus(income: Resources, difficulty: usize, day: i32) -> Resources {
    let factor = COMPUTER_INCOME.get(difficulty).copied().unwrap_or(1.0) - 1.0;
    std::array::from_fn(|material| {
        let exact = f64::from(income[material]) * factor;
        let whole = exact as i32;
        let extra_days = (exact * 7.0 - f64::from(whole) * 7.0 + 0.5) as i32;
        whole + i32::from((day - material as i32 + 6) % 7 < extra_days)
    })
}

/// How many creatures a map dwelling has for hire.
pub fn dwelling_stock(content: &Content) -> Option<(usize, i32)> {
    match content {
        Content::Dwelling { creature, stock } => Some((*creature, stock / STOCK_UNIT)),
        _ => None,
    }
}

/// Hire creatures from a dwelling of the current player into an army that stands at its door.
pub fn hire_from_dwelling(
    state: &mut GameState,
    army: ArmyId,
    object: ObjectId,
    count: i32,
    tables: &Tables,
) -> Result<(), TownError> {
    let color = state.players.get(state.current_player).map(|p| p.color).ok_or(TownError::NotYourTown)?;
    let o = state.object(object).filter(|o| o.owner == Some(color)).ok_or(TownError::NotYourTown)?;
    let (creature, stock) = dwelling_stock(&o.content).ok_or(TownError::NotYourTown)?;
    let there = state.army(army).filter(|a| a.owner == Some(color) && o.doors.iter().any(|d| d.outside == a.at));
    let there = there.ok_or(TownError::NotYourTown)?;
    let (mut members, mut movement) = (there.army.clone(), there.movement_left);
    if count <= 0 || count > stock {
        return Err(TownError::NotEnoughCreatures);
    }
    let cost = towns::hire_price(state, object, creature, tables).map(|c| c * count);
    if !towns::add_hired(&mut members, &mut movement, creature, count, tables) {
        return Err(TownError::NoRoom);
    }
    towns::pay(state, color, &cost)?;
    if let Some(a) = state.army_mut(army) {
        (a.army, a.movement_left) = (members, movement);
    }
    if let Some(Content::Dwelling { stock, .. }) = state.object_mut(object).map(|o| &mut o.content) {
        *stock -= count * STOCK_UNIT;
    }
    Ok(())
}
