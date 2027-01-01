//! The pointer and the keyboard focus.
//!
//! Elements aren't kept anywhere: every frame each screen says again where its elements are,
//! and gets the answer (pointed at, clicked) at once. Elements lying above others must be
//! named first: the first one under the mouse takes it, and what is below, the map or the
//! battlefield last of all, sees [`Ui::pointer_is_free`] as false.

use macroquad::prelude::*;

use crate::{ButtonLook, Screen};

/// Tells the elements of a screen apart from one frame to the next.
///
/// A name, and a number for the lines of a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WidgetId(pub &'static str, pub usize);

impl From<&'static str> for WidgetId {
    fn from(name: &'static str) -> WidgetId {
        WidgetId(name, 0)
    }
}

impl From<(&'static str, usize)> for WidgetId {
    fn from((name, line): (&'static str, usize)) -> WidgetId {
        WidgetId(name, line)
    }
}

/// What the mouse and the keyboard did in this frame, as far as the interface cares.
#[derive(Debug, Clone, Copy, Default)]
pub struct Input {
    /// In window points.
    pub mouse: Vec2,
    /// The left button went down, or up, in this frame.
    pub pressed: bool,
    pub released: bool,
    /// Tab, and Shift+Tab: the next and the previous element.
    pub next: bool,
    pub previous: bool,
    /// Enter or Space: like a click on the element with the focus.
    pub activate: bool,
    /// Escape.
    pub cancel: bool,
}

impl Input {
    /// The input of the current frame.
    pub fn read() -> Input {
        let tab = is_key_pressed(KeyCode::Tab);
        let shift = is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
        Input {
            mouse: mouse_position().into(),
            pressed: is_mouse_button_pressed(MouseButton::Left),
            released: is_mouse_button_released(MouseButton::Left),
            next: tab && !shift,
            previous: tab && shift,
            activate: is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::Space),
            cancel: is_key_pressed(KeyCode::Escape),
        }
    }
}

/// How an element is doing in this frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Response {
    /// The mouse is over it.
    pub hovered: bool,
    /// The mouse button went down on it and is still down. It looks pressed only while
    /// `hovered` too: letting go elsewhere is not a click.
    pub held: bool,
    pub clicked: bool,
    pub focused: bool,
}

/// What happens at a place where things can be taken and dropped: [`Ui::drag_place`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DragResponse {
    /// As of any other element. Dragging isn't a click.
    pub response: Response,
    /// What is being dragged from another place is over this one now.
    pub over: Option<WidgetId>,
    /// It was let go here in this frame.
    pub dropped: Option<WidgetId>,
}

/// How far the mouse has to go with the button down before it drags, in units: a hand isn't
/// quite still in a click.
const DRAG_BEGINS: f32 = 5.;

#[derive(Debug)]
pub struct Ui {
    pub screen: Screen,
    input: Input,
    /// Some element has the pointer in this frame.
    pointer_taken: bool,
    /// The element the mouse button went down on.
    held: Option<WidgetId>,
    /// Where the button went down, in units.
    pressed_at: Vec2,
    /// The mouse has gone far enough since then.
    dragging: bool,
    focus: Option<WidgetId>,
    /// Clickable elements in the order they were named: in this frame, and in the last one.
    named: Vec<WidgetId>,
    named_before: Vec<WidgetId>,
}

impl Ui {
    pub fn new(screen: Screen) -> Ui {
        Ui {
            screen,
            input: Input::default(),
            pointer_taken: false,
            held: None,
            pressed_at: Vec2::ZERO,
            dragging: false,
            focus: None,
            named: Vec::new(),
            named_before: Vec::new(),
        }
    }

    /// Start a frame. The window may have changed its size, so the screen comes anew too.
    pub fn begin(&mut self, screen: Screen, input: Input) {
        // In the frame of the release the held element still had to see it; now it's over.
        if self.input.released {
            self.held = None;
        }
        self.screen = screen;
        self.input = input;
        self.pointer_taken = false;
        if self.input.pressed {
            self.pressed_at = self.pointer();
            self.dragging = false;
        }
        self.dragging |= self.held.is_some() && self.pointer().distance(self.pressed_at) >= DRAG_BEGINS;
        self.named_before = std::mem::take(&mut self.named);
        // an element that is gone from the screen can't keep the focus
        self.focus = self.focus.filter(|id| self.named_before.contains(id));
        self.held = self.held.filter(|id| self.named_before.contains(id));
        self.move_focus();
    }

    fn move_focus(&mut self) {
        // The focus is the keyboard's: a click takes it away, so that Space after a click on a
        // button doesn't press the button again.
        if self.input.cancel || self.input.pressed {
            self.focus = None;
        }
        let count = self.named_before.len();
        if count == 0 || !(self.input.next || self.input.previous) {
            return;
        }
        let now = self.focus.and_then(|id| self.named_before.iter().position(|&n| n == id));
        let index = match (now, self.input.previous) {
            (Some(i), false) => (i + 1) % count,
            (Some(i), true) => (i + count - 1) % count,
            (None, false) => 0,
            (None, true) => count - 1,
        };
        self.focus = Some(self.named_before[index]);
    }

    /// The mouse, in units.
    pub fn pointer(&self) -> Vec2 {
        self.screen.to_units(self.input.mouse)
    }

    /// A part of the interface that isn't clickable, but hides what is below it, such as
    /// the background of a panel. Name its buttons before it.
    pub fn cover(&mut self, area: Rect) {
        self.take_pointer(area);
    }

    /// Something to click on: a button, a line of a list.
    pub fn clickable(&mut self, id: impl Into<WidgetId>, area: Rect) -> Response {
        let inside = self.take_pointer(area);
        self.element(id.into(), inside)
    }

    /// The same, if it is known already whether the mouse is on it.
    fn element(&mut self, id: WidgetId, inside: bool) -> Response {
        self.named.push(id);
        let hovered = inside && self.held.is_none_or(|held| held == id);
        if hovered && self.input.pressed {
            self.held = Some(id);
        }
        let held = self.held == Some(id);
        let focused = self.focus == Some(id);
        let clicked = held && hovered && self.input.released || focused && self.input.activate;
        Response { hovered, held, clicked, focused }
    }

    /// An element that the mouse can drag something from and to, such as a place in an army.
    /// What is there, and whether it may go, is the caller's business.
    pub fn drag_place(&mut self, id: impl Into<WidgetId>, area: Rect) -> DragResponse {
        let id = id.into();
        let inside = self.take_pointer(area);
        let mut response = self.element(id, inside);
        let dragged = self.dragged();
        if dragged == Some(id) {
            response.clicked = false;
        }
        let over = dragged.filter(|&from| inside && from != id);
        DragResponse { response, over, dropped: over.filter(|_| self.input.released) }
    }

    /// The element that the mouse drags something from now, also in the frame in which the
    /// button is released.
    pub fn dragged(&self) -> Option<WidgetId> {
        self.held.filter(|_| self.dragging)
    }

    /// A button: how it looks now and whether it was clicked. A disabled one only hides what
    /// is below it.
    pub fn button(&mut self, id: impl Into<WidgetId>, area: Rect, enabled: bool) -> (ButtonLook, bool) {
        if !enabled {
            self.cover(area);
            return (ButtonLook::Disabled, false);
        }
        let response = self.clickable(id, area);
        (ButtonLook::of(response), response.clicked)
    }

    /// The mouse is over no element named so far, nor is it held by one: what lies below
    /// the interface may use it.
    pub fn pointer_is_free(&self) -> bool {
        !self.pointer_taken && self.held.is_none()
    }

    /// No element has the focus: keys such as Enter and Space may mean something else.
    pub fn keys_are_free(&self) -> bool {
        self.focus.is_none()
    }

    /// Whether the mouse is over the area and nothing above has it.
    fn take_pointer(&mut self, area: Rect) -> bool {
        let taken = !self.pointer_taken && area.contains(self.pointer());
        self.pointer_taken |= taken;
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANEL: Rect = Rect { x: 0., y: 0., w: 200., h: 100. };
    const OK: Rect = Rect { x: 10., y: 10., w: 50., h: 20. };
    const CANCEL: Rect = Rect { x: 70., y: 10., w: 50., h: 20. };
    const ON_OK: Vec2 = vec2(20., 20.);
    const ON_CANCEL: Vec2 = vec2(80., 20.);
    const ON_MAP: Vec2 = vec2(500., 500.);

    /// 2 points in a unit, to notice when the two are mixed up.
    fn screen() -> Screen {
        Screen { size: vec2(800., 600.), scale: 2. }
    }

    fn at(units: Vec2) -> Input {
        Input { mouse: units * 2., ..Default::default() }
    }

    fn press(units: Vec2) -> Input {
        Input { pressed: true, ..at(units) }
    }

    fn release(units: Vec2) -> Input {
        Input { released: true, ..at(units) }
    }

    /// One frame of a panel with two buttons: their answers, and whether the map below
    /// gets the mouse.
    fn frame(ui: &mut Ui, input: Input) -> (Response, Response, bool) {
        ui.begin(screen(), input);
        let ok = ui.clickable("ok", OK);
        let cancel = ui.clickable("cancel", CANCEL);
        ui.cover(PANEL);
        (ok, cancel, ui.pointer_is_free())
    }

    #[test]
    fn a_click_is_down_and_up_on_the_same_element() {
        let mut ui = Ui::new(screen());
        let (ok, cancel, _) = frame(&mut ui, press(ON_OK));
        assert!(ok.hovered && ok.held && !ok.clicked && !cancel.hovered);
        let (ok, cancel, _) = frame(&mut ui, release(ON_OK));
        assert!(ok.clicked && !cancel.clicked);
        assert!(!frame(&mut ui, at(ON_OK)).0.held);

        // down on one, up on the other: nobody is clicked
        frame(&mut ui, press(ON_OK));
        let (ok, cancel, _) = frame(&mut ui, at(ON_CANCEL));
        assert!(ok.held && !ok.hovered && !cancel.hovered);
        let (ok, cancel, _) = frame(&mut ui, release(ON_CANCEL));
        assert!(!ok.clicked && !cancel.clicked);

        // both within one frame, at a low frame rate
        let (ok, ..) = frame(&mut ui, Input { released: true, ..press(ON_OK) });
        assert!(ok.clicked);
    }

    #[test]
    fn the_map_gets_only_what_the_interface_leaves() {
        let mut ui = Ui::new(screen());
        assert!(frame(&mut ui, at(ON_MAP)).2);
        assert!(!frame(&mut ui, at(ON_OK)).2);
        assert!(!frame(&mut ui, at(vec2(150., 90.))).2, "the panel's background");
        // dragged off a button: the button still has the mouse
        frame(&mut ui, press(ON_OK));
        assert!(!frame(&mut ui, release(ON_MAP)).2);
        assert!(frame(&mut ui, at(ON_MAP)).2);
        // pressed on the map, let go over a button: not a click on the button
        frame(&mut ui, press(ON_MAP));
        assert!(!frame(&mut ui, release(ON_OK)).0.clicked);
    }

    #[test]
    fn things_are_dragged_from_place_to_place() {
        let places = |ui: &mut Ui, input| {
            ui.begin(screen(), input);
            let places = (ui.drag_place("from", OK), ui.drag_place("to", CANCEL));
            (places, ui.dragged())
        };
        let (from, to) = (WidgetId("from", 0), WidgetId("to", 0));
        let mut ui = Ui::new(screen());
        // a hand that trembles still clicks
        places(&mut ui, press(ON_OK));
        let ((first, _), dragged) = places(&mut ui, release(ON_OK + vec2(2., 1.)));
        assert!(first.response.clicked && dragged.is_none());

        places(&mut ui, press(ON_OK));
        let ((first, second), dragged) = places(&mut ui, at(ON_MAP));
        assert!(first.response.held && !first.response.hovered && second.over.is_none());
        assert_eq!(dragged, Some(from));
        let ((_, second), _) = places(&mut ui, at(ON_CANCEL));
        assert_eq!((second.over, second.dropped), (Some(from), None));
        assert!(!second.response.hovered);
        let ((first, second), dragged) = places(&mut ui, release(ON_CANCEL));
        assert_eq!((second.dropped, dragged), (Some(from), Some(from)));
        assert!(!first.response.clicked && !second.response.clicked);
        assert_eq!(places(&mut ui, at(ON_CANCEL)).1, None);

        // brought back to where it was: neither dropped nor clicked
        places(&mut ui, press(ON_CANCEL));
        places(&mut ui, at(ON_OK));
        let ((first, second), dragged) = places(&mut ui, release(ON_CANCEL));
        assert!(!second.response.clicked && second.dropped.is_none() && first.dropped.is_none());
        assert_eq!(dragged, Some(to));
        // let go beside everything
        places(&mut ui, press(ON_OK));
        places(&mut ui, at(ON_MAP));
        let ((first, second), _) = places(&mut ui, release(ON_MAP));
        assert!(!first.response.clicked && second.dropped.is_none());
    }

    #[test]
    fn tab_moves_the_focus() {
        let mut ui = Ui::new(screen());
        let next = Input { next: true, ..at(ON_MAP) };
        let previous = Input { previous: true, ..at(ON_MAP) };
        frame(&mut ui, at(ON_MAP));
        assert!(ui.keys_are_free());
        assert!(frame(&mut ui, next).0.focused);
        assert!(frame(&mut ui, next).1.focused);
        assert!(frame(&mut ui, next).0.focused, "around the end");
        assert!(frame(&mut ui, previous).1.focused);
        assert!(!ui.keys_are_free());
        // Enter clicks the element with the focus only
        let (ok, cancel, _) = frame(&mut ui, Input { activate: true, ..at(ON_MAP) });
        assert!(!ok.clicked && cancel.clicked);
        frame(&mut ui, Input { cancel: true, ..at(ON_MAP) });
        assert!(ui.keys_are_free());

        // a closed panel doesn't keep the focus
        frame(&mut ui, next);
        ui.begin(screen(), at(ON_MAP));
        ui.begin(screen(), at(ON_MAP));
        assert!(ui.keys_are_free());
    }
}
