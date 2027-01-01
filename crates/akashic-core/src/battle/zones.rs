use rand::seq::SliceRandom;

use super::Battle;
use crate::Event;

impl Battle {
    /// Draws up to `n` cards, reshuffling the discard into the deck when it runs out.
    /// Stops early when both deck and discard are empty.
    pub(crate) fn draw(&mut self, n: usize) -> Vec<Event> {
        let mut events = Vec::new();
        for _ in 0..n {
            if self.deck.is_empty() {
                if self.discard.is_empty() {
                    break;
                }
                // Deck top is the end of the vector; keep discard order when not shuffling,
                // so the earliest discarded card is drawn first.
                self.deck = self.discard.drain(..).rev().collect();
                if self.shuffle_deck {
                    self.deck.shuffle(&mut self.rng);
                }
                events.push(Event::Reshuffled);
            }
            let card = self.deck.pop().expect("deck not empty");
            self.hand.push(card);
            events.push(Event::Drew(card));
        }
        events
    }

    /// Draws until the hand holds `hand_size` cards.
    pub(crate) fn draw_to_hand_size(&mut self) -> Vec<Event> {
        let missing = self.config.hand_size.saturating_sub(self.hand.len());
        self.draw(missing)
    }
}
