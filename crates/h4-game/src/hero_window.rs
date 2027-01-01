//! The window of a hero: numbers, skills, what it wears and what lies in its backpack. The
//! pictures are the game's own (`dialog.army.*`).
//!
//! A click on a thing in the backpack puts it on, a click on a worn one takes it off. (In the
//! game things are dragged with the mouse.) The heroes of the army are switched in the row
//! below.

use h4_formats::archive::Resources;
use h4_rules::abilities::{self, of_creature};
use h4_rules::artifact_effects::{sum, Does};
use h4_rules::artifacts::{KEYWORDS, SLOTS as PLACES};
use h4_rules::battle::morale::{army_morale, ArmyMember};
use h4_rules::hero_stats::{stats_of_hero, SKILLS};
use h4_rules::heroes::{adv_model_name, BASE_CLASSES, CLASSES};
use h4_rules::skills::{primary_of, PRIMARY};
use h4_rules::tables::Tables;
use h4_state::army::{Army, ArmyId, Hero, Skill, Slot};
use h4_ui::{font_for_height, Align, Button, ButtonLook, Ink, Layers, Screen, TextFont, Ui};
use macroquad::prelude::{vec2, Color, Rect, Vec2, WHITE};

use crate::portraits::{PortraitSize, Portraits};
use crate::skill_icons::SkillIcons;
use crate::texts::Texts;
use crate::windows::{Scene, WindowOrder};

const SIZE: Vec2 = vec2(800., 600.);
/// Behind a description.
const NOTE: Color = Color::new(0.09, 0.07, 0.05, 0.95);
/// Where the descriptions go: over the skills and down to the edge, as some are long, or over
/// the figure of the hero.
const OVER_SKILLS: Rect = Rect::new(24., 160., 240., 400.);
const OVER_FIGURE: Rect = Rect::new(270., 155., 284., 290.);

/// Things of the backpack that are seen at once, in two columns.
const SHOWN: usize = 10;
/// The arrows of the backpack's scroll bar.
const ARROW_UP: Rect = Rect::new(560., 172., 32., 32.);
const ARROW_DOWN: Rect = Rect::new(560., 330., 32., 34.);

/// The rings of the army's members: the first one and the distance to the next.
const RINGS: Vec2 = vec2(145., 472.);
const RING_STEP: f32 = 59.;

pub struct HeroWindow {
    window: Layers,
    rings: Layers,
    /// Pictures of luck and morale, 34 units wide.
    fortune: Layers,
    /// Pictures of artifacts, in the groups of the game's table.
    artifacts: Vec<Layers>,
    /// The figure of the hero shown last, with the places for artifacts, by its name.
    figure: Option<(String, Layers)>,
    ok: Button,
    texts: Texts,
    small: TextFont,
    skills: SkillIcons,
    /// First row of the backpack on screen.
    row: usize,
}

impl HeroWindow {
    pub fn load(res: &Resources) -> Result<HeroWindow, String> {
        let mut artifacts = Vec::new();
        for group in ["armor", "item", "weapon", "special"] {
            artifacts.push(Layers::load(res, &format!("icons.artifacts.{group}"))?);
        }
        Ok(HeroWindow {
            window: Layers::load(res, "dialog.army.layout")?,
            rings: Layers::load(res, "icons.creature_rings")?,
            fortune: Layers::load(res, "icons.morale.34")?,
            artifacts,
            figure: None,
            ok: Button::load(res, "ok")?,
            texts: Texts::load(res)?,
            small: TextFont::load(res, font_for_height(14))?,
            skills: SkillIcons::default(),
            row: 0,
        })
    }

    pub fn show(
        &mut self,
        army: ArmyId,
        slot: usize,
        scene: &Scene,
        portraits: &mut Portraits,
        ui: &mut Ui,
    ) -> Option<WindowOrder> {
        let army = &scene.state.army(army)?.army;
        let Some(Slot::Hero(hero)) = army.slots.get(slot)? else { return None };
        let corner = ((ui.screen.size - SIZE) / 2.).max(Vec2::ZERO).floor();
        for part in ["Background", "Hero_Background", "Skill_Frame", "Single_Ring_Background"] {
            self.window.draw(&ui.screen, part, corner);
        }
        self.draw_numbers(hero, army, scene, portraits, &ui.screen, corner);

        let mut order = None;
        let mut note = self.show_skills(hero, scene, ui, corner);
        for (thing, clicked) in [self.show_worn(hero, scene, ui, corner), self.show_backpack(hero, ui, corner)] {
            order = order.or(clicked);
            if let Some(artifact) = thing {
                note = self.texts.artifact(artifact).map(|a| {
                    // a few descriptions begin with the name themselves
                    let text = a.text.strip_prefix(&a.name).unwrap_or(&a.text).trim_start();
                    (format!("{}\n\n{text}", a.name), OVER_SKILLS)
                });
            }
        }
        order = order.or(self.show_members(army, slot, scene, portraits, ui, corner));
        if let Some((text, area)) = note {
            let area = area.offset(corner);
            ui.screen.fill(area, NOTE);
            let inner = Rect::new(area.x + 10., area.y + 8., area.w - 20., area.h - 16.);
            scene.fonts.text.draw_in(&ui.screen, &text, inner, Align::Left, Ink::light(WHITE));
        }
        let book = self.window.place("SpellBook_Released")?.offset(corner);
        let (look, opened) = ui.button("hero_book", book, true);
        let picture = match look {
            ButtonLook::Pressed => "SpellBook_Pressed",
            ButtonLook::Highlighted => "SpellBook_Highlighted",
            _ => "SpellBook_Released",
        };
        self.window.draw(&ui.screen, picture, corner);
        order = order.or(opened.then_some(WindowOrder::Spells));
        let at = self.window.place("ok_button")?.point() + corner;
        let (look, clicked) = ui.button("hero_ok", self.ok.area(at), true);
        self.ok.draw(&ui.screen, at, look);
        order.or(clicked.then_some(WindowOrder::Close))
    }

    /// Portrait, name, class and the numbers on the scroll at the top.
    fn draw_numbers(
        &self,
        hero: &Hero,
        army: &Army,
        scene: &Scene,
        portraits: &mut Portraits,
        screen: &Screen,
        corner: Vec2,
    ) {
        if let Some(place) = self.window.place("creature_portrait") {
            portraits.draw_hero(scene.res, screen, hero, PortraitSize::Large, place.offset(corner).center());
        }
        self.window.draw(screen, "Portrait_Border", corner);
        let write = |place: &str, font: &TextFont, text: &str| {
            if let Some(place) = self.window.place(place) {
                font.draw_centered(screen, text, place.offset(corner), Ink::PLAIN);
            }
        };
        let class = self.texts.get(CLASSES.get(hero.current_class()).map_or("hero", |c| c.keyword));
        // only our own test hero has no name
        write("name_text", &scene.fonts.text, if hero.name.is_empty() { class } else { &hero.name });
        write("class_text", &scene.fonts.text, &format!("{class} {}", hero.level));

        let number = |icon: &str, text: String| {
            self.window.draw(screen, icon, corner);
            write(&format!("{}_Text", icon.replace(' ', "_")), &self.small, &text);
        };
        number("Experience", hero.experience.to_string());
        let luck = sum(hero, |does| if let Does::Luck(n) = does { Some(n) } else { None });
        for (name, value) in [("Luck", luck.clamp(-10, 10)), ("Morale", morale(hero, army, scene.tables))] {
            // the window has only a place for these: there is a picture for every value
            if let Some(place) = self.window.place(name) {
                self.fortune.draw(screen, &format!("{value} {name}"), corner + place.center() - Vec2::splat(17.));
            }
            write(&format!("{name}_Text"), &self.small, &value.to_string());
        }
        // a hero with impossible numbers can't come from the rules, only from a broken save
        let Ok(stats) = stats_of_hero(hero) else { return };
        number("Damage", format!("{}-{}", stats.damage_low, stats.damage_high));
        number("Hit Points", format!("{}/{}", if hero.dead { 0 } else { stats.hit_points - hero.wounds }, stats.hit_points));
        // the rules keep a tenth of what the tables of creatures show
        let shown = |value: f32| format!("{:.0}", value * 10.);
        number("Melee_Attack", shown(stats.attack.of(false)));
        number("Ranged_Attack", shown(stats.attack.of(true)));
        number("Melee_Defense", shown(stats.defense.of(false)));
        number("Ranged_Defense", shown(stats.defense.of(true)));
        number("Speed", stats.speed.to_string());
        let steps = sum(hero, |does| if let Does::CombatMovement(n) = does { Some(n) } else { None });
        number("Move", (HERO_MOVE + steps / 100).to_string());
        number("Spell_Points", format!("{}/{}", hero.spell_points, stats.spell_points));
        let shoots = stats.abilities.contains(&abilities::RANGED);
        number("Shots", if shoots { stats.shots.to_string() } else { "-".into() });
    }

    /// The skills, a row for each primary one. The description of the one under the mouse.
    fn show_skills(&mut self, hero: &Hero, scene: &Scene, ui: &mut Ui, corner: Vec2) -> Option<(String, Rect)> {
        let mut note = None;
        let rows = hero.skills.keys().copied().filter(|&s| s < PRIMARY);
        for (row, primary) in rows.enumerate() {
            let skills = (0..SKILLS.len() as u8).filter(|&s| primary_of(s) == primary);
            for (column, skill) in skills.enumerate() {
                let Some(&mastery) = hero.skills.get(&skill) else { continue };
                let Some(x) = self.window.place(&format!("skill_{}", column + 1)).map(|p| p.x) else { continue };
                let first = if row == 0 { "skill_1".to_string() } else { format!("skill_row_{}", row + 1) };
                let Some(y) = self.window.place(&first).map(|p| p.y) else { continue };
                let at = vec2(x, y) + corner;
                let skill = Skill { skill, mastery };
                self.skills.draw(scene.res, &ui.screen, skill, 52, at);
                if ui.clickable(("hero_skill", usize::from(skill.skill)), Rect::new(at.x, at.y, 52., 52.)).hovered {
                    let table = &scene.tables.skills;
                    note = Some((format!("{}\n\n{}", table.name(skill), table.description(skill)), OVER_FIGURE));
                }
            }
        }
        note
    }

    /// The figure of the hero with what it wears: the thing under the mouse, and the order if
    /// it was clicked.
    fn show_worn(&mut self, hero: &Hero, scene: &Scene, ui: &mut Ui, corner: Vec2) -> (Option<usize>, Option<WindowOrder>) {
        let (mut hovered, mut order) = (None, None);
        let Some(at) = self.window.place("hero_inventory").map(|p| p.point() + corner) else { return (None, None) };
        let Some(name) = figure_name(hero) else { return (None, None) };
        if self.figure.as_ref().is_none_or(|(shown, _)| *shown != name) {
            let figure = Layers::load(scene.res, &format!("dialog.army.{name}"));
            self.figure = figure.map_err(|e| log::error!("{e}")).ok().map(|f| (name, f));
        }
        let Some((_, figure)) = &self.figure else { return (None, None) };
        figure.draw(&ui.screen, "Background", at);
        for (number, artifact) in hero.equipped.iter().enumerate() {
            let (Some(artifact), Some(place)) = (*artifact, figure.place(PLACES[number])) else { continue };
            let place = place.offset(at);
            self.draw_artifact(&ui.screen, artifact, place.point());
            let response = ui.clickable(("worn", number), place);
            if response.hovered {
                hovered = Some(artifact);
            }
            if response.clicked {
                order = Some(WindowOrder::TakeOff(number));
            }
        }
        (hovered, order)
    }

    /// The same for the backpack. More than ten things are scrolled by the arrows beside it.
    fn show_backpack(&mut self, hero: &Hero, ui: &mut Ui, corner: Vec2) -> (Option<usize>, Option<WindowOrder>) {
        let (mut hovered, mut order) = (None, None);
        let rows = hero.backpack.len().div_ceil(2);
        let last = rows.saturating_sub(SHOWN / 2);
        self.window.draw(&ui.screen, "Up_Disabled", corner);
        if last > 0 {
            if ui.clickable("backpack_up", ARROW_UP.offset(corner)).clicked {
                self.row = self.row.saturating_sub(1);
            }
            if ui.clickable("backpack_down", ARROW_DOWN.offset(corner)).clicked {
                self.row += 1;
            }
        }
        // also when another hero with fewer things is shown now
        self.row = self.row.min(last);
        for (i, &artifact) in hero.backpack.iter().enumerate().skip(self.row * 2).take(SHOWN) {
            let cell = format!("backpack {} slot", i - self.row * 2 + 1);
            let Some(place) = self.window.place(&cell).map(|p| p.offset(corner)) else { continue };
            self.draw_artifact(&ui.screen, artifact, place.point());
            let response = ui.clickable(("backpack", i), place);
            if response.hovered {
                hovered = Some(artifact);
            }
            if response.clicked {
                order = Some(WindowOrder::PutOn(i));
            }
        }
        (hovered, order)
    }

    fn draw_artifact(&self, screen: &Screen, artifact: usize, at: Vec2) {
        let Some(keyword) = KEYWORDS.get(artifact) else { return };
        // each picture is in one group only, and `draw` skips a picture that isn't there
        for icons in &self.artifacts {
            icons.draw(screen, keyword, at);
        }
    }

    /// The seven members in their rings; a click on a hero shows that one.
    fn show_members(
        &self,
        army: &Army,
        shown: usize,
        scene: &Scene,
        portraits: &mut Portraits,
        ui: &mut Ui,
        corner: Vec2,
    ) -> Option<WindowOrder> {
        let mut order = None;
        for (slot, member) in army.slots.iter().enumerate() {
            let at = corner + RINGS + vec2(slot as f32 * RING_STEP, 0.);
            let Some(place) = self.rings.place("portrait").map(|p| p.offset(at)) else { continue };
            let mut look = if slot == shown { "_Highlight" } else { "" };
            let mut text = String::new();
            match member {
                None => {}
                Some(Slot::Creatures(s)) => {
                    portraits.draw_creature(scene.res, &ui.screen, s.creature, PortraitSize::Small, place.center());
                    text = s.count.to_string();
                }
                Some(Slot::Hero(h)) => {
                    portraits.draw_hero(scene.res, &ui.screen, h, PortraitSize::Small, place.center());
                    let response = ui.clickable(("member", slot), place);
                    if response.hovered {
                        look = "_Highlight";
                    }
                    if response.clicked {
                        order = Some(WindowOrder::Choose(slot));
                    }
                }
            }
            let ring = match slot {
                0 => "Left",
                6 => "Right",
                _ => "Middle",
            };
            self.rings.draw(&ui.screen, &format!("{ring}{look}"), at);
            if let Some(line) = self.rings.place("number_text").map(|p| p.offset(at)) {
                self.small.draw_centered(&ui.screen, &text, line, Ink::PLAIN);
            }
        }
        order
    }
}

/// The combat movement of every hero, in steps (`32a1f0`).
const HERO_MOVE: i32 = 24;

/// The resource with the figure of a hero of its class and gender.
fn figure_name(hero: &Hero) -> Option<String> {
    // the figures are called as the models on the map, `hero.life_might_male`
    let model = adv_model_name(hero.class.try_into().ok()?, hero.male.into())?;
    model.strip_prefix("hero.").map(str::to_string)
}

/// The morale of a hero before a battle: what its army and its own artifacts give. Artifacts
/// of other heroes, which may add to it, are counted when a battle starts.
pub fn morale(hero: &Hero, army: &Army, tables: &Tables) -> i32 {
    let own = |hero: &Hero| BASE_CLASSES.get(hero.class).map_or(0, |c| c.alignment);
    let members = army.slots.iter().flatten().filter_map(|member| {
        Some(match member {
            Slot::Hero(h) => ArmyMember { alignment: own(h), count: 1, undead: false },
            Slot::Creatures(s) => ArmyMember {
                alignment: tables.creatures.get(s.creature)?.alignment,
                count: s.count,
                undead: of_creature(s.creature).contains(&abilities::UNDEAD),
            },
        })
    });
    let members: Vec<ArmyMember> = members.collect();
    let worn = sum(hero, |does| if let Does::Morale(n) = does { Some(n) } else { None });
    (army_morale(own(hero), &members) + worn).clamp(-10, 10)
}
