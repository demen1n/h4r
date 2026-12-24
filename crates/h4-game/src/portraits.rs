//! The round pictures of creatures and heroes in the game's windows.

use std::collections::HashMap;

use h4_formats::archive::Resources;
use h4_rules::battle::state::{BattleUnit, UnitKind};
use h4_rules::creatures::KEYWORDS;
use h4_rules::portraits::portrait_picture;
use h4_ui::{Layers, Screen};
use macroquad::prelude::*;

/// The two sizes the pictures come in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortraitSize {
    Small,
    Large,
}

impl PortraitSize {
    /// Width and height.
    fn units(self) -> f32 {
        match self {
            PortraitSize::Small => 52.,
            PortraitSize::Large => 82.,
        }
    }
}

#[derive(Default)]
pub struct Portraits {
    /// Groups of pictures by resource name, loaded when first needed. `None`: can't be
    /// loaded, which was said in the log.
    groups: HashMap<String, Option<Layers>>,
}

impl Portraits {
    /// Draw a unit's picture around a point. A hero without a portrait stays blank: the
    /// game gives each one a portrait at the start, we don't yet (#254).
    pub fn draw(&mut self, res: &Resources, screen: &Screen, unit: &BattleUnit, size: PortraitSize, center: Vec2) {
        let picture = match &unit.kind {
            UnitKind::Creature { creature, .. } => {
                KEYWORDS.get(*creature).map(|&name| ("icons.creatures".to_string(), name))
            }
            UnitKind::Hero { hero, .. } => portrait_picture(hero.portrait),
        };
        let Some((group, name)) = picture else { return };
        let resource = format!("{group}.{}", size.units());
        let layers = self.groups.entry(resource).or_insert_with_key(|resource| {
            Layers::load(res, resource).map_err(|e| log::error!("{e}")).ok()
        });
        if let Some(layers) = layers {
            layers.draw(screen, name, center - Vec2::splat(size.units() / 2.));
        }
    }
}
