use std::sync::Arc;

use druid::{im::Vector, Data, Lens};

use super::{Track, TrackId};

/// A "Song Radio" station: a list of tracks Spotify generates from a single
/// seed track. Produced by [`crate::webapi::WebApi::song_radio`].
#[derive(Clone, Data, Lens)]
pub struct SongRadio {
    pub seed: TrackId,
    pub tracks: Vector<Arc<Track>>,
}
