//! Getting a battle ready, in the open field or for a castle: the field, the castle, the
//! scenery, the armies in their places.
//!
//! Rules don't open game archives, so whoever starts a battle hands over what comes from
//! the files ([`BattleFiles`]). Bridges and battles at sea are not here yet
//! (#222, #197).

use h4_formats::combat_object::CombatHeaderEntry;
use h4_state::army::MapArmy;

use super::deployment::Formation;
use super::ground::BattleGround;
use super::scenery::Scenery;
use super::siege::{Castle, CastlePart};
use super::state::BattleState;
use crate::battlefield::PlacedObstacle;
use crate::creatures::CreatureStats;
use crate::obstacle_placement::{ObstacleWeights, PlacerContext, SiegeLayout};
use crate::battle::summoning::Summon;
use crate::spells::SpellTable;

/// What a battle needs from the game's files.
pub struct BattleFiles<'a> {
    /// Everything that can stand on a field; `None` leaves the field bare.
    pub scenery: Option<SceneryFiles<'a>>,
    /// The game's spells; `None` for a battle where no spell or effect works.
    pub spells: Option<&'a SpellTable>,
    /// The footprint diameter of a `combat_actor` model, by its name
    /// ([`super::state::BattleUnit::model_name`]).
    pub footprint: &'a dyn Fn(&str) -> Result<u8, String>,
    /// The parts of a castle by its name ([`super::siege::castle_name`]); `None`: towns are
    /// fought for in the open field.
    pub castle: Option<CastleFiles<'a>>,
}

/// Reads `castle.<name>.h4d` and the models of its parts.
pub type CastleFiles<'a> = &'a dyn Fn(&str) -> Result<Vec<CastlePart>, String>;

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
/// `ground` is made from the map ([`BattleGround::from_map`]) or the same everywhere
/// ([`BattleGround::plain`]). It changes under a castle.
pub fn start(
    attacker: &MapArmy,
    defender: &MapArmy,
    creatures: &[CreatureStats],
    ground: &mut BattleGround,
    castle: Option<&Castle>,
    seed: u32,
    files: &BattleFiles,
) -> Result<(BattleState, Scenery), String> {
    if let Some(castle) = castle {
        ground.make_room_for(castle);
    }
    let mut field = ground.field();
    field.block_edges();
    let mut battle = BattleState::from_armies(attacker, defender, creatures, field, seed)?;
    if let Some(spells) = files.spells {
        battle.set_spells(spells.clone());
        battle.bring_spells(attacker, defender)?;
    }

    let mut context = PlacerContext::default();
    if let Some(castle) = castle {
        battle.place_castle(castle)?;
        context.siege = battle.siege().map(|siege| SiegeLayout {
            castle_x: siege.outer_row,
            gate: siege.gate.as_ref().map_or((0, 0), |gate| gate.at),
        });
    }

    // Before anybody stands on the field: the placer keeps the start places free itself.
    let mut scenery = match &files.scenery {
        Some(s) => battle.place_scenery(s.models, s.weights, &context, s.segments)?,
        None => Scenery::default(),
    };
    scenery.castle = castle.iter().flat_map(|c| &c.parts).map(|p| (p.model.clone(), p.position)).collect();

    // Ask the files now for those who may come later.
    let summon = |creature: usize| {
        let stats = creatures.get(creature).ok_or_else(|| format!("missing creature stats for {creature}"))?.clone();
        Ok(Summon { creature, size: (files.footprint)(&stats.keyword)?, stats })
    };
    battle.set_summons(battle.summonable().into_iter().map(summon).collect::<Result<_, String>>()?);

    let mut sizes = Vec::new();
    for unit in battle.units() {
        sizes.push((unit.id, (files.footprint)(&unit.model_name()?)?));
    }
    // Armies in our state have no formation yet, so both stand loose (the first of the three).
    let defenders = match castle.map(|c| c.level) {
        None => Formation::Loose,
        Some(3) => Formation::InTowers,
        Some(_) => Formation::BehindWalls,
    };
    battle.deploy_initial([Formation::Loose, defenders], &sizes)?;
    Ok((battle, scenery))
}
