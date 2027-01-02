//! What a hero learns: the skills offered at a new level, what each of them needs, and the
//! class that a set of skills makes.
//!
//! Ported from the exe and checked against it (`decomp/hero_skills.md`,
//! `tests/hero_skills_vectors.tsv`). A person chooses one of up to three offered skills
//! ([`next_choice`], [`choose`]); every other hero chooses by a simple rule of the game
//! ([`choose_for_others`]).

use std::collections::BTreeMap;

use h4_formats::table::Table;
use h4_state::army::{ArmyId, Hero, Skill, Slot};
use h4_state::GameState;

use crate::hero_stats::{keep_health_share, skill, SKILLS};
use crate::heroes::CLASSES;
use crate::magic;
use crate::random::GlobalRandom;
use crate::tables::Tables;

/// The first nine skills are primary; each has three secondary ones.
pub const PRIMARY: u8 = 9;
/// A hero has at most this many primary skills.
pub const MAX_PRIMARY: usize = 5;
/// The highest mastery, grandmaster.
const MAX_MASTERY: u8 = 4;
/// How many skills are offered at a level.
const OFFERED: usize = 3;
/// The primary skill "combat" is always offered if it wasn't for this many levels.
const COMBAT_EVERY: u32 = 3;
/// A level worked out from skills is never higher.
const MAX_LOWEST_LEVEL: u32 = 40;

/// The primary skill a skill belongs to; a primary one belongs to itself (`453cc0`).
pub fn primary_of(skill: u8) -> u8 {
    if skill < PRIMARY { skill } else { (skill - PRIMARY) / 3 }
}

/// The skills, with the mastery of each, that a hero needs before it can learn `skill` at
/// `mastery` (`455b50`).
pub fn requirements(skill: u8, mastery: u8) -> Vec<Skill> {
    // For each mastery the one needed of the other skill; `None` needs nothing.
    type Needs = [Option<u8>; 5];
    const EASY: Needs = [Some(0), Some(0), Some(1), Some(1), Some(2)];
    let (group, place) = (primary_of(skill), (skill.max(PRIMARY) - PRIMARY) % 3);
    let first = PRIMARY + 3 * group;
    let magic = group >= 4;
    let needs: Vec<(u8, Needs)> = match (skill < PRIMARY, magic) {
        // Tactics grow with offense and defense, scouting with pathfinding, nobility with
        // estates and mining. Combat needs nothing.
        (true, false) => {
            const LATE: Needs = [None, None, Some(0), Some(1), Some(2)];
            const SCOUTING: Needs = [None, None, Some(0), Some(1), Some(3)];
            match group {
                0 | 3 => vec![(first, LATE), (first + 1, LATE)],
                2 => vec![(first, SCOUTING)],
                _ => Vec::new(),
            }
        }
        // A school of magic and its first two secondary skills pull each other up.
        (true, true) => vec![
            (first, [None, Some(0), Some(1), Some(2), Some(4)]),
            (first + 1, [None, None, Some(0), Some(2), Some(4)]),
        ],
        (false, true) => match place {
            0 => vec![(group, [Some(0), Some(1), Some(2), Some(3), Some(3)])],
            1 => vec![(group, [Some(1), Some(2), Some(2), Some(3), Some(3)])],
            _ => vec![(group, EASY)],
        },
        // Stealth needs as much scouting.
        (false, false) if skill == skill::STEALTH => {
            vec![(group, [Some(0), Some(1), Some(2), Some(3), Some(4)])]
        }
        (false, false) => vec![(group, EASY)],
    };
    needs.into_iter().filter_map(|(skill, needs)| Some(Skill { skill, mastery: (*needs.get(usize::from(mastery))?)? })).collect()
}

pub(crate) fn primary_count(skills: &BTreeMap<u8, u8>) -> usize {
    skills.range(..PRIMARY).count()
}

/// The mastery the hero would get next: 0 for a skill it doesn't have.
fn next_mastery(skills: &BTreeMap<u8, u8>, skill: u8) -> u8 {
    skills.get(&skill).map_or(0, |m| m + 1)
}

pub(crate) fn meets(skills: &BTreeMap<u8, u8>, wanted: Skill) -> bool {
    requirements(wanted.skill, wanted.mastery).iter().all(|n| skills.get(&n.skill).is_some_and(|&m| m >= n.mastery))
}

/// How well a set of skills fits a class (`337ac0`): the masteries of everything that belongs
/// to the primary skills of the class, less a little for the classes that need several.
pub fn class_score(class: usize, skills: &BTreeMap<u8, u8>) -> i32 {
    // By the number of primary skills of the class, VA 0x989a40.
    const PENALTY: [i32; 6] = [0, 0, 1, 3, 3, 3];
    let Some(class) = CLASSES.get(class) else { return 0 };
    let needed: Vec<u8> = class.skills.iter().copied().filter(|&s| s < PRIMARY).collect();
    let points = |p: u8| skills.iter().filter(|(&s, _)| primary_of(s) == p).map(|(_, &m)| i32::from(m) + 1).sum::<i32>();
    needed.iter().map(|&p| points(p)).sum::<i32>() - PENALTY[needed.len()]
}

/// The class that fits best (`337b80`), the last one if several do. `None` if no score is
/// above -1: the search starts at 0.
pub fn best_class(skills: &BTreeMap<u8, u8>) -> Option<usize> {
    let mut best = (0, None);
    for class in 0..CLASSES.len() {
        let score = class_score(class, skills);
        if score >= best.0 {
            best = (score, Some(class));
        }
    }
    best.1
}

/// Give the hero the class its skills make, if that is an advanced one and fits better than
/// the one it has (`32b600`). Tells whether the class changed.
fn update_class(hero: &mut Hero) -> bool {
    let now = hero.current_class();
    match best_class(&hero.skills) {
        Some(best) if best >= crate::heroes::BASE_CLASSES.len() && class_score(best, &hero.skills) > class_score(now, &hero.skills) => {
            hero.advanced_class = Some(best);
            true
        }
        _ => false,
    }
}

/// The class a hero would get by learning this, if it is a new one.
pub fn class_after(hero: &Hero, skill: Skill) -> Option<usize> {
    let mut hero = hero.clone();
    take_skill(&mut hero, skill);
    update_class(&mut hero).then_some(hero.current_class())
}

/// The lowest level at which a hero of this class can have these skills (`338250`).
pub fn lowest_level(class: usize, skills: &BTreeMap<u8, u8>) -> u32 {
    let steps: u32 = skills.values().map(|&m| u32::from(m) + 1).sum();
    let given = CLASSES.get(class).map_or(0, |c| c.skills.len() as u32);
    // The classes on the map start with fewer skills than any hero has; never below 1 then.
    (1 + steps).saturating_sub(given).min(MAX_LOWEST_LEVEL)
}

/// `table.skills` and `table.skill_weights`, by the number of the skill (and the class).
#[derive(Debug, Clone, Default)]
pub struct SkillTable {
    /// Name and description of each mastery.
    texts: Vec<[(String, String); 5]>,
    /// How often a class is offered a skill.
    weights: Vec<[i32; SKILLS.len()]>,
}

impl SkillTable {
    pub fn read(skills: &Table, weights: &Table) -> Result<SkillTable, String> {
        const MASTERIES: [&str; 5] = ["basic", "advanced", "expert", "master", "grandmaster"];
        // Unlike the other tables, these two have a single row of titles.
        let column = |t: &Table, name: &str| {
            let titles = t.rows.first().and_then(|r| r.iter().position(|c| c.trim() == name));
            titles.ok_or(format!("no column {name:?} in the tables of skills"))
        };
        let row_of = |t: &Table, column: usize, keyword: &str| -> Result<Vec<String>, String> {
            let row = t.rows.iter().find(|r| r.get(column).is_some_and(|c| c.trim().eq_ignore_ascii_case(keyword)));
            Ok(row.ok_or(format!("no {keyword:?} in the tables of skills"))?.clone())
        };
        let (keyword, name, help) = (column(skills, "Keyword")?, column(skills, "Name")?, column(skills, "Help Text")?);
        let mut texts = Vec::new();
        for skill in SKILLS {
            let mut of_skill: [(String, String); 5] = Default::default();
            for (text, mastery) in of_skill.iter_mut().zip(MASTERIES) {
                let row = row_of(skills, keyword, &format!("{skill}_{mastery}"))?;
                let cell = |c: usize| row.get(c).cloned().unwrap_or_default();
                *text = (cell(name), cell(help));
            }
            texts.push(of_skill);
        }
        let class_column = column(weights, "Class")?;
        let mut by_class = Vec::new();
        for class in &CLASSES {
            let row = row_of(weights, class_column, class.keyword)?;
            let mut of_class = [0; SKILLS.len()];
            for (weight, skill) in of_class.iter_mut().zip(SKILLS) {
                let text = row.get(column(weights, skill)?).map_or("", |c| c.trim());
                *weight = if text.is_empty() { 0 } else { text.parse().map_err(|_| format!("weight {text:?} of a skill"))? };
            }
            by_class.push(of_class);
        }
        Ok(SkillTable { texts, weights: by_class })
    }

    /// Only weights, without texts: for tests.
    pub fn from_weights(weight: impl Fn(usize, usize) -> i32) -> SkillTable {
        let of_class = |class| std::array::from_fn(|skill| weight(class, skill));
        SkillTable { texts: Vec::new(), weights: (0..CLASSES.len()).map(of_class).collect() }
    }

    /// How often heroes of a class are offered the skill; 0: never.
    pub fn weight(&self, class: usize, skill: u8) -> i32 {
        self.weights.get(class).and_then(|w| w.get(usize::from(skill))).copied().unwrap_or(0)
    }

    pub fn name(&self, s: Skill) -> &str {
        self.text(s).map_or("?", |t| &t.0)
    }

    pub fn description(&self, s: Skill) -> &str {
        self.text(s).map_or("", |t| &t.1)
    }

    fn text(&self, s: Skill) -> Option<&(String, String)> {
        self.texts.get(usize::from(s.skill))?.get(usize::from(s.mastery))
    }
}

/// The making of one offer: what is on it so far.
struct Offer<'a> {
    hero: &'a Hero,
    /// Skills the map allows heroes to learn, a bit each.
    allowed: u64,
    table: &'a SkillTable,
    list: Vec<Skill>,
}

impl Offer<'_> {
    fn has(&self, skill: u8) -> bool {
        self.list.iter().any(|s| s.skill == skill)
    }

    /// The next step in a skill, if it can be offered: not offered already, not at its
    /// highest, allowed by the map if new, and with everything it needs.
    fn step(&self, skill: u8) -> Option<Skill> {
        let mastery = next_mastery(&self.hero.skills, skill);
        let step = Skill { skill, mastery };
        let new_and_forbidden = mastery == 0 && self.allowed & (1 << skill) == 0;
        let fine = !self.has(skill) && mastery <= MAX_MASTERY && !new_and_forbidden && meets(&self.hero.skills, step);
        fine.then_some(step)
    }

    /// Add a skill of a primary skill the hero has (`32afa0`), rather of one that isn't on
    /// the offer yet; the first ones rather of what the hero's class is about.
    fn add_known(&mut self, rng: &mut GlobalRandom) {
        let known = |skill: u8| self.hero.skills.contains_key(&primary_of(skill));
        let mut steps: Vec<Skill> = (0..SKILLS.len() as u8).filter(|&s| known(s)).filter_map(|s| self.step(s)).collect();
        if steps.is_empty() {
            return;
        }
        let mut groups: Vec<u8> = steps.iter().map(|s| primary_of(s.skill)).collect();
        groups.sort_unstable();
        groups.dedup();
        let prefer = |groups: &mut Vec<u8>, wanted: &dyn Fn(u8) -> bool| {
            if groups.iter().any(|&g| wanted(g)) {
                groups.retain(|&g| wanted(g));
            }
        };
        if self.list.len() < 2 {
            let class = CLASSES.get(self.hero.current_class()).map_or(&[][..], |c| c.skills);
            prefer(&mut groups, &|g| class.contains(&g));
        }
        prefer(&mut groups, &|g| !self.list.iter().any(|s| primary_of(s.skill) == g));
        // The game rolls for one of the groups, but then forgets which one it was and takes
        // any skill of all of them. The roll still has to be made.
        rng.below(groups.len());
        steps.retain(|s| groups.contains(&primary_of(s.skill)));
        self.list.push(steps[rng.below(steps.len())]);
    }

    /// Add one of these by the weights of the class (`32a700`). False if there is none.
    fn add_by_weight(&mut self, steps: &[Skill], rng: &mut GlobalRandom) -> bool {
        let class = self.hero.current_class();
        // What the hero knows already is never too rare.
        let weight = |s: &Skill| {
            let weight = self.table.weight(class, s.skill);
            if s.mastery > 0 { weight.max(2) } else { weight }
        };
        let total: i32 = steps.iter().map(weight).sum();
        let Ok(total @ 1..) = usize::try_from(total) else { return false };
        let mut left = rng.below(total) as i32;
        for s in steps {
            left -= weight(s);
            if left < 0 {
                self.list.push(*s);
                return true;
            }
        }
        false
    }

    /// Everything that can be offered, a new primary skill only if there is room for it.
    fn all_steps(&self) -> Vec<Skill> {
        let full = primary_count(&self.hero.skills) >= MAX_PRIMARY;
        let steps = (0..SKILLS.len() as u8).filter_map(|s| self.step(s));
        steps.filter(|s| !full || s.skill >= PRIMARY || s.mastery > 0).collect()
    }
}

/// The skills offered to a hero that gains a level after `level` (`32a9a0`): three, or fewer
/// if there aren't so many.
pub fn offer(hero: &mut Hero, level: u32, allowed: u64, table: &SkillTable, rng: &mut GlobalRandom) -> Vec<Skill> {
    let primaries = primary_count(&hero.skills);
    let mut offer = Offer { hero, allowed, table, list: Vec::new() };
    // Two skills, or three if no new primary skill can come, from what the hero knows.
    offer.add_known(rng);
    offer.add_known(rng);
    if primaries == MAX_PRIMARY {
        offer.add_known(rng);
    }
    let combat = Skill { skill: skill::TOUGHNESS, mastery: next_mastery(&hero.skills, skill::TOUGHNESS) };
    let may_have_combat = primaries < MAX_PRIMARY || combat.mastery > 0;
    if offer.list.len() < OFFERED
        && !offer.has(combat.skill)
        && combat.mastery <= MAX_MASTERY
        && may_have_combat
        && level >= hero.combat_offered_at + COMBAT_EVERY
        && allowed & (1 << combat.skill) != 0
    {
        offer.list.push(combat);
    }
    // The third: a new primary skill if the hero has come far enough with those it has.
    let mut new_primary = false;
    if offer.list.len() < OFFERED {
        let steps: usize = hero.skills.values().map(|&m| usize::from(m) + 1).sum();
        if steps / 6 < primaries {
            offer.add_known(rng);
        } else if primaries < MAX_PRIMARY {
            let new: Vec<Skill> = (0..PRIMARY).filter(|p| !hero.skills.contains_key(p)).filter_map(|p| offer.step(p)).collect();
            offer.add_by_weight(&new, rng);
            new_primary = true;
        }
    }
    if offer.list.len() >= 2 && !new_primary {
        // The game doesn't remember here that combat was offered, unlike below.
        return offer.list;
    }
    // Too few: whatever can be offered, first by weight, then just any.
    while offer.list.len() < OFFERED {
        let steps = offer.all_steps();
        if !offer.add_by_weight(&steps, rng) {
            break;
        }
    }
    while offer.list.len() < OFFERED {
        let steps = offer.all_steps();
        if steps.is_empty() {
            break;
        }
        offer.list.push(steps[rng.below(steps.len())]);
    }
    let list = offer.list;
    if list.iter().any(|s| s.skill == skill::TOUGHNESS) {
        hero.combat_offered_at = level;
    }
    list
}

/// What a hero nobody leads takes from its offer (`32bc30`): combat while it is below a third
/// of the level, resistance below a sixth, else any.
fn choice_without_player(level: u32, offered: &[Skill], rng: &mut GlobalRandom) -> Option<Skill> {
    let behind = |skill: u8, share: u32| offered.iter().find(|s| s.skill == skill && u32::from(s.mastery) < level / share);
    let wanted = behind(skill::TOUGHNESS, 3).or_else(|| behind(skill::RESISTANCE, 6));
    match wanted {
        Some(s) => Some(*s),
        None if offered.is_empty() => None,
        None => Some(offered[rng.below(offered.len())]),
    }
}

/// Learn a skill (`3309c0`). The hero may already know it better, or have no room for another
/// primary skill: then nothing happens. Some skills bring a spell with them.
///
/// The game changes the level and the skill in one step and we in two, so the wounds may
/// differ by a percent of the health.
pub fn learn(hero: &mut Hero, s: Skill, rng: &mut GlobalRandom) {
    let before = hero.skills.get(&s.skill).copied();
    if take_skill(hero, s) {
        magic::learn_with_skill(hero, before, s, rng);
    }
}

/// The step a hero could take next in a skill, if it has all that this step needs: basic
/// mastery for a skill it doesn't have. `None` for a grandmaster too.
pub fn next_step(hero: &Hero, skill: u8) -> Option<Skill> {
    let step = Skill { skill, mastery: next_mastery(&hero.skills, skill) };
    let new_primary = skill < PRIMARY && step.mastery == 0;
    let has_room = !new_primary || primary_count(&hero.skills) < MAX_PRIMARY;
    (step.mastery <= MAX_MASTERY && has_room && meets(&hero.skills, step)).then_some(step)
}

/// Learn a skill from a teacher on the map: the hero's class may change with it.
pub fn learn_from_teacher(hero: &mut Hero, s: Skill, rng: &mut GlobalRandom) {
    learn(hero, s, rng);
    update_class(hero);
}

/// The skill alone, without its spell. Tells whether it was new.
fn take_skill(hero: &mut Hero, s: Skill) -> bool {
    let known = hero.skills.get(&s.skill).is_some_and(|&m| m >= s.mastery);
    let no_room = !hero.skills.contains_key(&primary_of(s.skill)) && primary_count(&hero.skills) >= MAX_PRIMARY;
    if known || no_room {
        return false;
    }
    keep_health_share(hero, |hero| {
        hero.skills.insert(s.skill, s.mastery);
    });
    true
}

/// Let a hero without a player make all the choices it has left.
pub fn choose_alone(hero: &mut Hero, allowed: u64, table: &SkillTable, rng: &mut GlobalRandom) {
    while hero.skill_choices > 0 {
        let level = hero.level.saturating_sub(hero.skill_choices);
        let offered = offer(hero, level, allowed, table, rng);
        if let Some(s) = choice_without_player(level, &offered, rng) {
            learn(hero, s, rng);
        }
        hero.skill_choices -= 1;
    }
    hero.offered.clear();
}

/// The choices of all heroes that no person leads. They get their new class only when all of
/// them are made, as in the game.
pub fn choose_for_others(state: &mut GameState, tables: &Tables, rng: &mut GlobalRandom) {
    let people: Vec<_> = state.players.iter().filter(|p| p.human).map(|p| p.color).collect();
    let allowed = state.allowed_skills;
    for army in state.armies.iter_mut().filter(|a| !a.owner.is_some_and(|o| people.contains(&o))) {
        for slot in &mut army.army.slots {
            match slot {
                Some(Slot::Hero(hero)) if hero.skill_choices > 0 => {
                    choose_alone(hero, allowed, &tables.skills, rng);
                    update_class(hero);
                }
                _ => {}
            }
        }
    }
}

/// The next hero of a person that has a skill to choose, with its offer made
/// ([`Hero::offered`]). The offer stays in the state, so loading a game doesn't change it.
/// Heroes of the others choose on the way.
pub fn next_choice(state: &mut GameState, tables: &Tables, rng: &mut GlobalRandom) -> Option<(ArmyId, usize)> {
    choose_for_others(state, tables, rng);
    let allowed = state.allowed_skills;
    for army in &mut state.armies {
        for (i, slot) in army.army.slots.iter_mut().enumerate() {
            let Some(Slot::Hero(hero)) = slot else { continue };
            while hero.skill_choices > 0 {
                if hero.offered.is_empty() {
                    let level = hero.level.saturating_sub(hero.skill_choices);
                    hero.offered = offer(hero, level, allowed, &tables.skills, rng);
                }
                if !hero.offered.is_empty() {
                    return Some((army.id, i));
                }
                // This hero knows all there is.
                hero.skill_choices -= 1;
            }
        }
    }
    None
}

/// What came of a choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Learned {
    pub skill: Skill,
    /// The class the hero has now, if it changed.
    pub new_class: Option<usize>,
}

/// Take skill number `index` of a hero's offer.
pub fn choose(state: &mut GameState, army: ArmyId, slot: usize, index: usize, rng: &mut GlobalRandom) -> Result<Learned, String> {
    let member = state.army_mut(army).and_then(|a| a.army.slots.get_mut(slot));
    let Some(Some(Slot::Hero(hero))) = member else { return Err("there is no such hero".into()) };
    let skill = *hero.offered.get(index).ok_or("this skill is not offered")?;
    learn(hero, skill, rng);
    hero.offered.clear();
    hero.skill_choices = hero.skill_choices.saturating_sub(1);
    let changed = update_class(hero);
    Ok(Learned { skill, new_class: hero.advanced_class.filter(|_| changed) })
}

/// A hero as the map gives it, on its way into the game (`331560`): its level is at least what
/// its skills need if the map gives none (0), and for a higher one it learns by itself what it
/// is missing. Its skills of magic bring it spells, and it starts well rested.
pub fn prepare_map_hero(hero: &mut Hero, allowed: u64, table: &SkillTable, rng: &mut GlobalRandom) {
    // The game gives a hero its skills one by one, and a spell may come with each.
    for (skill, mastery) in std::mem::take(&mut hero.skills) {
        hero.skills.insert(skill, mastery);
        magic::learn_with_skill(hero, None, Skill { skill, mastery }, rng);
    }
    let lowest = lowest_level(hero.class, &hero.skills);
    if hero.level == 0 {
        hero.level = lowest.max(1);
    }
    hero.skill_choices = hero.level.saturating_sub(lowest);
    choose_alone(hero, allowed, table, rng);
    update_class(hero);
    hero.spell_points = magic::most_points(hero);
}
