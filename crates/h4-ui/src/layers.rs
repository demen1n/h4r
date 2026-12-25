//! The game's windows. A window is stored as a resource of named layers (`layers.*`), each
//! with its place in the window. Some are pictures to draw; others are only rectangles that
//! tell where something goes: a button, a text, a portrait. Those have an outline drawn into
//! them for the artists, which must not be shown.

use std::cell::OnceCell;
use std::collections::HashMap;

use h4_formats::archive::Resources;
use h4_formats::sprite::{read_bitmap_group, Layer};
use macroquad::prelude::*;

use crate::{Response, Screen};

/// The layers of one resource, by name. Upper and lower case are the same, the game's files
/// mix them.
pub struct Layers {
    layers: HashMap<String, Placed>,
}

struct Placed {
    layer: Layer,
    /// Made when first drawn: most layers of a window are only places.
    texture: OnceCell<Texture2D>,
}

impl Layers {
    /// Load `layers.<name>`, such as `combat.1024`.
    pub fn load(res: &Resources, name: &str) -> Result<Layers, String> {
        let data = res.read(&format!("layers.{name}.h4d")).map_err(|e| e.to_string())?;
        let layers = read_bitmap_group(&data).map_err(|e| format!("layers {name}: {e}"))?;
        let named = |layer: Layer| (layer.name.to_lowercase(), Placed { layer, texture: OnceCell::new() });
        Ok(Layers { layers: layers.into_iter().map(named).collect() })
    }

    /// Where a layer is in its window. `None` if the window has no such layer.
    pub fn place(&self, name: &str) -> Option<Rect> {
        let r = self.layers.get(&name.to_lowercase())?.layer.rect;
        Some(Rect::new(r.left as f32, r.top as f32, r.width() as f32, r.height() as f32))
    }

    /// Draw a layer at its place in the window whose top left corner is at `window`, in
    /// units. Does nothing if there is no such layer.
    pub fn draw(&self, screen: &Screen, name: &str, window: Vec2) {
        if let Some(place) = self.place(name) {
            self.draw_part(screen, name, Rect::new(0., 0., place.w, place.h), window + place.point());
        }
    }

    /// Draw a part of a layer's picture, given in the picture's own pixels, at a point.
    pub fn draw_part(&self, screen: &Screen, name: &str, part: Rect, at: Vec2) {
        self.draw_resized(screen, name, part, Rect::new(at.x, at.y, part.w, part.h));
    }

    /// The same, but make the part as large as `to`. For the rare place that the game has
    /// no picture of the right size for.
    pub fn draw_resized(&self, screen: &Screen, name: &str, part: Rect, to: Rect) {
        let Some(placed) = self.layers.get(&name.to_lowercase()) else { return };
        let (width, height) = (placed.layer.rect.width(), placed.layer.rect.height());
        // the size of a texture is 16 bits; none of the game's pictures is that large
        let (Ok(w), Ok(h)) = (u16::try_from(width), u16::try_from(height)) else { return };
        if w == 0 || h == 0 {
            return;
        }
        let texture = placed.texture.get_or_init(|| {
            let texture = Texture2D::from_rgba8(w, h, &placed.layer.to_rgba());
            texture.set_filter(FilterMode::Nearest); // units are whole pixels
            texture
        });
        let to = screen.to_window(Rect::new(to.x.round(), to.y.round(), to.w, to.h));
        let params = DrawTextureParams { dest_size: Some(to.size()), source: Some(part), ..Default::default() };
        draw_texture_ex(texture, to.x, to.y, WHITE, params);
    }
}

/// The four pictures of a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonLook {
    #[default]
    Released,
    Highlighted,
    Pressed,
    Disabled,
}

impl ButtonLook {
    /// As in the game (rva `1a0cd0`, `1a0a50`): pressed only while the mouse is on it. The
    /// keyboard focus, which the game doesn't have, looks like the mouse being there.
    pub fn of(response: Response) -> ButtonLook {
        if response.held && response.hovered {
            ButtonLook::Pressed
        } else if response.hovered || response.focused {
            ButtonLook::Highlighted
        } else {
            ButtonLook::Released
        }
    }

    /// The name of its layer.
    fn layer(self) -> &'static str {
        match self {
            ButtonLook::Released => "released",
            ButtonLook::Highlighted => "highlighted",
            ButtonLook::Pressed => "pressed",
            ButtonLook::Disabled => "disabled",
        }
    }
}

/// The pictures of one button. [`crate::Ui::button`] tells which of them to draw.
pub struct Button {
    layers: Layers,
    size: Vec2,
}

impl Button {
    /// Load `layers.button.<name>`, such as `combat.wait`.
    pub fn load(res: &Resources, name: &str) -> Result<Button, String> {
        let layers = Layers::load(res, &format!("button.{name}"))?;
        let released = layers.place(ButtonLook::Released.layer()).ok_or(format!("button {name} has no picture"))?;
        Ok(Button { layers, size: released.size() })
    }

    /// Its area when its top left corner is at a point. The window's place for the button
    /// gives only that corner: its size is often a little different.
    pub fn area(&self, corner: Vec2) -> Rect {
        Rect::new(corner.x, corner.y, self.size.x, self.size.y)
    }

    pub fn draw(&self, screen: &Screen, corner: Vec2, look: ButtonLook) {
        self.layers.draw(screen, look.layer(), corner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_is_pressed_only_under_the_mouse() {
        let look = |hovered, held, focused| ButtonLook::of(Response { hovered, held, focused, clicked: false });
        assert_eq!(look(false, false, false), ButtonLook::Released);
        assert_eq!(look(true, false, false), ButtonLook::Highlighted);
        assert_eq!(look(true, true, true), ButtonLook::Pressed);
        // dragged off with the button down
        assert_eq!(look(false, true, false), ButtonLook::Released);
        assert_eq!(look(false, false, true), ButtonLook::Highlighted);
    }
}
