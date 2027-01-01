//! The upper part of the army window when it shows a hero: numbers, skills, what it wears and what lies in its backpack. The
//! pictures are the game's own (`dialog.army.*`).
//!
//! A click on a thing in the backpack puts it on, a click on a worn one takes it off (our own
//! way). As in the game, things can be dragged with the mouse, to the ring of another hero in
//! the rows below, which belong to [`crate::army_window`].

use h4_formats::archive::Resources;
use h4_rules::abilities::{self, of_creature};
use h4_rules::artifact_effects::{sum, Does};
use h4_rules::artifacts::{KEYWORDS, SLOTS as PLACES};
use h4_rules::battle::morale::{army_morale, ArmyMember};
use h4_rules::hero_stats::{stats_of_hero, SKILLS};
use h4_rules::heroes::{adv_model_name, BASE_CLASSES, CLASSES};
use h4_rules::skills::{primary_of, PRIMARY};
use h4_rules::tables::Tables;
use h4_state::army::{Army, Hero, Skill, Slot};
use h4_ui::{font_for_height, ButtonLook, Ink, Layers, Screen, TextFont, Ui, WidgetId};
use macroquad::prelude::{vec2, Rect, Vec2};

use crate::portraits::{PortraitSize, Portraits};
use crate::skill_icons::SkillIcons;
use crate::texts::Texts;
use crate::windows::{Scene, WindowOrder};

/// A description and where it goes.
pub type Note = (String, Rect);

/// Where the descriptions go: over the skills and down to the edge, as some are long, or over
/// the figure of the hero.
pub const OVER_SKILLS: Rect = Rect::new(24., 160., 240., 400.);
const OVER_FIGURE: Rect = Rect::new(270., 155., 284., 290.);

/// Things of the backpack that are seen at once, in two columns.
const SHOWN: usize = 10;
/// The arrows of the backpack's scroll bar.
const ARROW_UP: Rect = Rect::new(560., 172., 32., 32.);
const ARROW_DOWN: Rect = Rect::new(560., 330., 32., 34.);

/// Artifacts on the body and in the backpack, for the mouse.
pub const WORN: &str = "worn";
pub const BACKPACK: &str = "backpack";

pub struct HeroWindow {
    /// The whole army window.
    pub window: Layers,
    /// Pictures of luck and morale, 34 units wide.
    pub fortune: Layers,
    /// Pictures of artifacts, in the groups of the game's table.
    artifacts: Vec<Layers>,
    /// The figure of the hero shown last, with the places for artifacts, by its name.
    figure: Option<(String, Layers)>,
    pub texts: Texts,
    pub small: TextFont,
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
            fortune: Layers::load(res, "icons.morale.34")?,
            artifacts,
            figure: None,
            texts: Texts::load(res)?,
            small: TextFont::load(res, font_for_height(14))?,
            skills: SkillIcons::default(),
            row: 0,
        })
    }

    /// The upper part of the army window for a hero. Besides the order, the text about what is
    /// under the mouse, which goes over everything else.
    pub fn show(
        &mut self,
        hero: &Hero,
        army: &Army,
        scene: &Scene,
        portraits: &mut Portraits,
        ui: &mut Ui,
        corner: Vec2,
    ) -> (Option<WindowOrder>, Option<Note>) {
        for part in ["Hero_Background", "Skill_Frame"] {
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
        if let Some(book) = self.window.place("SpellBook_Released").map(|p| p.offset(corner)) {
            let (look, opened) = ui.button("hero_book", book, true);
            let picture = match look {
                ButtonLook::Pressed => "SpellBook_Pressed",
                ButtonLook::Highlighted => "SpellBook_Highlighted",
                _ => "SpellBook_Released",
            };
            self.window.draw(&ui.screen, picture, corner);
            order = order.or(opened.then_some(WindowOrder::Spells));
        }
        // nothing is explained while something is carried
        (order, note.filter(|_| ui.dragged().is_none()))
    }

    /// The artifact that the mouse drags out of this window.
    pub fn draw_dragged(&self, hero: &Hero, ui: &Ui) {
        let artifact = match ui.dragged() {
            Some(WidgetId(WORN, place)) => hero.equipped.get(place).copied().flatten(),
            Some(WidgetId(BACKPACK, index)) => hero.backpack.get(index).copied(),
            _ => None,
        };
        if let Some(artifact) = artifact {
            self.draw_artifact(&ui.screen, artifact, ui.pointer() - Vec2::splat(22.));
        }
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
            let response = ui.drag_place((WORN, number), place).response;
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
            let response = ui.drag_place((BACKPACK, i), place).response;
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
    let alignment = BASE_CLASSES.get(hero.class).map_or(0, |c| c.alignment);
    let worn = sum(hero, |does| if let Does::Morale(n) = does { Some(n) } else { None });
    (company_morale(alignment, army, tables) + worn).clamp(-10, 10)
}

/// What an army as a whole gives to a member of this alignment.
pub fn company_morale(alignment: usize, army: &Army, tables: &Tables) -> i32 {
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
    army_morale(alignment, &members)
}
