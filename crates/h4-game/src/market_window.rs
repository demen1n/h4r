//! The marketplace (`dialog.marketplace`, `decomp/marketplace.md`): on the left what the player
//! has, on the right what it can be exchanged for, below both the two that are chosen, a bar for
//! the amount and the buttons. The pictures and their places are the game's own; the rules are
//! in [`h4_rules::marketplace`].
//!
//! As in [`crate::hire_window`], first the places get the mouse, which can be tested without a
//! screen, then everything is drawn.

use h4_formats::archive::Resources;
use h4_rules::marketplace::{most, rate, Market, Rate};
use h4_state::map::ObjectId;
use h4_state::{GameState, Resources as Funds};
use h4_ui::{font_for_height, Align, Button, ButtonLook, Ink, Layers, Screen, TextFont, Ui};
use macroquad::prelude::{is_key_pressed, vec2, KeyCode, Rect, Vec2};

use crate::fonts::write_fitting;
use crate::hire_window::{corner_of, purse};
use crate::map_panel::with_thousands;
use crate::number_bar::{NumberBar, Range};
use crate::texts::Texts;
use crate::windows::{Scene, WindowOrder, MATERIALS};

const SIZE: Vec2 = vec2(800., 600.);

/// An open market, and what the player has chosen there so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counter {
    pub market: Market,
    /// The town it was opened from: then it lies over the town, not over the map.
    pub town: Option<ObjectId>,
    /// Materials by their index in [`Funds`].
    pub sell: Option<usize>,
    pub buy: Option<usize>,
    /// How many steps of the rate.
    pub steps: i32,
}

/// Two different materials are chosen: on what terms they are exchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terms {
    pub sell: usize,
    pub buy: usize,
    pub rate: Rate,
    /// As many steps as the purse allows.
    pub most: i32,
}

impl Counter {
    pub fn new(market: Market, town: Option<ObjectId>) -> Counter {
        Counter { market, town, sell: None, buy: None, steps: 0 }
    }

    pub fn terms(&self, purse: &Funds) -> Option<Terms> {
        let (sell, buy) = (self.sell?, self.buy?);
        let rate = rate(self.market, sell, buy).ok()?;
        let most = most(purse, self.market, sell, buy).ok()?;
        Some(Terms { sell, buy, rate, most })
    }

    /// What an order changes of what is chosen; `None` if it is about something else. Another
    /// material makes the player choose the amount anew (`2c5950`, `2c5a00`).
    pub fn choose(self, order: WindowOrder, state: &GameState) -> Option<Counter> {
        let most = self.terms(&purse(state)).map_or(0, |terms| terms.most);
        Some(match order {
            WindowOrder::Sell(material) if self.sell == Some(material) => self,
            WindowOrder::Buy(material) if self.buy == Some(material) => self,
            WindowOrder::Sell(material) => Counter { sell: Some(material), steps: 0, ..self },
            WindowOrder::Buy(material) => Counter { buy: Some(material), steps: 0, ..self },
            WindowOrder::Amount(steps) => Counter { steps: steps.clamp(0, most), ..self },
            WindowOrder::HireMost => Counter { steps: most, ..self },
            _ => return None,
        })
    }
}

/// What the mouse does in the window.
#[derive(Default)]
struct Answer {
    order: Option<WindowOrder>,
    most: ButtonLook,
    buy: ButtonLook,
    close: ButtonLook,
}

pub struct MarketWindow {
    dialog: Layers,
    /// Large pictures of the materials; each is drawn for the corner of its place.
    materials: Layers,
    most: Button,
    buy: Button,
    close: Button,
    bar: NumberBar,
    /// The largest first.
    fonts: Vec<TextFont>,
}

impl MarketWindow {
    pub fn load(res: &Resources) -> Result<MarketWindow, String> {
        let fonts = [20, 16, 14, 12, 10].map(font_for_height);
        MarketWindow::with_fonts(res, fonts.iter().map(|name| TextFont::load(res, name)).collect::<Result<_, _>>()?)
    }

    /// Fonts need a screen; tests do without them.
    fn with_fonts(res: &Resources, fonts: Vec<TextFont>) -> Result<MarketWindow, String> {
        Ok(MarketWindow {
            dialog: Layers::load(res, "dialog.marketplace")?,
            materials: Layers::load(res, "icons.materials.64")?,
            most: Button::load(res, "max")?,
            buy: Button::load(res, "buy")?,
            close: Button::load(res, "close")?,
            bar: NumberBar::load(res)?,
            fonts,
        })
    }

    fn place(&self, name: &str, corner: Vec2) -> Rect {
        self.dialog.place(name).unwrap_or_default().offset(corner)
    }

    pub fn show(&mut self, counter: Counter, scene: &Scene, texts: &Texts, ui: &mut Ui) -> Option<WindowOrder> {
        let corner = corner_of(ui.screen.size, SIZE);
        let purse = purse(scene.state);
        let terms = counter.terms(&purse);
        let answer = self.ask(&counter, terms, corner, ui);

        let screen = &ui.screen;
        self.dialog.draw(screen, "Background", corner);
        let title = match counter.market {
            Market::Kingdom => "market_place.misc",
            Market::TradingPost => "trading_post.misc",
        };
        self.write(screen, texts.get(title), self.place("Title", corner), 20., Ink::RAISED);
        let words = match terms {
            Some(Terms { sell, rate, most: 0, .. }) => format!("{}: at least {} needed", name_of(sell, texts), rate.give),
            _ => texts.get("market_place_intro.misc").to_string(),
        };
        self.write_lines(screen, &words, self.place("Text", corner));

        // what would go away and come in, shown in the purse at once
        let (give, get) = terms.map_or((0, 0), |t| (t.rate.give * counter.steps, t.rate.get * counter.steps));
        for (material, name) in MATERIALS.iter().enumerate() {
            for (suffix, chosen) in [("", counter.sell), ("_2", counter.buy)] {
                let icon = self.place(&format!("{name}_Icon{suffix}"), corner);
                self.materials.draw(screen, name, icon.point());
                if chosen == Some(material) {
                    self.draw_frame(screen, icon);
                }
            }
            let change = if counter.sell == Some(material) { -give } else if counter.buy == Some(material) { get } else { 0 };
            let amount = with_thousands(purse[material] + change);
            self.write(screen, &amount, self.place(&format!("Kingdom_{name}"), corner), 14., Ink::PLAIN);
            if let Some(sell) = counter.sell {
                let text = rate_text(counter.market, sell, material, texts);
                self.write(screen, &text, self.place(&format!("{name}_Exchange"), corner), 14., Ink::PLAIN);
            }
        }
        for (place, number, chosen, amount) in [("Selling_Icon", "Qty_Selling", counter.sell, give), ("Buying_Icon", "Exchange_Rate", counter.buy, get)] {
            if let Some(name) = chosen.and_then(|material| MATERIALS.get(material)) {
                self.materials.draw(screen, name, self.place(place, corner).point());
            }
            if terms.is_some() {
                self.write(screen, &with_thousands(amount), self.place(number, corner), 14., Ink::RAISED);
            }
        }
        self.bar.draw(screen, self.place("Scrollbar", corner), range_of(&counter, terms));
        self.most.draw(screen, self.place("Max_Button", corner).point(), answer.most);
        self.buy.draw(screen, self.place("Sell_Button", corner).point(), answer.buy);
        self.close.draw(screen, self.place("Close_Button", corner).point(), answer.close);

        let enter = counter.steps > 0 && ui.keys_are_free() && is_key_pressed(KeyCode::Enter);
        let by_key = || range_of(&counter, terms).ask_keys().map(WindowOrder::Amount);
        answer.order.or(enter.then_some(WindowOrder::Agree)).or_else(by_key)
    }

    /// The mouse in the window.
    fn ask(&self, counter: &Counter, terms: Option<Terms>, corner: Vec2, ui: &mut Ui) -> Answer {
        let mut answer = Answer::default();
        for (material, name) in MATERIALS.iter().enumerate() {
            if ui.clickable(("market_sell", material), self.place(&format!("{name}_Icon"), corner)).clicked {
                answer.order = Some(WindowOrder::Sell(material));
            }
            if ui.clickable(("market_buy", material), self.place(&format!("{name}_Icon_2"), corner)).clicked {
                answer.order = Some(WindowOrder::Buy(material));
            }
        }
        let can_trade = terms.is_some_and(|t| t.most > 0);
        if can_trade {
            let chosen = self.bar.ask(self.place("Scrollbar", corner), range_of(counter, terms), ui);
            answer.order = answer.order.or(chosen.map(WindowOrder::Amount));
        }
        let mut button = |id: &'static str, button: &Button, place: &str, enabled, order| {
            let (look, clicked) = ui.button(id, button.area(self.place(place, corner).point()), enabled);
            if clicked {
                answer.order = Some(order);
            }
            look
        };
        answer.most = button("market_most", &self.most, "Max_Button", can_trade, WindowOrder::HireMost);
        answer.buy = button("market_agree", &self.buy, "Sell_Button", counter.steps > 0, WindowOrder::Agree);
        answer.close = button("market_close", &self.close, "Close_Button", true, WindowOrder::Close);
        answer
    }

    /// The bright frame around a chosen material. Its own place is that around the wood.
    fn draw_frame(&self, screen: &Screen, icon: Rect) {
        if let Some(wood) = self.dialog.place("Wood_Icon") {
            self.dialog.draw(screen, "Frame", icon.point() - wood.point());
        }
    }

    fn write(&self, screen: &Screen, text: &str, place: Rect, height: f32, ink: Ink) {
        write_fitting(&self.fonts, screen, text, place, height, ink);
    }

    /// Several lines in the largest font in which they fit.
    fn write_lines(&self, screen: &Screen, text: &str, place: Rect) {
        let fits = |font: &&TextFont| font.lines(text, place.w) as f32 * font.line_height() <= place.h;
        if let Some(font) = self.fonts.iter().skip(1).find(fits).or(self.fonts.last()) {
            let height = font.lines(text, place.w) as f32 * font.line_height();
            let middle = Rect { y: place.y + ((place.h - height) / 2.).max(0.).floor(), ..place };
            font.draw_in(screen, text, middle, Align::Center, Ink::PLAIN);
        }
    }
}

fn range_of(counter: &Counter, terms: Option<Terms>) -> Range {
    Range { least: 0, most: terms.map_or(0, |t| t.most), now: counter.steps }
}

/// What the game calls a material.
fn name_of(material: usize, texts: &Texts) -> String {
    let name = MATERIALS.get(material).copied().unwrap_or("?");
    texts.help("marketplace", &name.to_lowercase()).map_or(name.to_string(), |help| help.name.clone())
}

/// Under a material on the right (`2c6060`): "4 / 1" are four of what is sold for one of it.
/// One of anything brings gold, so for gold only the gold is written.
fn rate_text(market: Market, sell: usize, buy: usize, texts: &Texts) -> String {
    match rate(market, sell, buy) {
        Ok(Rate { get, .. }) if buy == 0 => get.to_string(),
        Ok(Rate { give, get }) => format!("{give} / {get}"),
        Err(_) => texts.get("not_applicable.misc").to_string(),
    }
}

/// A material in an order of a script: its name or its number.
pub fn parse_material(word: &str) -> Option<usize> {
    let by_name = MATERIALS.iter().position(|name| name.eq_ignore_ascii_case(word));
    by_name.or_else(|| word.parse().ok().filter(|&material| material < MATERIALS.len()))
}

#[cfg(test)]
mod tests {
    use h4_ui::Input;

    use super::*;

    const SCREEN: Screen = Screen { size: vec2(1024., 768.), scale: 2. };
    const GOLD: usize = 0;
    const WOOD: usize = 1;

    fn window() -> Option<(Resources, MarketWindow)> {
        let Ok(res) = Resources::open(h4_formats::archive::data_dir(None)) else {
            println!("skipped: no game data");
            return None;
        };
        let window = MarketWindow::with_fonts(&res, Vec::new()).unwrap();
        Some((res, window))
    }

    fn counter(sell: Option<usize>, buy: Option<usize>, steps: i32) -> Counter {
        Counter { sell, buy, steps, ..Counter::new(Market::Kingdom, None) }
    }

    /// The button of the mouse goes down and up at a point.
    fn click(window: &MarketWindow, counter: Counter, purse: &Funds, at: Vec2) -> Option<WindowOrder> {
        let mut ui = Ui::new(SCREEN);
        let corner = corner_of(SCREEN.size, SIZE);
        let mouse = Input { mouse: (at + corner) * SCREEN.scale, ..Default::default() };
        let mut last = None;
        for input in [Input { pressed: true, ..mouse }, Input { released: true, ..mouse }] {
            ui.begin(SCREEN, input);
            last = window.ask(&counter, counter.terms(purse), corner, &mut ui).order.or(last);
        }
        last
    }

    #[test]
    fn the_mouse_finds_materials_and_buttons() {
        let Some((_, window)) = window() else { return };
        let purse = [1000, 5, 0, 0, 0, 0, 0];
        let chosen = counter(Some(GOLD), Some(WOOD), 1);
        let at = |x, y| click(&window, chosen, &purse, vec2(x, y));
        assert_eq!(at(214., 382.), Some(WindowOrder::Sell(GOLD)));
        assert_eq!(at(590., 382.), Some(WindowOrder::Buy(GOLD)));
        assert_eq!(at(112., 166.), Some(WindowOrder::Sell(WOOD)));
        assert_eq!(at(490., 274.), Some(WindowOrder::Buy(6)));
        assert_eq!(at(290., 558.), Some(WindowOrder::HireMost));
        assert_eq!(at(510., 558.), Some(WindowOrder::Agree));
        assert_eq!(at(730., 558.), Some(WindowOrder::Close));
        // the arrows of the bar
        assert_eq!(at(322., 500.), Some(WindowOrder::Amount(0)));
        assert_eq!(at(472., 500.), Some(WindowOrder::Amount(2)));
    }

    #[test]
    fn without_a_deal_only_the_way_out_is_open() {
        let Some((_, window)) = window() else { return };
        // nothing chosen, the same material twice, and too poor for one step
        let poor = counter(Some(GOLD), Some(WOOD), 0);
        for (counter, gold) in [(counter(None, None, 0), 1000), (counter(Some(WOOD), Some(WOOD), 0), 1000), (poor, 374)] {
            let at = |x, y| click(&window, counter, &[gold, 9, 0, 0, 0, 0, 0], vec2(x, y));
            assert_eq!([at(290., 558.), at(510., 558.), at(472., 500.)], [None; 3]);
            assert_eq!(at(730., 558.), Some(WindowOrder::Close));
        }
    }

    #[test]
    fn scripts_name_materials() {
        assert_eq!((parse_material("gold"), parse_material("Gems"), parse_material("3")), (Some(0), Some(6), Some(3)));
        assert_eq!((parse_material("7"), parse_material("silver"), parse_material("-1")), (None, None, None));
    }

    /// Needs the game: a missing place would only be left out on screen, and nobody would notice.
    #[test]
    fn the_game_has_what_the_window_draws() {
        let Some((res, window)) = window() else { return };
        let has = |name: &str| assert!(window.dialog.place(name).is_some(), "no {name}");
        for name in MATERIALS {
            for place in [format!("{name}_Icon"), format!("{name}_Icon_2"), format!("Kingdom_{name}"), format!("{name}_Exchange")] {
                has(&place);
            }
            assert!(window.materials.place(name).is_some(), "no picture of {name}");
        }
        for name in ["Background", "Title", "Text", "Frame", "Selling_Icon", "Buying_Icon", "Qty_Selling", "Exchange_Rate", "Scrollbar", "Max_Button", "Sell_Button", "Close_Button"] {
            has(name);
        }
        let texts = Texts::load(&res).unwrap();
        for key in ["market_place.misc", "trading_post.misc", "market_place_intro.misc", "not_applicable.misc"] {
            assert_ne!(texts.get(key), key);
        }
        assert_eq!(rate_text(Market::Kingdom, WOOD, GOLD, &texts), "41");
        assert_eq!(rate_text(Market::Kingdom, WOOD, 3, &texts), "6 / 1");
        assert_eq!(rate_text(Market::TradingPost, 3, WOOD, &texts), "1 / 1");
    }
}
