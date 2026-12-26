//! What the game's tables say, gathered for the rules of the adventure map.

use h4_formats::table::Table;
use h4_state::Resources;

use crate::artifacts::{self, ArtifactInfo};
use crate::creatures::{self, CreatureStats, KEYWORDS};
use crate::banks::{self, BankKind};
use crate::magic::{self, SpellInfo};
use crate::skills::SkillTable;
use crate::standard_heroes::StandardHeroes;
use crate::towns::BuildingTable;

#[derive(Debug, Clone, Default)]
pub struct Tables {
    /// By creature id.
    pub creatures: Vec<CreatureStats>,
    /// What one creature costs, by creature id.
    pub creature_costs: Vec<Resources>,
    pub buildings: BuildingTable,
    pub skills: SkillTable,
    /// By artifact id.
    pub artifacts: Vec<ArtifactInfo>,
    pub heroes: StandardHeroes,
    /// By spell number.
    pub spells: Vec<SpellInfo>,
    /// Kinds of creature banks.
    pub banks: Vec<BankKind>,
}

impl Tables {
    /// From the game's `table.<name>`, which `read` gets by name.
    pub fn load(read: impl Fn(&str) -> Result<Table, String>) -> Result<Tables, String> {
        let creature_table = &read("creatures")?;
        let columns = PriceColumns::of(creature_table, "table.creatures")?;
        let keyword = creature_table.column("Keyword").ok_or("table.creatures has no column \"Keyword\"")?;
        let creature_costs = KEYWORDS
            .iter()
            .map(|k| {
                let row = creature_table.data_rows().iter().find(|r| r.get(keyword).is_some_and(|c| c.trim().eq_ignore_ascii_case(k)));
                columns.read(row.ok_or(format!("table.creatures has no {k:?}"))?)
            })
            .collect::<Result<_, _>>()?;
        let creatures = creatures::in_enum_order(&creatures::from_table(creature_table)?)?;
        Ok(Tables {
            banks: banks::from_table(&read("creature_banks")?, &creatures)?,
            creatures,
            creature_costs,
            buildings: BuildingTable::from_table(&read("buildings")?)?,
            skills: SkillTable::read(&read("skills")?, &read("skill_weights")?)?,
            artifacts: artifacts::from_table(&read("Artifacts")?)?,
            heroes: StandardHeroes::from_table(&read("heroes")?)?,
            spells: magic::from_table(&read("Spells")?)?,
        })
    }

    /// Nothing for a creature the tables don't know.
    pub fn creature_cost(&self, creature: usize) -> Resources {
        self.creature_costs.get(creature).copied().unwrap_or_default()
    }
}

/// The columns of a price, which the tables name alike.
pub(crate) struct PriceColumns {
    columns: [usize; 7],
    table: &'static str,
}

impl PriceColumns {
    pub(crate) fn of(table: &Table, name: &'static str) -> Result<PriceColumns, String> {
        let mut columns = [0; 7];
        for (c, title) in columns.iter_mut().zip(["Gold", "Wood", "Ore", "Crystal", "Sulfur", "Mercury", "Gems"]) {
            *c = table.column(title).ok_or(format!("{name} has no column {title:?}"))?;
        }
        Ok(PriceColumns { columns, table: name })
    }

    /// Empty cells are zeros.
    pub(crate) fn read(&self, row: &[String]) -> Result<Resources, String> {
        let mut price = Resources::default();
        for (p, &c) in price.iter_mut().zip(&self.columns) {
            let text = row.get(c).map_or("", |s| s.trim());
            if !text.is_empty() {
                *p = text.parse().map_err(|_| format!("{}: price {text:?} is not a number", self.table))?;
            }
        }
        Ok(price)
    }
}
