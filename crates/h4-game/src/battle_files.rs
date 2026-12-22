//! What a battle needs from the game's archives: scenery models with their weights, and
//! the footprints of the creatures' and heroes' combat models.

use h4_formats::archive::Resources;
use h4_formats::combat_actor::CombatActorModel;
use h4_formats::combat_object::{CombatHeaderEntry, CombatHeaderTable, CombatObject};
use h4_formats::table::Table;
use h4_rules::battle::start::{BattleFiles, SceneryFiles};
use h4_rules::battlefield::PlacedObstacle;
use h4_rules::obstacle_placement::ObstacleWeights;

/// The lists that every battle uses, read once.
pub struct BattleData {
    models: Vec<CombatHeaderEntry>,
    weights: ObstacleWeights,
}

impl BattleData {
    pub fn load(res: &Resources) -> Result<BattleData, String> {
        let headers = res.read(CombatHeaderTable::RESOURCE).and_then(|b| CombatHeaderTable::read(&b));
        let weights = res.read("table.combat_obstacles.h4d").and_then(|b| Table::read(&b, "combat_obstacles"));
        Ok(BattleData {
            models: headers.map_err(|e| e.to_string())?.entries,
            weights: ObstacleWeights::from_table(&weights.map_err(|e| e.to_string())?),
        })
    }

    /// Lend everything to `f`, which starts a battle with it. (The rules borrow the
    /// functions that read models, so those have to live here while `f` runs.)
    pub fn with_files<T>(&self, res: &Resources, f: impl FnOnce(&BattleFiles) -> T) -> T {
        let segments = |model: usize| {
            let name = format!("combat_object.{}.h4d", self.models[model].name);
            let object = res.read(&name).and_then(|b| CombatObject::read(&b)).map_err(|e| e.to_string())?;
            PlacedObstacle::all_segments(&object)
        };
        let footprint = |name: &str| {
            let model = res.read(&format!("combat_actor.{name}.h4d")).and_then(|b| CombatActorModel::read(&b));
            model.map(|m| m.footprint_size()).map_err(|e| format!("{name}: {e}"))
        };
        f(&BattleFiles {
            scenery: Some(SceneryFiles { models: &self.models, weights: &self.weights, segments: &segments }),
            footprint: &footprint,
        })
    }
}
