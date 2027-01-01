//! The windows that open when a person's army has met another one (`h4_rules::encounter`): whom
//! of the enemy a hero can win over, and whether an enemy that runs may go. The game's pictures
//! (`dialog.charm_or_diplomacy`, `dialog.charm_and_diplomacy`, `dialog.enemy_runs`) and texts.

use h4_formats::archive::Resources;
use h4_rules::encounter::{self, Approach, Offer};
use h4_state::army::{ArmyId, Hero, Skill, Slot, Stack};
use h4_ui::{Align, Button, ButtonLook, Ink, Layers, Ui};
use macroquad::prelude::{vec2, Rect, Vec2};

use crate::portraits::{PortraitSize, Portraits};
use crate::skill_icons::SkillIcons;
use crate::texts::Texts;
use crate::windows::{Scene, WindowOrder};

/// Room for one kind of creatures, and how many of them stand in a row. (Ours.)
const CELL: Vec2 = vec2(72., 70.);
const IN_A_ROW: usize = 4;

pub struct EncounterWindow {
    /// Only one of the two skills has found somebody.
    one: Layers,
    /// Both have: charm on the right, diplomacy on the left.
    both: Layers,
    runs: Layers,
    ok: Button,
    buy: Button,
    close: Button,
    icons: SkillIcons,
    texts: Texts,
}

/// Draw the background of a window around the middle of the screen; its top left corner.
fn open(window: &Layers, parts: &[&str], ui: &Ui) -> Vec2 {
    let size = parts.iter().filter_map(|part| window.place(part)).fold(Vec2::ZERO, |size, r| size.max(r.point() + r.size()));
    let corner = ((ui.screen.size - size) / 2.).max(Vec2::ZERO).floor();
    for part in parts {
        window.draw(&ui.screen, part, corner);
    }
    corner
}

impl EncounterWindow {
    pub fn load(res: &Resources) -> Result<EncounterWindow, String> {
        Ok(EncounterWindow {
            one: Layers::load(res, "dialog.charm_or_diplomacy")?,
            both: Layers::load(res, "dialog.charm_and_diplomacy")?,
            runs: Layers::load(res, "dialog.enemy_runs")?,
            ok: Button::load(res, "ok")?,
            buy: Button::load(res, "buy")?,
            close: Button::load(res, "close")?,
            icons: SkillIcons::default(),
            texts: Texts::load(res)?,
        })
    }

    /// Whom `army` can win over of the army `other`. Closing the window refuses them.
    pub fn show_offers(&mut self, army: ArmyId, other: ArmyId, scene: &Scene, portraits: &mut Portraits, ui: &mut Ui) -> Option<WindowOrder> {
        let Some(offers) = encounter::offers(scene.state, army, other, scene.tables) else {
            return Some(WindowOrder::Close); // nothing to choose from: that would be a bug of ours
        };
        let came = scene.state.army(army)?;
        let (window, text) = match (&offers.charm, &offers.diplomacy) {
            (Some(_), Some(_)) => (&self.both, self.texts.get("charm_and_diplomacy.charmdialog").to_string()),
            (Some(_), None) => (&self.one, self.texts.get("charm.charmdialog").to_string()),
            (None, diplomacy) => {
                let price = diplomacy.as_ref().map_or(0, |offer| offer.price);
                let price = format!("{price} {}", self.texts.get("gold"));
                (&self.one, self.texts.fill("diplomacy.charmdialog", &[("material", &price)]))
            }
        };
        let corner = open(window, &["Background", "Top", "Bottom", "Left", "Right"], ui);
        let place = |name: &str| window.place(name).map(|place| place.offset(corner));
        if let Some(area) = place("text") {
            scene.fonts.text.draw_centered(&ui.screen, &text, area, Ink::PLAIN);
        }
        if let (Some(area), false) = (place("Title"), offers.charm.is_some() && offers.diplomacy.is_some()) {
            let title = if offers.charm.is_some() { "charm_title.charmdialog" } else { "diplomacy_title.charmdialog" };
            scene.fonts.title.draw_centered(&ui.screen, self.texts.get(title), area, Ink::PLAIN);
        }
        let mut order = None;
        for (approach, offer) in [(Approach::Charm, &offers.charm), (Approach::Diplomacy, &offers.diplomacy)] {
            let Some(offer) = offer else { continue };
            let (icon, creatures, button, picture, affordable) = match approach {
                Approach::Charm => ("Charm", "charm_creatures", "ok_button", &self.ok, true),
                Approach::Diplomacy => {
                    let gold = came.owner.and_then(|color| scene.state.player(color)).map_or(0, |p| p.resources[0]);
                    ("Diplomacy", "diplomacy_creatures", "buy_button", &self.buy, offer.price <= gold)
                }
            };
            if let Some(at) = place(icon) {
                let skill = skill_shown(&came.army.slots, offer, approach);
                self.icons.draw(scene.res, &ui.screen, skill, 82, at.point());
            }
            if approach == Approach::Diplomacy {
                for part in ["Gold_Background", "Gold"] {
                    window.draw(&ui.screen, part, corner);
                }
                if let Some(area) = place("gold_text") {
                    scene.fonts.text.draw_centered(&ui.screen, &offer.price.to_string(), area, Ink::PLAIN);
                }
            }
            if let Some(area) = place(creatures) {
                draw_creatures(&offer.stacks, area, scene, portraits, ui);
            }
            if let Some(at) = place(button) {
                let (look, clicked) = ui.button(button, picture.area(at.point()), affordable);
                picture.draw(&ui.screen, at.point(), look);
                order = clicked.then_some(WindowOrder::Persuade(approach)).or(order);
            }
        }
        if let Some(at) = place("close_button") {
            let (look, clicked) = ui.button("close_button", self.close.area(at.point()), true);
            self.close.draw(&ui.screen, at.point(), look);
            order = clicked.then_some(WindowOrder::Close).or(order);
        }
        order
    }

    /// The enemy runs: let it, or fight, with or without looking at the battle.
    pub fn show_runs(&mut self, scene: &Scene, ui: &mut Ui) -> Option<WindowOrder> {
        let corner = open(&self.runs, &["background"], ui);
        let place = |name: &str| self.runs.place(name).map(|place| place.offset(corner));
        if let Some(area) = place("text") {
            scene.fonts.text.draw_centered(&ui.screen, self.texts.get("enemy_runs_question.misc"), area, Ink::PLAIN);
        }
        let choices = [
            ("Run", "run_text", "enemy_runs_run.misc", WindowOrder::LetRun),
            ("Fight", "fight_text", "enemy_runs_fight.misc", WindowOrder::Fight { quick: false }),
            ("Quick_Combat", "quick_combat_text", "enemy_runs_quick_combat.misc", WindowOrder::Fight { quick: true }),
        ];
        let mut order = None;
        for (button, label, text, choice) in choices {
            if let Some(area) = place(label) {
                scene.fonts.text.draw_centered(&ui.screen, self.texts.get(text), area, Ink::PLAIN);
            }
            let Some(area) = place(&format!("{button}_Released")) else { continue };
            let (look, clicked) = ui.button(button, area, true);
            let look = match look {
                ButtonLook::Pressed => "Pressed",
                ButtonLook::Highlighted => "Highlighted",
                ButtonLook::Released | ButtonLook::Disabled => "Released",
            };
            self.runs.draw(&ui.screen, &format!("{button}_{look}"), corner);
            order = clicked.then_some(choice).or(order);
        }
        order
    }
}

/// The skill of the hero who speaks; one with only an artifact is shown as a beginner.
fn skill_shown(slots: &[Option<Slot>], offer: &Offer, approach: Approach) -> Skill {
    let mastery = |hero: &Hero| hero.skills.get(&approach.skill()).copied();
    let mastery = match slots.get(offer.hero) {
        Some(Some(Slot::Hero(hero))) => mastery(hero).unwrap_or_default(),
        _ => 0,
    };
    Skill { skill: approach.skill(), mastery }
}

/// Who would come, in rows in the middle of an area.
fn draw_creatures(stacks: &[Stack], area: Rect, scene: &Scene, portraits: &mut Portraits, ui: &Ui) {
    let rows = stacks.chunks(IN_A_ROW);
    let top = area.y + (area.h - rows.len() as f32 * CELL.y) / 2.;
    for (row, stacks) in rows.enumerate() {
        let left = area.x + (area.w - stacks.len() as f32 * CELL.x) / 2.;
        for (column, stack) in stacks.iter().enumerate() {
            let at = vec2(left + column as f32 * CELL.x, top + row as f32 * CELL.y).floor();
            portraits.draw_creature(scene.res, &ui.screen, stack.creature, PortraitSize::Small, at + vec2(CELL.x / 2., 26.));
            let line = Rect::new(at.x, at.y + 52., CELL.x, CELL.y - 52.);
            scene.fonts.text.draw_in(&ui.screen, &stack.count.to_string(), line, Align::Center, Ink::PLAIN);
        }
    }
}
