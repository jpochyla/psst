//! Messages of Soloist's local WebSocket API.
//!
//! <https://developer.spotify.com/documentation/soloist/reference/websocket-api>

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Play {
        uri: String,
    },
    Resume,
    Pause,
    SkipNext,
    Seek(Duration),
    /// In percent.
    SetVolume(u8),
    AddToQueue {
        uri: String,
    },
    SetShuffle(bool),
    SetRepeatContext(bool),
    SetRepeatTrack(bool),
    Activate,
    GetAuthState,
    GetState,
    GetQueue,
    /// Nothing Soloist knows about.  Starts it again after it has failed.
    Wake,
}

impl Command {
    pub fn to_message(&self) -> Option<String> {
        let mut message: Value = match self {
            Self::Play { uri } => json!({"command": "play", "uri": uri}),
            Self::Resume => json!({"command": "play"}),
            Self::Pause => json!({"command": "pause"}),
            Self::SkipNext => json!({"command": "skip_next"}),
            Self::Seek(position) => {
                json!({"command": "seek", "position_ms": position.as_millis() as u64})
            }
            Self::SetVolume(volume) => json!({"command": "set_volume", "volume": volume}),
            Self::AddToQueue { uri } => json!({"command": "add_to_queue", "uri": uri}),
            Self::SetShuffle(on) => json!({"command": "set_shuffle", "enabled": on}),
            Self::SetRepeatContext(on) => json!({"command": "set_repeat_context", "enabled": on}),
            Self::SetRepeatTrack(on) => json!({"command": "set_repeat_track", "enabled": on}),
            Self::Activate => json!({"command": "activate"}),
            Self::GetAuthState => json!({"command": "get_auth_state"}),
            Self::GetState => json!({"command": "get_state"}),
            Self::GetQueue => json!({"command": "get_queue", "limit": 10}),
            Self::Wake => return None,
        };
        message["type"] = json!("command");
        Some(message.to_string())
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    AuthState {
        logged_in: bool,
    },
    PlaybackState {
        #[serde(default)]
        status: Status,
        item: Option<Entity>,
        position: Option<Position>,
        is_active: Option<bool>,
    },
    TrackChanged {
        item: Option<Entity>,
    },
    PlaybackChanged {
        status: Status,
    },
    DeviceChanged {
        is_active: bool,
    },
    PositionSync {
        position: Position,
    },
    QueueChanged {
        #[serde(default)]
        upcoming: Vec<QueueEntry>,
    },
    Error {
        #[serde(default)]
        message: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Idle,
    Playing,
    Paused,
    Buffering,
    #[default]
    #[serde(other)]
    Unknown,
}

/// A track or an episode.  Everything but the URI is optional, and the URI may
/// be empty.
#[derive(Debug, Default, Deserialize)]
pub struct Entity {
    #[serde(default)]
    pub uri: String,
    decorations: Option<Decorations>,
}

#[derive(Debug, Deserialize)]
struct Decorations {
    playback: Option<PlaybackDecoration>,
}

#[derive(Debug, Deserialize)]
struct PlaybackDecoration {
    duration_ms: Option<f64>,
}

impl Entity {
    /// Zero if Soloist does not tell.
    pub fn duration(&self) -> Duration {
        self.decorations
            .as_ref()
            .and_then(|decorations| decorations.playback.as_ref())
            .and_then(|playback| playback.duration_ms)
            .map(millis)
            .unwrap_or_default()
    }
}

/// Where the playback head was at `timestamp_ms`, and how fast it moves.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Position {
    #[serde(default)]
    position_ms: f64,
    #[serde(default)]
    timestamp_ms: f64,
    #[serde(default)]
    speed: f64,
}

impl Position {
    pub fn is_moving(&self) -> bool {
        self.speed > 0.0
    }

    /// The position right now.
    pub fn current(&self) -> Duration {
        let elapsed = if self.timestamp_ms > 0.0 && self.is_moving() {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            (now.as_millis() as f64 - self.timestamp_ms).max(0.0) * self.speed
        } else {
            0.0
        };
        millis(self.position_ms + elapsed)
    }
}

#[derive(Debug, Deserialize)]
pub struct QueueEntry {
    #[serde(default)]
    source: String,
    item: Option<Entity>,
}

impl QueueEntry {
    /// The URI, if the track was put into the queue explicitly.
    pub fn into_queued_uri(self) -> Option<String> {
        if self.source == "queue" {
            self.item.map(|item| item.uri)
        } else {
            None
        }
    }
}

fn millis(ms: f64) -> Duration {
    Duration::from_millis(ms.max(0.0) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Message {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn commands_follow_the_documented_shape() {
        let message: Value = serde_json::from_str(
            &Command::Seek(Duration::from_millis(1500))
                .to_message()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            message,
            json!({"type": "command", "command": "seek", "position_ms": 1500})
        );
        assert_eq!(Command::Wake.to_message(), None);
    }

    #[test]
    fn reads_a_playback_state() {
        let message = parse(
            r#"{"type":"playback_state","status":"playing","is_active":true,"volume":50,
                "item":{"uri":"spotify:track:a","entity_type":"track",
                        "decorations":{"identity":{"name":"A"},"playback":{"duration_ms":180000}}},
                "position":{"position_ms":4200,"timestamp_ms":0,"speed":1.0}}"#,
        );
        let Message::PlaybackState {
            status,
            item: Some(item),
            position: Some(position),
            is_active: Some(true),
        } = message
        else {
            panic!("unexpected {message:?}");
        };
        assert_eq!(status, Status::Playing);
        assert_eq!(item.uri, "spotify:track:a");
        assert_eq!(item.duration(), Duration::from_secs(180));
        assert_eq!(position.current(), Duration::from_millis(4200));
    }

    #[test]
    fn tolerates_missing_fields_and_unknown_values() {
        assert!(matches!(
            parse(r#"{"type":"playback_state","item":null,"position":null}"#),
            Message::PlaybackState {
                status: Status::Unknown,
                item: None,
                ..
            }
        ));
        assert!(matches!(
            parse(r#"{"type":"playback_changed","status":"rewinding"}"#),
            Message::PlaybackChanged {
                status: Status::Unknown
            }
        ));
        assert!(matches!(
            parse(r#"{"type":"command_result","command":"pause"}"#),
            Message::Other
        ));
    }

    #[test]
    fn only_explicitly_queued_tracks_count() {
        let Message::QueueChanged { upcoming } = parse(
            r#"{"type":"queue_changed","previous":[],"upcoming":[
                {"uid":"1","source":"queue","item":{"uri":"spotify:track:a"}},
                {"uid":"2","source":"autoplay","item":{"uri":"spotify:track:b"}}]}"#,
        ) else {
            panic!();
        };
        let queued: Vec<String> = upcoming
            .into_iter()
            .filter_map(QueueEntry::into_queued_uri)
            .collect();
        assert_eq!(queued, ["spotify:track:a"]);
    }
}
