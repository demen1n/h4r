//! Magic on the map: what a mage guild teaches, which spells a hero can learn and how its
//! spell points come back (`decomp/magic.md`).
//!
//! A town draws the spells of its guild when the game starts, all five levels at once, and
//! opens them as the guild and its libraries are built. A hero learns everything open to it
//! just by coming to the town. It needs the skill of the spell's school: the skill of mastery
//! `m` (0 basic .. 4 grandmaster) opens the levels up to `m + 1`.

use std::collections::BTreeSet;

use h4_formats::map_army::SpellSet;
use h4_formats::map_body::GuildSpells;
use h4_formats::table::Table;
use h4_state::army::{ArmyId, Hero, Skill, Slot};
use h4_state::map::{Content, ObjectId};
use h4_state::town::Town;
use h4_state::GameState;

use crate::artifact_effects::{self, Does};
use crate::effects::flag;
use crate::hero_stats::{stats_of_hero, SPELL_POINT_SKILLS};
use crate::random::GlobalRandom;
use crate::spells::{SpellRecord, SpellTable, KEYWORDS, SCHOOLS};
use crate::towns::building::{GRAIL, LIBRARIES, MAGE_GUILD_1};

/// Levels of spells, 1..=5.
pub const LEVELS: usize = 5;

/// The skill of a school is this plus the number of the school (`life` .. `nature`).
pub(crate) const SCHOOL_SKILLS: usize = 4;

const ORDER: usize = 1;
/// The town without mages, and the number of the schools.
const STRONGHOLD: usize = 5;

/// What the game's table says of a spell besides what a battle asks
/// ([`crate::spells::SpellRecord`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpellInfo {
    pub name: String,
    pub description: String,
    /// 1..=5; 0 for effects that nobody casts.
    pub level: usize,
    /// Spell points.
    pub cost: i32,
    /// Index into the schools, which go like the town types; `None` for no school.
    pub school: Option<usize>,
    /// Can be learned at all.
    pub teachable: bool,
    /// A guild has at least one of these in each level of each school, if there are any.
    pub important: bool,
    /// Is cast on the map; some of these also in battle.
    pub on_map: bool,
    pub in_battle: bool,
    /// Its numbers, as a battle knows them too.
    pub record: SpellRecord,
}

/// From `table.Spells`, by spell number. A spell the table lacks stays empty.
pub fn from_table(table: &Table) -> Result<Vec<SpellInfo>, String> {
    let column = |title: &str| table.column(title).ok_or_else(|| format!("table.Spells has no column {title:?}"));
    let (keyword, name, help, level, cost) =
        (column("Keyword")?, column("Name")?, column("Help Text")?, column("Level")?, column("Cost")?);
    let (school, teachable, important) = (column("Alignment")?, column("Teachable")?, column("High Priority")?);
    let (on_map, in_battle) = (column("Adventure")?, column("Combat")?);
    let records = SpellTable::from_table(table)?;
    let mut spells = vec![SpellInfo::default(); KEYWORDS.len()];
    for row in table.data_rows() {
        let cell = |column: usize| row.get(column).map_or("", |c| c.trim());
        let number = |column: usize| match cell(column) {
            "" => Ok(0),
            text => text.parse::<i32>().map_err(|_| format!("table.Spells: {text:?} of {} is not a number", cell(keyword))),
        };
        let Some(id) = KEYWORDS.iter().position(|k| k.eq_ignore_ascii_case(cell(keyword))) else { continue };
        spells[id] = SpellInfo {
            name: cell(name).to_string(),
            description: cell(help).to_string(),
            level: usize::try_from(number(level)?).ok().filter(|&l| l <= LEVELS).ok_or("table.Spells: a level above 5")?,
            cost: number(cost)?,
            school: SCHOOLS[..STRONGHOLD].iter().position(|s| s.eq_ignore_ascii_case(cell(school))),
            teachable: !cell(teachable).is_empty(),
            important: !cell(important).is_empty(),
            on_map: !cell(on_map).is_empty(),
            in_battle: !cell(in_battle).is_empty(),
            record: u8::try_from(id).ok().and_then(|id| records.get(id)).copied().unwrap_or_default(),
        };
    }
    Ok(spells)
}

/// How many spells of a level (1..=5) a guild has of its own school and of each of the two
/// schools next to it (VA `0x9951d0`).
const OWN_SPELLS: [usize; LEVELS] = [3, 3, 2, 2, 1];
const NEXT_SPELLS: [usize; LEVELS] = [2, 2, 2, 1, 1];

/// Draws the guilds and shrines of a map, one after another: a spell that is in fewer of them
/// comes first.
pub struct GuildDraw<'a> {
    spells: &'a [SpellInfo],
    /// What the map allows; `None` is everything.
    allowed: Option<&'a SpellSet>,
    /// In how many guilds and shrines of the map each spell is.
    used: Vec<u32>,
}

impl<'a> GuildDraw<'a> {
    pub fn new(spells: &'a [SpellInfo], allowed: Option<&'a SpellSet>) -> GuildDraw<'a> {
        GuildDraw { spells, allowed, used: vec![0; spells.len()] }
    }

    /// All spells of one town (`49b1d0`). `stored` is what the map says of the town.
    pub fn draw(&mut self, town_type: usize, stored: Option<&GuildSpells>, rng: &mut GlobalRandom) -> Vec<u8> {
        let mut guild: Vec<usize> = Vec::new();
        if town_type >= STRONGHOLD {
            return Vec::new();
        }
        for level in 1..=LEVELS {
            for school in 0..STRONGHOLD {
                let count = match (town_type + STRONGHOLD - school) % STRONGHOLD {
                    0 => OWN_SPELLS[level - 1],
                    1 | 4 => NEXT_SPELLS[level - 1],
                    _ => continue,
                };
                self.draw_level(&mut guild, level, school, count, stored, rng);
            }
        }
        // spell numbers go up to 217
        guild.into_iter().map(|spell| spell as u8).collect()
    }

    fn draw_level(
        &mut self,
        guild: &mut Vec<usize>,
        level: usize,
        school: usize,
        count: usize,
        stored: Option<&GuildSpells>,
        rng: &mut GlobalRandom,
    ) {
        let mut left = count;
        let all: Vec<usize> = (0..self.spells.len())
            .filter(|&s| self.spells[s].level == level && self.spells[s].school == Some(school))
            .collect();
        // what the map wants, even spells nobody could learn otherwise
        for &spell in all.iter().filter(|&&s| stored.is_some_and(|g| g.required.contains(s))).take(count) {
            self.take(guild, spell);
            left -= 1;
        }
        let teachable: Vec<usize> = all.into_iter().filter(|&s| self.spells[s].teachable).collect();
        let in_town: Vec<usize> =
            teachable.iter().copied().filter(|&s| stored.is_none_or(|g| g.allowed.contains(s))).collect();
        let on_map: Vec<usize> =
            in_town.iter().copied().filter(|&s| self.allowed.is_none_or(|a| a.contains(s))).collect();

        // first of all one important spell, any with the same chance
        let important: Vec<usize> = on_map.iter().copied().filter(|&s| self.spells[s].important).collect();
        if left > 0 && !important.is_empty() && !important.iter().any(|s| guild.contains(s)) {
            self.take(guild, important[rng.next() as usize % important.len()]);
            left -= 1;
        }
        // then what both the map and the town allow; if that is not enough, what the town
        // allows; and then anything
        for candidates in [on_map, in_town, teachable] {
            while left > 0 {
                let free = || candidates.iter().copied().filter(|s| !guild.contains(s));
                let Some(least) = free().map(|s| self.used[s]).min() else { break };
                let rarest: Vec<usize> = free().filter(|&s| self.used[s] == least).collect();
                self.take(guild, rarest[rng.next() as usize % rarest.len()]);
                left -= 1;
            }
        }
    }

    /// The spell of a shrine (`6aec0`): from what the shrine and the map allow; if there is
    /// nothing, from what the map allows, and then any. `None` if the school has no spell of
    /// this level (1..=5) at all.
    pub fn draw_shrine(
        &mut self,
        school: usize,
        level: usize,
        stored: Option<&SpellSet>,
        rng: &mut GlobalRandom,
    ) -> Option<u8> {
        let teachable: Vec<usize> = (0..self.spells.len())
            .filter(|&s| self.spells[s].teachable && self.spells[s].level == level && self.spells[s].school == Some(school))
            .collect();
        let on_map: Vec<usize> =
            teachable.iter().copied().filter(|&s| self.allowed.is_none_or(|a| a.contains(s))).collect();
        let in_shrine: Vec<usize> = on_map.iter().copied().filter(|&s| stored.is_none_or(|a| a.contains(s))).collect();
        let candidates = [in_shrine, on_map, teachable].into_iter().find(|c| !c.is_empty())?;
        let least = candidates.iter().map(|&s| self.used[s]).min()?;
        let rarest: Vec<usize> = candidates.into_iter().filter(|&s| self.used[s] == least).collect();
        let spell = rarest[rng.next() as usize % rarest.len()];
        self.used[spell] += 1;
        u8::try_from(spell).ok()
    }

    fn take(&mut self, guild: &mut Vec<usize>, spell: usize) {
        guild.push(spell);
        self.used[spell] += 1;
    }
}

/// Schools of the two libraries by town type (VA `0x995d38`).
const LIBRARY_SCHOOLS: [[usize; 2]; STRONGHOLD] = [[4, 1], [0, 2], [1, 3], [2, 4], [3, 0]];

/// Level of the mage guild, 0 without one. Maps mark guilds as built even in strongholds,
/// which can't have them; those don't count.
pub fn guild_level(town: &Town) -> usize {
    if town.town_type >= STRONGHOLD {
        return 0;
    }
    (1..=LEVELS).rev().find(|level| town.built.contains(MAGE_GUILD_1 + level - 1)).unwrap_or(0)
}

/// The spells the town teaches now (`49b970`): of its own school and of the schools of its
/// libraries, up to the level of the guild. `order_grail`: the owner has the grail of Order,
/// which opens all levels in the towns of Order that have a guild.
pub fn open_spells(town: &Town, order_grail: bool, spells: &[SpellInfo]) -> Vec<u8> {
    let level = match guild_level(town) {
        0 => return Vec::new(),
        _ if order_grail && town.town_type == ORDER => LEVELS,
        level => level,
    };
    let Some(libraries) = LIBRARY_SCHOOLS.get(town.town_type) else { return Vec::new() };
    let mut schools = vec![town.town_type];
    schools.extend(libraries.iter().zip(LIBRARIES).filter(|(_, b)| town.built.contains(*b)).map(|(s, _)| *s));
    let open = |s: &u8| {
        spells.get(usize::from(*s)).is_some_and(|i| i.level <= level && i.school.is_some_and(|s| schools.contains(&s)))
    };
    town.guild.iter().copied().filter(open).collect()
}

/// Whether a town of Order gets the good of its grail: the town itself or another of the same
/// player has it (`16260`).
pub fn has_order_grail(state: &GameState, town: ObjectId) -> bool {
    let Some(object) = state.object(town) else { return false };
    let grail = |content: &Content| matches!(content, Content::Town(t) if t.town_type == ORDER && t.built.contains(GRAIL));
    grail(&object.content) || object.owner.is_some() && state.objects.iter().any(|o| o.owner == object.owner && grail(&o.content))
}

/// Whether the hero's skills are enough for a spell (`32dc50`).
pub fn can_learn(hero: &Hero, spell: u8, spells: &[SpellInfo]) -> bool {
    let Some(info) = spells.get(usize::from(spell)) else { return false };
    let Some(school) = info.school else { return false };
    let mastery = hero.skills.get(&((SCHOOL_SKILLS + school) as u8)).map(|&m| usize::from(m) + 1);
    !hero.spells.contains(&spell) && info.level <= mastery.unwrap_or(0)
}

/// Spells one of which comes with the first step of a skill (`156b30`): the skills needed, and
/// the spells.
const SPELLS_OF_SKILLS: [(&[Skill], &[&str]); 10] = [
    (&[basic(7)], &["bloodlust", "burning hands", "firebreathing", "haste", "magic arrow"]),
    (&[basic(6)], &["curse", "poison", "raise skeletons", "ray of suffering"]),
    (&[basic(4)], &["bind wound", "bless", "holy armor"]),
    (&[basic(8)], &["nature haste", "stoneskin", "summon leprechaun", "summon sprite", "summon wolf"]),
    (&[basic(5)], &["blur", "precision", "magic fist"]),
    // Demonology (28) brings a demon for each step of nature magic.
    (&[Skill { skill: 8, mastery: 0 }, basic(28)], &["summon imps"]),
    (&[Skill { skill: 8, mastery: 1 }, basic(28)], &["summon cerberus"]),
    (&[Skill { skill: 8, mastery: 2 }, basic(28)], &["summon ice demon"]),
    (&[Skill { skill: 8, mastery: 3 }, basic(28)], &["summon venom spawn"]),
    (&[Skill { skill: 8, mastery: 4 }, basic(28)], &["summon devils"]),
];

const fn basic(skill: u8) -> Skill {
    Skill { skill, mastery: 0 }
}

/// The spells a hero gets as it learns `new` (`3309c0`), told by the skills it had `before`.
/// Each list whose last missing skill this is gives one spell, unless the hero knows one of
/// the list already. Their levels are never above what the skills open.
pub fn learn_with_skill(hero: &mut Hero, before: Option<u8>, new: Skill, rng: &mut GlobalRandom) {
    for (needs, list) in SPELLS_OF_SKILLS {
        let completed = |need: &Skill| need.skill == new.skill && need.mastery <= new.mastery && before.is_none_or(|m| m < need.mastery);
        let has = |need: &Skill| need.skill == new.skill || hero.skills.get(&need.skill).is_some_and(|&m| m >= need.mastery);
        if !needs.iter().any(completed) || !needs.iter().all(has) {
            continue;
        }
        let numbers: Vec<u8> = list.iter().filter_map(|name| KEYWORDS.iter().position(|k| k == name)).map(|n| n as u8).collect();
        if !numbers.iter().any(|n| hero.spells.contains(n)) {
            hero.spells.insert(numbers[rng.next() as usize % numbers.len()]);
        }
    }
}

/// Percent of the spell points a hero has at least after it comes to a guild of each level
/// (VA `0x995d24`).
const POINTS_FOR_VISIT: [i32; LEVELS] = [35, 50, 65, 80, 100];

/// Somebody has come to the town, or something new was built: the heroes there learn what is
/// open to them, and those who come also rest (`496360`, `496570`). In the game dead heroes
/// learn too. Tells what each hero learned: army, slot, spells.
pub fn teach(state: &mut GameState, town: ObjectId, armies: &[ArmyId], spells: &[SpellInfo]) -> Vec<(ArmyId, usize, Vec<u8>)> {
    let grail = has_order_grail(state, town);
    let Some(Content::Town(t)) = state.object(town).map(|o| &o.content) else { return Vec::new() };
    let (open, level) = (open_spells(t, grail, spells), guild_level(t));
    let mut learned = Vec::new();
    for &id in armies {
        let Some(army) = state.army_mut(id) else { continue };
        for (slot, member) in army.army.slots.iter_mut().enumerate() {
            let Some(Slot::Hero(hero)) = member else { continue };
            let new: Vec<u8> = open.iter().copied().filter(|&s| can_learn(hero, s, spells)).collect();
            hero.spells.extend(&new);
            if level > 0 {
                rest(hero, POINTS_FOR_VISIT[level - 1]);
            }
            if !new.is_empty() {
                learned.push((id, slot, new));
            }
        }
    }
    learned
}

/// A night in or next to a town with a guild gives a hero all its spell points, and with the
/// grail of Order up to twice as many (`499f10`).
pub fn night_in_town(town: &Town, order_grail: bool, hero: &mut Hero) {
    match guild_level(town) {
        0 => {}
        level if order_grail && town.town_type == ORDER => rest(hero, 75 + 25 * level as i32),
        _ => rest(hero, 100),
    }
}

/// At least this percent of the most spell points the hero can have.
fn rest(hero: &mut Hero, percent: i32) {
    hero.spell_points = hero.spell_points.max(most_points(hero) * percent / 100);
}

/// The most spell points a hero can have by itself.
pub fn most_points(hero: &Hero) -> i32 {
    // a hero with impossible numbers is refused when a battle starts
    stats_of_hero(hero).map_or(0, |s| s.spell_points)
}

/// The second skill of each school, which makes its spells stronger (VA `0x989014`).
const POWER_SKILLS: [u8; 5] = [22, 25, 28, 31, 34];
/// Sorcery, which makes damaging spells stronger still.
const SORCERY: u8 = 32;
/// What it adds, percent: without the skill, basic .. grandmaster (VA `0x989110`).
const SORCERY_BONUS: [i32; 6] = [0, 20, 40, 60, 80, 100];

/// One more than the mastery of a skill, 0 without it.
fn step(hero: &Hero, skill: u8) -> usize {
    hero.skills.get(&skill).map_or(0, |&m| usize::from(m) + 1)
}

/// Whether the hero is good enough at the school of a spell to cast it (`32dba0`).
pub fn has_skill_for(hero: &Hero, spell: &SpellRecord) -> bool {
    let steps = spell.school.map_or(0, |school| step(hero, SCHOOL_SKILLS as u8 + school));
    usize::from(spell.level) <= steps
}

/// How strong a spell of this hero is: damage, hit points, creatures (`32db20`). `grail` is what
/// the player's grail adds, percent.
pub fn spell_power(hero: &Hero, spell: u8, record: &SpellRecord, grail: i32) -> i32 {
    let skill = record.school.and_then(|s| POWER_SKILLS.get(usize::from(s)));
    let mut percent = 100 + 20 * skill.map_or(0, |&s| step(hero, s) as i32);
    if record.flags & flag::DAMAGE != 0 {
        percent += SORCERY_BONUS[step(hero, SORCERY).min(5)];
    }
    percent += artifact_effects::spell_power(hero, spell, record) + grail;
    record.power(i32::try_from(hero.level).unwrap_or(i32::MAX), percent)
}

/// Every night a living hero gets some spell points back (`32d9b0`). More than it can have are
/// left as they are.
pub fn new_day(hero: &mut Hero) {
    let most = most_points(hero);
    if hero.spell_points >= most {
        return;
    }
    let skills: i32 = SPELL_POINT_SKILLS.iter().filter_map(|s| hero.skills.get(s)).map(|&m| i32::from(m) * 2 + 2).sum();
    let artifacts = artifact_effects::sum(hero, |does| match does {
        Does::SpellPointsADay(n) => Some(n),
        _ => None,
    });
    hero.spell_points = (hero.spell_points + 2 + skills + artifacts).min(most);
}

/// Spell points a hero gets for good, with the points themselves (`2bfd90`).
pub fn raise_most_points(hero: &mut Hero, by: i32) {
    let before = hero.spell_points;
    hero.bonuses.spell_points += by;
    hero.spell_points = before.max((before + by).min(most_points(hero)));
}

/// The armies a town teaches when its window opens: the garrison and the one
/// that came.
pub fn pupils(state: &GameState, town: ObjectId, visitor: Option<ArmyId>) -> Vec<ArmyId> {
    state.garrison(town).map(|a| a.id).into_iter().chain(visitor).collect()
}

/// Spells for a book, by school and level.
pub fn in_order(known: &BTreeSet<u8>, spells: &[SpellInfo]) -> Vec<u8> {
    let mut all: Vec<u8> = known.iter().copied().filter(|&s| spells.get(usize::from(s)).is_some()).collect();
    all.sort_by_key(|&s| (spells[usize::from(s)].school, spells[usize::from(s)].level, s));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use h4_state::town::{BuildingSet, DWELLINGS};

    /// Four spells of each level and school, the first of them important.
    fn spells() -> Vec<SpellInfo> {
        (0..100)
            .map(|i| SpellInfo {
                level: i / 20 + 1,
                school: Some(i / 4 % 5),
                teachable: true,
                important: i % 4 == 0,
                ..SpellInfo::default()
            })
            .collect()
    }

    fn town(town_type: usize, built: &[usize], guild: Vec<u8>) -> Town {
        Town {
            name: String::new(),
            town_type,
            built: BuildingSet::of(built),
            forbidden: BuildingSet::default(),
            built_today: false,
            days_to_hero: 0,
            days_to_vortex: 0,
            population: [0; DWELLINGS],
            guild,
        }
    }

    #[test]
    fn a_guild_has_its_own_and_the_next_schools() {
        let table = spells();
        let mut draw = GuildDraw::new(&table, None);
        let guild = draw.draw(0, None, &mut GlobalRandom::new(7));
        let count = |level: usize, school: usize| {
            guild.iter().filter(|&&s| table[usize::from(s)].level == level && table[usize::from(s)].school == Some(school)).count()
        };
        for level in 1..=LEVELS {
            assert_eq!(count(level, 0), OWN_SPELLS[level - 1], "life");
            assert_eq!(count(level, 1), NEXT_SPELLS[level - 1], "order");
            assert_eq!(count(level, 4), NEXT_SPELLS[level - 1], "nature");
            assert_eq!(count(level, 2) + count(level, 3), 0, "death and chaos");
            // with a choice of one important spell in each group it is always there
            assert!(guild.contains(&((level as u8 - 1) * 20)));
        }
        assert!(draw.draw(STRONGHOLD, None, &mut GlobalRandom::new(7)).is_empty());
    }

    #[test]
    fn a_map_decides_what_is_there() {
        let table = spells();
        let set = |spells: &[usize]| {
            let mut bytes = vec![0; 24];
            spells.iter().for_each(|&s| bytes[s / 8] |= 1 << (s % 8));
            SpellSet(bytes)
        };
        // life of level 1 is 0..4; the town wants 3 and allows 1 and 2, the map allows only 2
        let stored = GuildSpells { required: set(&[3]), allowed: set(&[1, 2]) };
        let allowed = set(&[2]);
        let guild = GuildDraw::new(&table, Some(&allowed)).draw(0, Some(&stored), &mut GlobalRandom::new(1));
        assert_eq!(guild[..3], [3, 2, 1]);
    }

    #[test]
    fn rare_spells_come_first() {
        let table = spells();
        let mut draw = GuildDraw::new(&table, None);
        let mut rng = GlobalRandom::new(3);
        let level_5 = |guild: Vec<u8>| guild.into_iter().filter(|&s| s >= 80 && table[usize::from(s)].school == Some(0)).collect::<Vec<_>>();
        // level 5 has one spell, always the only important one
        assert_eq!(level_5(draw.draw(0, None, &mut rng)), [80]);
        assert_eq!(draw.used[80], 1);
        // of 4 spells 3 are taken each time, so after 4 towns the count can't differ by more than
        // what the important one adds
        (0..3).for_each(|_| drop(draw.draw(0, None, &mut rng)));
        let used: Vec<u32> = draw.used[1..4].to_vec();
        assert!(used.iter().max().unwrap() - used.iter().min().unwrap() <= 1, "{used:?}");
    }

    #[test]
    fn what_is_built_opens_spells() {
        let table = spells();
        // Order (1): life of level 1, order of levels 1 and 2, death of level 1
        let guild = vec![0, 4, 24, 8];
        let open = |built: &[usize], grail| open_spells(&town(1, built, guild.clone()), grail, &table);
        assert_eq!(open(&[], true), [0; 0], "a grail without a guild teaches nothing");
        assert_eq!(open(&[20], false), [4]);
        assert_eq!(open(&[20, 25], false), [0, 4]);
        assert_eq!(open(&[20, 21, 26], false), [4, 24, 8]);
        assert_eq!(open(&[20], true), [4, 24]);
    }

    #[test]
    fn skills_bring_spells_and_open_levels() {
        let id = |name: &str| KEYWORDS.iter().position(|k| *k == name).unwrap() as u8;
        let mut rng = GlobalRandom::new(5);
        let mut hero = Hero::new(9, true);
        let table = spells();
        assert!(!can_learn(&hero, 16, &table), "no nature magic yet");
        crate::skills::learn(&mut hero, basic(8), &mut rng);
        assert_eq!(hero.spells.len(), 1);
        crate::skills::learn(&mut hero, Skill { skill: 8, mastery: 1 }, &mut rng);
        assert_eq!(hero.spells.len(), 1, "only the first step brings a spell");
        assert!(can_learn(&hero, 36, &table) && !can_learn(&hero, 56, &table));
        // demonology brings all demons that nature magic is enough for
        crate::skills::learn(&mut hero, basic(28), &mut rng);
        assert!(hero.spells.contains(&id("summon imps")) && hero.spells.contains(&id("summon cerberus")));
        assert!(!hero.spells.contains(&id("summon ice demon")));
        crate::skills::learn(&mut hero, Skill { skill: 8, mastery: 2 }, &mut rng);
        assert!(hero.spells.contains(&id("summon ice demon")));
    }

    #[test]
    fn spell_points_come_back() {
        let mut hero = Hero::new(3, true);
        hero.skills.insert(21, 1);
        assert_eq!(most_points(&hero), 30);
        new_day(&mut hero);
        assert_eq!(hero.spell_points, 6);
        raise_most_points(&mut hero, 6);
        assert_eq!((hero.spell_points, most_points(&hero)), (12, 36));
        rest(&mut hero, POINTS_FOR_VISIT[1]);
        assert_eq!(hero.spell_points, 18);
        night_in_town(&town(1, &[20], Vec::new()), false, &mut hero);
        assert_eq!(hero.spell_points, 36);
        night_in_town(&town(1, &[20, 21], Vec::new()), true, &mut hero);
        assert_eq!(hero.spell_points, 45);
        new_day(&mut hero);
        assert_eq!(hero.spell_points, 45, "what is above the most stays");
    }

    /// Shrines share the count of used spells with each other, and leave their own list only
    /// if nothing of it fits.
    #[test]
    fn shrines_take_the_rarest_spell_they_may_teach() {
        let spell = |level| SpellInfo { level, school: Some(2), teachable: true, ..SpellInfo::default() };
        let spells = [spell(1), spell(1), spell(2), spell(1)];
        let mut rng = GlobalRandom::new(1);
        let on_map = SpellSet(vec![0b0111]);
        let mut draw = GuildDraw::new(&spells, Some(&on_map));
        let mut two: Vec<_> = (0..2).map(|_| draw.draw_shrine(2, 1, None, &mut rng)).collect();
        two.sort();
        assert_eq!(two, [Some(0), Some(1)]);
        // this shrine has only a spell that the map forbids: back to those of the map
        let own = SpellSet(vec![0b1000]);
        assert!(matches!(draw.draw_shrine(2, 1, Some(&own), &mut rng), Some(0 | 1)));
        assert_eq!(draw.draw_shrine(2, 5, None, &mut rng), None);
        assert_eq!(draw.draw_shrine(5, 1, None, &mut rng), None);
    }
}
