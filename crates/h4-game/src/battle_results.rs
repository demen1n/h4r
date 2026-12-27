//! The window with the outcome of a battle: the game's own pictures, places and words
//! (rva `2abbe0`, `2aa180`; `decomp/battle_window.md`).
//!
//! The game also plays a little film in the frame in the middle (#140).

use h4_formats::archive::Resources;
use h4_rules::battle::state::{BattleState, BattleUnit, UnitKind};
use h4_rules::battle::Side;
use h4_ui::{font_for_height, Button, ButtonLook, Ink, Layers, Screen, TextFont, Ui};
use macroquad::prelude::*;

use crate::portraits::{PortraitSize, Portraits};
use crate::texts::Texts;

/// Height of the main text; the names and headings are as high as their places (`2a9c30`).
const TEXT_SIZE: u32 = 20;
/// The losses of a side stand in two rows of four.
const RINGS: (usize, usize) = (4, 2);
/// Size of one ring in `creature_rings`, with room for its shadow.
const RING_CELL: f32 = 82.;

pub struct ResultsWindow {
    layers: Layers,
    rings: Layers,
    ok: Button,
    ok_look: ButtonLook,
    text: TextFont,
    /// Text places with a font of their own.
    headings: Vec<(&'static str, TextFont)>,
    numbers: TextFont,
}

impl ResultsWindow {
    pub fn load(res: &Resources) -> Result<ResultsWindow, String> {
        let font = |size: u32| TextFont::load(res, font_for_height(size));
        let layers = Layers::load(res, "dialog.Combat_results")?;
        let mut headings = Vec::new();
        for name in ["title", "victor", "defeated", "victor_losses", "defeated_losses"] {
            let place = layers.place(name).ok_or(format!("the results window has no place for {name}"))?;
            headings.push((name, font(place.h as u32)?));
        }
        Ok(ResultsWindow {
            rings: Layers::load(res, "creature_rings")?,
            ok: Button::load(res, "ok")?,
            ok_look: ButtonLook::default(),
            text: font(TEXT_SIZE)?,
            numbers: font(11)?,
            layers,
            headings,
        })
    }

    /// The window's top left corner: it is in the middle of the screen.
    fn corner(&self, screen: &Screen) -> Vec2 {
        let size = self.layers.place("background").map_or(Vec2::ZERO, |r| r.size());
        ((screen.size - size) / 2.).floor()
    }

    fn ok_corner(&self, screen: &Screen) -> Vec2 {
        self.corner(screen) + self.layers.place("ok_button").map_or(Vec2::ZERO, |r| r.point())
    }

    /// Whether the window was closed. It takes the whole mouse: nothing below it can be
    /// clicked.
    pub fn input(&mut self, ui: &mut Ui) -> bool {
        let area = self.ok.area(self.ok_corner(&ui.screen));
        let (look, clicked) = ui.button("results_ok", area, true);
        self.ok_look = look;
        ui.cover(ui.screen.top_band(ui.screen.size.y));
        clicked || is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::Escape)
    }

    /// `by_hand`: the sides played by a person, to tell whose victory it is.
    #[allow(clippy::too_many_arguments)] // all of them are only read
    pub fn draw(
        &self,
        res: &Resources,
        screen: &Screen,
        texts: &Texts,
        portraits: &mut Portraits,
        battle: &BattleState,
        winner: Option<Side>,
        by_hand: &[Side],
    ) {
        let corner = self.corner(screen);
        for name in ["background", "winner_frame", "loser_frame", "cut_scene_frame"] {
            self.layers.draw(screen, name, corner);
        }
        // the winner is at the left; if nobody is left both have lost
        let left = winner.unwrap_or(Side::Attacker);
        let right = match left {
            Side::Attacker => Side::Defender,
            Side::Defender => Side::Attacker,
        };
        let lost = by_hand.len() == 1 && winner != Some(by_hand[0]);
        let text = match winner {
            None => "both_died.combat",
            Some(_) if lost => "player_loses_battle.combat",
            Some(_) => "player_won_battle.combat",
        };
        let place = |name: &str| self.layers.place(name).map(|r| r.offset(corner));
        if let Some(area) = place("combat_results_text") {
            self.text.draw_centered(screen, texts.get(text), area, Ink::RAISED);
        }
        for (name, font) in &self.headings {
            let key = match *name {
                "title" => "combat_results_title.combat",
                "victor" if winner.is_some() => "victorious.combat",
                "victor" | "defeated" => "defeated.combat",
                "victor_losses" => "creatures_lost_victor.combat",
                _ => "creatures_lost_loser.combat",
            };
            if let Some(area) = place(name) {
                font.draw_centered(screen, texts.get(key), area, Ink::RAISED);
            }
        }
        for (side, portrait, rings) in
            [(left, "winner_portrait", "winner_rings"), (right, "loser_portrait", "loser_rings")]
        {
            if let (Some(leader), Some(area)) = (leader(battle, side), place(portrait)) {
                portraits.draw(res, screen, leader, PortraitSize::Large, area.point() + area.size() / 2.);
            }
            if let Some(area) = place(rings) {
                self.draw_losses(res, screen, portraits, battle, side, area);
            }
        }
        // over the portraits, which reach under the frames
        for name in ["winner_frame", "loser_frame"] {
            self.layers.draw(screen, name, corner);
        }
        self.ok.draw(screen, self.ok_corner(screen), self.ok_look);
    }

    fn draw_losses(
        &self,
        res: &Resources,
        screen: &Screen,
        portraits: &mut Portraits,
        battle: &BattleState,
        side: Side,
        area: Rect,
    ) {
        let (columns, rows) = RINGS;
        let step = vec2(
            (area.w - RING_CELL) / (columns - 1) as f32,
            (area.h - RING_CELL) / (rows - 1) as f32,
        );
        for (i, (unit, lost)) in losses(battle, side).into_iter().take(columns * rows).enumerate() {
            let cell = (area.point() + vec2((i % columns) as f32, (i / columns) as f32) * step).floor();
            if let Some(place) = self.rings.place("portrait") {
                portraits.draw(res, screen, unit, PortraitSize::Small, cell + place.point() + place.size() / 2.);
            }
            // The game's rings are cut to stand side by side; the two ends make a whole one.
            self.rings.draw(screen, "left", cell);
            self.rings.draw(screen, "right", cell);
            // a hero is one, there is nothing to count
            if matches!(unit.kind, UnitKind::Hero { .. }) {
                continue;
            }
            self.rings.draw(screen, "inset", cell);
            if let Some(place) = self.rings.place("inset_text") {
                self.numbers.draw_centered(screen, &lost.to_string(), place.offset(cell), Ink::PLAIN);
            }
        }
    }
}

/// Everybody a side has lost creatures of, and how many, in the order of the army's slots.
fn losses(battle: &BattleState, side: Side) -> Vec<(&BattleUnit, i32)> {
    let mut lost: Vec<_> = battle
        .units()
        .iter()
        .filter(|u| u.side == side && !u.summoned())
        .map(|u| (u, u.body.initial_count - u.body.count))
        .filter(|(_, lost)| *lost > 0)
        .collect();
    lost.sort_by_key(|(unit, _)| unit.slot);
    lost
}

/// Who stands for an army in the window: its first hero, or its first stack, the same as
/// on the map.
fn leader(battle: &BattleState, side: Side) -> Option<&BattleUnit> {
    let units = || battle.units().iter().filter(|u| u.side == side && !u.summoned());
    units().filter(|u| matches!(u.kind, UnitKind::Hero { .. })).min_by_key(|u| u.slot).or(units().min_by_key(|u| u.slot))
}
