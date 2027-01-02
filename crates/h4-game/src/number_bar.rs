//! The scroll bar with which a number is chosen (`control.horizontal_scroll`): how many creatures
//! are hired, or go to another place.

use h4_formats::archive::Resources;
use h4_ui::{Layers, Screen, Ui, WidgetId};
use macroquad::prelude::{is_key_down, is_key_pressed, KeyCode, Rect};

pub struct NumberBar(Layers);

/// The least and the largest number, and the one that is chosen now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub least: i32,
    pub most: i32,
    pub now: i32,
}

/// The parts of the bar: the arrows, what is between them, and how wide the thumb is.
struct Parts {
    less: Rect,
    more: Rect,
    track: Rect,
    thumb: f32,
}

impl NumberBar {
    pub fn load(res: &Resources) -> Result<NumberBar, String> {
        Layers::load(res, "control.horizontal_scroll").map(NumberBar)
    }

    fn parts(&self, place: Rect) -> Option<Parts> {
        let (up, down) = (self.0.place("up_released")?, self.0.place("down_released")?);
        let less = Rect::new(place.x, place.y, up.w, up.h);
        let more = Rect::new(place.right() - down.w, place.y, down.w, down.h);
        let track = Rect::new(less.right(), place.y, more.x - less.right(), up.h);
        Some(Parts { less, more, track, thumb: self.0.place("thumb")?.w })
    }

    /// The number that the mouse chooses in this frame, if it is another one.
    pub fn ask(&self, place: Rect, range: Range, ui: &mut Ui) -> Option<i32> {
        self.ask_one(0, place, range, ui)
    }

    /// The same where a window has several bars: each has a `number`.
    pub fn ask_one(&self, number: usize, place: Rect, range: Range, ui: &mut Ui) -> Option<i32> {
        let Parts { less, more, track, thumb } = self.parts(place)?;
        let mut new = range.now;
        if ui.clickable(WidgetId("number_less", number), less).clicked {
            new -= 1;
        }
        if ui.clickable(WidgetId("number_more", number), more).clicked {
            new += 1;
        }
        // (a click beside the thumb moves it by a fifth in the game)
        if ui.clickable(WidgetId("number_track", number), track).held {
            let along = ((ui.pointer().x - track.x - thumb / 2.) / (track.w - thumb).max(1.)).clamp(0., 1.);
            new = range.least + (along * (range.most - range.least) as f32).round() as i32;
        }
        range.changed_to(new)
    }

    pub fn draw(&self, screen: &Screen, place: Rect, range: Range) {
        let Some(Parts { less, more, track, thumb }) = self.parts(place) else { return };
        let picture = |name: &str, area: Rect| self.0.draw_part(screen, name, Rect::new(0., 0., area.w, area.h), area.point());
        let mut x = track.x;
        while let Some(middle) = self.0.place("background").filter(|_| x < track.right()) {
            let width = middle.w.min(track.right() - x);
            picture("background", Rect::new(x, track.y, width, middle.h));
            x += width;
        }
        picture("up_released", less);
        picture("down_released", more);
        if let Some(place) = self.0.place("thumb") {
            let along = (range.now - range.least) as f32 / (range.most - range.least).max(1) as f32;
            picture("thumb", Rect::new((track.x + along * (track.w - thumb).max(0.)).floor(), track.y + place.y, place.w, place.h));
        }
    }
}

impl Range {
    /// The same with the arrow keys; Shift makes larger steps.
    pub fn ask_keys(self) -> Option<i32> {
        let step = if is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift) { 10 } else { 1 };
        let way = i32::from(is_key_pressed(KeyCode::Right)) - i32::from(is_key_pressed(KeyCode::Left));
        self.changed_to(self.now + way * step)
    }

    fn changed_to(self, new: i32) -> Option<i32> {
        let new = new.max(self.least).min(self.most);
        (new != self.now).then_some(new)
    }
}
