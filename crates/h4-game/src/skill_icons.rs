//! Pictures of skills with the sign of their mastery, for the windows that show heroes.

use std::collections::HashMap;

use h4_formats::archive::Resources;
use h4_rules::hero_stats::SKILLS;
use h4_rules::skills::primary_of;
use h4_state::army::Skill;
use h4_ui::{Layers, Screen};
use macroquad::prelude::Vec2;

#[derive(Default)]
pub struct SkillIcons {
    /// Groups of pictures by resource name; `None`: can't be loaded.
    groups: HashMap<String, Option<Layers>>,
}

impl SkillIcons {
    /// The picture of a skill with the sign of its mastery over it, 27, 52 or 82 units wide.
    pub fn draw(&mut self, res: &Resources, screen: &Screen, skill: Skill, size: u32, at: Vec2) {
        let name = |s: u8| SKILLS.get(usize::from(s)).copied().unwrap_or("");
        // the group of "toughness" is called by what the interface calls the skill
        let group = match name(primary_of(skill.skill)) {
            "toughness" => "combat",
            other => other,
        };
        let icons = self.groups.entry(format!("icons.skills.{group}.{size}")).or_insert_with_key(|resource| {
            Layers::load(res, resource).map_err(|e| log::error!("{e}")).ok()
        });
        if let Some(icons) = icons {
            icons.draw(screen, name(skill.skill), at);
            // basic has no sign
            let signs = ["", "Advanced", "Expert", "Master", "Grandmaster"];
            icons.draw(screen, signs.get(usize::from(skill.mastery)).copied().unwrap_or(""), at);
        }
    }
}
