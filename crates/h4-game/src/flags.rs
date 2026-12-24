//! The waving flags that show whose a town, a mine or a hero is: `animation.flags.<color>`.

use h4_formats::animation::Animation;
use h4_formats::archive::Resources;
use h4_state::Color;
use macroquad::prelude::*;

use crate::windows::COLORS;
use crate::Camera;

struct Flag {
    animation: Animation,
    pictures: Vec<Texture2D>,
}

/// One for each player color, and a gray one for what nobody owns yet.
pub struct Flags(Vec<Option<Flag>>);

impl Flags {
    pub fn load(res: &Resources) -> Flags {
        let flag = |name: &&str| {
            let read = |name: &str| Animation::read(&res.read(name)?);
            let animation = read(&format!("animation.Flags.{name}.h4d")).map_err(|e| log::error!("flag {name}: {e}")).ok()?;
            let area = animation.bounds()?;
            let pictures = (0..animation.pictures.len())
                .map(|i| {
                    let t = Texture2D::from_rgba8(area.width() as u16, area.height() as u16, &animation.picture(i, area));
                    t.set_filter(FilterMode::Nearest);
                    t
                })
                .collect();
            Some(Flag { animation, pictures })
        };
        Flags(COLORS.iter().chain(&["Gray"]).map(flag).collect())
    }

    /// `at`: the foot of the pole, in map pixels.
    pub fn draw(&self, camera: &Camera, color: Option<Color>, at: Vec2, time: f32) {
        let index = color.map_or(COLORS.len(), usize::from);
        let Some(Some(flag)) = self.0.get(index) else { return };
        let Some((x, y)) = flag.animation.corner() else { return };
        let step = (time * 1000. / f32::from(flag.animation.milliseconds.max(1))) as usize % flag.animation.steps.len().max(1);
        let Some(picture) = flag.animation.steps.get(step).and_then(|&i| flag.pictures.get(i)) else { return };
        let to = camera.to_screen(at + vec2(x as f32, y as f32));
        let size = Some(picture.size() * camera.zoom);
        draw_texture_ex(picture, to.x, to.y, WHITE, DrawTextureParams { dest_size: size, ..Default::default() });
    }
}
