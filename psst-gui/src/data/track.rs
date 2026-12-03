use std::{convert::TryFrom, sync::Arc, time::Duration};

use druid::{im::Vector, lens::Map, Data, Lens};
use itertools::Itertools;
use psst_core::item_id::{ItemId, ItemIdType};
use serde::{Deserialize, Serialize};

use crate::data::{AlbumLink, ArtistLink};

#[derive(Clone, Debug, Data, Lens, Deserialize)]
pub struct Track {
    #[serde(default)]
    pub id: TrackId,
    pub name: Arc<str>,
    pub album: Option<AlbumLink>,
    pub artists: Vector<ArtistLink>,
    #[serde(rename = "duration_ms")]
    #[serde(deserialize_with = "super::utils::deserialize_millis")]
    pub duration: Duration,
    pub disc_number: usize,
    pub track_number: usize,
    pub explicit: bool,
    pub is_local: bool,
    #[serde(skip_deserializing)]
    pub local_path: Option<Arc<str>>,
    pub is_playable: Option<bool>,
    #[serde(default)]
    pub popularity: Option<u32>,
    #[serde(skip)]
    pub track_pos: usize,
    pub lyrics: Option<Arc<[TrackLines]>>,
}

impl Track {
    /// Spotify reports that this track cannot be played in the user's market.
    /// Local files carry `is_playable: false` as well, but those we play from disk.
    pub fn is_unavailable(&self) -> bool {
        self.is_playable == Some(false) && self.local_path.is_none()
    }

    pub fn lens_artist_name() -> impl Lens<Self, Arc<str>> {
        Map::new(
            |track: &Self| track.artist_name(),
            |_, _| {
                // Immutable.
            },
        )
    }

    pub fn lens_album_name() -> impl Lens<Self, Arc<str>> {
        Map::new(
            |track: &Self| track.album_name(),
            |_, _| {
                // Immutable.
            },
        )
    }

    pub fn artist_name(&self) -> Arc<str> {
        self.artists
            .front()
            .map(|artist| artist.name.clone())
            .unwrap_or_else(|| "Unknown".into())
    }

    pub fn artist_names(&self) -> String {
        self.artists
            .iter()
            .map(|artist| artist.name.clone())
            .join(", ")
    }

    pub fn album_name(&self) -> Arc<str> {
        self.album
            .as_ref()
            .map(|album| album.name.clone())
            .unwrap_or_else(|| "Unknown".into())
    }

    pub fn url(&self) -> String {
        format!("https://open.spotify.com/track/{}", self.id.0.to_base62())
    }
}

#[derive(Clone, Debug, Data, Lens, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrackLines {
    pub start_time_ms: String,
    pub words: String,
    pub end_time_ms: String,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Hash, Deserialize, Serialize)]
#[serde(try_from = "String")]
#[serde(into = "String")]
pub struct TrackId(pub ItemId);

impl Data for TrackId {
    fn same(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl TryFrom<String> for TrackId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        ItemId::from_base62(&value, ItemIdType::Track)
            .ok_or("Invalid ID")
            .map(Self)
    }
}

impl From<TrackId> for String {
    fn from(id: TrackId) -> Self {
        id.0.to_base62()
    }
}

#[derive(Clone, Data, Debug, Deserialize)]
#[allow(dead_code)]
pub struct AudioAnalysis {
    pub segments: Vector<AudioSegment>,
}

#[derive(Clone, Data, Debug, Deserialize)]
#[allow(dead_code)]
pub struct AudioSegment {
    #[serde(flatten)]
    pub interval: TimeInterval,
    pub loudness_start: f64,
    pub loudness_max: f64,
    pub loudness_max_time: f64,
}

#[derive(Clone, Data, Debug, Deserialize)]
#[allow(dead_code)]
pub struct TimeInterval {
    #[serde(deserialize_with = "super::utils::deserialize_secs")]
    pub start: Duration,
    #[serde(deserialize_with = "super::utils::deserialize_secs")]
    pub duration: Duration,
    pub confidence: f64,
}
