//! The rings that hold the members of an army, in the frame of the map and in the windows:
//! frames in rows, portraits, and plates with the number of creatures or a hero's health.

use h4_formats::archive::Resources;
use h4_rules::hero_stats::stats_of_hero;
use h4_state::army::{Hero, Slot, SLOTS};
use h4_ui::{font_for_height, Ink, Layers, Screen, TextFont};
use macroquad::prelude::{vec2, Rect, Vec2};

use crate::portraits::{PortraitSize, Portraits};

/// How the seven rings of an army lie; each row of the game's pictures is made for its
/// neighbours (`243520`, table VA `0x984b50`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Four above, three below: the frame of the map.
    Map,
    /// One row alone, and the upper and the lower one of two.
    Single,
    Upper,
    Lower,
}

/// The lower of two rows begins so much below the upper one (`2b7220`).
pub const ROW_STEP: f32 = 72.;

/// One ring, from the place of its army.
pub struct Ring {
    name: &'static str,
    /// Where the pictures of the ring go.
    at: Vec2,
    pub portrait: Rect,
}

pub struct Rings {
    layers: Layers,
    numbers: TextFont,
}

impl Rings {
    pub fn load(res: &Resources) -> Result<Rings, String> {
        let layers = Layers::load(res, "creature_rings")?;
        let height = layers.place("inset_text").map_or(11., |p| p.h);
        Ok(Rings { numbers: TextFont::load(res, font_for_height(height as u32))?, layers })
    }

    pub fn ring(&self, shape: Shape, slot: usize) -> Option<Ring> {
        ring(&self.layers, shape, slot)
    }

    pub fn draw_portrait(&self, screen: &Screen, res: &Resources, portraits: &mut Portraits, ring: &Ring, at: Vec2, member: &Slot) {
        draw_member(screen, res, portraits, member, at + ring.portrait.center());
    }

    pub fn draw_frame(&self, screen: &Screen, ring: &Ring, at: Vec2, highlighted: bool) {
        let look = if highlighted { "_highlight" } else { "" };
        self.layers.draw(screen, &format!("{}{look}", ring.name), at + ring.at);
    }

    /// The plate of a member. Plates lie over the next row of rings, so they are drawn last.
    pub fn draw_plate(&self, screen: &Screen, ring: &Ring, at: Vec2, member: &Slot) {
        let at = at + ring.at;
        self.layers.draw(screen, "inset", at);
        match member {
            Slot::Creatures(stack) => {
                if let Some(place) = self.layers.place("inset_text").map(|p| p.offset(at)) {
                    self.numbers.draw_centered(screen, &stack.count.to_string(), place, Ink::PLAIN);
                }
            }
            Slot::Hero(hero) => self.draw_bars(screen, hero, at),
        }
    }

    fn draw_bars(&self, screen: &Screen, hero: &Hero, at: Vec2) {
        let Ok(stats) = stats_of_hero(hero) else { return };
        let health = if hero.dead { 0 } else { stats.hit_points - hero.wounds };
        for (bar, now, most) in [("health_bar", health, stats.hit_points), ("mana_bar", hero.spell_points, stats.spell_points)] {
            self.layers.draw(screen, &format!("{bar}_border"), at);
            let Some(place) = self.layers.place(bar) else { continue };
            let width = (place.w * now as f32 / most.max(1) as f32).clamp(0., place.w).floor();
            if width > 0. {
                self.layers.draw_part(screen, bar, Rect::new(0., 0., width, place.h), at + place.point());
            }
        }
    }

    /// A member that the mouse carries.
    pub fn draw_carried(&self, screen: &Screen, res: &Resources, portraits: &mut Portraits, member: &Slot, middle: Vec2) {
        draw_member(screen, res, portraits, member, middle);
        if let Some(border) = self.layers.place("drag_border") {
            self.layers.draw_part(screen, "drag_border", Rect::new(0., 0., border.w, border.h), middle - border.size() / 2.);
        }
    }
}

/// The small portrait of a member around a point.
pub fn draw_member(screen: &Screen, res: &Resources, portraits: &mut Portraits, member: &Slot, middle: Vec2) {
    match member {
        Slot::Hero(hero) => portraits.draw_hero(res, screen, hero, PortraitSize::Small, middle),
        Slot::Creatures(s) => portraits.draw_creature(res, screen, s.creature, PortraitSize::Small, middle),
    }
}

fn ring(layers: &Layers, shape: Shape, slot: usize) -> Option<Ring> {
    const MAP: [&str; SLOTS] = ["top_left", "top", "top", "top_right", "bottom_left", "bottom", "bottom_right"];
    let in_row = |left, middle, right| std::array::from_fn(|i| if i == 0 { left } else if i == SLOTS - 1 { right } else { middle });
    let names: [&'static str; SLOTS] = match shape {
        Shape::Map => MAP,
        Shape::Single => in_row("left", "middle", "right"),
        Shape::Upper => in_row("top_left", "top", "top_right"),
        Shape::Lower => in_row("bottom_left", "bottom", "bottom_right"),
    };
    let name = *names.get(slot)?;
    let (first, y) = match shape {
        Shape::Map if slot >= 4 => (4, layers.place(names[0])?.h),
        Shape::Lower => (0, ROW_STEP),
        _ => (0, 0.),
    };
    // the rings lie side by side, each in a picture as wide as it needs
    let x: f32 = names[first..slot].iter().filter_map(|n| layers.place(n)).map(|r| r.w).sum();
    let at = vec2(x, y) - layers.place(name)?.point();
    Some(Ring { name, at, portrait: layers.place("portrait")?.offset(at) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs the game: all the pictures of the rings are there, and the rings of a row don't
    /// cover each other.
    #[test]
    fn rings_lie_side_by_side() {
        let dir = h4_formats::archive::data_dir(None);
        let Ok(res) = Resources::open(&dir) else {
            eprintln!("no game data, skipped");
            return;
        };
        let layers = Layers::load(&res, "creature_rings").expect("the game has them");
        for shape in [Shape::Map, Shape::Single, Shape::Upper, Shape::Lower] {
            let rings: Vec<Ring> = (0..SLOTS).filter_map(|slot| ring(&layers, shape, slot)).collect();
            assert_eq!(rings.len(), SLOTS);
            for ring in &rings {
                let highlight = format!("{}_highlight", ring.name);
                assert!(layers.place(&highlight).is_some(), "{highlight}");
            }
            for (i, a) in rings.iter().enumerate() {
                assert!(rings[i + 1..].iter().all(|b| a.portrait.intersect(b.portrait).is_none_or(|common| common.w <= 0. || common.h <= 0.)));
            }
        }
        for name in ["inset", "inset_text", "drag_border", "health_bar", "health_bar_border", "mana_bar", "mana_bar_border"] {
            assert!(layers.place(name).is_some(), "{name}");
        }
    }
}
