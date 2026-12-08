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
    added_items_in_main_queue: Vec<(usize, usize)>,
    user_items: Vec<PlaybackItem>,
    position: usize,
    positions: Vec<usize>,
    behavior: QueueBehavior,
    playing_from_user_items: bool,
}

impl Queue {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            added_items_in_main_queue: Vec::new(),
            user_items: Vec::new(),
            position: 0,
            positions: Vec::new(),
            behavior: QueueBehavior::default(),
            playing_from_user_items: false,
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.positions.clear();
        self.position = 0;
        self.playing_from_user_items = false;
    }

    pub fn clear_user_items(&mut self) {
        self.user_items.clear();
    }

    pub fn fill(&mut self, items: Vec<PlaybackItem>, position: usize) {
        self.positions.clear();
        self.added_items_in_main_queue.clear();
        self.items = items;
        self.position = position;
        self.playing_from_user_items = false;
        self.compute_positions();
    }

    /// Drop the first `index` user items, so the one at `index` plays next.
    pub fn skip_to_place_in_queue(&mut self, index: usize) {
        self.user_items.drain(..index.min(self.user_items.len()));
    }

    pub fn add(&mut self, item: PlaybackItem) {
        self.user_items.push(item);
    }

    /// Whether the current item was added by the user with "add to queue",
    /// as opposed to being part of the loaded album, playlist, etc.
    pub fn is_playing_user_item(&self) -> bool {
        self.playing_from_user_items
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.user_items.len() {
            self.user_items.remove(index);
        }
    }

    /// Move the user item at `from` so it ends up at index `to`.
    pub fn move_user_item(&mut self, from: usize, to: usize) {
        if from < self.user_items.len() && to < self.user_items.len() {
            let item = self.user_items.remove(from);
            self.user_items.insert(to, item);
        }
    }

    /// Returns `true` if the position already points at the item to play, so
    /// the caller must not advance it.
    fn handle_added_queue(&mut self) -> bool {
        if !self.added_items_in_main_queue.is_empty() {
            let item_index = self.added_items_in_main_queue[0].0;
            let position_index = self.added_items_in_main_queue[0].1;
            self.items.remove(item_index - 1);
            self.positions.remove(position_index);

            self.added_items_in_main_queue.remove(0);
            if self.position > 0 {
                self.position -= 1;
            }
        }

        if !self.user_items.is_empty() {
            let item = self.user_items.remove(0);
            self.items.insert(self.positions.len(), item);

            // Without a current item (nothing loaded, or the queue has run
            // out) there is nothing to insert after, so the item goes last.
            let no_current = self.position >= self.positions.len();
            let insert_at = if no_current {
                self.positions.len()
            } else {
                self.position + 1
            };
            self.positions.insert(insert_at, self.positions.len());

            self.added_items_in_main_queue
                .push((self.positions.len(), insert_at));
            self.playing_from_user_items = true;
            if no_current {
                self.position = insert_at;
            }
            no_current
        } else {
            self.playing_from_user_items = false;
            false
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
        self.playing_from_user_items = false;
    }

    pub fn skip_to_next(&mut self) {
        if !self.handle_added_queue() {
            self.position = self.next_position();
        }
    }

    pub fn skip_to_following(&mut self) {
        if !self.handle_added_queue() {
            self.position = self.following_position();
        }
    }

    pub fn get_current(&self) -> Option<&PlaybackItem> {
        let position = self.positions.get(self.position).copied()?;
        self.items.get(position)
    }

    pub fn get_following(&self) -> Option<&PlaybackItem> {
        if let Some(position) = self.positions.get(self.position).copied() {
            if let Some(item) = self.items.get(position) {
                return Some(item);
            }
        } else {
            return self.user_items.first();
        }
        None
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
    fn user_items_are_flagged_only_while_they_play() {
        let mut queue = Queue::new();
        queue.fill(vec![item(1), item(2)], 0);
        assert!(!queue.is_playing_user_item());

        queue.add(item(9));
        queue.skip_to_following();
        assert_eq!(queue.get_current(), Some(&item(9)));
        assert!(queue.is_playing_user_item());

        queue.skip_to_following();
        assert_eq!(queue.get_current(), Some(&item(2)));
        assert!(!queue.is_playing_user_item());
    }

    /// Play `count` user items, one after the other.
    fn play_user_items(queue: &mut Queue, count: usize) {
        for _ in 0..count {
            queue.skip_to_following();
            assert!(queue.is_playing_user_item());
        }
    }

    #[test]
    fn remove_counts_from_the_next_unplayed_user_item() {
        let mut queue = Queue::new();
        queue.fill(vec![item(1), item(2)], 0);
        for id in [10, 11, 12, 13] {
            queue.add(item(id));
        }
        play_user_items(&mut queue, 2);
        assert_eq!(queue.get_current(), Some(&item(11)));

        // 12 and 13 are left; remove the second of them.
        queue.remove(1);
        queue.skip_to_following();
        assert_eq!(queue.get_current(), Some(&item(12)));
        queue.skip_to_following();
        assert_eq!(queue.get_current(), Some(&item(2)));
        assert!(!queue.is_playing_user_item());
    }

    #[test]
    fn skip_to_place_counts_from_the_next_unplayed_user_item() {
        let mut queue = Queue::new();
        queue.fill(vec![item(1), item(2)], 0);
        for id in [10, 11, 12] {
            queue.add(item(id));
        }
        play_user_items(&mut queue, 3);
        for id in [20, 21, 22] {
            queue.add(item(id));
        }

        // Jump to the second of the three that are left.
        queue.skip_to_place_in_queue(1);
        queue.skip_to_next();
        assert_eq!(queue.get_current(), Some(&item(21)));
        queue.skip_to_following();
        assert_eq!(queue.get_current(), Some(&item(22)));
        queue.skip_to_following();
        assert_eq!(queue.get_current(), Some(&item(2)));
    }

    #[test]
    fn out_of_range_indices_are_ignored() {
        let mut queue = Queue::new();
        queue.fill(vec![item(1), item(2)], 0);
        queue.add(item(10));
        queue.remove(5);
        queue.skip_to_place_in_queue(5);
        queue.skip_to_following();
        assert_eq!(queue.get_current(), Some(&item(2)));
    }

    #[test]
    fn moved_user_items_play_in_the_new_order() {
        let mut queue = Queue::new();
        queue.fill(vec![item(1), item(2)], 0);
        for id in [10, 11, 12] {
            queue.add(item(id));
        }

        queue.move_user_item(2, 0);
        queue.move_user_item(1, 2);
        // Out of range, ignored.
        queue.move_user_item(0, 3);
        queue.move_user_item(3, 0);

        for id in [12, 11, 10] {
            queue.skip_to_following();
            assert_eq!(queue.get_current(), Some(&item(id)));
        }
        queue.skip_to_following();
        assert_eq!(queue.get_current(), Some(&item(2)));
    }

    #[test]
    fn user_items_play_when_nothing_is_loaded() {
        let mut queue = Queue::new();
        queue.add(item(10));
        queue.add(item(11));

        queue.skip_to_next();
        assert_eq!(queue.get_current(), Some(&item(10)));
        assert!(queue.is_playing_user_item());
        queue.skip_to_following();
        assert_eq!(queue.get_current(), Some(&item(11)));
        queue.skip_to_following();
        assert_eq!(queue.get_current(), None);

        queue.add(item(12));
        queue.skip_to_next();
        assert_eq!(queue.get_current(), Some(&item(12)));
    }

    #[test]
    fn user_items_play_after_the_queue_has_run_out() {
        let mut queue = Queue::new();
        queue.fill(vec![item(1)], 0);
        queue.skip_to_following();
        assert_eq!(queue.get_current(), None);

        queue.add(item(10));
        queue.skip_to_next();
        assert_eq!(queue.get_current(), Some(&item(10)));
        assert!(queue.is_playing_user_item());
    }

    #[test]
    fn loading_a_new_queue_resets_the_flag() {
        let mut queue = Queue::new();
        queue.fill(vec![item(1), item(2)], 0);
        queue.add(item(2));
        queue.skip_to_next();
        assert!(queue.is_playing_user_item());

        // The same track, but started from its playlist.
        queue.fill(vec![item(1), item(2)], 1);
        assert_eq!(queue.get_current(), Some(&item(2)));
        assert!(!queue.is_playing_user_item());
    }
}
