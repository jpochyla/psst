use std::sync::Arc;

use druid::{im::Vector, Data, Lens};

use super::{Track, TrackId};

/// A "Song Radio" station: a list of tracks Spotify generates from a single
/// seed track.
#[derive(Clone, Data, Lens)]
pub struct SongRadio {
    pub seed: TrackId,
    /// The seed track itself, shown at the top of the page.  `None` if it could
    /// not be loaded.
    pub seed_track: Option<Arc<Track>>,
    pub tracks: Vector<Arc<Track>>,
}
