//! An owned, serializable battle, independent of the adventure map and renderer.
//!
//! This is the foundation for #53, not a new combat resolver. The caller supplies
//! the field and effective combat stats; `deploy_initial` supplies recovered
//! deployment (#57), `begin_initiative_round` schedules turns/wait/defense (#60),
//! `add_damage`/`apply_damage` turn damage into losses (#68).
//! A hero fights as a stack of one: the exe
//! has a single class for both, and so do we ([`Body`]); only the source of the numbers
//! differs ([`UnitKind`]).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use h4_state::army::{ArmyId, Boost, Hero, MapArmy, Slot, SLOTS};
use h4_state::Color;
use serde::{Deserialize, Serialize};

use super::area_spells::SpellTarget;
use super::initiative::{
    defending_defense, morale_result, InitiativeStats, RoundInitiative, UnitInitiative,
};
use super::luck::{apply_target_luck, TargetLuck};
use super::melee::RetaliationFlag;
use super::outcome::{BattleResult, Left};
use super::siege::Siege;
use super::summoning::Summon;
use super::unit_effects::{stays_on_dead, UnitEffect};
use super::wounds;
use super::guarding_spells::{Aside, SanctuaryPause};
use super::influence::Influence;
use super::Side;
use crate::battlefield::{BattlefieldGrid, CellOccupant, CombatFootprint, PlacedObstacle};
use crate::creatures::CreatureStats;
use crate::effects::effect;
use crate::artifact_effects::{self, Does};
use crate::hero_stats::{stats_of_hero, HeroStats};
use crate::heroes::combat_model_name;
use crate::map_magic;
use crate::random::{CombatDice, CombatRandom};
use crate::spells::SpellTable;

/// Version of our JSON fixture, not the original game's saved-battle format.
pub const SNAPSHOT_VERSION: u32 = 22;

/// Stable within one battle. Also the occupant ID in the collision grid and the
/// ID passed to combat dice. IDs are never vector indices or adventure army IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct UnitId(pub u32);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BattleArmy {
    pub source: ArmyId,
    pub owner: Option<Color>,
    /// Preserve empty slots and map each original slot to its battle unit.
    pub slots: [Option<UnitId>; SLOTS],
}

/// Top-left collision cell and native rounded-footprint diameter.
/// Real combat models use sizes 3..7; explicit fixtures may use any nonzero size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitPosition {
    pub at: (i32, i32),
    pub size: u8,
}

/// Who a unit is and the numbers it came with. What battle does to it is in [`Body`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
// At most fourteen of them in a battle: the room a creature wastes here is nothing.
#[allow(clippy::large_enum_variant)]
pub enum UnitKind {
    Creature {
        creature: usize,
        /// Copy table values so a fixture is independent of installed resources.
        stats: CreatureStats,
    },
    Hero { hero: Hero, stats: HeroStats },
}

/// What changes in battle, the same for a stack of creatures and for a hero, who is a
/// stack of one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Body {
    pub initial_count: i32,
    pub count: i32,
    /// Damage the top creature has taken; the others are unhurt. This is
    /// how the exe keeps it (there is no "top creature hit points" field).
    pub wounds: i32,
    /// Damage accepted by `add_damage` and not yet turned into wounds.
    pub pending_damage: i32,
    /// Whether the pending damage kills for good (the flag of the latest
    /// `add_damage`). Who sets it in the game is not recovered yet.
    pub pending_permanent: bool,
    /// Creatures that died from damage flagged as permanent.
    pub permanent_deaths: i32,
    /// Creatures killed by the latest damage (`+0xa68`): a guardian angel brings back no more.
    pub last_losses: i32,
    pub shots: i32,
    /// Spell points left (`+0xd0`).
    pub spell_points: i32,
    /// "Already retaliated" and when it is forgotten (`battle::melee`).
    pub retaliation: RetaliationFlag,
    /// Spells and other effects on the unit, in the order they came
    /// ([`super::unit_effects`]).
    pub effects: Vec<UnitEffect>,
    /// What heroes and their artifacts do to it now ([`super::influence`]).
    pub influence: Influence,
    /// All the abilities it has now, ascending: its own, from artifacts, from effects.
    pub abilities: Vec<u8>,
    /// Luck and morale of its own that it brought from the map (`+0x10` and `+0x14` of the
    /// army's member, [`crate::bonuses`]).
    pub luck: i32,
    pub morale: i32,
    /// Terrains that a bonus of the map makes native to it (`2535d0`).
    pub at_home_on: Vec<u8>,
    /// So many hits more will do nothing to it (an artifact, `+0xa6c`).
    pub absorbs_hits: i32,
    /// Magic resistance a hero has from the towns of its player, percent (`+0x384` of the
    /// field by side).
    pub dampening: i32,
    /// Poison from hits whose damage isn't applied yet.
    pub pending_poison: i32,
    /// Poison, plague have already hurt it this round.
    pub poison_done: bool,
    pub plague_done: bool,
    /// It has already healed itself this round (`+0xa4d`).
    pub regenerated: bool,
    /// Who gets half of the spell points it spends (`magic leech`, `+0xad0`).
    pub leech: Option<UnitId>,
    /// Whom it holds in place (`binding`).
    pub holds: Option<UnitId>,
    /// Who takes its damage (`martyr`, `+0xae4`).
    pub martyr: Option<UnitId>,
}

impl Body {
    pub(super) fn new(count: i32, shots: i32, spell_points: i32) -> Body {
        Body {
            initial_count: count,
            count,
            wounds: 0,
            pending_damage: 0,
            pending_permanent: false,
            permanent_deaths: 0,
            last_losses: 0,
            shots,
            spell_points,
            retaliation: RetaliationFlag::default(),
            effects: Vec::new(),
            influence: Influence::default(),
            abilities: Vec::new(),
            luck: 0,
            morale: 0,
            at_home_on: Vec::new(),
            absorbs_hits: 0,
            dampening: 0,
            pending_poison: 0,
            poison_done: false,
            plague_done: false,
            regenerated: false,
            leech: None,
            holds: None,
            martyr: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BattleUnit {
    pub id: UnitId,
    pub side: Side,
    /// Its place in the army on the map. `None` for those whom a spell brought in the middle
    /// of the battle: they belong to no army and are gone when it ends.
    pub slot: Option<usize>,
    pub kind: UnitKind,
    pub body: Body,
    /// None until deployment, and again when nothing is left of it, not even a body
    /// ([`BattleState::vanish`]). It is never silently replaced by a guessed cell.
    pub position: Option<UnitPosition>,
    /// Where it faces: a direction index of [`crate::battle::path::DIRECTIONS`] (the
    /// combat actor's `+0x6c`). Zones of control are an arc in front of it.
    pub facing: u8,
}

impl BattleUnit {
    pub fn alive(&self) -> bool {
        self.body.count > 0
    }

    /// Whether a spell brought it during the battle.
    pub fn summoned(&self) -> bool {
        self.slot.is_none()
    }

    /// Summoned and destroyed: the game forgets it, and here it stays only so that the log
    /// can name it.
    pub(super) fn forgotten(&self) -> bool {
        self.summoned() && self.position.is_none()
    }

    /// The number of the creature in the exe's list; `None` for a hero.
    pub fn creature(&self) -> Option<usize> {
        match self.kind {
            UnitKind::Creature { creature, .. } => Some(creature),
            UnitKind::Hero { .. } => None,
        }
    }

    /// Creatures that fell and can still be raised (`1b5520`).
    pub fn fallen(&self) -> i32 {
        (self.body.initial_count - self.body.permanent_deaths - self.body.count).max(0)
    }

    /// Whom the unit obeys now (`1f3b70`): hypnotized, it fights for the other side. This,
    /// not [`BattleUnit::side`], is what tells friend from foe. Its own side still counts for
    /// morale and for who wins: hypnotism passes.
    pub fn controller(&self) -> Side {
        let hypnotized = self.has_effect(effect::HYPNOTIZE) || self.has_effect(effect::SHORT_HYPNOTISM);
        if hypnotized { self.side.other() } else { self.side }
    }

    /// Hit points of one creature of the stack, or of the hero, when unhurt, with the
    /// effects that change them (`1efa50`).
    pub fn hit_points(&self) -> i32 {
        super::morale::hit_points_with_effects(self.own_hit_points(), &self.strength_effects())
    }

    /// Hit points without any effects.
    pub(super) fn own_hit_points(&self) -> i32 {
        match &self.kind {
            UnitKind::Creature { stats, .. } => stats.hit_points,
            UnitKind::Hero { stats, .. } => stats.hit_points,
        }
    }

    pub fn speed(&self) -> i32 {
        match &self.kind {
            UnitKind::Creature { stats, .. } => stats.speed,
            UnitKind::Hero { stats, .. } => stats.speed,
        }
    }

    /// Shots at the start of the battle; `body.shots` is what is left.
    pub fn full_shots(&self) -> i32 {
        match &self.kind {
            UnitKind::Creature { stats, .. } => stats.shots,
            UnitKind::Hero { stats, .. } => stats.shots,
        }
    }

    /// Index into [`crate::creatures::TOWN_TYPES`].
    pub fn alignment(&self) -> usize {
        match &self.kind {
            UnitKind::Creature { stats, .. } => stats.alignment,
            UnitKind::Hero { stats, .. } => stats.alignment,
        }
    }

    /// The abilities it has now, with those from spells and artifacts.
    pub fn abilities(&self) -> &[u8] {
        &self.body.abilities
    }

    /// Its own abilities: the creature's list in the exe, or what the hero's skills and
    /// artifacts give.
    pub fn own_abilities(&self) -> &[u8] {
        match &self.kind {
            UnitKind::Creature { creature, .. } => crate::abilities::of_creature(*creature),
            UnitKind::Hero { stats, .. } => &stats.abilities,
        }
    }

    /// The name of its `combat_actor` resource.
    pub fn model_name(&self) -> Result<String, String> {
        match &self.kind {
            UnitKind::Creature { stats, .. } => Ok(stats.keyword.clone()),
            UnitKind::Hero { hero, stats } => {
                let shoots = stats.abilities.contains(&crate::abilities::RANGED);
                combat_model_name(hero.class, hero.male, shoots).ok_or_else(|| "unknown hero class".into())
            }
        }
    }

    /// The effects that count in the hit points of a stack.
    fn strength_effects(&self) -> super::morale::StrengthEffects {
        let pool = |id| self.effect(id).map(|e| e.strength);
        super::morale::StrengthEffects {
            giant_strength: self.has_effect(effect::GIANT_STRENGTH),
            health_boost: self.has_effect(effect::HEALTH_BOOST),
            prayer: self.has_effect(effect::PRAYER),
            dragon_strength: self.has_effect(effect::DRAGON_STRENGTH),
            celestial_armor: pool(effect::CELESTIAL_ARMOR),
            life_drain: pool(effect::LIFE_DRAIN),
        }
    }

    /// Hit points the whole stack has left, with what its shields still take; pending damage
    /// not counted (`1f5350`). `None` only if the numbers don't fit together (see
    /// `wounds::total_hits`).
    pub fn total_hits(&self) -> Option<i32> {
        let own = wounds::total_hits(self.body.count, self.body.wounds, self.hit_points()).ok()?;
        let effects = self.strength_effects();
        own.checked_add(effects.celestial_armor.unwrap_or(0))?.checked_add(effects.life_drain.unwrap_or(0))
    }

    /// The wounds it has once the effects are over: the same share of fewer hit points, as
    /// when an effect ends during the battle ([`BattleState::remove_effect`]).
    pub fn wounds_without_effects(&self) -> i32 {
        wounds::rescale(self.body.wounds, self.hit_points(), self.own_hit_points())
    }

    /// Hit points of the top creature: what the player sees as its health.
    /// 0 for a dead stack.
    pub fn top_hit_points(&self) -> i32 {
        if self.alive() {
            self.hit_points() - self.body.wounds
        } else {
            0
        }
    }
}

/// Turn bookkeeping for either native initiative or an explicit fixture order.
/// In native mode `pending` is eligibility storage, not a precomputed sort.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TurnQueue {
    pub round: u32,
    pub active: Option<UnitId>,
    pub pending: VecDeque<UnitId>,
    pub completed: Vec<UnitId>,
    pub initiative: Option<RoundInitiative>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CombatEvent {
    Created {
        seed: u32,
    },
    Deployed {
        unit: UnitId,
        position: UnitPosition,
    },
    RoundStarted {
        round: u32,
        order: Vec<UnitId>,
    },
    TurnStarted {
        unit: UnitId,
    },
    TurnFinished {
        unit: UnitId,
    },
    /// A martyr is going to take this damage instead of the unit it was meant for.
    DamagePassed {
        unit: UnitId,
        martyr: UnitId,
        damage: i32,
    },
    InitiativeStarted {
        state: RoundInitiative,
    },
    Waited {
        unit: UnitId,
    },
    Defended {
        unit: UnitId,
    },
    /// The unit obeys this side from now on: hypnotized, or itself again.
    ControlChanged {
        unit: UnitId,
        side: Side,
    },
    TurnSpeedChanged {
        unit: UnitId,
        speed: i32,
    },
    Rolled {
        first: u32,
        second: u32,
        purpose: u32,
        value: u32,
    },
    /// `add_damage`: `accepted` of the `damage` asked for became pending.
    DamageAdded {
        unit: UnitId,
        damage: i32,
        accepted: i32,
        permanent: bool,
    },
    /// `apply_damage`: pending `damage` became wounds; the stack is left with
    /// `count` creatures and `wounds` on the top one.
    DamageApplied {
        unit: UnitId,
        damage: i32,
        killed: i32,
        count: i32,
        wounds: i32,
    },
    /// A shield of the unit, celestial armor or life drain, took part of its damage.
    Absorbed {
        unit: UnitId,
        effect: u8,
        damage: i32,
    },
    /// An artifact swallowed a whole hit.
    HitAbsorbed {
        unit: UnitId,
        damage: i32,
    },
    /// `kill`: creatures removed outright, without damage.
    Killed {
        unit: UnitId,
        killed: i32,
        count: i32,
    },
    /// The stack lost its last creature. Its body stays where it fell.
    Died {
        unit: UnitId,
    },
    /// A unit turned to face another direction.
    Turned {
        unit: UnitId,
        facing: u8,
    },
    /// The first round recorded the sides' strength for the morale.
    MoraleStrength {
        strength: [i32; 2],
    },
    /// A side's loss penalty changed at the start of a round.
    LossPenalty {
        side: Side,
        penalty: i32,
    },
    /// The active unit walked from one corner cell to another; `cost` is the
    /// path cost of the destination (the exe's "moved this turn").
    Moved {
        unit: UnitId,
        from: (i32, i32),
        to: (i32, i32),
        cost: u32,
    },
    /// A spell put a unit elsewhere.
    Carried {
        unit: UnitId,
        from: (i32, i32),
        to: (i32, i32),
    },
    /// An effect came on a unit or was renewed. `turns` 0: until the battle ends.
    EffectAdded {
        unit: UnitId,
        effect: u8,
        strength: i32,
        turns: u8,
    },
    EffectRemoved {
        unit: UnitId,
        effect: u8,
    },
    /// Stunned, blind or frozen: the turn passes without an action.
    TurnSkipped {
        /// What keeps it from acting.
        effect: u8,
        unit: UnitId,
    },
    /// A spell was cast and paid for.
    SpellCast {
        unit: UnitId,
        spell: u8,
        cost: i32,
        target: SpellTarget,
    },
    /// Spell points somebody got from another's spell.
    SpellPointsTaken {
        unit: UnitId,
        points: i32,
    },
    /// Hit points and creatures that came back.
    Healed {
        unit: UnitId,
        revived: i32,
        healed: i32,
    },
    /// A spell brought a new unit. It has everything but its turn: see `JoinedRound`.
    Appeared {
        unit: UnitId,
        spell: u8,
        position: UnitPosition,
    },
    /// A new unit takes its turn in the round that goes on.
    JoinedRound {
        entry: UnitInitiative,
    },
    /// A spell made a stack that was there already larger by so many.
    Reinforced {
        unit: UnitId,
        number: i32,
    },
    /// A dead stack stands on its place again.
    Rose {
        unit: UnitId,
    },
    /// So many of the bodies were used up by a spell: nobody can raise them again.
    BodiesUsed {
        unit: UnitId,
        number: i32,
    },
    /// Nothing is left on the field of a dead stack.
    Vanished {
        unit: UnitId,
    },
    /// The castle gate opens for a defender, and closes behind the last one.
    GateOpened,
    GateClosed,
    /// A blow took so many hits from the gate.
    GateStruck {
        unit: UnitId,
        damage: i32,
    },
}

/// What `apply_damage` or `kill` did to a stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Losses {
    /// Damage that was turned into wounds (0 for `kill`).
    pub damage: i32,
    pub killed: i32,
    /// Creatures left.
    pub count: i32,
    /// Whether this step killed the stack.
    pub died: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct BattleData {
    version: u32,
    field: BattlefieldGrid,
    armies: [BattleArmy; 2],
    units: Vec<BattleUnit>,
    turns: TurnQueue,
    random: CombatRandom,
    events: Vec<CombatEvent>,
    /// The sides' strength at the first round and their current loss penalties (v6).
    morale: MoraleLosses,
    /// The game's spell table (v10); empty without the game's files.
    spells: SpellTable,
    /// The creatures that the spells of this battle can bring (v16).
    summons: Vec<Summon>,
    /// When each side can cast a sanctuary again (v18).
    sanctuary_pauses: [Option<SanctuaryPause>; 2],
    /// What angels and martyrs did and no report has yet; empty between actions.
    asides: VecDeque<Aside>,
    /// The castle that is stormed (v20; towers: v21).
    siege: Option<Siege>,
}

/// What the battlefield keeps for the morale of the two sides (index 0 attacker).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MoraleLosses {
    /// Strength at the start of the first round (`battlefield+0x454`); `None` before it.
    pub initial: Option<[i32; 2]>,
    /// The loss penalty each side's units carry in their morale base (`+0x40c`).
    pub penalty: [i32; 2],
}

/// What [`BattleState::morale`] doesn't look up itself: the caller supplies it.
pub struct MoraleSources<'a> {
    /// The army member's own bonus (`+0x14` of the stack or hero: [`Body::morale`]) and
    /// whether it is under the "morale" spell on the map.
    pub member_bonus: i32,
    pub member_morale_effect: bool,
    /// The strongest aura on the unit in this battle (`+0xaec`; heroes' skills, #212).
    pub influence: i32,
    /// Abilities of a unit (`undead` counts for the whole army, `undead` and
    /// `mechanical` zero the unit's own morale), ids of [`crate::damage::ability`].
    pub has_ability: &'a dyn Fn(UnitId, u8) -> bool,
    /// Combat effects on this unit, ids of [`super::morale::effect`].
    pub has_effect: &'a dyn Fn(u8) -> bool,
}

/// Read access is shared; mutations go through methods that also write events.
/// Loading JSON validates cross-references and collision occupancy before use.
#[derive(Debug, Clone, PartialEq)]
pub struct BattleState {
    data: BattleData,
}

/// Where a side faces when its creatures are made (`1eb050`).
fn initial_facing(side: Side) -> u8 {
    match side {
        Side::Attacker => 0,
        Side::Defender => 4,
    }
}

pub(super) fn side_index(side: Side) -> usize {
    usize::from(side == Side::Defender)
}

fn occupied_ids(field: &BattlefieldGrid) -> BTreeSet<u32> {
    let mut ids = BTreeSet::new();
    for x in 0..field.row_count() as i32 {
        if let Some((start, end)) = field.row_bounds(x) {
            for y in start..end {
                let cell = field
                    .cell(x, y)
                    .expect("y comes from row_bounds(x), so the cell exists");
                ids.extend(cell.occupants.iter().map(|o| o.id));
            }
        }
    }
    ids
}

/// A unit as an object on the collision grid. A living unit blocks its cells;
/// the body of a dead one stays on the field but blocks nothing, like in the
/// exe (rva `1ef5a0`: number > 0).
fn unit_obstacle(
    id: UnitId,
    position: UnitPosition,
    blocks: bool,
) -> Result<PlacedObstacle, String> {
    if position.size == 0 {
        return Err("battle units need a nonzero model footprint size".into());
    }
    Ok(PlacedObstacle {
        at: position.at,
        footprint: CombatFootprint {
            size: position.size,
        },
        occupant: CellOccupant {
            id: id.0,
            blocks,
            // A creature sets no cell flags (its slots +0x48/+0x58/+0x60 answer
            // no, RVA f140) and is not scenery.
            ..Default::default()
        },
    })
}

fn place_unit(
    field: &mut BattlefieldGrid,
    id: UnitId,
    position: UnitPosition,
    blocks: bool,
) -> Result<(), String> {
    let obstacle = unit_obstacle(id, position, blocks)?;
    for (dx, dy) in obstacle.footprint.cells() {
        let x = position
            .at
            .0
            .checked_add(dx)
            .ok_or("unit coordinate overflow")?;
        let y = position
            .at
            .1
            .checked_add(dy)
            .ok_or("unit coordinate overflow")?;
        if field.is_blocked(x, y, Some(id.0)) {
            return Err("unit position is blocked or outside the field".into());
        }
    }
    field.add_obstacle(obstacle).map_err(str::to_owned)
}

impl BattleState {
    /// Own copies of two armies and an already prepared field. This neither
    /// consumes global randomness nor changes either map army. Existing field
    /// occupants are retained as scenery; unit IDs avoid all their identities.
    pub fn from_armies(
        attacker: &MapArmy,
        defender: &MapArmy,
        creatures: &[CreatureStats],
        field: BattlefieldGrid,
        seed: u32,
    ) -> Result<Self, String> {
        if attacker.id == defender.id {
            return Err("an army cannot battle itself".into());
        }
        let mut armies = Vec::new();
        let mut units = Vec::new();
        let mut used = occupied_ids(&field);
        let mut next_id = 1u32;
        for (side, source) in [(Side::Attacker, attacker), (Side::Defender, defender)] {
            let mut army = BattleArmy {
                source: source.id,
                owner: source.owner,
                slots: [None; SLOTS],
            };
            for (slot, member) in source.army.slots.iter().enumerate() {
                let Some(member) = member else { continue };
                // A dead hero stays in the army on the map but doesn't fight (`22da90`).
                if matches!(member, Slot::Hero(h) if h.dead) {
                    continue;
                }
                while used.contains(&next_id) {
                    next_id = next_id.checked_add(1).ok_or("battle unit IDs exhausted")?;
                }
                let id = UnitId(next_id);
                used.insert(next_id);
                let (kind, mut body) = match member {
                    Slot::Creatures(stack) => {
                        let stats = creatures
                            .get(stack.creature)
                            .ok_or_else(|| {
                                format!("missing creature stats for {}", stack.creature)
                            })?
                            .clone();
                        let body = Body::new(stack.count, stats.shots, stats.spell_points);
                        (UnitKind::Creature { creature: stack.creature, stats }, body)
                    }
                    Slot::Hero(hero) => {
                        let stats = stats_of_hero(hero)?;
                        let mut body = Body::new(1, stats.shots, hero.spell_points);
                        // What is left of an earlier battle today.
                        body.wounds = hero.wounds;
                        body.absorbs_hits = artifact_effects::sum(hero, |does| match does {
                            Does::AbsorbHits(n) => Some(n),
                            _ => None,
                        });
                        (UnitKind::Hero { hero: hero.clone(), stats }, body)
                    }
                };
                let bonuses = &source.army.bonuses[slot];
                body.luck = bonuses.sum(Boost::Luck);
                body.morale = bonuses.sum(Boost::Morale);
                body.at_home_on = bonuses.native_lands().collect();
                army.slots[slot] = Some(id);
                units.push(BattleUnit {
                    id,
                    side,
                    slot: Some(slot),
                    kind,
                    body,
                    position: None,
                    // The creature's constructor (`1eb050` → `1d5320`): the attackers
                    // face direction 0, (-1, 0), the defenders 4, (1, 0) — toward
                    // each other across the field.
                    facing: initial_facing(side),
                });
            }
            if army.slots.iter().all(Option::is_none) {
                return Err("each side needs at least one battle participant".into());
            }
            armies.push(army);
        }
        // Our IDs/modulus are an explicit local convention,
        // not yet a recovered native battlefield allocation rule.
        let modulus = units
            .iter()
            .map(|u| u.id.0)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("battle RNG modulus overflow")?;
        let mut state = Self {
            data: BattleData {
                version: SNAPSHOT_VERSION,
                field,
                armies: armies.try_into().expect("two battle sides"),
                units,
                turns: TurnQueue::default(),
                random: CombatRandom::new(seed, modulus),
                events: vec![CombatEvent::Created { seed }],
                morale: MoraleLosses::default(),
                spells: SpellTable::default(),
                summons: Vec::new(),
                sanctuary_pauses: [None; 2],
                asides: VecDeque::new(),
                siege: None,
            },
        };
        for unit in &mut state.data.units {
            unit.update_abilities();
        }
        state.refresh_influence()?;
        state.validate()?;
        Ok(state)
    }

    /// A copy to try something out on, with different dice from here on: whoever looks
    /// ahead must not learn what this battle is going to roll. The copy starts with an
    /// empty log, as no rule reads it, so it can't be saved.
    pub(crate) fn with_other_dice(&self, trial: u32) -> BattleState {
        // Every field by name: `clone()` would copy the log and the old dice for nothing.
        let BattleData { version, field, armies, units, turns, random, events: _, morale, spells, summons, sanctuary_pauses, asides, siege } =
            &self.data;
        BattleState {
            data: BattleData {
                version: *version,
                field: field.clone(),
                armies: armies.clone(),
                units: units.clone(),
                turns: turns.clone(),
                // Any fixed numbers would do; the same battle has to give the same answer.
                random: random.reseeded(0x5eed + trial),
                events: Vec::new(),
                morale: *morale,
                spells: spells.clone(),
                summons: summons.clone(),
                sanctuary_pauses: *sanctuary_pauses,
                asides: asides.clone(),
                siege: siege.clone(),
            },
        }
    }

    /// How the battle ended, for [`crate::battle::outcome::settle`] (`16f2c0`). `None` while
    /// both sides still have someone alive. A side that has nobody left but those it summoned
    /// can fight on, but it can't win.
    pub fn result(&self) -> Option<BattleResult> {
        let alive = |side, summoned| {
            self.data.units.iter().any(|u| u.side == side && u.alive() && u.summoned() == summoned)
        };
        let (attacker, defender) = (alive(Side::Attacker, false), alive(Side::Defender, false));
        let winner = match (attacker, defender) {
            (true, true) => return None,
            (true, false) if alive(Side::Defender, true) => return None,
            (false, true) if alive(Side::Attacker, true) => return None,
            (true, false) => Some(Side::Attacker),
            (false, true) => Some(Side::Defender),
            (false, false) => None,
        };
        Some(BattleResult { winner, left: self.left(), escape: None })
    }

    /// Who is left of both armies now, by side and slot.
    pub fn left(&self) -> [[Option<Left>; SLOTS]; 2] {
        let mut left = [[None; SLOTS]; 2];
        for unit in &self.data.units {
            let spell_points = unit.body.spell_points;
            // Effects end with the battle. How the game carries the wounds of a hero over then
            // isn't read: taken as when an effect ends earlier.
            let (count, wounds) = (unit.body.count, unit.wounds_without_effects());
            let Some(slot) = unit.slot else { continue };
            left[side_index(unit.side)][slot] = Some(Left { count, wounds, spell_points });
        }
        left
    }

    pub fn field(&self) -> &BattlefieldGrid {
        &self.data.field
    }
    /// The spell table the effects are looked up in. Without one nothing takes effect.
    pub fn spells(&self) -> &SpellTable {
        &self.data.spells
    }
    pub fn set_spells(&mut self, spells: SpellTable) {
        self.data.spells = spells;
    }
    /// Put the spells on the heroes that they got on the map for this battle
    /// ([`crate::bonuses::drink`]; the game does so when it makes the units, `1eb050`).
    pub fn bring_spells(&mut self, attacker: &MapArmy, defender: &MapArmy) -> Result<(), String> {
        for (side, army) in [(Side::Attacker, attacker), (Side::Defender, defender)] {
            for (slot, bonuses) in army.army.bonuses.iter().enumerate() {
                let Some(id) = self.units().iter().find(|u| (u.side, u.slot) == (side, Some(slot))).map(|u| u.id) else {
                    continue; // a dead hero
                };
                for &spell in bonuses.spells.iter().filter(|s| !map_magic::ON_THE_MAP.contains(s)) {
                    // None of the spells that come this way depends on its strength.
                    self.add_effect(id, spell, 0)?;
                }
            }
        }
        Ok(())
    }

    /// The creatures that spells of this battle can bring, see [`super::summoning`].
    pub fn summons(&self) -> &[Summon] {
        &self.data.summons
    }
    pub fn set_summons(&mut self, summons: Vec<Summon>) {
        self.data.summons = summons;
    }
    /// What the towns of each side's player add to the magic resistance of its heroes,
    /// percent: attacker, defender. Creatures get nothing (`23e230` doesn't look at it).
    pub fn set_dampening(&mut self, percent: [i32; 2]) {
        for unit in &mut self.data.units {
            unit.body.dampening = percent[side_index(unit.side)];
        }
    }
    /// For the other modules of the battle rules: they keep what `validate` checks.
    pub(super) fn unit_mut(&mut self, id: UnitId) -> Result<&mut BattleUnit, String> {
        self.data.units.iter_mut().find(|u| u.id == id).ok_or_else(|| "unknown battle unit".into())
    }
    /// The castle, for [`super::siege`].
    pub(super) fn siege_state(&self) -> &Option<Siege> {
        &self.data.siege
    }
    pub(super) fn siege_state_mut(&mut self) -> &mut Option<Siege> {
        &mut self.data.siege
    }
    pub(super) fn sanctuary_pauses(&self) -> &[Option<SanctuaryPause>; 2] {
        &self.data.sanctuary_pauses
    }

    pub(super) fn sanctuary_pauses_mut(&mut self) -> &mut [Option<SanctuaryPause>; 2] {
        &mut self.data.sanctuary_pauses
    }

    pub(super) fn push_aside(&mut self, aside: Aside) {
        self.data.asides.push_back(aside);
    }

    pub(super) fn next_aside(&mut self) -> Option<Aside> {
        self.data.asides.pop_front()
    }

    pub(super) fn log(&mut self, event: CombatEvent) {
        self.data.events.push(event);
    }
    /// The field itself, for setup code of this crate (scenery before deployment).
    /// The caller keeps the invariants that `validate` checks.
    pub(crate) fn field_mut(&mut self) -> &mut BattlefieldGrid {
        &mut self.data.field
    }
    pub fn armies(&self) -> &[BattleArmy; 2] {
        &self.data.armies
    }
    pub fn units(&self) -> &[BattleUnit] {
        &self.data.units
    }
    pub fn unit(&self, id: UnitId) -> Option<&BattleUnit> {
        self.data.units.iter().find(|u| u.id == id)
    }
    pub fn turns(&self) -> &TurnQueue {
        &self.data.turns
    }
    pub fn events(&self) -> &[CombatEvent] {
        &self.data.events
    }

    pub(crate) fn clear_deployment(&mut self) -> Result<(), String> {
        if self.data.turns.round != 0 {
            return Err("deployment is closed after round one starts".into());
        }
        for unit in &mut self.data.units {
            self.data.field.remove_object(unit.id.0);
            unit.position = None;
        }
        Ok(())
    }

    pub(crate) fn can_deploy(&self, id: UnitId, position: UnitPosition) -> bool {
        let Ok(obstacle) = unit_obstacle(id, position, true) else {
            return false;
        };
        obstacle.footprint.cells().all(|(dx, dy)| {
            match (position.at.0.checked_add(dx), position.at.1.checked_add(dy)) {
                (Some(x), Some(y)) => !self.data.field.is_blocked(x, y, Some(id.0)),
                _ => false,
            }
        })
    }

    /// Put a unit into the cells it takes at a place. In a tower nobody looks who else stands on
    /// the edge of it (`1f6670`).
    fn occupy(&self, field: &mut BattlefieldGrid, id: UnitId, position: UnitPosition, blocks: bool) -> Result<(), String> {
        if self.tower_at(position).is_some() {
            return field.add_obstacle(unit_obstacle(id, self.space_of(position), blocks)?).map_err(str::to_owned);
        }
        place_unit(field, id, position, blocks)
    }

    /// A living unit takes cells of the field of this battle, instead of what it took before.
    fn reoccupy(&mut self, id: UnitId, position: UnitPosition) -> Result<(), String> {
        let mut field = self.data.field.clone();
        field.remove_object(id.0);
        self.occupy(&mut field, id, position, true)?;
        self.data.field = field;
        Ok(())
    }

    /// The dead stay on the cells they stood on, as a body that blocks nothing. Nobody asks
    /// whether those cells are free (`164080`), and they may not be: in a castle a big defender
    /// can stand on the edge of a tower while somebody else is in it (`decomp/siege.md`).
    fn lie_down(&mut self, id: UnitId, position: UnitPosition) -> Result<(), String> {
        let body = unit_obstacle(id, self.space_of(position), false)?;
        self.data.field.remove_object(id.0);
        self.data.field.add_obstacle(body).map_err(str::to_owned)
    }

    /// Deployment can be revised before round one. Rejected placements leave
    /// both the old occupancy and the log untouched.
    pub fn deploy(&mut self, id: UnitId, position: UnitPosition) -> Result<(), String> {
        // The game doesn't look who else starts in that tower.
        self.deploy_beside(id, self.in_tower(position))
    }

    /// The same, but nobody gets into a tower who stands over the edge of it.
    pub(super) fn deploy_beside(&mut self, id: UnitId, position: UnitPosition) -> Result<(), String> {
        if self.data.turns.round != 0 {
            return Err("deployment is closed after round one starts".into());
        }
        let index = self
            .data
            .units
            .iter()
            .position(|u| u.id == id)
            .ok_or("unknown battle unit")?;
        let mut field = self.data.field.clone();
        field.remove_object(id.0);
        self.occupy(&mut field, id, position, self.data.units[index].alive())?;
        self.data.field = field;
        self.data.units[index].position = Some(position);
        // Whoever walks lets go of the one it holds (`16bad0`).
        self.release_held(id)?;
        self.data
            .events
            .push(CombatEvent::Deployed { unit: id, position });
        Ok(())
    }

    /// Move the active unit's footprint corner to `to` (the move command in
    /// `battle::move_command` finds the place and the cost). The new cells must
    /// be free; on failure the field, the position and the log stay as they were.
    pub(crate) fn relocate(&mut self, id: UnitId, to: (i32, i32), cost: u32, facing: u8) -> Result<(), String> {
        if self.data.turns.active != Some(id) {
            return Err("only the unit whose turn it is can move".into());
        }
        let old = self.put(id, to)?;
        let to = self.unit(id).and_then(|u| u.position).map_or(to, |p| p.at);
        // Whoever walks lets go of the one it holds (`16bad0`).
        self.release_held(id)?;
        self.data.events.push(CombatEvent::Moved {
            unit: id,
            from: old,
            to,
            cost,
        });
        self.turn(id, facing)
    }

    /// Put a unit on another place and return the old one. Nothing is logged, and nothing
    /// changes if the place is taken.
    pub(super) fn put(&mut self, id: UnitId, to: (i32, i32)) -> Result<(i32, i32), String> {
        let unit = self.unit(id).ok_or("unknown battle unit")?;
        let old = unit.position.ok_or("the unit is not on the field")?;
        let door = UnitPosition { at: to, size: old.size };
        // A wall beside a tower is in the way even of somebody who would then get into the
        // tower (`1651e0`).
        if !self.can_deploy(id, door) {
            return Err("the place is taken or outside the field".into());
        }
        let position = self.in_tower(door);
        let mut field = self.data.field.clone();
        field.remove_object(id.0);
        self.occupy(&mut field, id, position, unit.alive())?;
        self.data.field = field;
        self.unit_mut(id)?.position = Some(position);
        Ok(old.at)
    }

    /// Turn a unit (`t_battlefield::set_current_direction` and its variant with an
    /// action, `164250` / `1642a0`). Nothing is logged if it already faces that way.
    /// Moves and strikes turn units themselves; this is for the rules that aren't ported
    /// yet (shots, spells) and for fixtures.
    pub fn turn(&mut self, id: UnitId, facing: u8) -> Result<(), String> {
        if facing >= 8 {
            return Err("a facing is a direction 0..8".into());
        }
        let unit = self
            .data
            .units
            .iter_mut()
            .find(|u| u.id == id)
            .ok_or("unknown battle unit")?;
        if unit.facing != facing {
            unit.facing = facing;
            self.data.events.push(CombatEvent::Turned { unit: id, facing });
        }
        Ok(())
    }

    /// The direction from one unit's footprint center toward another's (`1684a0`: both
    /// centers in 1/65536 of a cell, then the direction `11ede0`). Both must stand on
    /// the field.
    pub fn facing_toward(&self, who: UnitId, whom: UnitId) -> Result<u8, String> {
        let place = |id: UnitId| self.unit(id).and_then(|u| u.position).ok_or("the unit is not on the field");
        let (a, b) = (place(who)?, place(whom)?);
        Ok(super::facing::toward(a.at, a.size, b.at, b.size))
    }

    /// Movement points of a unit this turn (`1ef750`, see [`super::move_points`]): the
    /// base from the state (a creature's `Move` × 100, a hero 2400) with the
    /// modifiers the state doesn't keep yet (bonuses, abilities, effects, the sea).
    /// This is the value for [`super::move_command::MoveRules::movement`].
    pub fn movement_points(&self, id: UnitId, modifiers: &super::move_points::MoveModifiers) -> Result<i32, String> {
        use super::move_points::{creature_base, movement_points, HERO_BASE};
        let base = match &self.unit(id).ok_or("no such unit")?.kind {
            UnitKind::Creature { stats, .. } => creature_base(stats.movement),
            UnitKind::Hero { .. } => HERO_BASE,
        };
        Ok(movement_points(base, modifiers))
    }

    /// A side's strength for the morale (`1f5350` summed over its units, heroes
    /// too).
    pub fn side_strength(&self, side: Side) -> i32 {
        self.data
            .units
            .iter()
            .filter(|u| u.side == side)
            .fold(0i32, |sum, u| {
                let (body, effects) = (&u.body, u.strength_effects());
                sum.wrapping_add(super::morale::strength(body.count, u.own_hit_points(), body.wounds, &effects))
            })
    }

    /// The morale bookkeeping at the start of a round (`16f2c0`), to call before
    /// [`Self::begin_initiative_round`]: the first time it records the sides' strength
    /// (`1761e0`), later it recomputes the loss penalties (`176250`). Returns them.
    pub fn update_loss_penalties(&mut self) -> [i32; 2] {
        let now = [self.side_strength(Side::Attacker), self.side_strength(Side::Defender)];
        let Some(initial) = self.data.morale.initial else {
            self.data.morale.initial = Some(now);
            self.data.events.push(CombatEvent::MoraleStrength { strength: now });
            return self.data.morale.penalty;
        };
        let penalty = super::morale::loss_penalties(initial, now);
        for (index, side) in [Side::Attacker, Side::Defender].into_iter().enumerate() {
            if penalty[index] != self.data.morale.penalty[index] {
                self.data.events.push(CombatEvent::LossPenalty { side, penalty: penalty[index] });
            }
        }
        self.data.morale.penalty = penalty;
        penalty
    }

    pub fn morale_losses(&self) -> MoraleLosses {
        self.data.morale
    }

    /// The morale a unit's army gives it (`23fe40`): its alignment (a creature's from
    /// its stats, a hero's from its class) against every alignment in its army.
    pub fn army_morale(&self, id: UnitId, has_ability: &dyn Fn(UnitId, u8) -> bool) -> Result<i32, String> {
        use super::morale::{army_morale, ArmyMember};
        let unit = self.unit(id).ok_or("no such unit")?;
        let members: Vec<ArmyMember> = self
            .data
            .units
            .iter()
            // Only the army that came: the summoned don't change the mood of the others.
            .filter(|u| u.side == unit.side && !u.summoned())
            .map(|u| ArmyMember {
                alignment: u.alignment(),
                // The army as it came: a stack that died in battle still counts.
                count: u.body.initial_count,
                // The exe doesn't count a hero as undead for this, whatever it wears.
                undead: matches!(u.kind, UnitKind::Creature { .. })
                    && has_ability(u.id, crate::damage::ability::UNDEAD),
            })
            .collect();
        Ok(army_morale(unit.alignment(), &members))
    }

    /// A unit's effective morale (`1efbd0`) for [`super::initiative::InitiativeStats`]:
    /// the base it brought (its own morale and its army's) plus its side's loss penalty,
    /// the aura, then the getter's abilities, effects and limits.
    pub fn morale(&self, id: UnitId, sources: &MoraleSources) -> Result<i32, String> {
        use super::morale::{effect, effective_morale, member_morale, MoraleInputs};
        use crate::damage::ability;
        let unit = self.unit(id).ok_or("no such unit")?;
        let base = member_morale(sources.member_bonus, sources.member_morale_effect)
            + self.army_morale(id, sources.has_ability)?
            + self.data.morale.penalty[side_index(unit.side)];
        let on = |e| (sources.has_effect)(e);
        Ok(effective_morale(&MoraleInputs {
            base,
            influence: sources.influence,
            undead: (sources.has_ability)(id, ability::UNDEAD),
            mechanical: (sources.has_ability)(id, ability::MECHANICAL),
            sorrow: on(effect::SORROW),
            spiritual_fervor: on(effect::SPIRITUAL_FERVOR),
            morale_effect: on(effect::MORALE),
            despair: on(effect::DESPAIR),
        }))
    }

    /// Terrain bits under a footprint of `size` with its corner at `corner`, as the path
    /// finder sees them for `mover` (`224f60`, see [`super::terrain_costs`]): before a
    /// search the exe refreshes the combat terrain map for the mover (`225260`), so the
    /// special bits of the cells under the mover itself don't count. With `None` all of
    /// them count, as when the map is built (`224e50`). Terrain types 9 and above are an
    /// error (their bits aren't ported).
    pub fn terrain_bits(&self, corner: (i32, i32), size: u8, mover: Option<UnitId>) -> Result<u32, String> {
        let own = match mover {
            Some(id) => {
                let at = self.unit(id).and_then(|u| u.position).ok_or("the mover is not on the field")?;
                Some(self.space_of(at))
            }
            None => None,
        };
        // A cell is the mover's when it stands on it (all the cells of its tower are).
        let is_own = |cell: (i32, i32)| {
            own.is_some_and(|p| {
                crate::battlefield::CombatFootprint { size: p.size }.contains(cell.0 - p.at.0, cell.1 - p.at.1)
            })
        };
        super::terrain_costs::footprint_terrain_bits(&self.data.field, corner, size, |cell| !is_own(cell))
    }

    /// Begin a round with an externally computed permutation of living units.
    /// This is queue bookkeeping, not a choice of the game's initiative rules.
    pub fn begin_round(&mut self, order: &[UnitId]) -> Result<(), String> {
        if self.data.turns.active.is_some() || !self.data.turns.pending.is_empty() {
            return Err("the previous round still has turns".into());
        }
        let expected: BTreeSet<_> = self
            .data
            .units
            .iter()
            .filter(|u| u.alive())
            .map(|u| u.id)
            .collect();
        let actual: BTreeSet<_> = order.iter().copied().collect();
        if expected.is_empty() || expected != actual || order.len() != actual.len() {
            return Err("turn order must contain each living unit exactly once".into());
        }
        if self
            .data
            .units
            .iter()
            .any(|u| u.alive() && u.position.is_none())
        {
            return Err("deploy all living units before starting a round".into());
        }
        let round = self
            .data
            .turns
            .round
            .checked_add(1)
            .ok_or("round counter overflow")?;
        self.data.turns = TurnQueue {
            round,
            active: None,
            pending: order.iter().copied().collect(),
            completed: Vec::new(),
            initiative: None,
        };
        self.data.events.push(CombatEvent::RoundStarted {
            round,
            order: order.to_vec(),
        });
        Ok(())
    }

    /// Begin a native scheduled round. Provide resolved speed/morale for every
    /// participant, including heroes: hero combat stats are not guessed here.
    /// Morale consumes one (0, unit ID, 0x1c) combat roll per participant in
    /// battlefield order, including dead entries, as native round reset does.
    pub fn begin_initiative_round(
        &mut self,
        stats: &[(UnitId, InitiativeStats)],
    ) -> Result<(), String> {
        let ids: BTreeSet<_> = self.data.units.iter().filter(|u| !u.forgotten()).map(|u| u.id).collect();
        let supplied: BTreeSet<_> = stats.iter().map(|(id, _)| *id).collect();
        if stats.len() != ids.len() || supplied != ids {
            return Err("provide exactly one initiative input for every unit".into());
        }
        for (_, stat) in stats {
            morale_result(stat.morale, 0)?;
        }
        let previous = self.data.turns.initiative.clone();
        let mut trial = self.clone();
        let order: Vec<_> = trial
            .units()
            .iter()
            .filter(|u| u.alive())
            .map(|u| u.id)
            .collect();
        trial.begin_round(&order)?;
        trial.new_round_for_retaliation();
        let mut initiative = RoundInitiative {
            last_side: previous
                .as_ref()
                .map_or(Side::Defender, |old| old.last_side),
            entries: Vec::new(),
        };
        for unit in self.data.units.iter().filter(|u| !u.forgotten()) {
            let stat = stats
                .iter()
                .find(|(id, _)| *id == unit.id)
                .expect("IDs validated above")
                .1;
            let roll = (trial.roll(0, unit.id.0, 0x1c) % 10) as u8;
            initiative.entries.push(UnitInitiative {
                unit: unit.id,
                side: unit.controller(),
                stats: stat,
                morale_roll: roll,
                waiting: false,
                defending: previous
                    .as_ref()
                    .and_then(|old| old.entries.iter().find(|e| e.unit == unit.id))
                    .is_some_and(|e| e.defending),
            });
        }
        trial.data.events.push(CombatEvent::InitiativeStarted {
            state: initiative.clone(),
        });
        trial.data.turns.initiative = Some(initiative);
        *self = trial;
        Ok(())
    }

    /// Wait once in this round. Waiting does not finish the unit's action.
    pub fn wait(&mut self) -> Result<UnitId, String> {
        let id = self.data.turns.active.ok_or("there is no active turn")?;
        let initiative = self
            .data
            .turns
            .initiative
            .as_mut()
            .ok_or("waiting needs a native initiative round")?;
        let entry = initiative.entry_mut(id)?;
        if entry.waiting {
            return Err("this unit has already waited this round".into());
        }
        entry.waiting = true;
        self.data.turns.active = None;
        self.data.turns.pending.push_back(id);
        self.data.events.push(CombatEvent::Waited { unit: id });
        Ok(id)
    }

    /// End the action in a defensive stance. The stance lasts across round
    /// boundaries until this participant is next selected (native 167e2f).
    pub fn defend(&mut self) -> Result<UnitId, String> {
        let id = self.data.turns.active.ok_or("there is no active turn")?;
        let initiative = self
            .data
            .turns
            .initiative
            .as_mut()
            .ok_or("defense needs a native initiative round")?;
        initiative.entry_mut(id)?.defending = true;
        self.data.events.push(CombatEvent::Defended { unit: id });
        self.finish_turn()
    }

    pub fn is_defending(&self, id: UnitId) -> bool {
        self.data.turns.initiative.as_ref().is_some_and(|round| {
            round
                .entries
                .iter()
                .any(|entry| entry.unit == id && entry.defending)
        })
    }

    /// The unit's defense with the defensive stance, if it is in one (`1f1a80`). The
    /// getter's other modifiers, from spells and abilities, are not here. Attacks use this
    /// by themselves (`melee_command`).
    pub fn apply_defense_stance(
        &self,
        id: UnitId,
        defense: f32,
        effect_1f: bool,
    ) -> Result<f32, String> {
        self.unit(id).ok_or("unknown battle unit")?;
        Ok(if self.is_defending(id) {
            defending_defense(defense, effect_1f)
        } else {
            defense
        })
    }

    /// Spell/effect rules can refresh effective speed without rebuilding the
    /// round or drawing fresh morale dice. Next selection scans the new values.
    pub fn set_turn_speed(&mut self, id: UnitId, speed: i32) -> Result<(), String> {
        self.data
            .turns
            .initiative
            .as_mut()
            .ok_or("no native initiative round")?
            .entry_mut(id)?
            .stats
            .speed = speed;
        self.data
            .events
            .push(CombatEvent::TurnSpeedChanged { unit: id, speed });
        Ok(())
    }

    /// Tell the rest of the round whom a unit obeys, if that isn't `before` any more: equal
    /// speeds take turns by side.
    pub(super) fn control_changed(&mut self, id: UnitId, before: Side) -> Result<(), String> {
        let side = self.unit(id).ok_or("unknown battle unit")?.controller();
        if side == before {
            return Ok(());
        }
        if let Some(round) = self.data.turns.initiative.as_mut() {
            round.entry_mut(id)?.side = side;
        }
        self.data.events.push(CombatEvent::ControlChanged { unit: id, side });
        // Other heroes help it now, and if it is a hero, it helps others.
        self.refresh_influence()
    }

    /// Units killed while waiting for their turn are dropped from the queue
    /// here: a dead stack cannot act. They stay listed if they already moved.
    pub fn begin_next_turn(&mut self) -> Result<Option<UnitId>, String> {
        if self.data.turns.active.is_some() {
            return Err("finish the active turn first".into());
        }
        // Dead entries are removed before selection; waiting entries remain
        // eligible, but their negative priorities put them after ordinary ones.
        let alive: BTreeSet<_> = self
            .data
            .units
            .iter()
            .filter(|u| u.alive())
            .map(|u| u.id)
            .collect();
        self.data.turns.pending.retain(|id| alive.contains(id));
        let unit = if let Some(initiative) = &self.data.turns.initiative {
            initiative.next(|id| self.data.turns.pending.contains(&id))
        } else {
            self.data.turns.pending.front().copied()
        };
        if let Some(unit) = unit {
            self.data.turns.pending.retain(|id| *id != unit);
            if let Some(initiative) = self.data.turns.initiative.as_mut() {
                let entry = initiative.entry_mut(unit)?;
                let side = entry.side;
                entry.defending = false;
                initiative.last_side = side;
            }
            self.data.turns.active = Some(unit);
            self.data.events.push(CombatEvent::TurnStarted { unit });
            if let Some(priority) = self.acting_priority() {
                self.retaliation_turn_started(priority);
            }
            return Ok(Some(unit));
        }
        Ok(None)
    }

    /// Initiative priority of the stack whose turn it is (`1f2cc0`), the time
    /// stamp of the retaliation flag. `None` without a native initiative round
    /// or an active turn.
    pub fn acting_priority(&self) -> Option<i32> {
        let active = self.data.turns.active?;
        let initiative = self.data.turns.initiative.as_ref()?;
        initiative
            .entries
            .iter()
            .find(|e| e.unit == active)
            .map(|e| e.priority())
    }

    /// The "already retaliated" flag; `None` for unknown units.
    pub fn retaliation_flag(&self, id: UnitId) -> Option<RetaliationFlag> {
        Some(self.unit(id)?.body.retaliation)
    }

    /// Set or clear the flag (`1f6b20`). The time stamp is the priority of the
    /// acting stack, or 0 outside a native initiative round.
    pub fn set_retaliated(&mut self, id: UnitId, value: bool) -> Result<(), String> {
        let priority = self.acting_priority().unwrap_or(0);
        let unit = self
            .data
            .units
            .iter_mut()
            .find(|u| u.id == id)
            .ok_or("unknown battle unit")?;
        unit.body.retaliation.set(value, priority);
        Ok(())
    }

    /// Round reset for every stack's flag (`1ecfb0`).
    fn new_round_for_retaliation(&mut self) {
        for unit in &mut self.data.units {
            unit.body.retaliation.new_round();
            unit.body.regenerated = false;
            unit.body.poison_done = false;
            unit.body.plague_done = false;
        }
    }

    /// A stack with this priority starts its turn: flags that have waited long
    /// enough are forgotten (`1f6b60`).
    fn retaliation_turn_started(&mut self, priority: i32) {
        for unit in &mut self.data.units {
            unit.body.retaliation.turn_started(priority);
        }
    }

    pub fn finish_turn(&mut self) -> Result<UnitId, String> {
        let unit = self
            .data
            .turns
            .active
            .take()
            .ok_or("there is no active turn")?;
        self.data.turns.completed.push(unit);
        self.data.events.push(CombatEvent::TurnFinished { unit });
        self.count_down_effects(unit)?;
        Ok(unit)
    }

    /// A hit of `damage` on `target` (the exe's damage intake,
    /// rva `1f2800`). The damage only becomes *pending*: nobody dies until
    /// `apply_damage`. Several hits may pile up first, but never more than the
    /// stack has left, so the returned accepted damage can be less than asked.
    /// `permanent` marks the kills of this damage as permanent deaths.
    ///
    /// A living martyr of the target takes the damage instead, but only as much as it has
    /// hit points: the rest stays. It is hurt later, by `settle`; the returned damage counts
    /// its part, too.
    pub fn add_damage(
        &mut self,
        target: UnitId,
        damage: i32,
        permanent: bool,
    ) -> Result<i32, String> {
        self.add_damage_from(target, damage, permanent, Vec::new())
    }

    /// The same for damage that martyrs have already passed on: `from` are those it was
    /// meant for.
    pub(super) fn add_damage_from(
        &mut self,
        target: UnitId,
        damage: i32,
        permanent: bool,
        mut from: Vec<UnitId>,
    ) -> Result<i32, String> {
        let unit = self.unit_mut(target)?;
        // The exe ignores a hit below 1 before it touches anything.
        if damage < 1 {
            return Ok(0);
        }
        if unit.body.absorbs_hits > 0 {
            unit.body.absorbs_hits -= 1;
            self.data.events.push(CombatEvent::HitAbsorbed { unit: target, damage });
            return Ok(0);
        }
        let mut passed = 0;
        if let Some((martyr, taken)) = self.martyr_takes(target, damage, &from) {
            from.push(target);
            passed = taken;
            self.log(CombatEvent::DamagePassed { unit: target, martyr, damage: taken });
            self.push_aside(Aside::Passed { martyr, damage: taken, from });
        }
        let damage = damage - passed;
        if damage == 0 {
            return Ok(passed);
        }
        let unit = self.unit_mut(target)?;
        let total = unit.total_hits().ok_or("stack hit points overflow")?;
        let Body { pending_damage, pending_permanent, .. } = &mut unit.body;
        let accepted = wounds::accept_damage(damage, *pending_damage, total)?;
        *pending_damage += accepted;
        *pending_permanent = permanent;
        self.data.events.push(CombatEvent::DamageAdded {
            unit: target,
            damage,
            accepted,
            permanent,
        });
        Ok(accepted + passed)
    }

    /// [`Self::add_damage`] with the target's luck roll first (the exe does it
    /// inside the same function when the caller asks, rva `1f2800`). The die is
    /// `(target, attacker, 0x1b)` and goes through [`Self::roll`], so it is
    /// logged. A hit below 1 returns before any die is rolled, as in the exe.
    /// Returns the damage accepted and what the luck did.
    ///
    /// `luck` is the target's luck number, given by the caller (#66: the rules
    /// that make it from skills and artifacts are not ported).
    pub fn add_damage_with_luck(
        &mut self,
        target: UnitId,
        attacker: UnitId,
        damage: i32,
        permanent: bool,
        luck: i32,
    ) -> Result<(i32, TargetLuck), String> {
        let absorbs = self.unit(target).ok_or("unknown battle unit")?.body.absorbs_hits > 0;
        self.unit(attacker).ok_or("unknown battle unit")?;
        if absorbs {
            // before the die
            return Ok((self.add_damage(target, damage, permanent)?, TargetLuck::Normal));
        }
        if damage < 1 {
            return Ok((0, TargetLuck::Normal));
        }
        let die = self.roll(target.0, attacker.0, 0x1b);
        let (damage, result) = apply_target_luck(damage, die, luck);
        let accepted = self.add_damage(target, damage, permanent)?;
        Ok((accepted, result))
    }

    /// One shot fewer (the exe's `dec` of the shots field after a shot animation,
    /// rva `168933`; a stack with `unlimited_shots` skips it, which is the
    /// caller's check). Fails when the stack has no shots left: the exe's own
    /// checks never let a shot start then.
    pub fn spend_shot(&mut self, id: UnitId) -> Result<(), String> {
        let unit = self
            .data
            .units
            .iter_mut()
            .find(|u| u.id == id)
            .ok_or("unknown battle unit")?;
        if unit.body.shots <= 0 {
            return Err("the stack has no shots left".into());
        }
        unit.body.shots -= 1;
        Ok(())
    }

    /// Turn the pending damage of `target` into wounds and losses
    /// (the exe's rva `1ef2d0`, and rva `1eee40`
    /// for the arithmetic). Without pending damage nothing happens and nothing is
    /// logged. A stack that loses its last creature dies: see [`Self::kill`].
    pub fn apply_damage(&mut self, target: UnitId) -> Result<Losses, String> {
        self.apply_poison(target)?;
        let pending = std::mem::take(&mut self.unit_mut(target)?.body.pending_damage);
        let damage = self.absorb(target, pending)?;
        let unit = self
            .data
            .units
            .iter_mut()
            .find(|u| u.id == target)
            .ok_or("unknown battle unit")?;
        let hit_points = unit.hit_points();
        let Body {
            count,
            wounds,
            pending_permanent,
            permanent_deaths,
            last_losses,
            ..
        } = &mut unit.body;
        if pending == 0 {
            return Ok(Losses {
                damage: 0,
                killed: 0,
                count: *count,
                died: false,
            });
        }
        let resolved = wounds::resolve_damage(*count, *wounds, damage, hit_points)?;
        *count = resolved.count;
        *wounds = resolved.wounds;
        *last_losses = resolved.killed;
        if *pending_permanent {
            *permanent_deaths += resolved.killed;
        }
        *pending_permanent = false;
        self.data.events.push(CombatEvent::DamageApplied {
            unit: target,
            damage,
            killed: resolved.killed,
            count: resolved.count,
            wounds: resolved.wounds,
        });
        let died = resolved.killed > 0 && resolved.count == 0;
        if died {
            self.unit_died(target)?;
        } else {
            // Pain opens the eyes (`1eee40`).
            self.remove_effect(target, effect::BLIND)?;
            self.call_angel(target)?;
        }
        Ok(Losses {
            damage,
            killed: resolved.killed,
            count: resolved.count,
            died,
        })
    }

    /// Remove `number` creatures of `target` outright, without damage
    /// (`t_combat_creature::kill`, rva `1f3860`); the survivors keep the top
    /// creature's wounds. Pending damage that no longer fits is dropped.
    ///
    /// When a stack dies (here or in `apply_damage`) its body stays on its
    /// cells but stops blocking them, and if it was the active unit its turn
    /// ends. Death animations, effects ending with the stack and abilities that
    /// react to a death are not part of this.
    pub fn kill(&mut self, target: UnitId, number: i32) -> Result<Losses, String> {
        self.take_creatures(target, number, false)
    }

    /// The same, and nobody can bring them back (`1f38d0`).
    pub(super) fn kill_forever(&mut self, target: UnitId, number: i32) -> Result<Losses, String> {
        self.take_creatures(target, number, true)
    }

    fn take_creatures(&mut self, target: UnitId, number: i32, forever: bool) -> Result<Losses, String> {
        if number < 0 {
            return Err("cannot kill a negative number of creatures".into());
        }
        let unit = self
            .data
            .units
            .iter_mut()
            .find(|u| u.id == target)
            .ok_or("unknown battle unit")?;
        let Body { count, wounds, last_losses, permanent_deaths, .. } = &mut unit.body;
        let before = *count;
        let resolved = wounds::kill(*count, *wounds, number);
        if forever {
            *permanent_deaths += resolved.killed;
        }
        *count = resolved.count;
        *wounds = resolved.wounds;
        *last_losses = resolved.killed;
        // Our own bookkeeping, not the exe's: keep "pending <= hit points left".
        let total = unit.total_hits().ok_or("stack hit points overflow")?;
        unit.body.pending_damage = unit.body.pending_damage.min(total);
        self.data.events.push(CombatEvent::Killed {
            unit: target,
            killed: resolved.killed,
            count: resolved.count,
        });
        let died = before > 0 && resolved.count == 0;
        if died {
            self.unit_died(target)?;
        } else {
            self.call_angel(target)?;
        }
        Ok(Losses {
            damage: 0,
            killed: resolved.killed,
            count: resolved.count,
            died,
        })
    }

    /// Bookkeeping for a stack that just lost its last creature.
    fn unit_died(&mut self, id: UnitId) -> Result<(), String> {
        let position = self.unit(id).ok_or("unknown battle unit")?.position;
        if let Some(position) = position {
            self.lie_down(id, position)?;
        }
        self.data.events.push(CombatEvent::Died { unit: id });
        self.clear_effects(id)?;
        self.hero_fell(id)?;
        // Whoever was summoned leaves no body, unless it comes back by itself at once
        // (`1f4f70`).
        let unit = self.unit(id).ok_or("unknown battle unit")?;
        if (unit.summoned() || unit.fallen() == 0) && !self.will_rise(id) {
            self.vanish(id)?;
        }
        if self.data.turns.active == Some(id) {
            self.finish_turn()?;
        }
        Ok(())
    }

    /// Nothing is left of a dead unit on the field (`1f3be0`).
    pub(super) fn vanish(&mut self, id: UnitId) -> Result<(), String> {
        let unit = self.unit_mut(id)?;
        if unit.alive() {
            return Err("only the dead vanish".into());
        }
        if unit.position.take().is_some() {
            self.data.field.remove_object(id.0);
            self.data.events.push(CombatEvent::Vanished { unit: id });
        }
        Ok(())
    }

    /// A dead stack has living creatures again: they take its place on the field, and if it
    /// hasn't acted in this round, it still can.
    pub(super) fn stand_up(&mut self, id: UnitId) -> Result<(), String> {
        let position = self.unit(id).and_then(|u| u.position).ok_or("nothing is left to raise")?;
        self.reoccupy(id, position)?;
        self.data.events.push(CombatEvent::Rose { unit: id });
        // If it is a hero, it helps the others again; and everybody's heroes help it.
        self.refresh_influence()?;
        let speed = self.speed(id);
        let turns = &mut self.data.turns;
        if turns.round > 0 && !turns.completed.contains(&id) && !turns.pending.contains(&id) {
            turns.pending.push_back(id);
        }
        let entry = turns.initiative.as_mut().map(|round| round.entry_mut(id)).transpose()?;
        if entry.is_some_and(|e| e.stats.speed != speed) {
            self.set_turn_speed(id, speed)?;
        }
        Ok(())
    }

    /// Put a new unit on the field, in the middle of a round (`1639b0`). It hasn't acted yet,
    /// so its turn comes in this round, after those who are faster. `stats` tells its speed
    /// and morale once the unit is in the battle.
    pub(super) fn add_unit(
        &mut self,
        unit: BattleUnit,
        spell: u8,
        morale_roll: u8,
        stats: impl Fn(&BattleState, UnitId) -> Result<InitiativeStats, String>,
    ) -> Result<(), String> {
        let (id, position) = (unit.id, unit.position.ok_or("a new unit needs a place")?);
        let position = self.in_tower(position);
        let unit = BattleUnit { position: Some(position), ..unit };
        if self.data.turns.round == 0 || self.unit(id).is_some() || !unit.summoned() {
            return Err("this unit can't join the battle now".into());
        }
        self.reoccupy(id, position)?;
        self.data.units.push(unit);
        self.unit_mut(id)?.update_abilities();
        self.log(CombatEvent::Appeared { unit: id, spell, position });
        self.add_effect(id, spell, 0)?;
        self.refresh_influence()?;
        self.data.turns.pending.push_back(id);
        if self.data.turns.initiative.is_some() {
            let side = self.unit(id).ok_or("unknown battle unit")?.controller();
            let stats = stats(self, id)?;
            let entry = UnitInitiative { unit: id, side, stats, morale_roll, waiting: false, defending: false };
            self.log(CombatEvent::JoinedRound { entry: entry.clone() });
            if let Some(round) = self.data.turns.initiative.as_mut() {
                round.entries.push(entry);
            }
        }
        Ok(())
    }

    /// An ID nobody in this battle has had. It may be above the modulus of the battle's dice,
    /// which are thrown by the remainder then.
    pub(super) fn new_id(&self) -> Result<UnitId, String> {
        let units = self.data.units.iter().map(|u| u.id.0).max().unwrap_or(0);
        let objects = occupied_ids(&self.data.field).last().copied().unwrap_or(0);
        units.max(objects).checked_add(1).map(UnitId).ok_or_else(|| "battle unit IDs exhausted".into())
    }

    /// Dice and their observable counters belong to the battle. Record each
    /// result so the same action stream can be compared after fixture reload.
    /// This is the only way the battle's generator is used, which is why
    /// loading a snapshot can replay the logged rolls and check the generator.
    pub fn roll(&mut self, first: u32, second: u32, purpose: u32) -> u32 {
        let value = self.data.random.roll(first, second, purpose);
        self.data.events.push(CombatEvent::Rolled {
            first,
            second,
            purpose,
            value,
        });
        value
    }

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(&self.data).map_err(|e| e.to_string())
    }

    pub fn from_json(json: &str) -> Result<Self, String> {
        let state = Self {
            data: serde_json::from_str(json).map_err(|e| e.to_string())?,
        };
        state.validate()?;
        Ok(state)
    }

    fn validate(&self) -> Result<(), String> {
        let data = &self.data;
        if data.version != SNAPSHOT_VERSION {
            return Err(format!(
                "unsupported battle snapshot version {}",
                data.version
            ));
        }
        if data.armies[0].source == data.armies[1].source {
            return Err("an army cannot battle itself".into());
        }
        if data.armies.iter().any(|a| a.owner.is_some_and(|c| c >= 6)) {
            return Err("invalid battle army owner".into());
        }
        let bounds: Vec<_> = h4_formats::battlefield::row_bounds().collect();
        if data.field.row_count() != bounds.len()
            || bounds.iter().enumerate().any(|(x, &(start, end))| {
                data.field.row_bounds(x as i32) != Some((start as i32, end as i32))
            })
        {
            return Err("battle field does not have the standard geometry".into());
        }
        let sound = |siege: &Siege| {
            let gate = siege.gate.as_ref();
            (1..=3).contains(&siege.level) && gate.is_none_or(|g| g.hits > 0 && (0..=g.hits).contains(&g.lost))
        };
        if !data.siege.as_ref().is_none_or(sound) {
            return Err("invalid castle".into());
        }
        if !data.field.object_flags_match_occupants() {
            return Err("battle field cell flags disagree with the objects in the cells".into());
        }
        let mut ids = BTreeSet::new();
        let mut slots = [[None; SLOTS]; 2];
        for unit in &data.units {
            if unit.id.0 == 0 || !ids.insert(unit.id) || unit.slot.is_some_and(|s| s >= SLOTS) || unit.facing >= 8 {
                return Err("invalid or duplicate battle unit identity".into());
            }
            if let Some(slot) = unit.slot {
                if slots[side_index(unit.side)][slot].replace(unit.id).is_some() {
                    return Err("two battle units share an army slot".into());
                }
            }
            let Body { initial_count, count, wounds, pending_damage, permanent_deaths, shots, .. } = unit.body;
            let (hit_points, full_shots) = (unit.hit_points(), unit.full_shots());
            if initial_count <= 0
                || (matches!(unit.kind, UnitKind::Hero { .. }) && initial_count != 1)
                || !(0..=initial_count).contains(&count)
                || hit_points <= 0
                || !(0..=full_shots).contains(&shots)
                || unit.body.spell_points < 0
                || wounds < 0
                || (count == 0 && wounds != 0)
                || (count > 0 && wounds >= hit_points)
                || permanent_deaths < 0
                || permanent_deaths > initial_count - count
            {
                return Err(format!("impossible count, wounds or shots of {:?}: {:?}, {hit_points} hit points, {full_shots} shots", unit.id, unit.body));
            }
            if !unit.alive() && (unit.body.effects.iter().any(|e| !stays_on_dead(e.id)) || unit.body.holds.is_some()) {
                return Err("effects on a dead battle unit".into());
            }
            let martyr = unit.body.martyr;
            if martyr.is_some() != unit.has_effect(effect::MARTYR)
                || martyr.is_some_and(|id| !data.units.iter().any(|u| u.id == id && u.alive()))
            {
                return Err("a battle unit without its martyr".into());
            }
            // `add_damage` never lets pending damage exceed what is left.
            let total = unit.total_hits().ok_or("stack hit points overflow")?;
            if !(0..=total).contains(&pending_damage) {
                return Err("invalid pending damage".into());
            }
        }
        if data.armies[0].slots != slots[0] || data.armies[1].slots != slots[1] {
            return Err("army slots do not match battle units".into());
        }
        if data
            .armies
            .iter()
            .any(|a| a.slots.iter().all(Option::is_none))
        {
            return Err("each side needs at least one battle participant".into());
        }
        let random = data.random.snapshot();
        if data.units.iter().any(|u| !u.summoned() && u.id.0 >= random.id_modulus) {
            return Err("battle unit IDs exceed the combat RNG modulus".into());
        }
        // Check every repeated scenery identity has consistent flags, and each
        // unit occupies exactly its declared footprint, with no extra cells.
        let mut occupants = BTreeMap::new();
        let mut unit_cells: BTreeMap<UnitId, BTreeSet<(i32, i32)>> = BTreeMap::new();
        for (x, &(start, end)) in bounds.iter().enumerate() {
            for y in start..end {
                let cell = data
                    .field
                    .cell(x as i32, y as i32)
                    .expect("the geometry check above matched these bounds");
                let mut seen = BTreeSet::new();
                for occupant in &cell.occupants {
                    if !seen.insert(occupant.id)
                        || occupants
                            .insert(occupant.id, *occupant)
                            .is_some_and(|old| old != *occupant)
                    {
                        return Err("inconsistent or duplicate field occupant".into());
                    }
                    let id = UnitId(occupant.id);
                    if let Some(unit) = data.units.iter().find(|u| u.id == id) {
                        // The living block their cells and stand on free ones;
                        // a body blocks nothing and others may stand over it. Two can
                        // share cells of a tower.
                        let alive = unit.alive();
                        if occupant.skip_blocking
                            || occupant.blocks != alive
                            || (alive
                                && data.field.is_blocked(x as i32, y as i32, Some(id.0))
                                && !self.is_in_a_tower(x as i32, y as i32))
                        {
                            return Err("battle unit occupies a blocked cell".into());
                        }
                        unit_cells
                            .entry(id)
                            .or_default()
                            .insert((x as i32, y as i32));
                    }
                }
            }
        }
        for unit in &data.units {
            let expected = match unit.position {
                Some(position) => {
                    let position = self.space_of(position);
                    let obstacle = unit_obstacle(unit.id, position, unit.alive())?;
                    obstacle
                        .footprint
                        .cells()
                        .map(|(dx, dy)| {
                            Ok((
                                position
                                    .at
                                    .0
                                    .checked_add(dx)
                                    .ok_or("unit coordinate overflow")?,
                                position
                                    .at
                                    .1
                                    .checked_add(dy)
                                    .ok_or("unit coordinate overflow")?,
                            ))
                        })
                        .collect::<Result<BTreeSet<_>, String>>()?
                }
                None => BTreeSet::new(),
            };
            if unit_cells.remove(&unit.id).unwrap_or_default() != expected {
                return Err("battle unit position does not match its cell occupancy".into());
            }
        }
        let turns = &data.turns;
        let queue: Vec<_> = turns
            .pending
            .iter()
            .chain(turns.active.iter())
            .chain(&turns.completed)
            .copied()
            .collect();
        let queued: BTreeSet<_> = queue.iter().copied().collect();
        let alive: BTreeSet<_> = data
            .units
            .iter()
            .filter(|u| u.alive())
            .map(|u| u.id)
            .collect();
        // Units that died during the round may still be listed (pending or
        // completed), so the queue must cover the living, not equal them.
        if (turns.round == 0 && !queue.is_empty())
            || (turns.round > 0
                && (!queued.is_subset(&ids)
                    || !alive.is_subset(&queued)
                    || queue.len() != queued.len()
                    || turns.active.is_some_and(|id| !alive.contains(&id))
                    || data.units.iter().any(|u| u.alive() && u.position.is_none())))
        {
            return Err("invalid battle turn queue".into());
        }
        if let Some(initiative) = &turns.initiative {
            let native_ids: BTreeSet<_> = initiative.entries.iter().map(|e| e.unit).collect();
            // Of the summoned, those destroyed in an earlier round aren't there any more.
            let missing = data.units.iter().any(|u| !u.forgotten() && !native_ids.contains(&u.id));
            if turns.round == 0 || missing || !native_ids.is_subset(&ids) || native_ids.len() != initiative.entries.len()
            {
                return Err("invalid initiative participants".into());
            }
            for entry in &initiative.entries {
                morale_result(entry.stats.morale, entry.morale_roll)?;
                if self.unit(entry.unit).is_none_or(|u| u.controller() != entry.side) {
                    return Err("initiative side does not match participant".into());
                }
            }
        }
        if data.events.first() != Some(&CombatEvent::Created { seed: random.seed }) {
            return Err("battle log must begin with its creation seed".into());
        }
        // Replay every logged roll on a fresh generator: the values and the
        // final counters/checkpoints must match what the snapshot stores.
        let mut replay = CombatRandom::new(random.seed, random.id_modulus);
        let mut rounds = 0;
        for event in &data.events {
            match event {
                CombatEvent::Rolled {
                    first,
                    second,
                    purpose,
                    value,
                } => {
                    if replay.roll(*first, *second, *purpose) != *value {
                        return Err("logged roll does not match the battle seed".into());
                    }
                }
                CombatEvent::RoundStarted { round, .. } => {
                    rounds += 1;
                    if *round != rounds {
                        return Err("battle rounds must be logged in order".into());
                    }
                }
                _ => {}
            }
        }
        let mut controllers: BTreeMap<UnitId, Side> = data.units.iter().map(|u| (u.id, u.side)).collect();
        let mut native: Option<RoundInitiative> = None;
        let mut native_round = false;
        // Who is in the battle at each moment: the armies, and those who come and go.
        let mut present: Vec<UnitId> = data.units.iter().filter(|u| !u.summoned()).map(|u| u.id).collect();
        let mut appeared = 0;
        let mut rolls = BTreeMap::new();
        for event in &data.events {
            match event {
                CombatEvent::RoundStarted { .. } => {
                    if !native_round {
                        native = None;
                    }
                    native_round = false;
                    rolls.clear();
                }
                CombatEvent::Rolled {
                    first: 0,
                    second,
                    purpose: 0x1c,
                    value,
                } => {
                    rolls.insert(UnitId(*second), (*value % 10) as u8);
                }
                CombatEvent::InitiativeStarted { state } => {
                    let expected_side = native.as_ref().map_or(Side::Defender, |old| old.last_side);
                    if native_round
                        || state.last_side != expected_side
                        || state.entries.len() != present.len()
                    {
                        return Err("invalid initiative start event".into());
                    }
                    for (entry, &unit) in state.entries.iter().zip(&present) {
                        let defending = native
                            .as_ref()
                            .and_then(|old| old.entries.iter().find(|e| e.unit == entry.unit))
                            .is_some_and(|e| e.defending);
                        if entry.unit != unit || controllers.get(&unit) != Some(&entry.side)
                            || entry.waiting
                            || entry.defending != defending
                            || rolls.get(&entry.unit) != Some(&entry.morale_roll)
                        {
                            return Err("initiative inputs do not match the round log".into());
                        }
                        morale_result(entry.stats.morale, entry.morale_roll)?;
                    }
                    native = Some(state.clone());
                    native_round = true;
                }
                CombatEvent::Appeared { unit, .. } => {
                    let summoned = data.units.iter().any(|u| u.id == *unit && u.summoned());
                    if !summoned || present.contains(unit) {
                        return Err("this unit can't appear in the battle".into());
                    }
                    present.push(*unit);
                    appeared += 1;
                }
                CombatEvent::Vanished { unit } => {
                    let summoned = data.units.iter().any(|u| u.id == *unit && u.summoned());
                    present.retain(|id| id != unit || !summoned);
                }
                CombatEvent::JoinedRound { entry } if native_round => {
                    let round = native.as_mut().expect("native round event exists");
                    if round.entries.iter().any(|e| e.unit == entry.unit)
                        || present.last() != Some(&entry.unit)
                        || controllers.get(&entry.unit) != Some(&entry.side)
                        || entry.waiting
                        || entry.defending
                        || rolls.get(&entry.unit) != Some(&entry.morale_roll)
                    {
                        return Err("a new unit joined the round in a wrong way".into());
                    }
                    morale_result(entry.stats.morale, entry.morale_roll)?;
                    round.entries.push(entry.clone());
                }
                CombatEvent::TurnStarted { unit } if native_round => {
                    let round = native.as_mut().expect("native round event exists");
                    let entry = round.entry_mut(*unit)?;
                    entry.defending = false;
                    let side = entry.side;
                    round.last_side = side;
                }
                CombatEvent::Waited { unit } if native_round => {
                    let entry = native
                        .as_mut()
                        .expect("native round event exists")
                        .entry_mut(*unit)?;
                    if entry.waiting {
                        return Err("unit waited twice in round log".into());
                    }
                    entry.waiting = true;
                }
                CombatEvent::Defended { unit } if native_round => {
                    native
                        .as_mut()
                        .expect("native round event exists")
                        .entry_mut(*unit)?
                        .defending = true;
                }
                CombatEvent::ControlChanged { unit, side } => {
                    controllers.insert(*unit, *side);
                    if let Some(round) = native.as_mut().filter(|_| native_round) {
                        round.entry_mut(*unit)?.side = *side;
                    }
                }
                CombatEvent::TurnSpeedChanged { unit, speed } if native_round => {
                    native
                        .as_mut()
                        .expect("native round event exists")
                        .entry_mut(*unit)?
                        .stats
                        .speed = *speed;
                }
                CombatEvent::Waited { .. }
                | CombatEvent::Defended { .. }
                | CombatEvent::JoinedRound { .. }
                | CombatEvent::TurnSpeedChanged { .. } => {
                    return Err("native action outside initiative round".into())
                }
                _ => {}
            }
        }
        if appeared != data.units.iter().filter(|u| u.summoned()).count() {
            return Err("summoned units do not match the battle log".into());
        }
        if !native_round {
            native = None;
        }
        if native != turns.initiative {
            return Err("initiative state does not match its action log".into());
        }
        if rounds != turns.round {
            return Err("battle log does not match the round counter".into());
        }
        if replay != data.random {
            return Err("combat RNG state does not match the logged rolls".into());
        }
        for event in &data.events {
            let valid = match event {
                CombatEvent::Deployed { unit, position } | CombatEvent::Appeared { unit, position, .. } => {
                    ids.contains(unit) && position.size != 0
                }
                CombatEvent::TurnStarted { unit }
                | CombatEvent::TurnFinished { unit }
                | CombatEvent::Waited { unit }
                | CombatEvent::Defended { unit }
                | CombatEvent::ControlChanged { unit, .. }
                | CombatEvent::TurnSpeedChanged { unit, .. }
                | CombatEvent::DamageAdded { unit, .. }
                | CombatEvent::Absorbed { unit, .. }
                | CombatEvent::HitAbsorbed { unit, .. }
                | CombatEvent::DamageApplied { unit, .. }
                | CombatEvent::Killed { unit, .. }
                | CombatEvent::Died { unit }
                | CombatEvent::Moved { unit, .. }
                | CombatEvent::Carried { unit, .. }
                | CombatEvent::Turned { unit, .. }
                | CombatEvent::EffectAdded { unit, .. }
                | CombatEvent::EffectRemoved { unit, .. }
                | CombatEvent::TurnSkipped { unit, .. }
                | CombatEvent::SpellPointsTaken { unit, .. }
                | CombatEvent::Healed { unit, .. }
                | CombatEvent::Reinforced { unit, .. }
                | CombatEvent::Rose { unit }
                | CombatEvent::BodiesUsed { unit, .. }
                | CombatEvent::GateStruck { unit, .. }
                | CombatEvent::Vanished { unit } => ids.contains(unit),
                CombatEvent::DamagePassed { unit, martyr, .. } => ids.contains(unit) && ids.contains(martyr),
                CombatEvent::JoinedRound { entry } => ids.contains(&entry.unit),
                CombatEvent::SpellCast { unit, target, .. } => {
                    ids.contains(unit) && target.unit().is_none_or(|t| ids.contains(&t))
                }
                CombatEvent::RoundStarted { order, .. } => order.iter().all(|id| ids.contains(id)),
                CombatEvent::InitiativeStarted { state } => {
                    state.entries.iter().all(|entry| ids.contains(&entry.unit))
                }
                CombatEvent::Rolled { .. } | CombatEvent::GateOpened | CombatEvent::GateClosed => true,
                CombatEvent::Created { seed } => *seed == random.seed,
                CombatEvent::MoraleStrength { .. } | CombatEvent::LossPenalty { .. } => true,
            };
            if !valid {
                return Err("invalid battle log entry".into());
            }
        }
        // The morale bookkeeping is what its events say: the recorded strength, and each
        // side's latest penalty (0 if none was logged).
        let mut logged = MoraleLosses::default();
        for event in &data.events {
            match event {
                CombatEvent::MoraleStrength { strength } => {
                    if logged.initial.replace(*strength).is_some() {
                        return Err("the sides' strength was recorded twice".into());
                    }
                }
                CombatEvent::LossPenalty { side, penalty } => {
                    if logged.initial.is_none() {
                        return Err("a loss penalty before the sides' strength".into());
                    }
                    logged.penalty[side_index(*side)] = *penalty;
                }
                _ => {}
            }
        }
        if logged != data.morale {
            return Err("morale bookkeeping does not match its log".into());
        }
        Ok(())
    }
}

/// A battle is a source of dice for the rules (`damage::attack_hit` and the rest): every
/// roll goes through [`BattleState::roll`], so it lands in the battle log and a saved
/// battle can be replayed. Rules called during a battle should get the `BattleState`,
/// never its bare generator.
impl CombatDice for BattleState {
    fn roll(&mut self, first: u32, second: u32, purpose: u32) -> u32 {
        // The inherent `BattleState::roll` above, not this trait method again.
        BattleState::roll(self, first, second, purpose)
    }
}
