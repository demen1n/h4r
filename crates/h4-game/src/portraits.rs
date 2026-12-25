//! The small pictures of creatures, heroes and spells in the game's windows.

use std::collections::HashMap;

use h4_formats::archive::Resources;
use h4_rules::battle::state::{BattleUnit, UnitKind};
use h4_rules::creatures::KEYWORDS;
use h4_rules::portraits::portrait_picture;
use h4_rules::spells::SpellTable;
use h4_state::army::Hero;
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

    /// A picture of this size around a point.
    fn around(self, center: Vec2) -> Rect {
        let corner = center - Vec2::splat(self.units() / 2.);
        Rect::new(corner.x, corner.y, self.units(), self.units())
    }
}

#[derive(Default)]
pub struct Portraits {
    /// Groups of pictures by resource name, loaded when first needed. `None`: can't be
    /// loaded, which was said in the log.
    groups: HashMap<String, Option<Layers>>,
}

impl Portraits {
    /// Draw a unit's picture around a point.
    pub fn draw(&mut self, res: &Resources, screen: &Screen, unit: &BattleUnit, size: PortraitSize, center: Vec2) {
        match &unit.kind {
            UnitKind::Creature { creature, .. } => self.draw_creature(res, screen, *creature, size, center),
            UnitKind::Hero { hero, .. } => self.draw_hero(res, screen, hero, size, center),
        }
    }

    pub fn draw_creature(&mut self, res: &Resources, screen: &Screen, creature: usize, size: PortraitSize, center: Vec2) {
        if let Some(name) = KEYWORDS.get(creature) {
            self.draw_picture(res, screen, "icons.creatures", name, size, size.around(center));
        }
    }

    /// A hero without a portrait stays blank: the game gives each one a portrait at the
    /// start, we don't yet (#254).
    pub fn draw_hero(&mut self, res: &Resources, screen: &Screen, hero: &Hero, size: PortraitSize, center: Vec2) {
        if let Some((group, name)) = portrait_picture(hero.portrait) {
            self.draw_picture(res, screen, &group, name, size, size.around(center));
        }
    }

    /// Draw a spell's picture into a square. Some effects have none.
    pub fn draw_spell(&mut self, res: &Resources, screen: &Screen, spells: &SpellTable, spell: u8, area: Rect) {
        if let Some((group, name)) = spells.picture(spell) {
            self.draw_picture(res, screen, &group, name, PortraitSize::Small, area);
        }
    }

    fn draw_picture(&mut self, res: &Resources, screen: &Screen, group: &str, name: &str, size: PortraitSize, area: Rect) {
        let resource = format!("{group}.{}", size.units());
        let layers = self.groups.entry(resource).or_insert_with_key(|resource| {
            Layers::load(res, resource).map_err(|e| log::error!("{e}")).ok()
        });
        if let Some(layers) = layers {
            layers.draw_resized(screen, name, Rect::new(0., 0., size.units(), size.units()), area);
        }
    }
}
