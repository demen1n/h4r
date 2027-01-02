//! Rules of Heroes of Might and Magic IV, separate from graphics and input.
//!
//! Nothing here draws or reads the mouse: functions take the state they need and return
//! results (plus a log of what happened), so they can be checked by tests and compared
//! with the original game. Randomness is always passed in explicitly.
//!
//! - [`random`]: the game's two random number generators, bit-exact.
//! - [`damage`]: damage of one stack hitting another.
//! - [`battle`]: the rules of a battle; [`battle::state`] is the owned battle model
//!   with field occupancy, explicit deployment/turn order, JSON snapshots and an event log.
//! - [`map_battle`]: two armies of the map fighting, from the attack to the result.
//! - [`artifacts`]: artifact numbering, models and random picks.
//! - [`creatures`]: creature statistics from `table.creatures`.
//! - [`heroes`]: hero classes and hero models on the map.
//! - [`portraits`]: hero portraits by their ids.
//! - [`placement`]: what the random objects of a map become when a game starts.
//! - [`new_game`]: the [`h4_state::GameState`] of a map on day 1.
//! - [`movement`]: armies walking on the map: step costs, movement points, paths.
//! - [`encounter`]: two armies meet: who is won over without a fight, and who runs away.
//! - [`neutral_turn`]: what armies that belong to nobody do between two days.
//! - [`armies`]: moving creatures and heroes between armies and garrisons.
//! - [`academies`], [`teachers`]: places that teach heroes; [`mana`]: those that refresh them.
//! - [`objects`]: visiting mines, chests and mills, and what they bring.
//! - [`towns`]: building, hiring and growth in towns.
//! - [`save`]: our own saved games.
//! - [`standing`]: who is out of the game and who has won.
//! - [`tables`]: the game's tables gathered for these rules.
//! - [`turns`]: ending a turn and what a new day brings.
//! - [`vision`]: what each team sees of the map: the fog of war.
//! - [`combat_ai`]: a simple computer player for battles (ours, not the game's).
//! - [`battlefield`]: combat field cells, presets and obstacle footprints.
//! - [`obstacle_placement`]: random scenery on a combat field.
//! - [`obstruction`]: clearing ways to parts of the field the scenery cut off.

pub mod abilities;
pub mod academies;
pub mod armies;
pub mod artifact_effects;
pub mod artifacts;
pub mod banks;
pub mod battle;
pub mod battlefield;
pub mod bonuses;
pub mod combat_ai;
pub mod creatures;
pub mod damage;
pub mod effects;
pub mod encounter;
pub mod equipment;
pub mod exchange;
pub mod goals;
pub mod hero_stats;
pub mod heroes;
pub mod leaving;
pub mod magic;
pub mod mana;
pub mod map_ai;
pub mod map_battle;
pub mod map_magic;
pub mod marketplace;
pub mod missiles;
pub mod monster_zones;
pub mod movement;
pub mod neutral_turn;
pub mod new_game;
pub mod objects;
pub mod obstacle_placement;
pub mod obstruction;
pub mod passages;
pub mod placement;
pub mod portraits;
pub mod random;
pub mod save;
pub mod sea_finds;
pub mod ships;
pub mod skills;
pub mod special_buildings;
pub mod spells;
pub mod standard_heroes;
pub mod standing;
pub mod tables;
pub mod tavern;
pub mod teachers;
pub mod timed_events;
pub mod towns;
pub mod turns;
pub mod vision;
pub mod water;
pub mod zone_attack;
