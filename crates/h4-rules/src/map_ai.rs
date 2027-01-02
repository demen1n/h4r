//! A simple computer player for the adventure map, so that there is someone to play against.
//!
//! **This is ours, not the game's.** The original AI (`adventure_ai.cpp`) is to be ported
//! later. What will stay is the border: an AI looks at the state and gives an [`Order`], one
//! that a person could give too. The rules know nothing about it, and it has no rights of its
//! own. (It does see the whole map, through the fog of war: #369.)
//!
//! The one who runs the game asks [`MapAi::next`] for an order, carries it out with
//! [`MapAi::carry_out`], fights the battles a walk leads to, and visits objects with
//! [`MapAi::visit`], which also answers the questions objects ask. When an army has come somewhere
//! ([`Order::sends`]) and done all that, an enemy may attack it there
//! ([`crate::zone_attack`]). No order means that the turn is over.
//!
//! How this one thinks:
//! - towns first: build what brings gold and creatures, have two heroes, hire all that the
//!   gold is enough for;
//! - the garrison gives its troops to an army at the door; with a hero of its own it marches
//!   out. If a strong enemy is near it stays;
//! - the others bring their best creatures to the strongest army if a rival is too strong for it;
//! - the longer the game lasts, the worse the odds at which it fights a rival;
//! - every army goes where it gets the most for the time and the losses it takes. All is
//!   counted in gold, by rough prices.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use h4_state::army::{Army, ArmyId, Boost, Hero, MapArmy, Slot, Stack, SLOTS};
use h4_state::map::{Academy, Content, MapObject, ObjectId, SeaFind};
use h4_state::town::{Town, DWELLINGS};
use h4_state::{Color, GameState, Pos};

use crate::armies::{self, Place};
use crate::bonuses::{self, Gives};
use crate::encounter::{self, Approach, Joined, Offer, Offers};
use crate::exchange::{Exchange, Row};
use crate::monster_zones::Zones;
use crate::movement::{self, hostile, hostile_garrison, movement_left, Distances, MoveEvent};
use crate::objects::{self, VisitEvent};
use crate::random::GlobalRandom;
use crate::tables::Tables;
use crate::towns::{self, building, TownError};
use crate::{academies, heroes, magic, mana, passages, ships, tavern, teachers, vision};

/// What the computer player wants to do.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Order {
    Build { town: ObjectId, building: usize },
    /// From a dwelling of a town into its garrison.
    Hire { town: ObjectId, dwelling: usize, count: i32 },
    /// From a dwelling on the map into the army at its door.
    HireOnMap { army: ArmyId, object: ObjectId, count: i32 },
    /// A hero from the tavern: class, whether male, number among the candidates.
    HireHero { town: ObjectId, who: (usize, bool, usize) },
    /// One slot of a garrison joins the army at the door.
    Join { garrison: ArmyId, slot: usize, army: ArmyId },
    /// The army at the door goes inside and becomes the garrison, or a part of it.
    Enter { army: ArmyId, object: ObjectId },
    MarchOut { object: ObjectId },
    /// The best creatures of an army go over to another one that stands beside it.
    Reinforce { from: ArmyId, to: ArmyId },
    /// The way may be longer than the army can walk today. If it ends in a passage, the army
    /// wants to go on to `exit`.
    Walk { army: ArmyId, path: Vec<Pos>, exit: Option<ObjectId> },
}

impl Order {
    /// The army that the order brings to another place on the map. To be asked before the
    /// order is carried out.
    pub fn sends(&self, state: &GameState) -> Option<ArmyId> {
        match self {
            Order::Walk { army, .. } => Some(*army),
            Order::MarchOut { object } => state.garrison(*object).map(|g| g.id),
            _ => None,
        }
    }
}

/// More orders in a turn than any player needs: a guard against going round in circles.
const MOST_ORDERS: u32 = 400;
/// A building is saved for if its gold comes together in this many days.
const SAVING_DAYS: i32 = 2;
/// Only such buildings ([`building_value`]) are worth waiting for.
const WORTH_SAVING: i32 = 50;
/// How many living heroes a player wants, and one or two more for each time it has so much gold.
const HEROES: usize = 2;
const GOLD_FOR_MORE_HEROES: i32 = 15_000;
/// An army goes home for fresh troops if they make it stronger by at least this share. Measured
/// on "Beyond the lake": without it, or with a tenth, armies turn back for the recruits of every
/// single day and never reach the enemy, and up to four games of twelve have no end. With a
/// quarter all twelve have.
const WORTH_TURNING_BACK: f64 = 0.25;
/// An army attacks those who are this many times weaker.
const SURE_TO_WIN: f64 = 1.5;
/// That holds for the first weeks. Where two players have grown equally strong, each would wait
/// behind his walls for ever: both grow alike, so waiting changes nothing. Therefore an army needs
/// less to go against a rival the longer the game lasts: from this day on it is less by
/// [`BOLDER_A_WEEK`] every week, down to an equal fight. The stronger of two equals then goes.
const PATIENT_DAYS: u32 = 28;
const BOLDER_A_WEEK: f64 = 0.1;
/// The strength of a hero for each level. Measured: alone against random creatures, the
/// heroes of "Beyond the lake" (levels 10 and 15, our combat AI on both sides) win half of the
/// fights that can be won at all when the enemy is worth 30 to 70 a level.
const HERO_STRENGTH: f64 = 50.;
/// Troops are brought to the main army if they make it stronger by at least this share.
const WORTH_GATHERING: f64 = 0.1;
/// How much a rival's town is reinforced while an army is on the way, a day.
const REINFORCED: f64 = 0.25;
/// What creatures cost for each point of the experience they are worth, in gold. Rough.
const GOLD_PER_EXPERIENCE: f64 = 4.;
/// What a unit of each material is worth in gold.
const MATERIAL_VALUE: [f64; 7] = [1., 100., 100., 200., 200., 200., 200.];
/// What an artifact of each level is worth (`artifacts::LEVELS`).
const ARTIFACT_VALUE: [f64; 4] = [500., 2000., 4000., 8000.];
/// How much better a point of luck or morale makes an army until its next battle, as a part of
/// its worth: the numbers of the game's own computer (`1192d0`, `1193f0`).
const LUCK_POINT: f64 = 0.025;
const MORALE_POINT: f64 = 0.007;
/// The same for a hero with a spell from a fountain, and what a point of movement is worth in
/// gold. Our guesses: enough to turn aside, not enough to cross the map for it.
const HERO_SPELL: f64 = 0.1;
const MOVEMENT_VALUE: f64 = 0.1;
/// What horses for one kind of terrain, a level for a hero and a spell point are worth, in gold.
/// Also ours.
const HORSES_VALUE: f64 = 200.;
const LEVEL_VALUE: f64 = 2500.;
const SPELL_POINT_VALUE: f64 = 20.;
/// What a town is worth in gold: to take, or to keep.
const TOWN_VALUE: f64 = 30_000.;
/// A rival threatens a town that it can reach in so many days.
const THREAT_DAYS: f64 = 2.;
/// A town is given up, and the army goes its own way, if the enemy is more times stronger than
/// all who could defend it. Behind walls one can stand against somewhat more.
const HOLDS_AGAINST: f64 = 1. / 0.7;

/// Which creatures of the enemy the computer takes, if any: those worth the most for their price.
/// (Ours. The game weighs how much stronger the army would become and the gold, but also lets
/// charm win when both are worth the same, and never spends its last coin: `121760`.)
pub fn choose_offer(offers: &Offers, gold: i32, tables: &Tables) -> Option<Approach> {
    let gain = |offer: &Offer| {
        let worth = |s: &Stack| f64::from(s.count) * f64::from(tables.creatures.get(s.creature).map_or(0, |c| c.experience));
        offer.stacks.iter().map(worth).sum::<f64>() * GOLD_PER_EXPERIENCE - f64::from(offer.price)
    };
    let charm = offers.charm.as_ref().map_or(0., gain);
    let diplomacy = offers.diplomacy.as_ref().filter(|offer| offer.price < gold).map_or(0., gain);
    match (charm > 0., diplomacy > charm) {
        (_, true) => Some(Approach::Diplomacy),
        (true, false) => Some(Approach::Charm),
        (false, false) => None,
    }
}

/// An army of the computer has come to an enemy: before the battle its heroes win over whom they
/// can. To be called where people are asked; see [`crate::encounter`].
pub fn persuade(state: &mut GameState, came: ArmyId, met: ArmyId, tables: &Tables) -> Option<(Approach, Joined)> {
    let offers = encounter::offers(state, came, met, tables)?;
    let gold = state.army(came)?.owner.and_then(|color| state.player(color))?.resources[0];
    let approach = choose_offer(&offers, gold, tables)?;
    let joined = encounter::accept(state, came, met, approach, tables).ok()?;
    Some((approach, joined))
}

/// The thoughts of a computer player during one turn. Make a new one for every turn.
#[derive(Debug, Default)]
pub struct MapAi {
    given: u32,
    /// These armies do nothing more today.
    tired: HashSet<ArmyId>,
    /// Who has gone where today: once is enough.
    visited: HashSet<(ArmyId, ObjectId)>,
    /// What the rules didn't allow. It isn't tried again.
    refused: HashSet<Order>,
    /// The exit that the army walking now wants, if its way leads through a passage.
    exit: Option<ObjectId>,
    /// Who of the rivals can soon be at which own town. Found out once: they don't walk while it
    /// is our turn.
    threats: Option<Vec<Threat>>,
}

/// An army of a rival that can come to an own town within [`THREAT_DAYS`].
#[derive(Debug)]
struct Threat {
    town: ObjectId,
    rival: ArmyId,
}

/// How strong an army is: the experience its creatures are worth to the enemy. For a hero the
/// game gives far more experience than it is worth in a fight, so heroes count by our own
/// rough measure.
pub fn strength(army: &Army, tables: &Tables) -> f64 {
    army.slots.iter().flatten().map(|member| worth(member, tables)).sum()
}

fn worth(member: &Slot, tables: &Tables) -> f64 {
    match member {
        Slot::Creatures(stack) => creatures_worth(stack, tables),
        Slot::Hero(h) if h.dead => 0.,
        Slot::Hero(h) => HERO_STRENGTH * f64::from(h.level.max(1)),
    }
}

/// How many times stronger than a rival's army one has to be to fight it on this day.
fn enough_for_rival(day: u32) -> f64 {
    let weeks = f64::from(day.saturating_sub(PATIENT_DAYS)) / 7.;
    (SURE_TO_WIN - BOLDER_A_WEEK * weeks).max(1.)
}

fn creatures_worth(stack: &Stack, tables: &Tables) -> f64 {
    let each = tables.creatures.get(stack.creature).map_or(0, |c| c.experience);
    f64::from(stack.count) * f64::from(each)
}

fn has_living_hero(army: &Army) -> bool {
    army.heroes().any(|h| !h.dead)
}

/// Whether the army stands at a door of the object.
fn is_at_door(army: &MapArmy, object: &MapObject) -> bool {
    army.garrison_of.is_none() && object.doors.iter().any(|d| d.outside == army.at)
}

/// Whether an army can take in a stack of this kind.
fn has_room(army: &Army, creature: usize) -> bool {
    army.slots.iter().any(Option::is_none) || army.stacks().any(|s| s.creature == creature)
}

impl MapAi {
    pub fn new() -> MapAi {
        MapAi::default()
    }

    /// The next order of the player whose turn it is. `None`: the turn is over.
    pub fn next(&mut self, state: &GameState, tables: &Tables) -> Option<Order> {
        if self.given >= MOST_ORDERS {
            return None;
        }
        self.given += 1;
        let color = state.players.get(state.current_player)?.color;
        if self.threats.is_none() {
            self.threats = Some(threats(state, color, tables));
        }
        let own = |o: &&MapObject| o.owner == Some(color);
        for object in state.objects.iter().filter(own) {
            let Content::Town(town) = &object.content else { continue };
            if let Some(order) = self.town_order(state, color, object.id, town, tables) {
                return Some(order);
            }
        }
        for object in state.objects.iter().filter(own) {
            if let Some(order) = self.garrison_order(state, color, object, tables) {
                return Some(order);
            }
        }
        for army in state.armies.iter().filter(|a| a.owner == Some(color) && a.garrison_of.is_none()) {
            if self.tired.contains(&army.id) {
                continue;
            }
            if let Some(order) = self.army_order(state, color, army, tables) {
                return Some(order);
            }
            self.tired.insert(army.id);
        }
        None
    }

    /// Do what was ordered. A walk tells what it met, as [`movement::move_army`] does; battles
    /// and visits are left to the caller. An order that the rules refuse is not given again.
    pub fn carry_out(
        &mut self,
        order: &Order,
        state: &mut GameState,
        tables: &Tables,
        rng: &mut GlobalRandom,
    ) -> Vec<MoveEvent> {
        let done = match order {
            &Order::Build { town, building } => towns::build(state, town, building, tables).map_err(|e| e.to_string()),
            &Order::Hire { town, dwelling, count } => {
                towns::hire(state, town, dwelling, count, tables).map_err(|e| e.to_string())
            }
            &Order::HireOnMap { army, object, count } => {
                objects::hire_from_dwelling(state, army, object, count, tables).map_err(|e| e.to_string())
            }
            &Order::HireHero { town, who } => {
                tavern::hire(state, town, who, tables, rng).map(|_| ()).map_err(|e| e.to_string())
            }
            &Order::Join { garrison, slot, army } => {
                armies::transfer(state, garrison, slot, None, Place::Army(army)).map_err(|e| e.to_string())
            }
            &Order::Enter { army, object } => enter(state, army, object).map_err(|e| e.to_string()),
            &Order::Reinforce { from, to } => {
                // once a day is enough, also if some of them were too tired
                self.refused.insert(order.clone());
                reinforce(state, from, to, tables).map_err(|e| e.to_string())
            }
            &Order::MarchOut { object } => armies::march_out(state, object).map(|_| ()).map_err(|e| e.to_string()),
            Order::Walk { army, path, exit } => match movement::move_army(state, *army, path, &tables.creatures) {
                Ok(events) => {
                    self.exit = *exit;
                    match events.last() {
                        Some(MoveEvent::Entered { object }) => {
                            self.visited.insert((*army, *object));
                        }
                        Some(MoveEvent::Attack { .. }) => {}
                        // now that it sees who is there, it may think of something else
                        Some(MoveEvent::Noticed { .. }) => {}
                        // it came as far as it could
                        _ => {
                            self.tired.insert(*army);
                        }
                    }
                    return events;
                }
                Err(e) => Err(format!("{e:?}")),
            },
        };
        // people have come, or gone from one place to another
        vision::refresh(state, &tables.creatures);
        if let Err(e) = done {
            log::debug!("the computer's order {order:?} is refused: {e}");
            self.refused.insert(order.clone());
            if let Order::Walk { army, .. } = order {
                self.tired.insert(*army);
            }
        }
        Vec::new()
    }

    /// The army sent last visits the object it has come to, as [`visit`] does. If that is a
    /// passage, it takes the exit its way leads to.
    pub fn visit(
        &mut self,
        state: &mut GameState,
        army: ArmyId,
        object: ObjectId,
        tables: &Tables,
        rng: &mut GlobalRandom,
    ) -> Vec<VisitEvent> {
        let mut events = visit(state, army, object, tables, rng);
        if let Some(asked) = events.iter_mut().find(|e| matches!(e, VisitEvent::ExitChoice { .. })) {
            *asked = match self.exit.take() {
                Some(exit) => passages::travel(state, army, object, exit, &tables.creatures),
                None => VisitEvent::Nothing,
            };
        }
        // a passage that doesn't let it through would be tried again and again
        let is_passage = state.object(object).is_some_and(|o| matches!(o.content, Content::Passage { .. }));
        if is_passage && !events.iter().any(|e| matches!(e, VisitEvent::Carried { .. })) {
            self.tired.insert(army);
        }
        events
    }

    /// The army does nothing more today, for when the caller couldn't do what a walk led to.
    pub fn rest(&mut self, army: ArmyId) {
        self.tired.insert(army);
    }

    fn allowed(&self, order: Order) -> Option<Order> {
        (!self.refused.contains(&order)).then_some(order)
    }

    fn town_order(&self, state: &GameState, color: Color, id: ObjectId, town: &Town, tables: &Tables) -> Option<Order> {
        let funds = state.player(color)?.resources;
        let wanted = towns::buildings(town.town_type).map(|b| b.number).filter(|&b| {
            // tomorrow's building is already saved for today
            matches!(towns::can_build(town, b), Ok(()) | Err(TownError::BuiltToday))
        });
        let mut wanted: Vec<(i32, usize)> =
            wanted.map(|b| (building_value(town, b, funds[0]), b)).filter(|&(value, _)| value > 0).collect();
        wanted.sort_by_key(|&(value, b)| (-value, b));
        let cost = |b: usize| tables.buildings.info(town.town_type, b).map(|i| i.cost);
        if !town.built_today {
            let build = wanted.iter().find(|&&(_, b)| cost(b).is_some_and(|c| towns::affordable(&funds, &c, 1) == 1));
            let build = build.and_then(|&(_, building)| self.allowed(Order::Build { town: id, building }));
            if build.is_some() {
                return build;
            }
        }
        // if the gold for the best building comes together soon, creatures wait for it
        let at = state.object(id)?.at;
        let soon = funds[0] + objects::income(state, color)[0] * SAVING_DAYS;
        let saved_for = wanted.iter().filter(|&&(value, _)| value >= WORTH_SAVING).filter_map(|&(_, b)| cost(b));
        let saved = saved_for.filter(|c| c[0] <= soon && (1..7).all(|m| c[m] <= funds[m])).map(|c| c[0]).next();
        let safe = danger_near(state, color, at, 2., tables) == 0.;
        let mut to_spend = funds;
        to_spend[0] -= saved.filter(|_| safe).unwrap_or(0);

        let garrison = state.garrison(id).map(|g| &g.army);
        let heroes: usize = state
            .armies
            .iter()
            .filter(|a| a.owner == Some(color))
            .map(|a| a.army.heroes().filter(|h| !h.dead).count())
            .sum();
        let room = garrison.is_none_or(|g| g.slots.iter().any(Option::is_none));
        let wanted_heroes = HEROES + (funds[0] / GOLD_FOR_MORE_HEROES).clamp(0, 2) as usize;
        if heroes < wanted_heroes && room && tavern::is_open(town).is_ok() {
            let hero = (0..heroes::BASE_CLASSES.len())
                .filter_map(|class| Some((tavern::price(town.town_type, class)?, class)))
                .filter(|&(price, _)| price <= funds[0])
                .flat_map(|(price, class)| [(price, class, true), (price, class, false)])
                .filter(|&(_, class, male)| !tavern::candidates(state, class, male, tables).is_empty())
                .min_by_key(|&(price, class, _)| (price, class));
            if let Some((_, class, male)) = hero {
                let order = self.allowed(Order::HireHero { town: id, who: (class, male, 0) });
                if order.is_some() {
                    return order;
                }
            }
        }

        // the best creatures first
        (0..DWELLINGS).rev().find_map(|dwelling| {
            let creature = towns::resident(town.town_type, dwelling)?;
            let price = towns::hire_price(state, id, creature, tables);
            let count = towns::affordable(&to_spend, &price, towns::available(town, dwelling));
            if count <= 0 || garrison.is_some_and(|g| !has_room(g, creature)) {
                return None;
            }
            self.allowed(Order::Hire { town: id, dwelling, count })
        })
    }

    /// What the garrison of an own object does.
    fn garrison_order(&self, state: &GameState, color: Color, object: &MapObject, tables: &Tables) -> Option<Order> {
        let garrison = state.garrison(object.id).filter(|g| g.owner == Some(color))?;
        let own = strength(&garrison.army, tables);
        let town = matches!(object.content, Content::Town(_));
        let danger = if town { self.threat(state, object.id, tables) } else { danger_near(state, color, object.at, 2., tables) };
        if own <= 0. {
            return None;
        }
        let field = || state.armies.iter().filter(|a| a.owner == Some(color) && a.garrison_of.is_none());
        if let Some(army) = field().find(|a| is_at_door(a, object)) {
            // if they can't beat the enemy together, behind the walls is the better place
            if own + strength(&army.army, tables) < danger * enough_for_rival(state.day) {
                return None;
            }
            return (0..SLOTS).find_map(|slot| {
                let fits = match garrison.army.slots[slot].as_ref()? {
                    Slot::Creatures(s) => has_room(&army.army, s.creature),
                    // the hero has a way of its own to go
                    Slot::Hero(h) => h.dead && army.army.slots.iter().any(Option::is_none),
                };
                fits.then(|| self.allowed(Order::Join { garrison: garrison.id, slot, army: army.id }))?
            });
        }
        // somebody has to hold the place if a rival comes
        if danger > 0. && own < danger * enough_for_rival(state.day) {
            return None;
        }
        // creatures alone go only if no hero can come for them
        let led = has_living_hero(&garrison.army) || !field().any(|a| has_living_hero(&a.army));
        if !led {
            return None;
        }
        // nor does it go out to a stronger one who waits at the door
        let waiting = armies::free_door(state, object).and_then(|at| {
            let outside = MapArmy { at, garrison_of: None, goal: None, ship: None, ..garrison.clone() };
            let zones = Zones::around(state, &outside, &tables.creatures, |_| true);
            state.army(zones.holder(state, at)?)
        });
        if waiting.is_some_and(|e| strength(&e.army, tables) * enough_for_rival(state.day) > own) {
            return None;
        }
        self.allowed(Order::MarchOut { object: object.id })
    }

    /// How strong the strongest rival is who can soon be at this town of ours.
    fn threat(&self, state: &GameState, town: ObjectId, tables: &Tables) -> f64 {
        let here = self.threats.iter().flatten().filter(|t| t.town == town);
        let rivals = here.filter_map(|t| state.army(t.rival)).filter(|a| a.garrison_of.is_none());
        rivals.map(|a| strength(&a.army, tables)).fold(0., f64::max)
    }

    /// Its garrison alone is weaker than who can come: the town needs help.
    fn is_open(&self, state: &GameState, town: ObjectId, tables: &Tables) -> bool {
        garrison_strength(state, town, tables) < self.threat(state, town, tables)
    }

    fn army_order(&self, state: &GameState, color: Color, army: &MapArmy, tables: &Tables) -> Option<Order> {
        let funds = state.player(color)?.resources;
        let at_door = || state.objects.iter().filter(|o| o.owner == Some(color) && is_at_door(army, o));
        for object in at_door() {
            let Some((creature, stock)) = objects::dwelling_stock(&object.content) else { continue };
            let count = towns::affordable(&funds, &towns::hire_price(state, object.id, creature, tables), stock);
            if count > 0 && has_room(&army.army, creature) {
                let order = self.allowed(Order::HireOnMap { army: army.id, object: object.id, count });
                if order.is_some() {
                    return order;
                }
            }
        }
        // a night here brings the dead hero back
        if army.army.heroes().any(|h| h.dead) && at_door().any(|o| matches!(o.content, Content::Town(_))) {
            return None;
        }
        // and a town in danger keeps who can hold it
        for object in at_door().filter(|o| matches!(o.content, Content::Town(_)) && self.is_open(state, o.id, tables)) {
            let danger = self.threat(state, object.id, tables);
            let together = strength(&army.army, tables) + garrison_strength(state, object.id, tables);
            if together < danger * enough_for_rival(state.day) && together * HOLDS_AGAINST >= danger {
                return self.allowed(Order::Enter { army: army.id, object: object.id });
            }
        }
        if let Some(main) = main_army(state, color, tables).filter(|main| main.id != army.id && armies::beside(main.at, army.at)) {
            if !choose_best(&army.army, &main.army, tables).moves.is_empty() {
                let order = self.allowed(Order::Reinforce { from: army.id, to: main.id });
                if order.is_some() {
                    return order;
                }
            }
        }
        let to = self.best_target(state, color, army, tables)?;
        let movement::Way { path, exit } = movement::find_way(state, army.id, to, &tables.creatures)?;
        self.allowed(Order::Walk { army: army.id, path, exit })
    }

    /// Where the army gets the most for its time.
    fn best_target(&self, state: &GameState, color: Color, army: &MapArmy, tables: &Tables) -> Option<Pos> {
        let own = strength(&army.army, tables);
        let distances = Distances::from_army(state, army.id, &tables.creatures)?;
        let (left, day) = (
            movement_left(army, &tables.creatures),
            f64::from(movement::max_movement(army, &tables.creatures).max(1)),
        );
        let score = |value: f64, guards: f64, from_rival: bool, distance: i32, at: Pos| {
            let enough = if from_rival { enough_for_rival(state.day) } else { SURE_TO_WIN };
            if guards * enough > own {
                return None;
            }
            // the weaker the enemy, the less of us he takes with him
            let losses = if own > 0. { guards * guards / own * GOLD_PER_EXPERIENCE * 0.3 } else { 0. };
            let days = f64::from((distance - left).max(0)) / day;
            let mut score = (value - losses) / (1. + 2. * days + 0.3 * f64::from(distance) / day);
            if danger_near(state, color, at, 1., tables) > own * 1.3 {
                score *= 0.1;
            }
            (score > 0.).then_some((score, at))
        };
        let objects = state.objects.iter().filter(|o| {
            !o.doors.is_empty() && !self.visited.contains(&(army.id, o.id))
        });
        // what lies behind an enemy makes it worth beating
        let mut behind: HashMap<ArmyId, f64> = HashMap::new();
        // Guards grow as fast as we do. Those who stand between us and a rival's town are in the
        // way of the victory, so they are treated as the rival himself.
        let mut before_rival: HashSet<ArmyId> = HashSet::new();
        let places = objects.filter_map(|o| {
            let mut value = object_value(state, color, army, o, tables);
            if o.owner == Some(color) && matches!(o.content, Content::Town(_)) && self.is_open(state, o.id, tables) && !is_at_door(army, o) {
                // if it is a match for the enemy in the field, it goes for him instead
                let danger = self.threat(state, o.id, tables);
                let together = own + garrison_strength(state, o.id, tables);
                if (danger..danger * enough_for_rival(state.day)).contains(&together) {
                    value += TOWN_VALUE;
                }
            }
            if value <= 0. {
                return None;
            }
            if distances.to_object(state, o).is_none() {
                for (guard, distance) in distances.guards_before(state, o) {
                    let value = value / (1. + 2. * f64::from((distance - left).max(0)) / day);
                    let best = behind.entry(guard).or_default();
                    *best = best.max(value);
                    if o.owner.is_some_and(|owner| owner != color) && matches!(o.content, Content::Town(_)) {
                        before_rival.insert(guard);
                    }
                }
                return None;
            }
            let guards = hostile_garrison(state, o.id, Some(color)).and_then(|id| state.army(id));
            let guards = guards.map_or(0., |g| strength(&g.army, tables));
            let distance = distances.to_object(state, o)?;
            let town = matches!(o.content, Content::Town(_)) && o.owner.is_some();
            // troops of a rival are worth their price, in a town as in the field: otherwise the
            // greatest garrisons would cost more than any town is worth
            let value = if town { value + guards * GOLD_PER_EXPERIENCE } else { value };
            let more = if town { 1. + REINFORCED * f64::from((distance - left).max(0)) / day } else { 1. };
            score(value, guards * more, o.owner.is_some(), distance, o.doors[0].inside)
        });
        let places: Vec<(f64, Pos)> = places.collect();
        let enemies = state.armies.iter().filter(|a| {
            a.garrison_of.is_none() && hostile(state, Some(color), a.owner)
        });
        let enemies = enemies.filter_map(|a| {
            let guards = strength(&a.army, tables);
            // experience for our heroes, and a rival's army is worth its price
            let experience = if has_living_hero(&army.army) { guards } else { guards * 0.2 };
            let value = if a.owner.is_some() { 3000. + guards * GOLD_PER_EXPERIENCE } else { experience };
            let threatens = self.threats.iter().flatten().any(|t| t.rival == a.id && self.is_open(state, t.town, tables));
            let value = if threatens { value + TOWN_VALUE } else { value };
            let value = value + behind.get(&a.id).copied().unwrap_or(0.);
            score(value, guards, a.owner.is_some() || before_rival.contains(&a.id), distances.to_army(state, a.at)?, a.at)
        });
        // a strong rival has to be beaten by one army, not by several one after another
        let main = main_army(state, color, tables).filter(|main| main.id != army.id).and_then(|main| {
            let gain = choose_best(&army.army, &main.army, tables).gain;
            if gain < strength(&main.army, tables) * WORTH_GATHERING {
                return None;
            }
            let (distance, beside) = distances.beside(main.at).filter(|&(distance, _)| distance > 0)?;
            score(gain * GOLD_PER_EXPERIENCE, 0., false, distance, beside)
        });
        // the first of equals: the same state always gives the same order
        let best = places.into_iter().chain(enemies).chain(main).reduce(|best, next| if next.0 > best.0 { next } else { best });
        best.map(|(_, at)| at)
    }
}

/// The army that the others bring their troops to: the strongest one in the field with a hero.
/// Only if a rival has an army or a garrison that it can't beat as it is.
fn main_army<'a>(state: &'a GameState, color: Color, tables: &Tables) -> Option<&'a MapArmy> {
    let rivals = state.armies.iter().filter(|a| a.owner.is_some() && hostile(state, Some(color), a.owner));
    let strongest = rivals.map(|a| strength(&a.army, tables)).fold(0., f64::max);
    let led = state.armies.iter().filter(|a| a.owner == Some(color) && a.garrison_of.is_none() && has_living_hero(&a.army));
    let led = led.map(|a| (strength(&a.army, tables), a));
    // the first of equals
    let (own, main) = led.reduce(|best, next| if next.0 > best.0 { next } else { best })?;
    (own < strongest * SURE_TO_WIN).then_some(main)
}

/// Who should go from one army over to another.
#[derive(Debug, Default, PartialEq)]
struct Choice {
    /// From which slot into which. If others stand there, they change places.
    moves: Vec<(usize, usize)>,
    /// How much stronger the other army becomes.
    gain: f64,
}

/// The creatures of `from` that make the army `to` stronger: they join their own kind, take an
/// empty slot, or the place of a weaker stack.
fn choose_best(from: &Army, to: &Army, tables: &Tables) -> Choice {
    let mut coming: Vec<(f64, usize, Stack)> = Vec::new();
    for (slot, member) in from.slots.iter().enumerate() {
        if let Some(Slot::Creatures(stack)) = member {
            coming.push((creatures_worth(stack, tables), slot, *stack));
        }
    }
    coming.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut there = to.slots.clone();
    let mut choice = Choice::default();
    for (value, slot, stack) in coming {
        let same_kind = there.iter().position(|s| matches!(s, Some(Slot::Creatures(other)) if other.creature == stack.creature));
        if let Some(Some(Slot::Creatures(other))) = same_kind.map(|place| &mut there[place]) {
            other.count += stack.count;
        }
        let place = same_kind.or_else(|| there.iter().position(Option::is_none));
        if let Some(place) = place {
            if same_kind.is_none() {
                there[place] = Some(Slot::Creatures(stack));
            }
            choice.moves.push((slot, place));
            choice.gain += value;
            continue;
        }
        // heroes are never sent away
        let stacks = there.iter().enumerate().filter_map(|(place, s)| match s {
            Some(Slot::Creatures(other)) => Some((creatures_worth(other, tables), place)),
            _ => None,
        });
        if let Some((weakest, place)) = stacks.min_by(|a, b| a.0.total_cmp(&b.0)).filter(|&(weakest, _)| weakest < value) {
            there[place] = Some(Slot::Creatures(stack));
            choice.moves.push((slot, place));
            choice.gain += value - weakest;
        }
    }
    choice
}

/// The best of an army go over to another one. Those who are too tired stay.
fn reinforce(state: &mut GameState, from: ArmyId, to: ArmyId, tables: &Tables) -> Result<(), armies::TransferError> {
    let missing = armies::TransferError::NotYours;
    let (Some(source), Some(target)) = (state.army(from), state.army(to)) else { return Err(missing) };
    let moves = choose_best(&source.army, &target.army, tables).moves;
    let mut exchange = Exchange::between(state, Row::Tile(source.at), Row::Tile(target.at))?;
    for (slot, place) in moves {
        match exchange.move_member(state, (0, slot), (1, place), None) {
            Ok(()) | Err(armies::TransferError::Tired) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn garrison_strength(state: &GameState, object: ObjectId, tables: &Tables) -> f64 {
    state.garrison(object).map_or(0., |g| strength(&g.army, tables))
}

/// The army at the door goes into the object.
fn enter(state: &mut GameState, army: ArmyId, object: ObjectId) -> Result<(), armies::TransferError> {
    let at = state.army(army).ok_or(armies::TransferError::NoSuchMember)?.at;
    Exchange::between(state, Row::Tile(at), Row::Garrison(object))?.move_all(state, 0)?;
    Ok(())
}

/// Which armies of rivals can soon be at which towns of `color`.
fn threats(state: &GameState, color: Color, tables: &Tables) -> Vec<Threat> {
    let mut threats = Vec::new();
    let rivals = state.armies.iter().filter(|a| a.owner.is_some() && a.garrison_of.is_none() && hostile(state, Some(color), a.owner));
    for rival in rivals {
        let reach = f64::from(movement::max_movement(rival, &tables.creatures)) * THREAT_DAYS;
        let towns = state.objects.iter().filter(|o| o.owner == Some(color) && matches!(o.content, Content::Town(_)));
        let near = movement::past_zones(state, rival.id, towns, &tables.creatures);
        threats.extend(near.into_iter().filter(|&(_, far)| f64::from(far) <= reach).map(|(town, _)| Threat { town, rival: rival.id }));
    }
    threats
}

/// How strong the strongest army of a rival is that can come here in so many days, as the
/// crow flies; 0 without one.
fn danger_near(state: &GameState, color: Color, at: Pos, days: f64, tables: &Tables) -> f64 {
    let near = |a: &&MapArmy| {
        let tiles = (a.at.row - at.row).abs().max((a.at.col - at.col).abs());
        a.owner.is_some()
            && a.garrison_of.is_none()
            && a.at.level == at.level
            && hostile(state, Some(color), a.owner)
            && f64::from(tiles * 100) <= f64::from(movement::max_movement(a, &tables.creatures)) * days
    };
    state.armies.iter().filter(near).map(|a| strength(&a.army, tables)).fold(0., f64::max)
}

/// How much a town needs a building; 0: not at all.
fn building_value(town: &Town, number: usize, gold: i32) -> i32 {
    match number {
        b if b <= building::CITY_HALL => 100,
        // the better creatures first
        b if is_dwelling(b) => 60 + (b - building::DWELLING) as i32,
        b if opens_the_way(town, b) => WORTH_SAVING,
        building::TAVERN => 40,
        // it doesn't sail yet
        ships::SHIPYARD => 0,
        // for the rest there has to be gold to spare
        _ if gold > 20_000 => 10,
        _ => 0,
    }
}

fn is_dwelling(number: usize) -> bool {
    (building::DWELLING..building::DWELLING + DWELLINGS).contains(&number)
}

/// Whether a hall or a dwelling that isn't there yet needs this building, or needs another
/// one that needs it.
fn opens_the_way(town: &Town, number: usize) -> bool {
    towns::buildings(town.town_type).any(|b| {
        !town.built.contains(b.number)
            && !b.excludes.is_some_and(|other| town.built.contains(other))
            && b.needs.iter().any(|any| any.contains(&number))
            && (b.number <= building::CITY_HALL || is_dwelling(b.number) || opens_the_way(town, b.number))
    })
}

/// What an object is worth to this army of `color`, in gold.
fn object_value(state: &GameState, color: Color, army: &MapArmy, object: &MapObject, tables: &Tables) -> f64 {
    let hero = has_living_hero(&army.army);
    let materials = |material: usize, amount: i32| {
        MATERIAL_VALUE.get(material).map_or(0., |value| value * f64::from(amount))
    };
    let artifact = |id: usize| tables.artifacts.get(id).and_then(|a| ARTIFACT_VALUE.get(a.level)).copied().unwrap_or(0.);
    let own = object.owner == Some(color);
    let friend = object.owner.is_some() && !hostile(state, Some(color), object.owner);
    let gold = state.player(color).map_or(0, |p| p.resources[0]);
    match &object.content {
        // passages count by what is behind them: the distances lead through
        // the computer doesn't sail yet
        Content::Plain | Content::Passage { .. } | Content::Shipyard | Content::Lighthouse => 0.,
        Content::Town(_) if own => {
            let waiting = state.garrison(object.id).map_or(0., |g| strength(&g.army, tables));
            let waiting = if waiting < strength(&army.army, tables) * WORTH_TURNING_BACK { 0. } else { waiting };
            let dead = army.army.heroes().filter(|h| h.dead).count() as f64;
            // with nothing better to do, home is a good place
            let home = if is_at_door(army, object) { 0. } else { 1. + waiting * GOLD_PER_EXPERIENCE };
            home + dead * 5000.
        }
        Content::Dwelling { creature, .. } if own => {
            let stock = objects::dwelling_stock(&object.content).map_or(0, |(_, n)| n);
            let count = towns::affordable(
                &state.player(color).map_or([0; 7], |p| p.resources),
                &towns::hire_price(state, object.id, *creature, tables),
                stock,
            );
            if has_room(&army.army, *creature) && !is_at_door(army, object) {
                f64::from(count * tables.creatures.get(*creature).map_or(0, |c| c.experience)) * GOLD_PER_EXPERIENCE
            } else {
                0.
            }
        }
        Content::Town(_) | Content::Dwelling { .. } | Content::Mine { .. } | Content::Weekly { .. } if own || friend => 0.,
        Content::Town(_) => TOWN_VALUE,
        Content::Dwelling { .. } => 3000.,
        // a week of its work
        Content::Mine { material } => materials(*material, objects::MINE_PRODUCTION[*material] * 7),
        Content::Weekly { amount, material, .. } if hero => materials(*material, *amount) * 2.,
        Content::Pile { material, amount } => materials(*material, *amount),
        Content::Campfire { gold, material, amount } => f64::from(*gold) + materials(*material, *amount),
        Content::Chest { gold } => f64::from(*gold),
        Content::Artifact { artifact: id } if hero => artifact(*id),
        Content::SeaFind(SeaFind::Flotsam { gold, wood }) => f64::from(*gold) + materials(1, *wood),
        Content::SeaFind(SeaFind::GoldChest { gold }) => f64::from(*gold),
        Content::SeaFind(SeaFind::ArtifactChest { artifact: id } | SeaFind::Survivor { artifact: id }) if hero => artifact(*id),
        Content::Wagon { .. } if hero => 1000.,
        Content::Gem(_) if hero => 3000.,
        Content::School { .. } if gold < teachers::SCHOOL_FEE * 2 => 0.,
        Content::Teacher { .. } | Content::Shrine { .. } | Content::School { .. } => {
            if teachers::pupils(state, army.id, object.id, tables).is_empty() { 0. } else { 2500. }
        }
        Content::Bonus(source) => {
            let takers = bonuses::takers(&army.army, *source, &tables.creatures);
            let helped: f64 = takers.iter().filter_map(|&slot| army.army.slots[slot].as_ref()).map(|m| worth(m, tables)).sum();
            // a few recruits who have joined since don't make the whole army come again
            if helped < strength(&army.army, tables) / 2. {
                return 0.;
            }
            let has_from_here = || army.army.bonuses.iter().any(|b| b.has_from(*source));
            match bonuses::gives(*source) {
                // The game's own computer reckons so: a point of luck is a fortieth of the army
                // that gets it (`1192d0`), a point of morale 0.007 of it (`1193f0`).
                Gives::UntilBattle(gifts) => {
                    let part = |&(boost, amount): &(Boost, i32)| {
                        f64::from(amount) * if boost == Boost::Luck { LUCK_POINT } else { MORALE_POINT }
                    };
                    helped * GOLD_PER_EXPERIENCE * gifts.iter().map(part).sum::<f64>()
                }
                Gives::LuckOrMorale => helped * GOLD_PER_EXPERIENCE * (LUCK_POINT + MORALE_POINT) / 2.,
                // Ours. An army that still has it needn't come again, and one with nothing to
                // do would stand at a watering hole every morning.
                Gives::Movement { days, .. } if days < 7 || has_from_here() => 0.,
                Gives::Movement { amount, days } => f64::from(amount) * f64::from(days) * MOVEMENT_VALUE,
                Gives::NativeLand { .. } => if has_from_here() { 0. } else { HORSES_VALUE },
                // most get a point, some two
                Gives::Faith { .. } => helped * GOLD_PER_EXPERIENCE * MORALE_POINT * 1.5,
            }
        }
        Content::Academy(academy) => {
            let fee = academies::fee(academy.kind);
            // as with the other schools, some gold has to be left for the troops
            let wanted = gold >= fee * 2 && living_heroes(&army.army).any(|(_, hero)| best_lesson(hero, object.id, academy, tables).is_some());
            if wanted { 2500. } else { 0. }
        }
        Content::KnowledgeTree { wants_gems } => {
            if can_feed_tree(state, color, *wants_gems) && !academies::pupils(state, army.id, object.id).is_empty() { LEVEL_VALUE } else { 0. }
        }
        Content::ManaWell { percent } => living_heroes(&army.army).map(|(_, hero)| mana_value(hero, mana::from_well(hero, *percent))).sum(),
        Content::ManaVortex { days_left: 0 } => living_heroes(&army.army).map(|(_, hero)| mana_value(hero, mana::from_vortex(hero))).fold(0., f64::max),
        Content::HeroFountain { spells } => {
            let drinkers = bonuses::drinkers(&army.army, spells);
            let helped = drinkers.iter().filter_map(|&slot| army.army.slots[slot].as_ref()).map(|m| worth(m, tables));
            helped.sum::<f64>() * GOLD_PER_EXPERIENCE * HERO_SPELL
        }
        Content::Bank(bank) => {
            let treasure: f64 = (0..).zip(bank.materials).map(|(material, amount)| materials(material, amount)).sum();
            treasure + if hero { bank.artifacts.iter().map(|&a| artifact(a)).sum() } else { 0. }
        }
        // the rest is for heroes, and a message in a bottle is for people
        _ => 0.,
    }
}

fn living_heroes(army: &Army) -> impl Iterator<Item = (usize, &Hero)> {
    army.slots.iter().enumerate().filter_map(|(slot, member)| match member {
        Some(Slot::Hero(hero)) if !hero.dead => Some((slot, hero)),
        _ => None,
    })
}

/// The lesson that suits a hero best, by what its class is offered most often when it gains a
/// level. `None`: there is nothing for it here. A skill that its class never gets would only
/// take the room of a better one.
fn best_lesson(hero: &Hero, place: ObjectId, academy: &Academy, tables: &Tables) -> Option<usize> {
    let lessons = academies::lessons(hero, place, academy).into_iter().enumerate();
    let suits = lessons.filter(|(_, lesson)| lesson.open.is_ok());
    let suits = suits.map(|(i, lesson)| (tables.skills.weight(hero.current_class(), lesson.skill.skill), i));
    // the first of equals
    suits.filter(|&(weight, _)| weight > 0).max_by_key(|&(weight, i)| (weight, Reverse(i))).map(|(_, i)| i)
}

/// A player can pay for a level from a tree of knowledge and has as much left.
fn can_feed_tree(state: &GameState, color: Color, wants_gems: bool) -> bool {
    let has = state.player(color).map_or([0; 7], |p| p.resources);
    towns::affordable(&has, &academies::tree_price(wants_gems), 2) == 2
}

/// What so many spell points are worth to a hero. For a few of them it doesn't turn aside: they
/// come back overnight, and it would stand at the well every morning.
fn mana_value(hero: &Hero, points: i32) -> f64 {
    if points * 3 < magic::most_points(hero).max(1) { 0. } else { f64::from(points) * SPELL_POINT_VALUE }
}

/// Visit an object as [`objects::visit`] does, and answer what it asks, except where to go
/// through a passage: only [`MapAi::visit`] knows that.
pub fn visit(
    state: &mut GameState,
    army: ArmyId,
    object: ObjectId,
    tables: &Tables,
    rng: &mut GlobalRandom,
) -> Vec<VisitEvent> {
    // the best hero gets the good things
    let best = |state: &GameState, slots: &[usize]| {
        let level = |slot: &usize| match state.army(army).map(|a| &a.army.slots[*slot]) {
            Some(Some(Slot::Hero(h))) if !h.dead => Some(h.level),
            _ => None,
        };
        slots.iter().copied().filter(|s| level(s).is_some()).max_by_key(|s| level(s))
    };
    let mut events = Vec::new();
    for event in objects::visit(state, army, object, tables, rng) {
        match event {
            VisitEvent::ChestChoice { object, .. } => {
                let color = state.army(army).and_then(|a| a.owner);
                let gold = color.and_then(|c| state.player(c)).map_or(0, |p| p.resources[0]);
                events.extend(objects::open_chest(state, army, object, gold > 5000));
            }
            VisitEvent::GemChoice { object, .. } => {
                if let Some(slot) = best(state, &std::array::from_fn::<_, SLOTS, _>(|slot| slot)) {
                    events.extend(objects::use_gem(state, army, object, slot));
                }
            }
            VisitEvent::AltarChoice { object } => {
                if let Some(hero_slot) = best(state, &teachers::pupils(state, army, object, tables)) {
                    if let Ok(skill) = teachers::use_altar(state, army, object, hero_slot, rng) {
                        events.push(VisitEvent::SkillLearned { hero_slot, skill });
                    }
                }
            }
            VisitEvent::SchoolChoice { object } => {
                for hero_slot in teachers::pupils(state, army, object, tables) {
                    // without the gold they go on as they are
                    if let Ok(skill) = teachers::attend_school(state, army, object, hero_slot, tables, rng) {
                        events.push(VisitEvent::SkillLearned { hero_slot, skill });
                    }
                }
            }
            VisitEvent::AcademyChoice { object } => {
                for hero_slot in academies::pupils(state, army, object) {
                    // a university has several lessons for the same hero
                    while let Some(lesson) = lesson_to_take(state, army, object, hero_slot, tables) {
                        let Ok(skill) = academies::take_lesson(state, army, object, hero_slot, lesson, rng) else { break };
                        events.push(VisitEvent::SkillLearned { hero_slot, skill });
                    }
                }
            }
            VisitEvent::TreeChoice { object } => {
                for hero_slot in academies::pupils(state, army, object) {
                    let color = state.army(army).and_then(|a| a.owner);
                    let Some(Content::KnowledgeTree { wants_gems }) = state.object(object).map(|o| &o.content) else { break };
                    if !color.is_some_and(|color| can_feed_tree(state, color, *wants_gems)) {
                        break;
                    }
                    if let Err(e) = academies::use_tree(state, army, object, hero_slot) {
                        log::error!("BUG: a tree of knowledge refuses a hero it has chosen: {e}");
                    }
                }
            }
            VisitEvent::VortexChoice { object } => {
                let gain = |hero: &Hero| mana::from_vortex(hero);
                let thirsty = state.army(army).and_then(|a| living_heroes(&a.army).max_by_key(|&(slot, hero)| (gain(hero), Reverse(slot))));
                if let Some(slot) = thirsty.map(|(slot, _)| slot) {
                    mana::use_vortex(state, army, object, slot);
                }
            }
            other => events.push(other),
        }
    }
    events
}

/// The lesson that the hero in a slot takes next, if its player still has gold for other things.
fn lesson_to_take(state: &GameState, army: ArmyId, object: ObjectId, slot: usize, tables: &Tables) -> Option<usize> {
    let Content::Academy(academy) = &state.object(object)?.content else { return None };
    let army = state.army(army)?;
    let gold = state.player(army.owner?)?.resources[0];
    let Some(Slot::Hero(hero)) = &army.army.slots[slot] else { return None };
    if gold < academies::fee(academy.kind) * 2 { None } else { best_lesson(hero, object, academy, tables) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::CreatureStats;
    use h4_state::army::BonusSource;
    use h4_state::map::{AdventureMap, Door};
    use h4_state::Player;

    fn at(row: i32, col: i32) -> Pos {
        Pos { level: 0, row, col }
    }

    /// Every creature alike: worth 10 experience and 10 gold.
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
            experience: 10,
        };
        Tables { creatures: vec![creature; 74], creature_costs: vec![[10, 0, 0, 0, 0, 0, 0]; 74], ..Tables::default() }
    }

    fn game() -> GameState {
        let player = |color| Player {
            color,
            team: color,
            human: false,
            resources: [1000, 0, 0, 0, 0, 0, 0],
            gold_fraction: 0,
            alive: true,
        };
        GameState::new(AdventureMap::new(24, 1), vec![player(0), player(1)])
    }

    /// A one-tile object, entered from the tile below it.
    fn put(g: &mut GameState, pos: Pos, owner: Option<Color>, content: Content) -> ObjectId {
        g.add_object(MapObject {
            id: ObjectId(0),
            model: String::new(),
            type_name: String::new(),
            at: pos,
            size: (1, 1),
            owner,
            map_index: None,
            blocks: vec![pos],
            doors: vec![Door { outside: at(pos.row + 1, pos.col), inside: pos }],
            sworn: false,
            content,
        })
    }

    fn army(g: &mut GameState, owner: Option<Color>, pos: Pos, count: i32) -> ArmyId {
        let id = g.add_army(owner, pos, Army::of(&[Stack { creature: 0, count }]));
        movement::refresh_movement(g.army_mut(id).unwrap(), &tables().creatures);
        id
    }

    /// Where the first walk ordered leads to.
    fn goal(g: &GameState) -> Option<Pos> {
        match MapAi::new().next(g, &tables()) {
            Some(Order::Walk { path, .. }) => path.last().copied(),
            other => {
                assert_eq!(other, None);
                None
            }
        }
    }

    #[test]
    fn goes_for_what_is_near_and_beatable() {
        let mut g = game();
        army(&mut g, Some(0), at(12, 12), 50);
        assert_eq!(goal(&g), None, "nothing to do on an empty map");
        put(&mut g, at(12, 20), None, Content::Mine { material: 0 });
        let near = put(&mut g, at(12, 9), None, Content::Mine { material: 0 });
        assert_eq!(goal(&g), Some(at(12, 9)));
        // guards it can't beat for sure
        g.add_garrison(near, Army::of(&[Stack { creature: 0, count: 45 }]));
        assert_eq!(goal(&g), Some(at(12, 20)));
    }

    #[test]
    fn a_mine_of_its_own_needs_no_visit() {
        let mut g = game();
        army(&mut g, Some(0), at(12, 12), 50);
        put(&mut g, at(12, 9), Some(0), Content::Mine { material: 0 });
        assert_eq!(goal(&g), None);
    }

    #[test]
    fn a_strong_rival_keeps_it_away() {
        let mut g = game();
        army(&mut g, Some(0), at(12, 4), 50);
        put(&mut g, at(12, 10), None, Content::Pile { material: 0, amount: 1000 });
        put(&mut g, at(4, 1), None, Content::Pile { material: 0, amount: 500 });
        assert_eq!(goal(&g), Some(at(12, 10)), "the better pile");
        army(&mut g, Some(1), at(12, 23), 200);
        assert_eq!(goal(&g), Some(at(4, 1)), "the safer pile");
    }

    #[test]
    fn garrisons_join_or_march_out() {
        let mut g = game();
        let tables = tables();
        let mine = put(&mut g, at(12, 9), Some(0), Content::Mine { material: 0 });
        let garrison = g.add_garrison(mine, Army::of(&[Stack { creature: 0, count: 30 }])).unwrap();
        assert_eq!(MapAi::new().next(&g, &tables), Some(Order::MarchOut { object: mine }));
        // a rival too strong for it is near: it stays inside
        let rival = army(&mut g, Some(1), at(12, 16), 100);
        assert_eq!(MapAi::new().next(&g, &tables), None);
        g.remove_army(rival);
        let field = army(&mut g, Some(0), at(13, 9), 10);
        let mut ai = MapAi::new();
        let order = ai.next(&g, &tables).unwrap();
        assert_eq!(order, Order::Join { garrison, slot: 0, army: field });
        ai.carry_out(&order, &mut g, &tables, &mut GlobalRandom::new(1));
        assert_eq!(g.army(field).unwrap().army.stacks().next().unwrap().count, 40);
        assert_eq!(ai.next(&g, &tables), None);
    }

    fn town(g: &mut GameState, pos: Pos, owner: Color) -> ObjectId {
        let town = Town {
            name: String::new(),
            town_type: 0,
            built: Default::default(),
            forbidden: Default::default(),
            built_today: true,
            days_to_hero: 0,
            days_to_vortex: 0,
            population: [0; DWELLINGS],
            guild: Vec::new(),
        };
        put(g, pos, Some(owner), Content::Town(town))
    }

    /// Everybody of an army goes where it is told, until the computer has no more orders.
    fn play_turn(g: &mut GameState) -> Vec<Order> {
        let (tables, mut ai, mut rng) = (tables(), MapAi::new(), GlobalRandom::new(1));
        let mut orders = Vec::new();
        while let Some(order) = ai.next(g, &tables) {
            ai.carry_out(&order, g, &tables, &mut rng);
            orders.push(order);
        }
        orders
    }

    #[test]
    fn a_town_in_danger_keeps_its_army() {
        let mut g = game();
        let home = town(&mut g, at(12, 4), 0);
        let id = army(&mut g, Some(0), at(13, 4), 100);
        put(&mut g, at(3, 3), None, Content::Pile { material: 0, amount: 500 });
        assert_eq!(goal(&g), Some(at(3, 3)), "no danger: it goes for the gold");
        // as strong as the army, and near enough to come tomorrow
        let rival = army(&mut g, Some(1), at(13, 20), 100);
        assert_eq!(play_turn(&mut g), [Order::Enter { army: id, object: home }]);
        assert_eq!(strength(&g.garrison(home).unwrap().army, &tables()), 1000.);
        assert_eq!(play_turn(&mut g), [], "and there it stays");
        g.remove_army(rival);
        assert_eq!(MapAi::new().next(&g, &tables()), Some(Order::MarchOut { object: home }));
    }

    #[test]
    fn an_army_comes_home_in_time() {
        let mut g = game();
        let home = town(&mut g, at(12, 4), 0);
        let id = army(&mut g, Some(0), at(4, 12), 100);
        put(&mut g, at(3, 14), None, Content::Pile { material: 0, amount: 500 });
        assert_eq!(goal(&g), Some(at(3, 14)));
        army(&mut g, Some(1), at(20, 20), 100);
        assert_eq!(goal(&g), Some(at(12, 4)));
        assert_eq!(play_turn(&mut g).last(), Some(&Order::Enter { army: id, object: home }));
    }

    #[test]
    fn a_refused_order_is_not_given_again() {
        let mut g = game();
        let tables = tables();
        let mine = put(&mut g, at(12, 9), Some(0), Content::Mine { material: 0 });
        g.add_garrison(mine, Army::of(&[Stack { creature: 0, count: 30 }]));
        // somebody's army stands in front of the door
        army(&mut g, None, at(13, 9), 500);
        let mut ai = MapAi::new();
        let order = ai.next(&g, &tables).unwrap();
        assert_eq!(order, Order::MarchOut { object: mine });
        assert!(ai.carry_out(&order, &mut g, &tables, &mut GlobalRandom::new(1)).is_empty());
        assert_eq!(ai.next(&g, &tables), None);
    }

    #[test]
    fn answers_a_chest_by_its_purse() {
        let tables = tables();
        for (gold, learns) in [(100, false), (50_000, true)] {
            let mut g = game();
            g.players[0].resources[0] = gold;
            let mut led = Army::default();
            led.slots[0] = Some(Slot::Hero(Hero::new(0, true)));
            let id = g.add_army(Some(0), at(13, 9), led);
            let chest = put(&mut g, at(12, 9), None, Content::Chest { gold: 1000 });
            visit(&mut g, id, chest, &tables, &mut GlobalRandom::new(1));
            assert!(g.object(chest).is_none(), "it is opened");
            assert_eq!(g.players[0].resources[0] == gold, learns);
        }
    }

    /// Places that give a bonus are worth a visit only to who has something to gain there.
    #[test]
    fn drinks_from_a_fountain_once() {
        let mut g = game();
        let tables = tables();
        let id = army(&mut g, Some(0), at(12, 12), 50);
        // for heroes, and there are none; and for a day, which isn't worth the way
        put(&mut g, at(12, 14), None, Content::HeroFountain { spells: vec![1] });
        put(&mut g, at(14, 14), None, Content::Bonus(BonusSource::WateringHole));
        assert_eq!(goal(&g), None);
        for (pos, source) in [(at(12, 9), BonusSource::FountainOfFortune), (at(9, 12), BonusSource::Stables)] {
            let object = put(&mut g, pos, None, Content::Bonus(source));
            assert_eq!(goal(&g), Some(pos));
            visit(&mut g, id, object, &tables, &mut GlobalRandom::new(1));
            assert_eq!(goal(&g), None, "nothing more there");
        }
    }

    /// Most of the army has drunk already: a few who joined later don't bring all of it back.
    #[test]
    fn recruits_do_not_send_an_army_back_to_a_fountain() {
        let mut g = game();
        let id = army(&mut g, Some(0), at(12, 12), 50);
        let fountain = put(&mut g, at(12, 9), None, Content::Bonus(BonusSource::FountainOfFortune));
        visit(&mut g, id, fountain, &tables(), &mut GlobalRandom::new(1));
        g.army_mut(id).unwrap().army.slots[1] = Some(Slot::Creatures(Stack { creature: 1, count: 20 }));
        assert_eq!(goal(&g), None);
        g.army_mut(id).unwrap().army.slots[1] = Some(Slot::Creatures(Stack { creature: 1, count: 80 }));
        assert_eq!(goal(&g), Some(at(12, 9)), "now most of them have something to gain");
    }

    #[test]
    fn the_best_creatures_go_over() {
        let mut tables = tables();
        tables.creatures[1].experience = 100;
        let stack = |creature, count| Slot::Creatures(Stack { creature, count });
        let mut main = Army::default();
        // six kinds of ten creatures each, and a hero: no room
        for (slot, creature) in (2..8).enumerate() {
            main.slots[slot] = Some(stack(creature, 10 + slot as i32));
        }
        main.slots[6] = Some(Slot::Hero(Hero::new(0, true)));
        let mut helper = Army::default();
        helper.slots[0] = Some(stack(9, 5));
        helper.slots[1] = Some(stack(1, 20));
        helper.slots[2] = Some(stack(7, 30));
        let choice = choose_best(&helper, &main, &tables);
        // the strong ones take the place of the weakest stack, the same kind joins, and five weak
        // ones are of no use
        assert_eq!(choice, Choice { moves: vec![(1, 0), (2, 5)], gain: 2000. - 100. + 300. });
    }

    #[test]
    fn troops_come_together_against_a_strong_rival() {
        let mut g = game();
        let mut led = Army::of(&[Stack { creature: 0, count: 100 }]);
        led.slots[1] = Some(Slot::Hero(Hero::new(0, true)));
        let main = g.add_army(Some(0), at(4, 4), led);
        movement::refresh_movement(g.army_mut(main).unwrap(), &tables().creatures);
        let helper = army(&mut g, Some(0), at(4, 14), 60);
        assert_eq!(play_turn(&mut g), [], "nobody to fight");
        let far = town(&mut g, at(20, 22), 1);
        let garrison = g.add_garrison(far, Army::of(&[Stack { creature: 0, count: 90 }])).unwrap();
        g.army_mut(garrison).unwrap().owner = Some(1);
        let orders = play_turn(&mut g);
        assert!(matches!(&orders[..], [Order::Walk { army, .. }] if *army == helper), "{orders:?}");
        movement::refresh_movement(g.army_mut(helper).unwrap(), &tables().creatures);
        let orders = play_turn(&mut g);
        assert!(orders.contains(&Order::Reinforce { from: helper, to: main }), "{orders:?}");
        assert!(g.army(helper).is_none(), "all have gone over");
        assert_eq!(g.army(main).unwrap().army.stacks().next().unwrap().count, 160);
    }

    #[test]
    fn a_stalemate_ends() {
        let mut g = game();
        army(&mut g, Some(0), at(12, 12), 110);
        let rival = army(&mut g, Some(1), at(12, 16), 100);
        assert_eq!(goal(&g), None, "not sure to win");
        g.day = 29;
        assert_eq!(goal(&g), None, "four weeks are no stalemate yet");
        g.day = 70;
        assert_eq!(goal(&g), Some(at(12, 16)));
        // nobody hurries against an army that belongs to nobody and bars no way to a rival
        g.army_mut(rival).unwrap().owner = None;
        assert_eq!(goal(&g), None);
    }

    #[test]
    fn distances_agree_with_paths() {
        let mut g = game();
        let id = army(&mut g, Some(0), at(12, 12), 50);
        let mine = put(&mut g, at(5, 5), None, Content::Mine { material: 0 });
        let tables = tables();
        let distances = Distances::from_army(&g, id, &tables.creatures).unwrap();
        // 5 diagonal steps, 1 or 2 straight ones around the corner, and into the door from below
        let path = movement::find_path(&g, id, at(5, 5), &tables.creatures).unwrap();
        let mut from = at(12, 12);
        let mut cost = 0;
        for to in path {
            cost += if from.row != to.row && from.col != to.col { 150 } else { 100 };
            from = to;
        }
        assert_eq!(distances.to_object(&g, g.object(mine).unwrap()), Some(cost));
    }
}
