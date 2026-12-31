//! The window about leaving a battle: "are you sure?", why it can't be done, or whether the
//! enemy may buy itself off. The words are the game's, its frame too (`dialog.generic`); the
//! size is ours, the game fits it to the text.

use h4_formats::archive::Resources;
use h4_rules::leaving::{Escape, Leaving, Refusal};
use h4_ui::{Align, Button, ButtonLook, Ink, Layers, Screen, TextFont, Ui};
use macroquad::prelude::{is_key_pressed, vec2, KeyCode, Rect, Vec2};

use crate::texts::Texts;

const SIZE: Vec2 = vec2(440., 230.);
/// From the frame to the text, and to the buttons below it.
const PADDING: f32 = 30.;

/// What the screen of a battle takes from the map besides the battle.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// The colors of the players, the attacker's first.
    pub colors: [&'static str; 2],
    /// The town each side would go to, the attacker's first.
    pub refuges: [String; 2],
    /// The mine that the defenders have sworn to hold, by its material. `None` is a gate.
    pub mine: Option<usize>,
}

/// What the window says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    /// Does the player really want to leave so?
    Sure(Leaving),
    /// Does the player let the enemy go for its gold?
    Mercy,
    /// Nothing to answer: this is why the army stays.
    Refused,
}

pub struct LeaveWindow {
    frame: Layers,
    ok: Button,
    cancel: Button,
    looks: [ButtonLook; 2],
    font: TextFont,
    /// What is on screen.
    open: Option<(Question, String)>,
}

impl LeaveWindow {
    pub fn load(res: &Resources) -> Result<LeaveWindow, String> {
        Ok(LeaveWindow {
            frame: Layers::load(res, "dialog.generic")?,
            ok: Button::load(res, "ok")?,
            cancel: Button::load(res, "cancel")?,
            looks: [ButtonLook::default(); 2],
            font: TextFont::load(res, "prose_antique.20")?,
            open: None,
        })
    }

    pub fn show(&mut self, question: Question, text: String) {
        log::info!("{text}");
        self.open = Some((question, text));
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The window closes; what it was about.
    pub fn close(&mut self) -> Option<Question> {
        self.open.take().map(|(question, _)| question)
    }

    fn area(screen: &Screen) -> Rect {
        let corner = ((screen.size - SIZE) / 2.).floor();
        Rect::new(corner.x, corner.y, SIZE.x, SIZE.y)
    }

    /// The top left corners of OK and of the other button. A mere message has only OK.
    fn button_corners(&self, screen: &Screen) -> (Vec2, Option<Vec2>) {
        let window = Self::area(screen);
        let size = self.ok.area(Vec2::ZERO).size();
        let at = |middle: f32| vec2(window.x + window.w * middle - size.x / 2., window.y + window.h - PADDING - size.y).floor();
        match &self.open {
            Some((Question::Refused, _)) => (at(0.5), None),
            _ => (at(0.3), Some(at(0.7))),
        }
    }

    /// The answer given in this frame, if any. The window takes the whole mouse.
    pub fn input(&mut self, ui: &mut Ui) -> Option<bool> {
        let (ok, cancel) = self.button_corners(&ui.screen);
        let (look, yes) = ui.button("leave_yes", self.ok.area(ok), true);
        self.looks[0] = look;
        let mut no = is_key_pressed(KeyCode::Escape) || is_key_pressed(KeyCode::N);
        if let Some(at) = cancel {
            let (look, clicked) = ui.button("leave_no", self.cancel.area(at), true);
            self.looks[1] = look;
            no |= clicked;
        }
        ui.cover(ui.screen.top_band(ui.screen.size.y));
        // Enter presses the button that Tab has chosen, if there is one
        let yes = yes || is_key_pressed(KeyCode::Y) || is_key_pressed(KeyCode::Enter) && ui.keys_are_free();
        (yes || no).then_some(!no)
    }

    pub fn draw(&self, screen: &Screen) {
        let Some((_, text)) = &self.open else { return };
        let window = Self::area(screen);
        self.draw_frame(screen, window);
        let (ok, cancel) = self.button_corners(screen);
        let inside = Rect::new(window.x + PADDING, window.y + PADDING, window.w - 2. * PADDING, ok.y - window.y - PADDING);
        self.font.draw_in(screen, text, inside, Align::Center, Ink::RAISED);
        self.ok.draw(screen, ok, self.looks[0]);
        if let Some(at) = cancel {
            self.cancel.draw(screen, at, self.looks[1]);
        }
    }

    /// The game's frame is made of four corners and four sides for a window of any size, and a
    /// square of parchment to lay out like tiles.
    fn draw_frame(&self, screen: &Screen, window: Rect) {
        let size = |name: &str| self.frame.place(name).map_or(Vec2::ZERO, |r| r.size());
        let edge = 6.; // the parchment goes under the frame
        let tile = size("background");
        let paper = Rect::new(window.x + edge, window.y + edge, window.w - 2. * edge, window.h - 2. * edge);
        lay_out(&self.frame, screen, "background", tile, paper);

        let (top_left, bottom_right) = (size("top_left"), size("bottom_right"));
        let (top_right, bottom_left) = (size("top_right"), size("bottom_left"));
        let (right, bottom) = (window.x + window.w, window.y + window.h);
        let [across, down] = [size("top"), size("left")];
        let sides = [
            ("top", across, Rect::new(window.x + top_left.x, window.y, window.w - top_left.x - top_right.x, across.y)),
            ("bottom", across, Rect::new(window.x + bottom_left.x, bottom - across.y, window.w - bottom_left.x - bottom_right.x, across.y)),
            ("left", down, Rect::new(window.x, window.y + top_left.y, down.x, window.h - top_left.y - bottom_left.y)),
            ("right", down, Rect::new(right - down.x, window.y + top_right.y, down.x, window.h - top_right.y - bottom_right.y)),
        ];
        for (name, tile, area) in sides {
            lay_out(&self.frame, screen, name, tile, area);
        }
        for (name, size, at) in [
            ("top_left", top_left, window.point()),
            ("top_right", top_right, vec2(right - top_right.x, window.y)),
            ("bottom_left", bottom_left, vec2(window.x, bottom - bottom_left.y)),
            ("bottom_right", bottom_right, vec2(right, bottom) - bottom_right),
        ] {
            self.frame.draw_part(screen, name, Rect::new(0., 0., size.x, size.y), at);
        }
    }
}

/// Fill an area with copies of a picture, cutting the last ones.
fn lay_out(layers: &Layers, screen: &Screen, name: &str, tile: Vec2, area: Rect) {
    if tile.x < 1. || tile.y < 1. {
        return; // there is no such picture
    }
    let mut y = 0.;
    while y < area.h {
        let mut x = 0.;
        while x < area.w {
            let part = Rect::new(0., 0., tile.x.min(area.w - x), tile.y.min(area.h - y));
            layers.draw_part(screen, name, part, area.point() + vec2(x, y));
            x += tile.x;
        }
        y += tile.y;
    }
}

/// "Are you sure?", with the town and the price.
pub fn sure_text(texts: &Texts, escape: &Escape, town: &str) -> String {
    let key = match escape.how {
        Leaving::Retreat => "wish_to_retreat.combat",
        Leaving::Surrender => "wish_to_surrender.combat",
    };
    texts.fill(key, &[("town_name", town), ("surrender_cost", &escape.price.to_string())])
}

/// Why an army can't leave (`17a470`, `17b0b0`). `hero` is the name of the one in shackles.
pub fn refusal_text(texts: &Texts, how: Leaving, refusal: Refusal, places: &Places, hero: &str) -> String {
    let retreat = how == Leaving::Retreat;
    let by_kind = |retreats, surrenders| texts.get(if retreat { retreats } else { surrenders }).to_string();
    match refusal {
        Refusal::Sworn(_) => {
            let key = if retreat { "retreat_override" } else { "surrender_override" };
            match places.mine {
                Some(material) => texts.object("mine", "", key).replace("%object_name", texts.mine(material)),
                None => texts.object("garrison", "", key).to_string(),
            }
        }
        Refusal::InTown => texts.get("no_retreat_from_town.combat").to_string(),
        Refusal::ToNeutral => texts.get("no_surrender_to_neutral.misc").to_string(),
        Refusal::TownsThreatened => by_kind("town_blocked_by_enemy_retreat.combat", "town_blocked_by_enemy_surrender.combat"),
        Refusal::TownsBlocked => by_kind("town_blocked_retreat.combat", "town_blocked_surrender.combat"),
        Refusal::TownTooNear => texts.get("town_too_close.combat").to_string(),
        // an army of nobody has no player to read this
        Refusal::NoTown | Refusal::NoOwner => by_kind("no_town_after_retreat.combat", "no_town_after_surrender.combat"),
        Refusal::Shackled { artifact, .. } => {
            let artifact = texts.artifact(artifact).map_or("", |a| a.name.as_str());
            texts.fill("shackles_prevent_retreat.misc", &[("hero_name", hero), ("an_artifact", artifact)])
        }
        Refusal::NoHeroes => texts.get("no_heroes.misc").to_string(),
        Refusal::TooExpensive { price } => format!("{} ({price})", texts.get("insufficient_gold.combat")),
    }
}
