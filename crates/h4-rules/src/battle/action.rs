//! What the active unit of a battle can do, and doing it.
//!
//! The rules of each step live in their own modules (`move_command`, `melee_command`,
//! `fire_field`...) and take many inputs. Here those inputs are gathered from the battle,
//! so that whoever makes the decisions — a person through the interface, or an AI — only
//! reads [`Options`] and answers with an [`Action`]. Nothing here chooses.

use std::collections::{BTreeMap, HashMap};

use super::area_shot::cell_center;
use super::area_spells::SpellTarget;
use super::casting::{Aim, CastReport, SpellOption};
use super::fire_field::ShotRules;
use super::gate_strike::{gate_positions, strike_gate};
use super::initiative::InitiativeStats;
use super::melee_command::{area_attack, effects_of, ranged_attack, MeleeContext, RangedContext, RangedReport, StackRules};
use super::move_command::{
    approach_and_attack_on, attack_positions_on, move_unit_on, search_for, turns_to_reach, AttackOrder, MoveReport, MoveRules,
};
use super::move_points::MoveModifiers;
use super::path::{flags, PathSearch};
use super::retaliation::can_shoot;
use super::siege::GateReport;
use super::state::{BattleState, MoraleSources, UnitId, UnitKind, UnitPosition};
use super::terrain_costs::{as_entry_costs, terrain_costs, TerrainCostInput};
use super::zone_of_control::{zones_for, ZoneTraits};
use crate::abilities;
use crate::artifact_effects::{self, Does};
use crate::effects::effect;

/// One order to the active unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Act later in this round.
    Wait,
    Defend,
    /// Walk toward this footprint corner, as far as the movement goes.
    MoveTo { at: (i32, i32) },
    /// Walk to `stand_at` (one of the target's attack positions) and strike; if it's too
    /// far for this turn, only walk toward it.
    Strike { target: UnitId, stand_at: (i32, i32) },
    /// Walk to one of [`Options::gate`] and strike the gate of the castle; if it's too far for
    /// this turn, only walk toward it.
    StrikeGate { stand_at: (i32, i32) },
    /// Shoot at an enemy; a unit that hits areas aims at its middle.
    Shoot { target: UnitId },
    /// Shoot at the area around a cell ([`Options::shoots_areas`]).
    ShootArea { at: (i32, i32) },
    /// Cast a spell ([`Options::spells`]). What the target has to be depends on its [`Aim`].
    Cast { spell: u8, target: SpellTarget },
}

/// What came of an [`Action`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionReport {
    Waited,
    Defended,
    Moved(MoveReport),
    Struck(AttackOrder),
    Gate(GateReport),
    Shot(RangedReport),
    Cast(CastReport),
}

/// An [`Action`] carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Performed {
    pub report: ActionReport,
    /// Those who died of it and came back to life by themselves: phoenixes.
    pub reborn: Vec<CastReport>,
}

/// A place to strike an enemy from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrikeOption {
    pub target: UnitId,
    pub stand_at: (i32, i32),
    /// The direction of the blow in degrees ([`attack_angles`](super::attack_angles)).
    pub angle: i32,
    /// Path cost of the place.
    pub cost: u32,
    /// The movement is enough to strike this turn.
    pub now: bool,
}

/// A place to strike the gate of a castle from; the fields are those of [`StrikeOption`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateOption {
    pub stand_at: (i32, i32),
    pub angle: i32,
    pub cost: u32,
    pub now: bool,
}

/// An enemy that can be shot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShotOption {
    pub target: UnitId,
    /// The damage is divided by this (distance, obstacles).
    pub penalty: i32,
}

/// Everything the active unit can do. Defending is always possible.
pub struct Options {
    pub unit: UnitId,
    pub movement: i32,
    pub can_wait: bool,
    pub shots: Vec<ShotOption>,
    /// Its shots hit areas and it can shoot now: any cell can be aimed at
    /// ([`BattleState::aim_area`]).
    pub shoots_areas: bool,
    /// The spells it can cast now.
    pub spells: Vec<SpellOption>,
    /// Every reachable place next to every enemy, near and far.
    pub strikes: Vec<StrikeOption>,
    /// Every reachable place at the closed gate, for who can break it.
    pub gate: Vec<GateOption>,
    /// The finished path search: which corners can be reached and at what cost.
    pub paths: PathSearch,
    mover: PreparedMover,
}

impl Options {
    /// Whether the unit goes by air.
    pub fn flies(&self) -> bool {
        self.mover.flies
    }

    /// In how many turns the unit gets to a place, at most 4; -1 if it can't.
    pub fn turns_to(&self, battle: &BattleState, place: (i32, i32)) -> i32 {
        let from = battle.unit(self.unit).and_then(|u| u.position).map(|p| p.at);
        from.map_or(-1, |from| turns_to_reach(&self.paths, from, place, self.movement))
    }

    /// Where the unit goes when a cell is pointed at (`227140`): the cheapest place from
    /// which it covers the cell. `None` if there is none or it already stands there.
    pub fn place_covering(&self, cell: (i32, i32)) -> Option<(i32, i32)> {
        place_covering(&self.paths, cell)
    }

    /// The cells the unit can cover in this turn, wherever within its movement it goes
    /// (`17b9a0`). Without those only its present place covers.
    pub fn reach(&self, battle: &BattleState) -> Vec<(i32, i32)> {
        let map = &self.paths.map;
        let near = |at| self.place_covering(at).is_some_and(|place| self.turns_to(battle, place) == 1);
        let rows = (0..map.row_count() as i32).filter_map(|x| map.row(x).map(|(start, end)| (x, start, end)));
        rows.flat_map(|(x, start, end)| (start..end).map(move |y| (x, y))).filter(|&at| near(at)).collect()
    }
}

/// What the move rules ask about the active unit, read out of the battle beforehand: the
/// move itself changes the battle, so it can't look there.
struct PreparedMover {
    movement: i32,
    flies: bool,
    teleports: bool,
    long_weapon: bool,
    held: bool,
    terrain: Box<dyn Fn((i32, i32)) -> u32>,
    costs: Vec<(u32, u16)>,
}

impl PreparedMover {
    fn new(battle: &BattleState, id: UnitId) -> Result<Self, String> {
        let unit = battle.unit(id).ok_or("unknown battle unit")?;
        let movement = movement_of(battle, id)?;
        let size = battle.unit(id).and_then(|u| u.position).ok_or("the unit is not on the field")?.size;
        // Defenders see the ground as it is with their gate open.
        let opened = battle.with_gate_opened_for(id);
        let battle = opened.as_ref().unwrap_or(battle);
        let mut bits = HashMap::new();
        for x in 0..battle.field().row_count() as i32 {
            let Some((start, end)) = battle.field().row_bounds(x) else { continue };
            for y in start..end {
                // Corners whose footprint leaves the field have no terrain.
                if let Ok(b) = battle.terrain_bits((x, y), size, Some(id)) {
                    bits.insert((x, y), b);
                }
            }
        }
        Ok(PreparedMover {
            movement,
            flies: (has(battle, id, abilities::FLYING) || unit.has_effect(effect::FLIGHT))
                && !unit.has_effect(effect::BIND_FLYER),
            held: unit.has_effect(effect::BINDING),
            teleports: has(battle, id, abilities::TELEPORT),
            long_weapon: has(battle, id, abilities::LONG_WEAPON),
            terrain: Box::new(move |at| bits.get(&at).copied().unwrap_or(0)),
            costs: as_entry_costs(&terrain_costs(&TerrainCostInput {
                terrain_walk: unit.has_effect(effect::TERRAIN_WALK),
                pathfinding: unit.pathfinding(),
                movement,
                at_home: std::array::from_fn(|i| unit.is_native(i as u8 + 1)),
            })),
        })
    }

    fn rules(&self) -> MoveRules<'_> {
        MoveRules {
            flies: self.flies,
            teleports: self.teleports,
            long_weapon: self.long_weapon,
            held: self.held,
            terrain: &*self.terrain,
            costs: &self.costs,
            ..MoveRules::plain(self.movement)
        }
    }
}

/// The movement a unit has in a turn as the battle stands now.
pub fn movement_of(battle: &BattleState, id: UnitId) -> Result<i32, String> {
    let unit = battle.unit(id).ok_or("unknown battle unit")?;
    battle.movement_points(id, &MoveModifiers {
        army_bonus: battle.aura(id).movement,
        artifact_bonus: match &unit.kind {
            UnitKind::Hero { hero, .. } => artifact_effects::sum(hero, |does| match does {
                Does::CombatMovement(n) => Some(n),
                _ => None,
            }),
            UnitKind::Creature { .. } => 0,
        },
        effects: unit.effect_ids(),
        ..Default::default()
    })
}

fn abilities_of(battle: &BattleState, id: UnitId) -> Vec<u8> {
    battle.unit(id).map_or(Vec::new(), |u| u.abilities().to_vec())
}

fn has(battle: &BattleState, id: UnitId, ability: u8) -> bool {
    battle.unit(id).is_some_and(|u| u.abilities().contains(&ability))
}

/// The zones of control around the active unit.
fn zones(battle: &BattleState, id: UnitId) -> Result<impl Fn((i32, i32)) -> [bool; 8], String> {
    let traits: BTreeMap<UnitId, ZoneTraits> = battle
        .units()
        .iter()
        .map(|u| {
            let has = |ability| u.abilities().contains(&ability);
            let traits = ZoneTraits {
                long_weapon: has(abilities::LONG_WEAPON),
                hydra_strike: has(abilities::HYDRA_STRIKE),
                flies: has(abilities::FLYING),
                ignores_zones: has(abilities::IGNORE_ZONES_OF_CONTROL),
            };
            (u.id, traits)
        })
        .collect();
    zones_for(battle, id, move |id| traits.get(&id).copied().unwrap_or_default())
}

/// Start the next unit's turn, beginning a new round when the last one is over. Units that
/// die of poison or can't act (stunned, blind, frozen) are passed over. `None` if nobody is
/// left to act or the battle is over.
pub fn next_turn(battle: &mut BattleState) -> Result<Option<UnitId>, String> {
    loop {
        let unit = match battle.begin_next_turn()? {
            Some(unit) => unit,
            None => {
                start_round(battle)?;
                let Some(unit) = battle.begin_next_turn()? else { return Ok(None) };
                unit
            }
        };
        let can_act = battle.start_turn()?;
        // Poison may kill a phoenix, too.
        battle.rise_again()?;
        if can_act {
            return Ok(Some(unit));
        }
        // Poison may have killed the last one of a side.
        if battle.result().is_some() {
            return Ok(None);
        }
    }
}

fn start_round(battle: &mut BattleState) -> Result<(), String> {
    // Morale as the game does it: the army's alignments (undead and mechanical creatures
    // by their abilities) and, from the second round, the loss penalty.
    battle.update_loss_penalties();
    let units = battle.units().iter().filter(|u| !u.forgotten());
    let stats = units.map(|u| Ok((u.id, initiative_stats(battle, u.id)?))).collect::<Result<Vec<_>, String>>()?;
    battle.begin_initiative_round(&stats)
}

/// The speed and morale of a unit as the battle stands now.
pub(super) fn initiative_stats(battle: &BattleState, id: UnitId) -> Result<InitiativeStats, String> {
    let unit = battle.unit(id).ok_or("unknown battle unit")?;
    let sources = MoraleSources {
        member_bonus: unit.body.morale,
        member_morale_effect: false,
        influence: battle.aura(id).morale,
        has_ability: &|id, ability| has(battle, id, ability),
        has_effect: &|id| unit.has_effect(id),
    };
    Ok(InitiativeStats { speed: battle.speed(id), morale: battle.morale(id, &sources)? })
}

/// What the unit whose turn it is can do.
pub fn options(battle: &BattleState) -> Result<Options, String> {
    let unit = battle.turns().active.ok_or("there is no active turn")?;
    let mover = PreparedMover::new(battle, unit)?;
    let rules = mover.rules();
    let paths = search_for(battle, unit, &rules, zones(battle, unit)?)?;
    let abilities = |id| abilities_of(battle, id);
    let effects = |id| effects_of(battle, id);
    let shot_rules = ShotRules { abilities: &abilities, effects: &effects };

    let me = battle.unit(unit).ok_or("unknown battle unit")?;
    let at_peace = me.has_effect(effect::SONG_OF_PEACE);
    let shoots_areas = battle.blast(unit).is_some() && !at_peace && {
        let threats = battle.threats_against(unit, &abilities, &effects)?.len();
        let threats = i32::try_from(threats).expect("a battle has few units");
        can_shoot(me.abilities(), &effects(unit), me.body.shots, threats)
    };

    let (mut shots, mut strikes) = (Vec::new(), Vec::new());
    // Whoever is no friend may be attacked: also our own berserk and anybody hypnotized.
    for other in battle.units().iter().filter(|u| !me.has_friend(u) && u.alive() && u.position.is_some()) {
        let target = other.id;
        let penalty = if shoots_areas {
            // Everybody hit has a penalty of his own; this is only "it can be aimed at".
            i32::from(!battle.is_cowed_by(unit, target) && aim_at_unit(battle, unit, target).is_some())
        } else if at_peace || battle.is_cowed_by(unit, target) {
            0
        } else {
            battle.shot_penalty(unit, target, &shot_rules)?
        };
        if penalty > 0 {
            shots.push(ShotOption { target, penalty });
        }
        for place in attack_positions_on(battle, &paths, unit, target, &rules)? {
            let now = i64::from(place.cost) <= i64::from(mover.movement);
            strikes.push(StrikeOption { target, stand_at: place.at, angle: place.angle, cost: place.cost, now });
        }
    }
    let within = |cost: u32| i64::from(cost) <= i64::from(mover.movement);
    let gate = gate_positions(battle, &paths, unit, &rules)
        .into_iter()
        .map(|p| GateOption { stand_at: p.at, angle: p.angle, cost: p.cost, now: within(p.cost) })
        .collect();
    let can_wait = battle
        .turns()
        .initiative
        .as_ref()
        .is_some_and(|round| round.entries.iter().any(|e| e.unit == unit && !e.waiting));
    let movement = mover.movement;
    let mut spells = battle.castable(unit)?;
    for spell in spells.iter_mut().filter(|s| s.aim == Aim::Front) {
        // Only an enemy within reach of this turn's movement (`467700`).
        spell.targets.retain(|&id| strikes.iter().any(|s| s.target == id && s.now));
    }
    spells.retain(|s| !s.targets.is_empty());
    Ok(Options { unit, movement, can_wait, shots, shoots_areas, spells, strikes, gate, paths, mover })
}

/// Where a unit can be teleported to (`47f0d0`): the path search as if it could teleport by
/// itself, so any place it fits in, however far. Bound units go nowhere.
pub fn teleport_paths(battle: &BattleState, unit: UnitId) -> Result<PathSearch, String> {
    let mover = PreparedMover::new(battle, unit)?;
    let rules = MoveRules { teleports: true, ..mover.rules() };
    search_for(battle, unit, &rules, zones(battle, unit)?)
}

/// Whether a unit fits in at a place, a footprint corner. Path searches also go over places
/// that are taken.
pub fn place_is_free(battle: &BattleState, unit: UnitId, at: (i32, i32)) -> bool {
    battle.unit(unit).and_then(|u| u.position).is_some_and(|p| battle.can_deploy(unit, UnitPosition { at, ..p }))
}

/// In how many turns any unit, not only the active one, gets to strike somebody: at most 4.
/// `None` if it can't get to anybody.
pub fn turns_to_strike(battle: &BattleState, unit: UnitId) -> Result<Option<i32>, String> {
    let mover = PreparedMover::new(battle, unit)?;
    let rules = mover.rules();
    let paths = search_for(battle, unit, &rules, zones(battle, unit)?)?;
    let me = battle.unit(unit).ok_or("unknown battle unit")?;
    let from = me.position.ok_or("the unit is not on the field")?.at;
    let mut best: Option<i32> = None;
    for enemy in battle.units().iter().filter(|u| u.controller() != me.controller() && u.alive() && u.position.is_some()) {
        for place in attack_positions_on(battle, &paths, unit, enemy.id, &rules)? {
            let turns = turns_to_reach(&paths, from, place.at, mover.movement);
            if turns > 0 && best.is_none_or(|best| turns < best) {
                best = Some(turns);
            }
        }
    }
    Ok(best)
}

/// The place a unit goes to when a cell is pointed at: the cheapest one from which it covers
/// the cell. `None` if there is none or it stands there already.
pub fn place_covering(paths: &PathSearch, cell: (i32, i32)) -> Option<(i32, i32)> {
    let place = paths.map.cell(cell).filter(|cell| cell.flags & flags::COVERED != 0)?.origin;
    paths.map.cell(place).filter(|place| place.cost > 0).map(|_| place)
}

/// Where an area shot meant for a unit falls.
fn aim_at_unit(battle: &BattleState, shooter: UnitId, target: UnitId) -> Option<(i32, i32)> {
    let position = battle.unit(target)?.position?;
    let half = i32::from(position.size) / 2;
    battle.aim_area(shooter, (position.at.0 + half, position.at.1 + half))
}

/// Carry out an order of the active unit and end its turn. `options` must come from this
/// same battle, unchanged since: the unit walks along the paths found there. An error
/// leaves the battle as it was.
pub fn perform(battle: &mut BattleState, options: &Options, action: Action) -> Result<Performed, String> {
    attempt(battle, |battle| perform_unchecked(battle, options, action))
}

/// The active unit shoots at somebody it may not even be able to choose itself (a berserk
/// unit does), and its turn ends.
pub(super) fn shoot_at(battle: &mut BattleState, unit: UnitId, target: UnitId, penalty: i32) -> Result<Performed, String> {
    attempt(battle, |battle| {
        battle.leave_sanctuary(unit)?;
        let report = shoot_one(battle, unit, target, penalty)?;
        end_turn_of(battle, unit)?;
        Ok(report)
    })
}

/// Do something with the battle, or leave it as it was if that fails.
fn attempt(
    battle: &mut BattleState,
    act: impl FnOnce(&mut BattleState) -> Result<ActionReport, String>,
) -> Result<Performed, String> {
    let before = battle.clone();
    let result = act(battle)
        .and_then(|report| Ok(Performed { report, reborn: battle.rise_again()? }));
    if result.is_err() {
        *battle = before;
    }
    result
}

fn perform_unchecked(battle: &mut BattleState, options: &Options, action: Action) -> Result<ActionReport, String> {
    let unit = options.unit;
    if battle.turns().active != Some(unit) {
        return Err("these options belong to another turn".into());
    }
    let rules = options.mover.rules();
    if matches!(action, Action::Strike { .. } | Action::StrikeGate { .. } | Action::Shoot { .. } | Action::ShootArea { .. } | Action::Cast { .. }) {
        battle.leave_sanctuary(unit)?;
    }
    let report = match action {
        // These two end the turn themselves.
        Action::Wait => return battle.wait().map(|_| ActionReport::Waited),
        Action::Defend => return battle.defend().map(|_| ActionReport::Defended),
        Action::MoveTo { at } => {
            ActionReport::Moved(move_unit_on(battle, &options.paths, unit, at, &rules)?)
        }
        Action::Strike { target, stand_at } => {
            let context = MeleeContext {
                attacker: StackRules::of_unit(battle, unit),
                target: StackRules::of_unit(battle, target),
                ..Default::default()
            };
            let paths = &options.paths;
            ActionReport::Struck(approach_and_attack_on(battle, paths, unit, target, stand_at, &rules, &context)?)
        }
        Action::StrikeGate { stand_at } => {
            ActionReport::Gate(strike_gate(battle, &options.paths, unit, stand_at, &rules)?)
        }
        Action::ShootArea { at } => {
            if !options.shoots_areas {
                return Err("the unit can't shoot at an area".into());
            }
            let at = battle.aim_area(unit, at).ok_or("a shot there hits no enemy")?;
            ActionReport::Shot(area_attack(battle, unit, cell_center(at))?)
        }
        Action::Cast { spell, target } => {
            let option = options.spells.iter().find(|s| s.spell == spell).ok_or("the unit can't cast this spell now")?;
            let can_be_there = match (option.aim, target.clone()) {
                (Aim::Unit, SpellTarget::Unit(id)) => option.targets.contains(&id),
                (Aim::All | Aim::Caster, SpellTarget::Nobody) => true,
                // What `aim_spell` has made of a cell; asked again, it gives the same.
                (Aim::Around { .. } | Aim::Ring, SpellTarget::Cell(cell)) => {
                    battle.aim_spell(unit, spell, cell).as_ref() == Some(&target)
                }
                (Aim::Ring, SpellTarget::Unit(id)) => battle.can_ring(unit, spell, id),
                (Aim::Front, SpellTarget::Near { target, stand_at }) => {
                    let place = |s: &&StrikeOption| s.target == target && s.stand_at == stand_at && s.now;
                    option.targets.contains(&target) && options.strikes.iter().any(|s| place(&s))
                }
                (Aim::Push, SpellTarget::Push { unit, direction }) => {
                    option.targets.contains(&unit) && battle.can_push(unit, direction)
                }
                (Aim::Teleport, SpellTarget::Teleport { unit, to }) => {
                    option.targets.contains(&unit)
                        && place_is_free(battle, unit, to)
                        && teleport_paths(battle, unit)?.map.cell(to).is_some_and(|c| c.flags & flags::REACHED != 0)
                }
                (Aim::Martyr, SpellTarget::Martyr { martyr, ward }) => {
                    martyr != ward && [martyr, ward].iter().all(|id| option.targets.contains(id))
                }
                (Aim::Sacrifice, SpellTarget::Sacrifice { victim, heir }) => {
                    option.targets.contains(&victim) && battle.heirs(unit, victim).contains(&heir)
                }
                (Aim::Draw, SpellTarget::Sand(cells)) => battle.is_stroke(&cells, option.power),
                _ => false,
            };
            if !can_be_there {
                return Err("the spell can't be aimed there".into());
            }
            let walked = match target {
                SpellTarget::Near { stand_at, .. }
                    if battle.unit(unit).and_then(|u| u.position).is_some_and(|p| p.at != stand_at) =>
                {
                    Some(move_unit_on(battle, &options.paths, unit, stand_at, &rules)?)
                }
                _ => None,
            };
            ActionReport::Cast(CastReport { walked, ..battle.cast(unit, spell, target)? })
        }
        Action::Shoot { target } if options.shoots_areas => {
            if !options.shots.iter().any(|s| s.target == target) {
                return Err("this target can't be shot".into());
            }
            let at = aim_at_unit(battle, unit, target).ok_or("this target can't be shot")?;
            ActionReport::Shot(area_attack(battle, unit, cell_center(at))?)
        }
        Action::Shoot { target } => {
            let shot = options.shots.iter().find(|s| s.target == target).ok_or("this target can't be shot")?;
            shoot_one(battle, unit, target, shot.penalty)?
        }
    };
    end_turn_of(battle, unit)?;
    Ok(report)
}

/// A unit killed by the answer to its attack has no turn left to finish.
fn end_turn_of(battle: &mut BattleState, unit: UnitId) -> Result<(), String> {
    if battle.turns().active == Some(unit) {
        battle.finish_turn()?;
    }
    Ok(())
}

/// An ordinary ranged attack, not at an area.
fn shoot_one(battle: &mut BattleState, unit: UnitId, target: UnitId, penalty: i32) -> Result<ActionReport, String> {
    let abilities = |id| abilities_of(battle, id);
    let effects = |id| effects_of(battle, id);
    let shot_rules = ShotRules { abilities: &abilities, effects: &effects };
    let threats = battle.threats_against(target, &abilities, &effects)?.len();
    let luck = |id| battle.luck(id);
    let context = RangedContext {
        attacker: StackRules::of_unit(battle, unit),
        target: StackRules::of_unit(battle, target),
        penalty,
        return_penalty: battle.shot_penalty(target, unit, &shot_rules)?,
        target_threats: i32::try_from(threats).expect("a battle has few units"),
        attacker_luck: luck(unit),
        target_luck: luck(target),
    };
    Ok(ActionReport::Shot(ranged_attack(battle, unit, target, &context)?))
}
