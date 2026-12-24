use rand::prelude::SliceRandom;

use super::PlaybackItem;

#[derive(Default, Debug)]
pub enum QueueBehavior {
    #[default]
    Sequential,
    Random,
    LoopTrack,
    LoopAll,
}

pub struct Queue {
    items: Vec<PlaybackItem>,
    user_items: Vec<PlaybackItem>,
    position: usize,
    user_items_position: usize,
    positions: Vec<usize>,
    behavior: QueueBehavior,
}

impl Queue {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            user_items: Vec::new(),
            position: 0,
            user_items_position: 0,
            positions: Vec::new(),
            behavior: QueueBehavior::default(),
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.positions.clear();
        self.position = 0;
    }

    pub fn fill(&mut self, items: Vec<PlaybackItem>, position: usize) {
        self.positions.clear();
        self.items = items;
        self.position = position;
        self.compute_positions();
    }

    pub fn add(&mut self, item: PlaybackItem) {
        self.user_items.push(item);
    }

    pub fn extend(&mut self, items: Vec<PlaybackItem>) {
        let start = self.items.len();
        self.items.extend(items);
        self.positions.extend(start..self.items.len());
    }

    pub fn has_following(&self) -> bool {
        match self.behavior {
            QueueBehavior::Sequential | QueueBehavior::Random => {
                self.position + 1 < self.positions.len()
                    || self.user_items.len() > self.user_items_position
            }
            QueueBehavior::LoopTrack | QueueBehavior::LoopAll => !self.items.is_empty(),
        }
    }

    fn handle_added_queue(&mut self) {
        if self.user_items.len() > self.user_items_position {
            self.items.insert(
                self.positions.len(),
                self.user_items[self.user_items_position],
            );
            self.positions
                .insert(self.position + 1, self.positions.len());
            self.user_items_position += 1;
        }
    }

    pub fn set_behaviour(&mut self, behavior: QueueBehavior) {
        self.behavior = behavior;
        self.compute_positions();
    }

    fn compute_positions(&mut self) {
        // In the case of switching away from shuffle, the position should be set back to
        // where it appears in the actual playlist order.
        let playlist_position = if self.positions.len() > 1 {
            self.positions[self.position]
        } else {
            self.position
        };
        // Start with an ordered 1:1 mapping.
        self.positions = (0..self.items.len()).collect();

        if let QueueBehavior::Random = self.behavior {
            // Swap the current position with the first item, so we will start from the
            // beginning, with the full queue ahead of us.  Then shuffle the rest of the
            // items and set the position to 0.
            if self.positions.len() > 1 {
                self.positions.swap(0, self.position);
                self.positions[1..].shuffle(&mut rand::rng());
            }
            self.position = 0;
        } else {
            self.position = playlist_position;
        }
    }

    pub fn skip_to_previous(&mut self) {
        self.position = self.previous_position();
    }

    pub fn skip_to_next(&mut self) {
        self.handle_added_queue();
        self.position = self.next_position();
    }

    pub fn skip_to_following(&mut self) {
        self.handle_added_queue();
        self.position = self.following_position();
    }

    pub fn get_current(&self) -> Option<&PlaybackItem> {
        let position = self.positions.get(self.position).copied()?;
        self.items.get(position)
    }

    /// The item `skip_to_following` would go to.
    pub fn get_following(&self) -> Option<&PlaybackItem> {
        if self.items.is_empty() {
            return None;
        }
        if !matches!(self.behavior, QueueBehavior::LoopTrack) {
            if let Some(item) = self.user_items.get(self.user_items_position) {
                return Some(item);
            }
        }
        let position = self.positions.get(self.following_position()).copied()?;
        self.items.get(position)
    }

    fn previous_position(&self) -> usize {
        match self.behavior {
            QueueBehavior::Sequential
            | QueueBehavior::Random
            | QueueBehavior::LoopTrack
            | QueueBehavior::LoopAll => self.position.saturating_sub(1),
        }
    }

    fn next_position(&self) -> usize {
        match self.behavior {
            QueueBehavior::Sequential | QueueBehavior::Random | QueueBehavior::LoopTrack => {
                self.position + 1
            }
            QueueBehavior::LoopAll => (self.position + 1) % self.items.len(),
        }
    }

    fn following_position(&self) -> usize {
        match self.behavior {
            QueueBehavior::Sequential | QueueBehavior::Random => self.position + 1,
            QueueBehavior::LoopTrack => self.position,
            QueueBehavior::LoopAll => (self.position + 1) % self.items.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        audio::normalize::NormalizationLevel,
        item_id::{ItemId, ItemIdType},
    };

    fn item(id: u128) -> PlaybackItem {
        PlaybackItem {
            item_id: ItemId::new(id, ItemIdType::Track),
            norm_level: NormalizationLevel::Track,
        }
    }

    #[test]
    fn has_following_until_the_last_item() {
        let mut queue = Queue::new();
        queue.fill(vec![item(1), item(2)], 0);
        assert!(queue.has_following());
        queue.skip_to_following();
        assert!(!queue.has_following());
    }

    #[test]
    fn user_items_and_looping_count_as_following() {
        let mut queue = Queue::new();
        queue.fill(vec![item(1)], 0);
        assert!(!queue.has_following());
        queue.add(item(2));
        assert!(queue.has_following());

        let mut queue = Queue::new();
        queue.fill(vec![item(1)], 0);
        queue.set_behaviour(QueueBehavior::LoopAll);
        assert!(queue.has_following());
    }

    #[test]
    fn following_is_what_plays_next() {
        for behavior in [
            QueueBehavior::Sequential,
            QueueBehavior::Random,
            QueueBehavior::LoopTrack,
            QueueBehavior::LoopAll,
        ] {
            let mut queue = Queue::new();
            queue.fill(vec![item(1), item(2), item(3)], 0);
            queue.set_behaviour(behavior);
            queue.add(item(4));
            for _ in 0..6 {
                let following = queue.get_following().copied();
                queue.skip_to_following();
                assert_eq!(following, queue.get_current().copied());
            }
        }
    }

    #[test]
    fn extend_continues_after_the_last_item() {
        let mut queue = Queue::new();
        queue.fill(vec![item(1), item(2)], 1);
        queue.extend(vec![item(3), item(4)]);
        assert!(queue.has_following());
        queue.skip_to_following();
        assert_eq!(queue.get_current(), Some(&item(3)));
        queue.skip_to_following();
        assert_eq!(queue.get_current(), Some(&item(4)));
        assert!(!queue.has_following());
    }
}
