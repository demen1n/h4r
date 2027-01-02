//! The marketplace: opening it from the map, from a town or at a trading post, and trading. The
//! rules are in [`h4_rules::marketplace`].

use h4_rules::marketplace::{trade, Deal, Market};
use h4_state::map::ObjectId;

use super::Play;
use crate::market_window::Counter;
use crate::windows::{Window, WindowOrder, MATERIALS};

impl Play {
    /// The button of the frame, the line of the game menu, or the key, which works over a town
    /// too. Any other window has to be closed first.
    pub fn open_market(&mut self) {
        let town = self.town_open();
        if self.busy() || self.is_over() || self.window.is_some() && town.is_none() {
            log::warn!("the marketplace can't be opened now");
            return;
        }
        self.show_market(Market::Kingdom, town);
    }

    pub(super) fn show_market(&mut self, market: Market, town: Option<ObjectId>) {
        self.aiming = None;
        self.window = Some(Window::Market(Counter::new(market, town)));
    }

    /// What is ordered in the open market. `None`: the order is about something else.
    pub(super) fn market_order(&mut self, counter: Counter, order: WindowOrder) -> Option<Result<(), String>> {
        if order == WindowOrder::Agree {
            return Some(self.exchange_materials(counter));
        }
        let counter = counter.choose(order, &self.state)?;
        self.window = Some(Window::Market(counter));
        Some(Ok(()))
    }

    fn exchange_materials(&mut self, counter: Counter) -> Result<(), String> {
        let Counter { market, town, sell, buy, steps } = counter;
        let (sell, buy) = sell.zip(buy).ok_or("choose what to sell and what to buy first")?;
        let color = self.color();
        let rate = trade(&mut self.state, color, market, Deal { sell, buy, steps }).map_err(|e| e.to_string())?;
        let (give, get) = (rate.give * steps, rate.get * steps);
        self.message = format!("{give} {} exchanged for {get} {}", MATERIALS[sell], MATERIALS[buy]);
        // after a trade nothing is chosen any more, as in the game (`2c6450`)
        self.show_market(market, town);
        Ok(())
    }
}
