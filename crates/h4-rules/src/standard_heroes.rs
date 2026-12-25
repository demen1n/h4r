//! The game's own heroes (`table.heroes`): name, class, gender and portrait. A hero of a map
//! that has no portrait or no name gets them from here (`decomp/placement.md`).

use h4_formats::table::Table;
use h4_state::HeroesUsed;

use crate::heroes::CLASSES;
use crate::portraits::portrait_by_keyword;
use crate::random::GlobalRandom;

/// A row of the table.
#[derive(Debug, Clone, PartialEq)]
pub struct StandardHero {
    pub name: String,
    pub male: bool,
    /// Index into [`CLASSES`]. `None` for a "generic" row: that one is only a name, for a
    /// hero whose portrait somebody else has already.
    pub class: Option<usize>,
    /// Number of its picture ([`crate::portraits`]).
    pub portrait: Option<usize>,
    pub biography: String,
    /// "Allowed By Default": may be chosen at random. Heroes of the campaigns may not.
    pub allowed: bool,
}

/// All rows in the table's order.
#[derive(Debug, Clone, Default)]
pub struct StandardHeroes(Vec<StandardHero>);

impl StandardHeroes {
    /// Read as the game does (`2673b0`): rows without a keyword are headings. Unlike the other
    /// tables this one has a single header row, so `Table::column` and `data_rows` don't fit.
    pub fn from_table(table: &Table) -> Result<StandardHeroes, String> {
        let (titles, rows) = table.rows.split_first().ok_or("table.heroes is empty")?;
        let column = |title: &str| titles.iter().position(|c| c.trim() == title).ok_or(format!("table.heroes has no column {title:?}"));
        let (keyword, name, sex) = (column("Keyword")?, column("Name")?, column("Sex")?);
        let (class, allowed, biography) = (column("Class")?, column("Allowed By Default")?, column("Biography")?);
        let mut heroes = Vec::new();
        for row in rows {
            let text = |c: usize| row.get(c).map(|s| s.trim()).unwrap_or_default();
            if text(keyword).is_empty() {
                continue;
            }
            heroes.push(StandardHero {
                name: text(name).to_string(),
                male: text(sex).eq_ignore_ascii_case("male"),
                class: CLASSES.iter().position(|c| c.keyword.eq_ignore_ascii_case(text(class))),
                portrait: portrait_by_keyword(text(keyword)),
                biography: text(biography).to_string(),
                allowed: !text(allowed).is_empty(),
            });
        }
        Ok(StandardHeroes(heroes))
    }

    /// The story of the hero with this portrait, empty if the table has none.
    pub fn biography(&self, portrait: usize) -> &str {
        self.of_portrait(portrait).map_or("", |row| &self.0[row].biography)
    }

    /// The row of a portrait. If there are several, the game remembers the last.
    fn of_portrait(&self, portrait: usize) -> Option<usize> {
        self.0.iter().rposition(|h| h.portrait == Some(portrait))
    }
}

/// What a hero of the map becomes.
#[derive(Debug, Clone, PartialEq)]
pub struct ChosenHero {
    /// Index into [`CLASSES`].
    pub class: usize,
    pub male: bool,
    pub name: String,
    pub portrait: Option<usize>,
}

/// Who is on the map already, so that the next hero is somebody else (the game's map keeps
/// two lists of counters at `+0xf0`).
pub struct Roster<'a> {
    heroes: &'a StandardHeroes,
    used: HeroesUsed,
}

impl<'a> Roster<'a> {
    /// `allowed`: the map's own list, by portrait; the table decides about those it leaves out.
    pub fn new(heroes: &'a StandardHeroes, allowed: Option<&'a [bool]>) -> Roster<'a> {
        Roster::resume(heroes, HeroesUsed { allowed: allowed.map(<[bool]>::to_vec), ..HeroesUsed::default() })
    }

    /// Go on with what [`Roster::into_used`] gave.
    pub fn resume(heroes: &'a StandardHeroes, mut used: HeroesUsed) -> Roster<'a> {
        // a game without the table of heroes, such as a test, has no counters
        used.portraits.resize(heroes.0.len(), 0);
        used.names.resize(heroes.0.len(), 0);
        Roster { heroes, used }
    }

    /// What a game has to remember.
    pub fn into_used(self) -> HeroesUsed {
        self.used
    }

    fn is_allowed(&self, hero: &StandardHero) -> bool {
        let by_map = hero.portrait.and_then(|p| self.used.allowed.as_ref()?.get(p).copied());
        by_map.unwrap_or(hero.allowed)
    }

    /// The hero with this portrait (`330e90`). The second one with it has another name.
    /// `None` if the table doesn't have the portrait.
    pub fn with_portrait(&mut self, portrait: usize) -> Option<ChosenHero> {
        let row = self.heroes.of_portrait(portrait)?;
        let taken = self.used.portraits[row] > 0;
        let male = self.heroes.0[row].male;
        let other = if taken { self.names_by_use(male).first().copied() } else { None };
        self.take(row, other.unwrap_or(row))
    }

    /// A random hero of this class and gender (`3311f0`, `267fb0`): one of those whose
    /// portraits were used the least. One roll, also if there is nobody to choose from (the
    /// game's own table always has somebody).
    pub fn random(&mut self, class: usize, male: bool, rng: &mut GlobalRandom) -> Option<ChosenHero> {
        let roll = rng.next() as usize;
        let rows = self.rows(class, male);
        // the remainder of a division by zero would be an error
        let index = roll.checked_rem(rows.len())?;
        self.take(rows[index].0, rows[index].1)
    }

    /// Everybody [`Roster::random`] would choose from now.
    pub fn candidates(&self, class: usize, male: bool) -> Vec<ChosenHero> {
        self.rows(class, male).into_iter().filter_map(|(row, name)| self.chosen(row, name)).collect()
    }

    /// The one with this number among the [`Roster::candidates`] comes to the map.
    pub fn choose(&mut self, class: usize, male: bool, index: usize) -> Option<ChosenHero> {
        let &(row, name) = self.rows(class, male).get(index)?;
        self.take(row, name)
    }

    /// The candidates: the row of the portrait and the row of the name.
    fn rows(&self, class: usize, male: bool) -> Vec<(usize, usize)> {
        let fits = |h: &StandardHero| h.class == Some(class) && h.male == male && h.portrait.is_some() && self.is_allowed(h);
        let fitting: Vec<usize> = (0..self.heroes.0.len()).filter(|&row| fits(&self.heroes.0[row])).collect();
        let least = fitting.iter().map(|&row| self.used.portraits[row]).min().unwrap_or(0);
        let candidates = fitting.into_iter().filter(|&row| self.used.portraits[row] == least);
        // if everybody is on the map already, the candidates get other names, one after another
        let names = if least == 0 { Vec::new() } else { self.names_by_use(male) };
        candidates.enumerate().map(|(i, row)| (row, if names.is_empty() { row } else { names[i % names.len()] })).collect()
    }

    /// Rows that are only names, the least used first, then in the table's order.
    fn names_by_use(&self, male: bool) -> Vec<usize> {
        let is_name = |h: &StandardHero| h.class.is_none() && h.male == male;
        let mut rows: Vec<usize> = (0..self.heroes.0.len()).filter(|&row| is_name(&self.heroes.0[row])).collect();
        rows.sort_by_key(|&row| self.used.names[row]);
        rows
    }

    /// Count the hero (`331560`).
    fn take(&mut self, row: usize, name: usize) -> Option<ChosenHero> {
        let hero = self.chosen(row, name)?;
        self.used.portraits[row] += 1;
        self.used.names[name] += 1;
        Some(hero)
    }

    fn chosen(&self, row: usize, name: usize) -> Option<ChosenHero> {
        let hero = &self.heroes.0[row];
        let class = hero.class?;
        Some(ChosenHero { class, male: hero.male, name: self.heroes.0[name].name.clone(), portrait: hero.portrait })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two knights, a knight of a campaign, and two spare names.
    fn heroes() -> StandardHeroes {
        let hero = |name: &str, class, portrait, allowed| StandardHero { name: name.into(), male: true, class, portrait, biography: String::new(), allowed };
        StandardHeroes(vec![
            hero("Ann's brother", Some(0), Some(7), true),
            hero("Bob", Some(0), Some(3), true),
            hero("Lysander", Some(0), Some(9), false),
            hero("spare 1", None, None, true),
            hero("spare 2", None, None, true),
        ])
    }

    #[test]
    fn nobody_comes_twice_until_all_are_there() {
        let heroes = heroes();
        let mut roster = Roster::new(&heroes, None);
        let mut rng = GlobalRandom::new(1);
        let mut names: Vec<String> = (0..4).map(|_| roster.random(0, true, &mut rng).unwrap().name).collect();
        names[..2].sort();
        assert_eq!(names[..2], ["Ann's brother", "Bob"]);
        // then the portraits come again under spare names, each once
        assert!(names[2..].iter().all(|n| n.starts_with("spare")), "{names:?}");
        assert_ne!(names[2], names[3]);
        assert_eq!(roster.random(1, true, &mut rng), None);
    }

    #[test]
    fn a_portrait_brings_name_and_class() {
        let heroes = heroes();
        let mut roster = Roster::new(&heroes, None);
        let first = roster.with_portrait(9).unwrap();
        assert_eq!((first.name.as_str(), first.class, first.portrait), ("Lysander", 0, Some(9)));
        assert_eq!(roster.with_portrait(9).unwrap().name, "spare 1");
        assert_eq!(roster.with_portrait(9).unwrap().name, "spare 2");
        assert_eq!(roster.with_portrait(100), None);
    }

    #[test]
    fn the_map_decides_who_may_come() {
        let heroes = heroes();
        let mut allowed = vec![false; 312];
        allowed[9] = true;
        let mut roster = Roster::new(&heroes, Some(&allowed));
        assert_eq!(roster.random(0, true, &mut GlobalRandom::new(5)).unwrap().name, "Lysander");
    }
}
