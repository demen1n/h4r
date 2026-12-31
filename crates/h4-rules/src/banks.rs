//! Creature banks: camps, nests and crypts whose guards grow every day, and with them the
//! treasure they sit on. From the exe, see `decomp/banks.md`.
//!
//! The guards are the garrison of the object ([`h4_state::army::MapArmy::garrison_of`]), so an
//! army that comes to the door has to fight them. The winner visits the bank and takes
//! everything.

use h4_formats::table::Table;
use h4_state::army::{Army, Slot, Stack};
use h4_state::map::{Bank, Content, ObjectId};
use h4_state::{GameState, Resources};

use crate::artifacts::ArtifactPool;
use crate::creatures::{CreatureStats, KEYWORDS};
use crate::placement::DIFFICULTY_STRENGTH;
use crate::random::GlobalRandom;
use crate::tables::Tables;
use crate::towns;

/// The treasure is worth this many times the experience of the guards (VA `0x984de0`).
const WORTH: i32 = 3;
/// ... and at the start by this much more (VA `0x97b310`).
const WORTH_AT_START: i32 = 1000;
/// Days a beaten bank stays empty (`248cd0`).
const REST: u32 = 28;
/// A new bank has already grown for less than this many days (`2491a0`).
const DAYS_BEFORE_START: u32 = 36;
/// What a unit of each material counts for (VA `0x98c3a0`), and the step of gold.
const MATERIAL_PRICES: [i64; 7] = [1, 125, 125, 250, 250, 250, 250];
const GOLD_STEP: i64 = 250;

/// The kinds of artifacts in the order of their prices (VA `0x984de8`).
const ARTIFACT_KINDS: usize = 15;
const ARTIFACT_PRICES: [i64; ARTIFACT_KINDS] =
    [250, 450, 500, 500, 500, 800, 900, 1500, 1600, 2000, 2500, 3000, 4000, 5000, 8000];
const POTION: usize = 2;
/// The kind of an artifact of each level (`artifacts::LEVELS`): items, treasures, minor and
/// major ones. The other kinds are parchments and scrolls with a spell of each level; an
/// artifact with a spell can't be told in the state yet, so banks don't have them.
const BY_LEVEL: [usize; 4] = [3, 9, 12, 14];

/// Creatures that live in a kind of bank.
#[derive(Debug, Clone, PartialEq)]
struct Guard {
    creature: usize,
    initial: i32,
    /// How many come in a day, in 1/256.
    per_day: i32,
}

/// One row of `table.creature_banks`. What a treasure consists of is given in weights: one
/// set for the guards of the first day, another for those who came later.
#[derive(Debug, Clone, PartialEq)]
pub struct BankKind {
    keyword: String,
    guards: Vec<Guard>,
    initial: [i64; 7],
    initial_artifacts: i64,
    added: [i64; 7],
    added_artifacts: i64,
    /// How many artifacts of each kind there can be, and of all together.
    most: [i64; ARTIFACT_KINDS],
    most_together: i64,
    /// What the treasure of the first guards is worth.
    value: i32,
}

/// Where the groups of columns begin: weights for the first treasure and for what is added
/// (seven materials and artifacts), and the largest numbers of artifacts.
const INITIAL: usize = 10;
const ADDED: usize = 18;
const MOST: usize = 26;
const MOST_TOGETHER: usize = 33;

/// From `table.creature_banks` (`247ba0`). The game goes by the places of the columns too:
/// many have the same titles.
pub fn from_table(table: &Table, creatures: &[CreatureStats]) -> Result<Vec<BankKind>, String> {
    // a table with other columns would give nonsense without a word
    let title = |column: usize| table.rows.get(1).and_then(|r| r.get(column)).map_or("", |c| c.trim());
    for (column, expected) in [(INITIAL, "Gold"), (ADDED, "Gold"), (MOST, "Parchments"), (MOST_TOGETHER, "Total")] {
        if title(column) != expected {
            return Err(format!("table.creature_banks: column {column} is {:?}, not {expected:?}", title(column)));
        }
    }
    table.data_rows().iter().filter(|row| row.first().is_some_and(|k| !k.trim().is_empty())).map(|row| read_row(row, creatures)).collect()
}

fn read_row(row: &[String], creatures: &[CreatureStats]) -> Result<BankKind, String> {
    let cell = |column: usize| row.get(column).map_or("", |c| c.trim());
    let keyword = cell(0).to_string();
    let bad = |text: &str| format!("table.creature_banks, {keyword}: {text:?} is not a number");
    // an empty cell is nothing
    let decimal = |column: usize| match cell(column) {
        "" => Ok(0.),
        text => text.parse::<f64>().map_err(|_| bad(text)),
    };
    let number = |column: usize| decimal(column).map(|n| n as i64);
    let mut guards = Vec::new();
    for group in 0..3 {
        let first = 1 + group * 3;
        // the game skips a creature it doesn't know as well
        let Some(creature) = KEYWORDS.iter().position(|k| k.eq_ignore_ascii_case(cell(first + 2))) else { continue };
        let per_day = (decimal(first + 1)? * 256.) as i32;
        guards.push(Guard { creature, initial: number(first)? as i32, per_day });
    }
    let weights = |first: usize| -> Result<[i64; 7], String> {
        let mut weights = [0; 7];
        for (i, weight) in weights.iter_mut().enumerate() {
            *weight = number(first + i)?;
        }
        Ok(weights)
    };
    let mut most = [0; ARTIFACT_KINDS];
    // parchments and scrolls are in the two columns before
    most[POTION] = number(MOST + 2)?;
    for (level, kind) in BY_LEVEL.into_iter().enumerate() {
        most[kind] = number(MOST + 3 + level)?;
    }
    let experience = |g: &Guard| creatures.get(g.creature).map_or(0, |c| c.experience) * g.initial;
    let value = guards.iter().map(experience).sum::<i32>() * WORTH + WORTH_AT_START;
    Ok(BankKind {
        guards,
        initial: weights(INITIAL)?,
        initial_artifacts: number(INITIAL + 7)?,
        added: weights(ADDED)?,
        added_artifacts: number(ADDED + 7)?,
        most,
        most_together: number(MOST_TOGETHER)?,
        value,
        keyword,
    })
}

/// A bank by its name in the map's files, still without guards: [`fill`] puts them there.
pub fn new_bank(kind: &str, tables: &Tables) -> Option<Bank> {
    let kind = tables.banks.iter().position(|b| b.keyword == kind)?;
    Some(Bank { kind, ..Bank::default() })
}

/// The first guards of a bank and its treasure, as the game starts (`2491a0`).
pub fn fill(state: &mut GameState, id: ObjectId, tables: &Tables, rng: &mut GlobalRandom) {
    let Some(Content::Bank(bank)) = state.object(id).map(|o| &o.content) else { return };
    let Some(kind) = tables.banks.get(bank.kind) else { return };
    let stacks: Vec<Stack> =
        kind.guards.iter().filter(|g| g.initial > 0).map(|g| Stack { creature: g.creature, count: g.initial }).collect();
    let mut bank = Bank { value: kind.value, growth: vec![0; kind.guards.len()], ..bank.clone() };
    let mut pool = ArtifactPool::resume(&tables.artifacts, std::mem::take(&mut state.artifacts_used));
    set_treasure(&mut bank, kind, &mut pool, rng);
    state.artifacts_used = pool.into_used();
    put_back(state, id, bank);
    towns::set_garrison(state, id, Army::of(&stacks));
    let days = rng.next() % DAYS_BEFORE_START;
    grow(state, id, days as i32, tables, rng);
}

fn put_back(state: &mut GameState, id: ObjectId, bank: Bank) {
    if let Some(object) = state.object_mut(id) {
        object.content = Content::Bank(bank);
    }
}

/// A new day of a bank (`2492e0`): a beaten one waits, another grows.
pub(crate) fn new_day(state: &mut GameState, id: ObjectId, tables: &Tables, rng: &mut GlobalRandom) {
    if let Some(Content::Bank(bank)) = state.object_mut(id).map(|o| &mut o.content) {
        if bank.days_to_rest > 0 {
            bank.days_to_rest -= 1;
            return;
        }
    }
    grow(state, id, 1, tables, rng);
}

/// The guards of some days come, more of them in a harder game (`24a890`). The treasure is
/// made anew if anybody came.
fn grow(state: &mut GameState, id: ObjectId, days: i32, tables: &Tables, rng: &mut GlobalRandom) {
    let Some(Content::Bank(bank)) = state.object(id).map(|o| &o.content) else { return };
    let Some(kind) = tables.banks.get(bank.kind) else { return };
    let mut bank = bank.clone();
    let mut army = state.garrison(id).map(|g| g.army.clone()).unwrap_or_default();
    let factor = DIFFICULTY_STRENGTH.get(state.difficulty).copied().unwrap_or(1.);
    let mut anybody = false;
    for (guard, part) in kind.guards.iter().zip(&mut bank.growth) {
        let grown = (f64::from(guard.per_day * days) * factor + f64::from(*part)) as i32;
        *part = grown & 0xff;
        let count = grown >> 8;
        if count > 0 {
            join(&mut army, guard.creature, count);
            let experience = tables.creatures.get(guard.creature).map_or(0, |c| c.experience);
            bank.value += experience * count * WORTH;
            anybody = true;
        }
    }
    if anybody {
        let mut pool = ArtifactPool::resume(&tables.artifacts, std::mem::take(&mut state.artifacts_used));
        set_treasure(&mut bank, kind, &mut pool, rng);
        state.artifacts_used = pool.into_used();
        towns::set_garrison(state, id, army);
    }
    put_back(state, id, bank);
}

/// Some more creatures of a kind. A bank has three kinds at most, so there is always room.
fn join(army: &mut Army, creature: usize, count: i32) {
    for slot in army.slots.iter_mut().flatten() {
        if let Slot::Creatures(stack) = slot {
            if stack.creature == creature {
                stack.count += count;
                return;
            }
        }
    }
    if let Some(free) = army.slots.iter_mut().find(|s| s.is_none()) {
        *free = Some(Slot::Creatures(Stack { creature, count }));
    }
}

/// `part` of `whole` as a share of `sum`; nothing of nothing.
fn share(part: i64, whole: i64, sum: i64) -> i64 {
    if sum > 0 { part * whole / sum } else { 0 }
}

/// What lies in the bank, by its worth (`24a9e0`): artifacts first, then materials from the
/// dearest to gold.
fn set_treasure(bank: &mut Bank, kind: &BankKind, pool: &mut ArtifactPool, rng: &mut GlobalRandom) {
    // the worth of the first guards and of those who came later
    let mut first = i64::from(kind.value);
    let mut later = i64::from(bank.value) - first;
    let mut first_weights: i64 = kind.initial.iter().sum();
    let mut later_weights: i64 = kind.added.iter().sum();
    // takes something out of both parts in proportion
    let spend = |first: &mut i64, later: &mut i64, spent: i64| {
        let from_first = share(spent, *first, *first + *later);
        *first -= from_first;
        *later -= spent - from_first;
    };
    if kind.most_together > 0 {
        let budget = share(kind.added_artifacts, later, later_weights + kind.added_artifacts)
            + share(kind.initial_artifacts, first, first_weights + kind.initial_artifacts);
        let (counts, spent) = artifacts_for(budget, &kind.most, kind.most_together);
        spend(&mut first, &mut later, spent);
        exchange_artifacts(&mut bank.artifacts, &counts, pool, rng);
    }
    for material in (0..kind.initial.len()).rev() {
        if first + later < 1 {
            break;
        }
        let worth = share(kind.initial[material], first, first_weights) + share(kind.added[material], later, later_weights);
        let amount = worth / MATERIAL_PRICES[material];
        bank.materials[material] = amount as i32;
        spend(&mut first, &mut later, amount * MATERIAL_PRICES[material]);
        first_weights -= kind.initial[material];
        later_weights -= kind.added[material];
    }
    bank.materials[0] -= bank.materials[0] % GOLD_STEP as i32;
}

/// How many artifacts of each kind a sum buys, and how much of it is spent (`249980`).
fn artifacts_for(budget: i64, most: &[i64; ARTIFACT_KINDS], most_together: i64) -> ([i64; ARTIFACT_KINDS], i64) {
    let mut counts = [0; ARTIFACT_KINDS];
    let mut rest = budget;
    // As many as possible of all kinds alike; what is left goes to the cheaper ones.
    loop {
        let mut one_of_each: i64 = (0..ARTIFACT_KINDS).filter(|&k| counts[k] < most[k]).map(|k| ARTIFACT_PRICES[k]).sum();
        let mut bought = false;
        for kind in (0..ARTIFACT_KINDS).rev().filter(|&k| most[k] > 0) {
            if counts[kind] >= most[kind] {
                continue;
            }
            let more = (rest / one_of_each).min(most[kind] - counts[kind]);
            if more > 0 {
                counts[kind] += more;
                rest -= more * ARTIFACT_PRICES[kind];
                bought = true;
            }
            one_of_each -= ARTIFACT_PRICES[kind];
        }
        if !bought || rest <= 0 {
            break;
        }
    }
    // Too many together: the cheapest go. The game means to buy a dearer one for what they
    // cost, but compares the wrong way round and never does; so with some of the sum left one
    // more artifact goes than has to.
    let mut together: i64 = counts.iter().sum();
    while together > most_together || rest > 0 && together == most_together {
        let Some(cheapest) = counts.iter().position(|&n| n > 0) else { break };
        let fewer = (together - most_together).max(1).min(counts[cheapest]);
        counts[cheapest] -= fewer;
        together -= fewer;
        rest += fewer * ARTIFACT_PRICES[cheapest];
    }
    (counts, budget - rest)
}

/// Keep the artifacts that are still wanted, give back the others and draw what is missing
/// (`249ba0`).
fn exchange_artifacts(have: &mut Vec<usize>, wanted: &[i64; ARTIFACT_KINDS], pool: &mut ArtifactPool, rng: &mut GlobalRandom) {
    let potions = wanted[POTION] > 0;
    let mut kept = [0; ARTIFACT_KINDS];
    have.retain(|&artifact| {
        let kind = if potions && pool.is_potion(artifact) { Some(POTION) } else { pool.level(artifact).and_then(|l| BY_LEVEL.get(l).copied()) };
        let keep = kind.is_some_and(|kind| {
            kept[kind] += 1;
            kept[kind] <= wanted[kind]
        });
        if !keep {
            pool.release(artifact);
        }
        keep
    });
    for kind in 0..ARTIFACT_KINDS {
        for _ in kept[kind]..wanted[kind] {
            have.extend(match BY_LEVEL.iter().position(|&k| k == kind) {
                Some(level) => pool.pick_level(level, rng),
                None => pool.pick_potion(rng),
            });
        }
    }
}

/// Take the materials of a bank without guards, and its artifacts if there is a hero to carry
/// them. The bank stays empty for some weeks then.
pub(crate) fn plunder(bank: &mut Bank, has_hero: bool) -> (Resources, Vec<usize>) {
    let materials = std::mem::take(&mut bank.materials);
    let artifacts = if has_hero { std::mem::take(&mut bank.artifacts) } else { Vec::new() };
    if materials != Resources::default() || !artifacts.is_empty() {
        bank.days_to_rest = REST;
    }
    (materials, artifacts)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ITEM: usize = 3;
    const TREASURE: usize = 9;

    fn most(items: i64, treasures: i64) -> [i64; ARTIFACT_KINDS] {
        let mut most = [0; ARTIFACT_KINDS];
        (most[ITEM], most[TREASURE]) = (items, treasures);
        most
    }

    #[test]
    fn a_sum_buys_artifacts_of_all_kinds_alike() {
        let bought = |budget, together| {
            let (counts, spent) = artifacts_for(budget, &most(3, 2), together);
            (counts[ITEM], counts[TREASURE], spent)
        };
        assert_eq!(bought(400, 5), (0, 0, 0));
        // an item, and nothing is left
        assert_eq!(bought(500, 5), (1, 0, 500));
        // one of each, then one more item
        assert_eq!(bought(3000, 5), (2, 1, 3000));
        // three of each kind at most; the full number with gold left loses an item, as in the game
        assert_eq!(bought(5500, 5), (3, 2, 5500));
        assert_eq!(bought(9000, 5), (2, 2, 5000));
        assert_eq!(bought(5500, 3), (0, 2, 4000));
    }

    /// 40 bandits worth 8 each, one more a day, and only gold.
    fn tables() -> Tables {
        let creature = CreatureStats {
            keyword: String::new(),
            name: String::new(),
            level: 1,
            hit_points: 10,
            damage_low: 1,
            damage_high: 2,
            attack: 10,
            defense: 10,
            speed: 5,
            movement: 20,
            shots: 0,
            spell_points: 0,
            spell_power: 0,
            weekly_growth: 14,
            alignment: 0,
            experience: 8,
        };
        let creatures = vec![creature; KEYWORDS.len()];
        let mut titles = vec![String::new(); 34];
        for (column, text) in [(INITIAL, "Gold"), (ADDED, "Gold"), (MOST, "Parchments"), (MOST_TOGETHER, "Total")] {
            titles[column] = text.into();
        }
        let mut row = vec![String::new(); 34];
        for (column, text) in [(0, "bandit_camp"), (1, "40"), (2, "1.00"), (3, "bandit"), (INITIAL, "100"), (ADDED, "100")] {
            row[column] = text.into();
        }
        let table = Table { rows: vec![vec![], titles, row] };
        Tables { banks: from_table(&table, &creatures).unwrap(), creatures, ..Tables::default() }
    }

    #[test]
    fn a_bank_grows_until_it_is_beaten_and_then_rests() {
        use h4_state::map::{AdventureMap, MapObject};
        use h4_state::Pos;

        let (tables, mut rng) = (tables(), GlobalRandom::new(1));
        let mut state = GameState::new(AdventureMap::new(4, 1), Vec::new());
        let id = state.add_object(MapObject {
            id: ObjectId(0),
            model: String::new(),
            type_name: "creature_bank".into(),
            at: Pos { level: 0, row: 1, col: 1 },
            size: (1, 1),
            owner: None,
            map_index: None,
            blocks: Vec::new(),
            doors: Vec::new(),
            sworn: false,
            content: Content::Bank(new_bank("bandit_camp", &tables).unwrap()),
        });
        assert!(new_bank("magic_lamp", &tables).is_none());
        fill(&mut state, id, &tables, &mut rng);
        let guards = |state: &GameState| match state.garrison(id).map(|g| &g.army.slots[0]) {
            Some(Some(Slot::Creatures(s))) => s.count,
            _ => 0,
        };
        let bank = |state: &GameState| match &state.object(id).unwrap().content {
            Content::Bank(bank) => bank.clone(),
            other => panic!("{other:?}"),
        };
        let start = guards(&state);
        assert!((40..76).contains(&start));
        assert_eq!(bank(&state).value, start * 24 + 1000);
        assert_eq!(bank(&state).materials, [bank(&state).value / 250 * 250, 0, 0, 0, 0, 0, 0]);
        new_day(&mut state, id, &tables, &mut rng);
        assert_eq!(guards(&state), start + 1);

        towns::set_garrison(&mut state, id, Army::default());
        let mut beaten = bank(&state);
        let (materials, artifacts) = plunder(&mut beaten, true);
        assert!(materials[0] >= 1750 && artifacts.is_empty());
        put_back(&mut state, id, beaten);
        for _ in 0..REST {
            new_day(&mut state, id, &tables, &mut rng);
            assert_eq!(guards(&state), 0);
        }
        // the first who comes back finds the old treasure and more: so it is in the game
        new_day(&mut state, id, &tables, &mut rng);
        assert_eq!(guards(&state), 1);
        assert!(bank(&state).materials[0] >= materials[0]);
    }
}
