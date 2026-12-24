//! Interface units and their place in the window.
//!
//! Three kinds of pixels meet here. The display has real pixels. macroquad measures the
//! window and the mouse in points, which are 2 real pixels each on a Retina display. The
//! interface is laid out in units: one unit is one pixel of the game's pictures. A unit always
//! covers a whole number of real pixels, so pictures and letters stay sharp.

use macroquad::prelude::*;

/// The smallest screen the original's windows are made for.
const SMALLEST: Vec2 = vec2(800., 600.);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    /// Size of the window in units: at least 800x600, unless the window has fewer pixels.
    pub size: Vec2,
    /// Window points in one unit.
    pub scale: f32,
}

impl Screen {
    /// The interface for a window of this many points, with `dpi` real pixels in a point:
    /// as large as it gets while 800x600 units still fit.
    pub fn new(window: Vec2, dpi: f32) -> Screen {
        let pixels = window * dpi;
        // The small addition keeps a rounding error from losing a whole step.
        let fits = (pixels / SMALLEST).min_element() + 0.001;
        let scale = fits.floor().max(1.) / dpi;
        Screen { size: window / scale, scale }
    }

    /// The screen of the current frame.
    pub fn current() -> Screen {
        Screen::new(vec2(screen_width(), screen_height()), screen_dpi_scale())
    }

    /// A window point (such as the mouse position) in units.
    pub fn to_units(&self, point: Vec2) -> Vec2 {
        point / self.scale
    }

    /// A rectangle in units as window points, for drawing.
    pub fn to_window(&self, r: Rect) -> Rect {
        Rect::new(r.x * self.scale, r.y * self.scale, r.w * self.scale, r.h * self.scale)
    }

    /// Fill a rectangle given in units.
    pub fn fill(&self, r: Rect, color: Color) {
        let r = self.to_window(r);
        draw_rectangle(r.x, r.y, r.w, r.h, color);
    }

    /// A band across the top of the screen, `height` units high.
    pub fn top_band(&self, height: f32) -> Rect {
        Rect::new(0., 0., self.size.x, height)
    }

    /// A band across the bottom of the screen, `height` units high.
    pub fn bottom_band(&self, height: f32) -> Rect {
        Rect::new(0., self.size.y - height, self.size.x, height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real pixels in a unit.
    fn pixels(window: (f32, f32), dpi: f32) -> f32 {
        Screen::new(window.into(), dpi).scale * dpi
    }

    #[test]
    fn a_unit_is_a_whole_number_of_pixels() {
        assert_eq!(pixels((800., 600.), 1.), 1.);
        assert_eq!(pixels((1280., 800.), 1.), 1.);
        assert_eq!(pixels((1280., 800.), 2.), 2.); // Retina: 2560x1600 pixels
        assert_eq!(pixels((1800., 1169.), 2.), 3.);
        assert_eq!(pixels((3840., 2160.), 1.), 3.);
        assert_eq!(pixels((1600., 1200.), 1.5), 3.); // a fractional display scale
        assert_eq!(pixels((400., 300.), 1.), 1.); // never smaller than the pictures
    }

    #[test]
    fn the_game_s_windows_fit() {
        for (w, h, dpi) in [(800., 600., 1.), (1280., 800., 2.), (1800., 1169., 2.), (1920., 1080., 1.25)] {
            let size = Screen::new(vec2(w, h), dpi).size;
            assert!(size.x >= 799.9 && size.y >= 599.9, "{w}x{h} at {dpi}: {size}");
        }
    }

    #[test]
    fn the_mouse_hits_what_is_drawn() {
        // the corners of an element, as drawn in the window, are the element's own corners
        let r = Rect::new(700., 520., 90., 40.);
        for (w, h, dpi) in [(1280., 800., 2.), (1800., 1169., 2.), (1920., 1080., 1.25), (1000., 700., 1.)] {
            let screen = Screen::new(vec2(w, h), dpi);
            let drawn = screen.to_window(r);
            for (point, unit) in [(drawn.point(), r.point()), (drawn.point() + drawn.size(), r.point() + r.size())] {
                assert!((screen.to_units(point) - unit).length() < 0.01);
            }
        }
    }
}
