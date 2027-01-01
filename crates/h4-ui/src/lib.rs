//! The foundation of the interface, shared by all screens:
//!
//! - [`Screen`]: one coordinate system for everything in the interface, whatever the size of
//!   the window and the pixels of the display;
//! - [`Ui`]: which element the mouse points at, clicks and the keyboard focus;
//! - [`Layers`]: the game's windows as they are stored, pictures and places by name;
//! - [`Button`]: a button in its four looks;
//! - [`TextFont`]: text in the game's fonts.
//!
//! The battlefield and the map have cameras of their own and stay in window points; the
//! interface lies over them. Only [`TextFont`], [`Screen::current`] and [`Input::read`] need a
//! window, the rest is plain logic with tests.

mod layers;
mod screen;
mod text;
mod ui;

pub use layers::{Button, ButtonLook, Layers};
pub use screen::Screen;
pub use text::{font_for_height, Align, Ink, TextFont};
pub use ui::{DragResponse, Input, Response, Ui, WidgetId};
