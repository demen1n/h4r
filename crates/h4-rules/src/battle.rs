//! A battle between two armies on a battlefield.
//!
//! [`state::BattleState`] owns everything about one battle; the other modules are the rules
//! that read and change it. [`start`] gets a battle ready, [`action`] is what the unit whose
//! turn it is can do, [`outcome`] is what the end of the battle does to the game. How the
//! adventure map uses all this is in [`crate::map_battle`].

pub mod action;
pub mod after_hit;
pub mod area_shot;
pub mod area_spells;
pub mod area_strike;
pub mod attack_angles;
pub mod berserk;
pub mod block;
pub mod casting;
pub mod deployment;
pub mod facing;
pub mod fire_field;
pub mod gate_strike;
pub mod ground;
pub mod ground_beyond;
pub mod ground_heights;
pub mod guarding_spells;
pub mod hostility;
pub mod influence;
pub mod initiative;
pub mod luck;
pub mod melee;
pub mod melee_command;
pub mod morale;
pub mod move_command;
pub mod move_points;
pub mod outcome;
pub mod path;
pub mod path_prepare;
pub mod path_template;
pub mod retaliation;
pub mod rewards;
pub mod scenery;
pub mod shooting;
pub mod siege;
pub mod start;
pub mod state;
pub mod moving_spells;
pub mod summoning;
pub mod terrain_costs;
pub mod threats;
pub mod unit_effects;
pub mod wall_line;
pub mod wounds;
pub mod zone_of_control;
pub use outcome::{settle, Aftermath, BattleResult, Left};
pub use state::BattleState;

use serde::{Deserialize, Serialize};

/// The two sides. The attacker is the army that stepped onto the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Attacker,
    Defender,
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::Attacker => Side::Defender,
            Side::Defender => Side::Attacker,
        }
    }
}
