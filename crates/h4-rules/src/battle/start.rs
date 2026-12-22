//! Getting a normal battle in the open field ready: the field, the scenery, the armies in
//! their places.
//!
//! Rules don't open game archives, so whoever starts a battle hands over what comes from
//! the files ([`BattleFiles`]). Sieges, bridges and battles at sea are not here yet
//! (#74, #222, #197).

use h4_formats::combat_object::CombatHeaderEntry;
use h4_state::army::MapArmy;

use super::deployment::Formation;
use super::scenery::Scenery;
use super::state::BattleState;
use crate::battlefield::{BattlefieldGrid, CellSurface, PlacedObstacle, FLAG_10};
use crate::creatures::CreatureStats;
use crate::obstacle_placement::{ObstacleWeights, PlacerContext};

/// What a battle needs from the game's files.
pub struct BattleFiles<'a> {
    /// Everything that can stand on a field; `None` leaves the field bare.
    pub scenery: Option<SceneryFiles<'a>>,
    /// The footprint diameter of a `combat_actor` model, by its name
    /// ([`super::state::BattleUnit::model_name`]).
    pub footprint: &'a dyn Fn(&str) -> Result<u8, String>,
}

/// The game's scenery models and how often each is chosen.
#[derive(Clone)]
pub struct SceneryFiles<'a> {
    pub models: &'a [CombatHeaderEntry],
    pub weights: &'a ObstacleWeights,
    /// The pieces of `models[i]`, see [`BattleState::place_scenery`].
    pub segments: &'a dyn Fn(usize) -> Result<Vec<PlacedObstacle>, String>,
}

/// A battle ready for its first turn, and the scenery that was placed (for drawing it).
///
/// `terrain` is the ground of the whole field, 0..=8 as in [`super::terrain_costs`]. The
/// game mixes the ground from the tiles around the battle; that isn't ported yet (#202).
pub fn start(
    attacker: &MapArmy,
    defender: &MapArmy,
    creatures: &[CreatureStats],
    terrain: u8,
    seed: u32,
    files: &BattleFiles,
) -> Result<(BattleState, Scenery), String> {
    let mut field = BattlefieldGrid::standard(CellSurface { terrain, flags: FLAG_10 });
    field.block_edges();
    let mut battle = BattleState::from_armies(attacker, defender, creatures, field, seed)?;

    // Before anybody stands on the field: the placer keeps the start places free itself.
    let scenery = match &files.scenery {
        Some(s) => battle.place_scenery(s.models, s.weights, &PlacerContext::default(), s.segments)?,
        None => Scenery::default(),
    };

    let mut sizes = Vec::new();
    for unit in battle.units() {
        sizes.push((unit.id, (files.footprint)(&unit.model_name()?)?));
    }
    // Armies in our state have no formation yet, so both stand loose (the first of the three).
    battle.deploy_initial([Formation::Loose; 2], &sizes)?;
    Ok((battle, scenery))
}
