use std::sync::Arc;

use druid::{im::Vector, Data, Lens};

use super::{Track, TrackId};

/// A "Song Radio" station: a list of tracks Spotify generates from a single
/// seed track.
#[derive(Clone, Data, Lens)]
pub struct SongRadio {
    pub seed: TrackId,
    pub tracks: Vector<Arc<Track>>,
}
