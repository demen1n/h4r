//! The question of a shipyard: buy a ship? One of the map asks with the words of its own
//! (`69850`), that of a town with others (`4b9090`); both may have to say that there is no room in
//! the water or not enough money. The rules are in [`h4_rules::ships`].
//!
//! The words, the frame and the buttons are the game's; the size is ours, and the town's
//! shipyard has a window with a picture there.

use h4_formats::archive::Resources;
use h4_rules::ships::{self, ShipError, PRICE};
use h4_state::map::{Content, ObjectId};
use h4_ui::{Align, Button, Ink, Layers, Ui};
use macroquad::prelude::{is_key_pressed, vec2, KeyCode, Rect};

use crate::leave_window::draw_frame;
use crate::texts::{fill, Texts};
use crate::windows::{Scene, WindowOrder};

const WIDTH: f32 = 460.;
/// From the frame to the text, and to the buttons below it.
const PADDING: f32 = 30.;

pub struct ShipWindow {
    frame: Layers,
    ok: Button,
    cancel: Button,
}

/// What a shipyard says, and whether it is a question.
fn words(object: ObjectId, scene: &Scene, texts: &Texts) -> (String, bool) {
    let answer = ships::can_buy(scene.state, object);
    let in_town = scene.state.object(object).is_some_and(|o| matches!(o.content, Content::Town(_)));
    let name = |key: &'static str| texts.get(key).to_lowercase();
    let price = format!("{}: {}, {}: {}", name("Gold.View_World"), PRICE[0], name("Wood.View_World"), PRICE[1]);
    let text = match answer {
        // only a script asks the shipyard of somebody else
        Err(ShipError::NotYours) => texts.get("town_cannot_build_boat_in_enemy.misc").into(),
        Ok(_) if in_town => format!("{}\n{price}", texts.get("town_buy_boat.misc")),
        Err(ShipError::NoRoom) if in_town => texts.get("town_no_place_for_boat.misc").into(),
        Err(ShipError::TooExpensive) if in_town => format!("{}\n{price}", texts.get("town_no_money_for_boat.misc")),
        answer => {
            let key = match answer {
                Ok(_) => "initial",
                Err(ShipError::NoRoom) => "full",
                Err(_) => "denied",
            };
            fill(texts.object("shipyard", "", key), &[("material_list", &price)])
        }
    };
    (text, answer.is_ok())
}

impl ShipWindow {
    pub fn load(res: &Resources) -> Result<ShipWindow, String> {
        Ok(ShipWindow {
            frame: Layers::load(res, "dialog.generic")?,
            ok: Button::load(res, "ok")?,
            cancel: Button::load(res, "cancel")?,
        })
    }

    /// Draws the window and tells the answer, if one is given in this frame.
    pub fn show(&self, object: ObjectId, scene: &Scene, texts: &Texts, ui: &mut Ui) -> Option<WindowOrder> {
        let (text, asks) = words(object, scene, texts);
        let font = &scene.fonts.title;
        let button = self.ok.area(vec2(0., 0.)).size();
        let inside = vec2(WIDTH - 2. * PADDING, font.lines(&text, WIDTH - 2. * PADDING) as f32 * font.line_height() + 8.);
        let size = vec2(WIDTH, inside.y + button.y + 3. * PADDING);
        let corner = ((ui.screen.size - size) / 2.).floor();
        draw_frame(&self.frame, &ui.screen, Rect::new(corner.x, corner.y, size.x, size.y));
        font.draw_in(&ui.screen, &text, Rect::new(corner.x + PADDING, corner.y + PADDING, inside.x, inside.y), Align::Center, Ink::RAISED);

        let at = |middle: f32| (corner + vec2(size.x * middle - button.x / 2., size.y - PADDING - button.y)).floor();
        let (ok, cancel) = if asks { (at(0.3), Some(at(0.7))) } else { (at(0.5), None) };
        let (look, clicked) = ui.button("ship_ok", self.ok.area(ok), true);
        self.ok.draw(&ui.screen, ok, look);
        let agreed = clicked || asks && is_key_pressed(KeyCode::Y) || ui.keys_are_free() && is_key_pressed(KeyCode::Enter);
        let refused = cancel.is_some_and(|at| {
            let (look, clicked) = ui.button("ship_cancel", self.cancel.area(at), true);
            self.cancel.draw(&ui.screen, at, look);
            clicked || is_key_pressed(KeyCode::N)
        });
        match (agreed, refused) {
            (true, _) if asks => Some(WindowOrder::Agree),
            (true, _) | (_, true) => Some(WindowOrder::Refuse),
            _ => None,
        }
    }
}
