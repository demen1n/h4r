//! The rows of rings in which armies are rearranged, in every window that has them: members are
//! dragged with the mouse, or picked up by a second click on the one that is chosen and put down
//! by the next click. Also the window in which a stack is divided (`dialog.split_creatures`).
//!
//! As the other windows, this only shows and asks: [`Rows`] is kept in the open
//! [`crate::windows::Window`], and only [`crate::play::Play`] changes it.

use h4_formats::archive::Resources;
use h4_rules::exchange::{Division, Exchange, Place, Thing};
use h4_state::army::{Slot, SLOTS};
use h4_state::GameState;
use h4_ui::{Align, Button, ButtonLook, Ink, Layers, Ui, WidgetId};
use macroquad::prelude::{is_key_down, is_key_pressed, vec2, Color, KeyCode, Rect, Vec2, WHITE};

use crate::creature_picture::CreaturePicture;
use crate::hero_window::{BACKPACK, WORN};
use crate::portraits::Portraits;
use crate::rings::{Rings, Shape};
use crate::texts::Texts;
use crate::windows::{Scene, WindowOrder};

/// Two rows of members and what the player is doing with them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rows {
    pub exchange: Exchange,
    /// The member that is chosen: the army window tells about it.
    pub shown: Place,
    /// The member that the mouse carries after two clicks.
    pub picked: Option<Place>,
    /// Stacks are divided instead of moved (the game's button for it).
    pub dividing: bool,
    pub question: Option<Question>,
}

/// What has to be answered first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Question {
    /// How many creatures are to be at `to`?
    Divide { from: Place, to: Place, division: Division, wanted: i32 },
    /// Really send this one away?
    Dismiss(Place),
}

impl Rows {
    pub fn new(exchange: Exchange, shown: Place) -> Rows {
        Rows { exchange, shown, picked: None, dividing: false, question: None }
    }

    /// Something has to be put down or answered before anything else.
    pub fn is_busy(&self) -> bool {
        self.picked.is_some() || self.dividing || self.question.is_some()
    }

    /// The number of a slot for scripts and the mouse: those of the second row follow.
    pub fn number((row, slot): Place) -> usize {
        row * SLOTS + slot
    }

    pub fn place(number: usize) -> Place {
        (number / SLOTS, number % SLOTS)
    }

    /// The first member there is, if the one shown has gone.
    pub fn show_somebody(&mut self, state: &GameState) {
        if self.exchange.member(state, self.shown).is_none() {
            let mut places = (0..2 * SLOTS).map(Rows::place);
            self.shown = places.find(|&p| self.exchange.member(state, p).is_some()).unwrap_or(self.shown);
        }
    }
}

/// What a script says about rearranging armies. Slots are counted from 0, those of the lower row
/// from 7: `move FROM TO [COUNT]`, `pick SLOT` (take it up as a click does, or put it back),
/// `split` (the button), `divide FROM TO`, then `amount N` (so many at the new place) and `agree`,
/// `all up` or `all down`, `swap` (the rows), `dismiss SLOT` and `agree`; `hand SLOT TO` (from the
/// backpack of the hero shown) and `handworn PLACE TO`.
pub fn parse_order(words: &[&str]) -> Option<WindowOrder> {
    let number = |i: usize| words.get(i)?.parse::<usize>().ok();
    let place = |i: usize| number(i).filter(|&n| n < 2 * SLOTS).map(Rows::place);
    let amount = |i: usize| words.get(i)?.parse::<i32>().ok();
    Some(match *words.first()? {
        "move" => WindowOrder::Move { from: place(1)?, to: place(2)?, count: amount(3) },
        "pick" => WindowOrder::PickUp(place(1)?),
        "split" => WindowOrder::DivideNext,
        "divide" => WindowOrder::Divide { from: place(1)?, to: place(2)? },
        "amount" => WindowOrder::Amount(amount(1)?),
        "agree" => WindowOrder::Agree,
        "all" => WindowOrder::MoveAll { from: if *words.get(1)? == "up" { 1 } else { 0 } },
        "swap" => WindowOrder::SwapRows,
        "dismiss" => WindowOrder::Dismiss(place(1)?),
        "hand" => WindowOrder::HandOver { thing: Thing::Carried(number(1)?), to: place(2)? },
        "handworn" => WindowOrder::HandOver { thing: Thing::Worn(number(1)?), to: place(2)? },
        _ => return None,
    })
}

/// The name of the rings for the mouse.
const RING: &str = "ring";
const QUESTION: Color = Color::new(0.09, 0.07, 0.05, 0.97);
const DIVIDE_SIZE: Vec2 = vec2(561., 432.);

/// How the buttons of the open question look, until it is drawn over everything else.
#[derive(Default, Clone, Copy)]
struct Looks {
    ok: ButtonLook,
    cancel: ButtonLook,
}

/// Where the buttons beside the rows go.
pub struct RowButtons {
    /// The upper row is the garrison of an object: the button to leave it has another picture.
    pub garrison: bool,
    pub down: Vec2,
    pub up: Vec2,
    pub split: Vec2,
    pub split_single: Vec2,
}

pub struct RowsView {
    rings: Rings,
    up: Button,
    down: Button,
    garrison_down: Button,
    split: Button,
    split_single: Button,
    divide: Layers,
    scroll: Layers,
    ok: Button,
    cancel: Button,
    picture: CreaturePicture,
    looks: Looks,
}

impl RowsView {
    pub fn load(res: &Resources) -> Result<RowsView, String> {
        Ok(RowsView {
            rings: Rings::load(res)?,
            up: Button::load(res, "move_up")?,
            down: Button::load(res, "move_down")?,
            garrison_down: Button::load(res, "move_garrison_down")?,
            split: Button::load(res, "split")?,
            split_single: Button::load(res, "split_single")?,
            divide: Layers::load(res, "dialog.split_creatures")?,
            scroll: Layers::load(res, "control.horizontal_scroll")?,
            ok: Button::load(res, "ok")?,
            cancel: Button::load(res, "cancel")?,
            picture: CreaturePicture::default(),
            looks: Looks::default(),
        })
    }

    /// The rows, one or two, with the left end of the upper one at a point.
    pub fn show(&mut self, rows: &Rows, scene: &Scene, portraits: &mut Portraits, ui: &mut Ui, at: Vec2) -> Option<WindowOrder> {
        let shapes: &[Shape] = if rows.exchange.has_two_rows() { &[Shape::Upper, Shape::Lower] } else { &[Shape::Single] };
        let carried = self.carried(rows, ui);
        let places = || (0..shapes.len()).flat_map(|row| (0..SLOTS).map(move |slot| (row, slot)));
        let mut order = None;
        for place in places() {
            let Some(ring) = self.rings.ring(shapes[place.0], place.1) else { continue };
            let member = rows.exchange.member(scene.state, place);
            let response = ui.drag_place((RING, Rows::number(place)), ring.portrait.offset(at));
            order = order.or_else(|| order_of(rows, place, member, response));
            if let Some(member) = member.filter(|_| carried != Some(place)) {
                self.rings.draw_portrait(&ui.screen, scene.res, portraits, &ring, at, member);
            }
            let target = response.over.is_some() || carried.is_some() && response.response.hovered;
            self.rings.draw_frame(&ui.screen, &ring, at, target || member.is_some() && rows.shown == place);
        }
        for place in places() {
            if let (Some(ring), Some(member)) = (self.rings.ring(shapes[place.0], place.1), rows.exchange.member(scene.state, place)) {
                self.rings.draw_plate(&ui.screen, &ring, at, member);
            }
        }
        order
    }

    /// Everybody down, everybody up, and the button that divides stacks, which stays pressed
    /// until one is divided. And the keys for all that.
    pub fn show_buttons(&self, rows: &Rows, places: &RowButtons, scene: &Scene, ui: &mut Ui) -> Option<WindowOrder> {
        let two = rows.exchange.has_two_rows();
        let mut order = None;
        if two {
            let down = if places.garrison { &self.garrison_down } else { &self.down };
            for (row, button, at) in [(0, down, places.down), (1, &self.up, places.up)] {
                let somebody = rows.exchange.army(scene.state, row).is_some();
                let (look, clicked) = ui.button(("move_row", row), button.area(at), somebody);
                button.draw(&ui.screen, at, look);
                order = order.or(clicked.then_some(WindowOrder::MoveAll { from: row }));
            }
        }
        let (button, at) = if two { (&self.split, places.split) } else { (&self.split_single, places.split_single) };
        let (look, clicked) = ui.button("divide", button.area(at), true);
        button.draw(&ui.screen, at, if rows.dividing { ButtonLook::Pressed } else { look });
        order = order.or(clicked.then_some(WindowOrder::DivideNext));
        if rows.question.is_some() {
            return order;
        }
        let by_key = [
            (KeyCode::X, WindowOrder::DivideNext),
            (KeyCode::Delete, WindowOrder::Dismiss(rows.shown)),
            (KeyCode::Down, WindowOrder::MoveAll { from: 0 }),
            (KeyCode::Up, WindowOrder::MoveAll { from: 1 }),
            (KeyCode::Space, WindowOrder::SwapRows),
        ];
        order.or(by_key.into_iter().find(|&(key, _)| is_key_pressed(key)).map(|(_, order)| order))
    }

    /// Who follows the mouse now.
    fn carried(&self, rows: &Rows, ui: &Ui) -> Option<Place> {
        match ui.dragged() {
            Some(WidgetId(RING, number)) => Some(Rows::place(number)),
            _ => rows.picked,
        }
    }

    /// The open question, before the rest of the window gets the mouse: nothing else works
    /// until it is answered.
    pub fn ask(&mut self, rows: &Rows, ui: &mut Ui) -> Option<WindowOrder> {
        let question = rows.question?;
        let corner = question_corner(ui, &question);
        let (ok, cancel) = self.question_buttons(&question);
        let mut order = None;
        let (look, agreed) = ui.button("question_ok", self.ok.area(corner + ok), true);
        self.looks.ok = look;
        let (look, refused) = ui.button("question_cancel", self.cancel.area(corner + cancel), true);
        self.looks.cancel = look;
        if let Question::Divide { division, wanted, .. } = question {
            order = self.slide(corner, &division, wanted, ui);
        }
        if agreed || ui.keys_are_free() && is_key_pressed(KeyCode::Enter) {
            order = Some(WindowOrder::Agree);
        }
        if refused {
            order = Some(WindowOrder::Close);
        }
        ui.cover(ui.screen.top_band(ui.screen.size.y));
        order
    }

    /// The scroll bar with the number of creatures, and the arrow keys for it.
    fn slide(&self, corner: Vec2, division: &Division, wanted: i32, ui: &mut Ui) -> Option<WindowOrder> {
        let Bar { less, more, track, thumb } = self.bar(corner)?;
        let mut new = wanted;
        let step = if is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift) { 10 } else { 1 };
        if ui.clickable("divide_less", less).clicked || is_key_pressed(KeyCode::Left) {
            new -= step;
        }
        if ui.clickable("divide_more", more).clicked || is_key_pressed(KeyCode::Right) {
            new += step;
        }
        // (a click beside the thumb moves it by a fifth in the game)
        if ui.clickable("divide_track", track).held {
            let along = ((ui.pointer().x - track.x - thumb / 2.) / (track.w - thumb).max(1.)).clamp(0., 1.);
            new = division.least + (along * (division.most - division.least) as f32).round() as i32;
        }
        let new = new.clamp(division.least, division.most);
        (new != wanted).then_some(WindowOrder::Amount(new))
    }

    fn bar(&self, corner: Vec2) -> Option<Bar> {
        let place = self.divide.place("scrollbar")?.offset(corner);
        let (up, down) = (self.scroll.place("up_released")?, self.scroll.place("down_released")?);
        let less = Rect::new(place.x, place.y, up.w, up.h);
        let more = Rect::new(place.right() - down.w, place.y, down.w, down.h);
        let track = Rect::new(less.right(), place.y, more.x - less.right(), up.h);
        Some(Bar { less, more, track, thumb: self.scroll.place("thumb")?.w })
    }

    /// Where the two buttons of a question are, from its corner.
    fn question_buttons(&self, question: &Question) -> (Vec2, Vec2) {
        match question {
            Question::Divide { .. } => {
                let place = |name| self.divide.place(name).map_or(Vec2::ZERO, |p| p.point());
                (place("ok_button"), place("cancel_button"))
            }
            Question::Dismiss(_) => (vec2(230., 90.), vec2(94., 90.)),
        }
    }

    /// What lies over the whole window: the member that follows the mouse, and the question.
    pub fn draw_over(&mut self, rows: &Rows, scene: &Scene, portraits: &mut Portraits, texts: &Texts, ui: &Ui) {
        let Some(question) = rows.question else {
            if let Some(member) = self.carried(rows, ui).and_then(|place| rows.exchange.member(scene.state, place)) {
                self.rings.draw_carried(&ui.screen, scene.res, portraits, member, ui.pointer());
            }
            return;
        };
        let corner = question_corner(ui, &question);
        match question {
            Question::Dismiss(place) => {
                ui.screen.fill(Rect::new(corner.x, corner.y, 400., 150.), QUESTION);
                if let Some(member) = rows.exchange.member(scene.state, place) {
                    crate::rings::draw_member(&ui.screen, scene.res, portraits, member, corner + vec2(50., 45.));
                }
                let text = Rect::new(corner.x + 90., corner.y + 14., 296., 66.);
                scene.fonts.text.draw_in(&ui.screen, texts.get("dismiss_creature.misc"), text, Align::Center, Ink::light(WHITE));
            }
            Question::Divide { from, division, wanted, .. } => {
                let Some(Slot::Creatures(stack)) = rows.exchange.member(scene.state, from) else { return };
                self.draw_division(stack.creature, &division, wanted, scene, texts, ui, corner);
            }
        }
        let (ok, cancel) = self.question_buttons(&question);
        self.ok.draw(&ui.screen, corner + ok, self.looks.ok);
        self.cancel.draw(&ui.screen, corner + cancel, self.looks.cancel);
    }

    #[allow(clippy::too_many_arguments)] // what is drawn, with what, and where
    fn draw_division(&mut self, creature: usize, division: &Division, wanted: i32, scene: &Scene, texts: &Texts, ui: &Ui, corner: Vec2) {
        let screen = &ui.screen;
        if let Some(stats) = scene.tables.creatures.get(creature) {
            for name in ["left_box", "right_box"] {
                if let Some(area) = self.divide.place(name) {
                    self.picture.draw(scene.res, screen, creature, stats, area.offset(corner));
                }
            }
        }
        self.divide.draw(screen, "Background", corner);
        let write = |name: &str, text: &str, font: &h4_ui::TextFont| {
            if let Some(place) = self.divide.place(name) {
                font.draw_centered(screen, text, place.offset(corner), Ink::PLAIN);
            }
        };
        let many = texts.creature(creature).map_or("?", |c| c.plural.as_str());
        write("title", &texts.fill("split_creatures.dialog", &[("creatures", many)]), &scene.fonts.title);
        write("source_number", &(division.total - wanted).to_string(), &scene.fonts.text);
        write("dest_number", &wanted.to_string(), &scene.fonts.text);

        let Some(Bar { less, more, track, thumb }) = self.bar(corner) else { return };
        let picture = |name: &str, area: Rect| self.scroll.draw_part(screen, name, Rect::new(0., 0., area.w, area.h), area.point());
        let mut x = track.x;
        while let Some(middle) = self.scroll.place("background").filter(|_| x < track.right()) {
            let width = middle.w.min(track.right() - x);
            picture("background", Rect::new(x, track.y, width, middle.h));
            x += width;
        }
        picture("up_released", less);
        picture("down_released", more);
        if let Some(place) = self.scroll.place("thumb") {
            let range = (division.most - division.least).max(1) as f32;
            let along = (wanted - division.least) as f32 / range * (track.w - thumb).max(0.);
            picture("thumb", Rect::new((track.x + along).floor(), track.y + place.y, place.w, place.h));
        }
    }
}

/// The parts of the scroll bar: the arrows, what is between them, and how wide the thumb is.
struct Bar {
    less: Rect,
    more: Rect,
    track: Rect,
    thumb: f32,
}

fn question_corner(ui: &Ui, question: &Question) -> Vec2 {
    let size = match question {
        Question::Divide { .. } => DIVIDE_SIZE,
        Question::Dismiss(_) => vec2(400., 150.),
    };
    ((ui.screen.size - size) / 2.).max(Vec2::ZERO).floor()
}

/// What a click on a ring, or something dropped on it, asks for.
fn order_of(rows: &Rows, place: Place, member: Option<&Slot>, ring: h4_ui::DragResponse) -> Option<WindowOrder> {
    let hero = matches!(member, Some(Slot::Hero(_)));
    match ring.dropped {
        Some(WidgetId(RING, number)) => return Some(put(rows, Rows::place(number), place)),
        Some(WidgetId(WORN, number)) if hero => return Some(WindowOrder::HandOver { thing: Thing::Worn(number), to: place }),
        Some(WidgetId(BACKPACK, number)) if hero => return Some(WindowOrder::HandOver { thing: Thing::Carried(number), to: place }),
        _ => {}
    }
    if !ring.response.clicked {
        return None;
    }
    match rows.picked {
        Some(from) if from != place => Some(put(rows, from, place)),
        // put back where it was
        Some(_) => Some(WindowOrder::PickUp(place)),
        None => member.map(|_| if rows.shown == place { WindowOrder::PickUp(place) } else { WindowOrder::Choose(Rows::number(place)) }),
    }
}

/// With Shift, or after the button for it, a part of the stack goes (`246360`).
fn put(rows: &Rows, from: Place, to: Place) -> WindowOrder {
    if rows.dividing || is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift) {
        WindowOrder::Divide { from, to }
    } else {
        WindowOrder::Move { from, to, count: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_rearrange_armies() {
        let parse = |s: &str| parse_order(&s.split_whitespace().collect::<Vec<_>>());
        assert_eq!(parse("move 0 8"), Some(WindowOrder::Move { from: (0, 0), to: (1, 1), count: None }));
        assert_eq!(parse("move 0 8 5"), Some(WindowOrder::Move { from: (0, 0), to: (1, 1), count: Some(5) }));
        assert_eq!(parse("all up"), Some(WindowOrder::MoveAll { from: 1 }));
        assert_eq!(parse("hand 2 7"), Some(WindowOrder::HandOver { thing: Thing::Carried(2), to: (1, 0) }));
        assert_eq!([parse("move 0 14"), parse("move 0"), parse("end")], [None; 3]);
    }

    #[test]
    fn slots_are_numbered_through_both_rows() {
        assert_eq!([0, 6, 7, 13].map(Rows::place), [(0, 0), (0, 6), (1, 0), (1, 6)]);
        assert!((0..2 * SLOTS).all(|n| Rows::number(Rows::place(n)) == n));
    }
}
