//! What an army on a ship has found in the sea: flotsam, a chest, somebody who was saved, a
//! message in a bottle. The object is gone by then, so the window gets what it was. Nothing is
//! asked. The rules are in [`h4_rules::sea_finds`].
//!
//! The words, the frame, the pictures and the button are the game's; the sizes are ours.

use h4_formats::archive::Resources;
use h4_rules::artifacts::KEYWORDS;
use h4_state::map::SeaFind;
use h4_ui::{Align, Button, Ink, Layers, Ui};
use macroquad::prelude::{is_key_pressed, vec2, KeyCode, Rect};

use crate::leave_window::draw_frame;
use crate::texts::{fill, Texts};
use crate::windows::{Scene, WindowOrder, MATERIALS};

const WIDTH: f32 = 460.;
/// From the frame to the text, and around the button.
const PADDING: f32 = 30.;
const TITLE: f32 = 36.;
/// A picture of the larger kind and a line below it.
const PICTURE: f32 = 64.;
const CAPTION: f32 = 22.;
/// From the middle of one picture to the next.
const STEP: f32 = 120.;

pub struct SeaFindWindow {
    frame: Layers,
    ok: Button,
    materials: Layers,
    /// In the groups of the game's table; each picture is in one of them.
    artifacts: Vec<Layers>,
}

/// Something in the window: its picture's name, and the line below it.
type Picture = (&'static str, String);

/// The title (may be empty) and the words of the game, and what has been found.
fn words(find: &SeaFind, texts: &Texts) -> (String, String, Vec<Picture>) {
    let artifact = |id: usize| texts.artifact(id).map_or("?", |a| a.name.as_str());
    let (kind, variety, key) = match find {
        SeaFind::Flotsam { .. } => ("flotsam", "", "initial"),
        SeaFind::GoldChest { .. } => ("treasure", "sea_chest", "gold"),
        SeaFind::ArtifactChest { .. } => ("treasure", "sea_chest", "artifact"),
        SeaFind::Survivor { .. } => ("shipwreck_survivor", "", "initial"),
        SeaFind::Bottle { .. } => ("ocean_bottle", "", "name"),
    };
    // the game puts none over gold from a chest and over a message
    let title = match find {
        SeaFind::GoldChest { .. } | SeaFind::Bottle { .. } => String::new(),
        _ => texts.object(kind, variety, "name").to_string(),
    };
    let told = texts.object(kind, variety, key);
    // in the order of the game's materials; what isn't there isn't named
    let materials: Vec<(usize, i32)> = match *find {
        SeaFind::Flotsam { gold, wood } => vec![(0, gold), (1, wood)],
        SeaFind::GoldChest { gold } => vec![(0, gold)],
        _ => Vec::new(),
    };
    let materials: Vec<(usize, i32)> = materials.into_iter().filter(|&(_, amount)| amount > 0).collect();
    let amounts: Vec<String> = materials.iter().map(|&(m, amount)| format!("{amount} {}", texts.get(["gold", "wood"][m]))).collect();
    let amounts = amounts.join(&format!(" {} ", texts.get("and.dialog")));
    let text = match find {
        // the longer name first: it begins with the other one
        SeaFind::Flotsam { .. } | SeaFind::GoldChest { .. } => fill(told, &[("material_list", &amounts), ("material", &amounts)]),
        SeaFind::ArtifactChest { artifact: id } | SeaFind::Survivor { artifact: id } => {
            fill(told, &[("an_artifact", artifact(*id)), ("artifact_name", artifact(*id))])
        }
        // The game shows an empty window then. It has these words for a sign without any.
        SeaFind::Bottle { text } if text.trim().is_empty() => texts.get("blank_message.misc").into(),
        SeaFind::Bottle { text } => text.clone(),
    };
    let pictures = match *find {
        SeaFind::ArtifactChest { artifact: id } | SeaFind::Survivor { artifact: id } => {
            KEYWORDS.get(id).map(|keyword| (*keyword, artifact(id).to_string())).into_iter().collect()
        }
        _ => materials.into_iter().map(|(m, amount)| (MATERIALS[m], amount.to_string())).collect(),
    };
    (title, text, pictures)
}

impl SeaFindWindow {
    pub fn load(res: &Resources) -> Result<SeaFindWindow, String> {
        let mut artifacts = Vec::new();
        for group in ["armor", "item", "weapon", "special"] {
            artifacts.push(Layers::load(res, &format!("icons.artifacts.{group}"))?);
        }
        Ok(SeaFindWindow {
            frame: Layers::load(res, "dialog.generic")?,
            ok: Button::load(res, "ok")?,
            materials: Layers::load(res, "icons.materials.64")?,
            artifacts,
        })
    }

    /// Draws the window and tells when it is to be closed.
    pub fn show(&self, find: &SeaFind, scene: &Scene, texts: &Texts, ui: &mut Ui) -> Option<WindowOrder> {
        let (title, text, pictures) = words(find, texts);
        let font = &scene.fonts.title;
        let button = self.ok.area(vec2(0., 0.)).size();
        let inside = vec2(WIDTH - 2. * PADDING, font.lines(&text, WIDTH - 2. * PADDING) as f32 * font.line_height() + 8.);
        let shown = if pictures.is_empty() { 0. } else { PICTURE + CAPTION + PADDING / 2. };
        let heading = if title.is_empty() { 0. } else { TITLE };
        // a map maker may write more than fits: the button stays on the screen
        let height = (heading + inside.y + shown + button.y + 3. * PADDING).min(ui.screen.size.y);
        let corner = ((ui.screen.size - vec2(WIDTH, height)) / 2.).floor();
        draw_frame(&self.frame, &ui.screen, Rect::new(corner.x, corner.y, WIDTH, height));
        let line = Rect::new(corner.x + PADDING, corner.y + PADDING, inside.x, heading);
        font.draw_in(&ui.screen, &title, line, Align::Center, Ink::RAISED);
        let below_title = Rect::new(line.x, line.bottom(), inside.x, inside.y);
        font.draw_in(&ui.screen, &text, below_title, Align::Center, Ink::RAISED);

        let left = corner.x + (WIDTH - STEP * (pictures.len().max(1) - 1) as f32) / 2.;
        for (i, (name, caption)) in pictures.iter().enumerate() {
            let middle = vec2(left + i as f32 * STEP, below_title.bottom() + PICTURE / 2.);
            for layers in self.artifacts.iter().chain([&self.materials]) {
                if let Some(picture) = layers.place(name) {
                    layers.draw(&ui.screen, name, (middle - picture.size() / 2. - picture.point()).floor());
                }
            }
            // the name of an artifact is long, but then it is alone
            let width = if pictures.len() == 1 { inside.x } else { STEP };
            let place = Rect::new(middle.x - width / 2., middle.y + PICTURE / 2., width, CAPTION);
            scene.fonts.text.draw_centered(&ui.screen, caption, place, Ink::RAISED);
        }

        let at = vec2(corner.x + (WIDTH - button.x) / 2., corner.y + height - PADDING - button.y).floor();
        let (look, clicked) = ui.button("sea_find_ok", self.ok.area(at), true);
        self.ok.draw(&ui.screen, at, look);
        (clicked || ui.keys_are_free() && is_key_pressed(KeyCode::Enter)).then_some(WindowOrder::Close)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use h4_formats::archive::data_dir;

    /// The game has words and pictures for everything that floats. Skipped without the game.
    #[test]
    fn the_game_has_words_and_pictures() {
        let dir = data_dir(None);
        if !dir.is_dir() {
            println!("skipped: no game data at {}", dir.display());
            return;
        }
        let res = Resources::open(dir).unwrap();
        let (texts, window) = (Texts::load(&res).unwrap(), SeaFindWindow::load(&res).unwrap());
        let told = |find: SeaFind, pictures: usize| {
            let (title, text, shown) = words(&find, &texts);
            assert_eq!(title.is_empty(), matches!(find, SeaFind::GoldChest { .. } | SeaFind::Bottle { .. }));
            assert!(!text.is_empty() && !text.contains('%') && !text.contains("initial"), "{find:?}: {text}");
            assert_eq!(shown.len(), pictures, "{find:?}");
            for (name, _) in shown {
                assert!(window.artifacts.iter().chain([&window.materials]).any(|l| l.place(name).is_some()), "no picture of {name}");
            }
            text
        };
        assert!(told(SeaFind::Flotsam { gold: 300, wood: 7 }, 2).contains("300"));
        assert!(!told(SeaFind::Flotsam { gold: 0, wood: 10 }, 1).contains("0 з"), "no gold isn't named");
        assert!(told(SeaFind::GoldChest { gold: 1500 }, 1).contains("1500"));
        told(SeaFind::ArtifactChest { artifact: 7 }, 1);
        told(SeaFind::Survivor { artifact: 7 }, 1);
        assert_eq!(told(SeaFind::Bottle { text: "north".into() }, 0), "north");
        told(SeaFind::Bottle { text: String::new() }, 0);
    }
}
