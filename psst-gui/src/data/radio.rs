use std::sync::Arc;

use druid::{im::Vector, Data, Lens};

use super::{Track, TrackId};

/// A "Song Radio" station: a list of tracks Spotify generates from a single
/// seed track.
#[derive(Clone, Data, Lens)]
pub struct SongRadio {
    pub seed: TrackId,
    pub tracks: Vector<Arc<Track>>,
    // pub seed_features: Option<AudioFeatures>,
}

// /// Audio features of a single track. Not currently used.
// #[derive(Clone, Debug, Data, Lens, serde::Deserialize)]
// pub struct AudioFeatures {
//     pub acousticness: f64,
//     pub danceability: f64,
//     pub energy: f64,
//     pub instrumentalness: f64,
//     pub liveness: f64,
//     pub loudness: f64,
//     pub speechiness: f64,
//     pub valence: f64,
//     pub tempo: f64,
//     pub key: i64,
//     pub mode: i64,
//     pub time_signature: i64,
// }
