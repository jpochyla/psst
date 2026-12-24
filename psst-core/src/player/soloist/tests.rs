use std::fs;

use serde_json::json;

use super::*;
use crate::{audio::normalize::NormalizationLevel, player::queue::QueueBehavior};

const DURATION_MS: u64 = 180_000;

struct Fixture {
    player: SoloistPlayer,
    commands: Receiver<Command>,
    events: Receiver<PlayerEvent>,
}

impl Fixture {
    fn new() -> Self {
        let (soloist, commands) = unbounded();
        let player = SoloistPlayer::with_connection(soloist);
        let events = player.receiver();
        Self {
            player,
            commands,
            events,
        }
    }

    /// Soloist is paired and plays the first of the items.
    fn playing(items: &[PlaybackItem]) -> Self {
        let mut fixture = Self::new();
        fixture.tell(json!({"type": "auth_state", "logged_in": true}));
        fixture.load(items, 0);
        fixture.tell(json!({"type": "device_changed", "is_active": true}));
        fixture.track_changed(&uri(items[0]));
        fixture.commands();
        fixture.events();
        fixture
    }

    fn load(&mut self, items: &[PlaybackItem], position: usize) {
        self.command(PlayerCommand::LoadQueue {
            items: items.to_vec(),
            position,
        });
    }

    fn command(&mut self, command: PlayerCommand) {
        self.player.handle(PlayerEvent::Command(command));
    }

    fn soloist(&mut self, event: SoloistEvent) {
        self.player.handle(PlayerEvent::Soloist(event));
    }

    fn tell(&mut self, message: serde_json::Value) {
        self.soloist(SoloistEvent::Message(
            serde_json::from_value(message).unwrap(),
        ));
    }

    fn track_changed(&mut self, uri: &str) {
        self.tell(json!({"type": "track_changed", "item": {
            "uri": uri,
            "decorations": {"playback": {"duration_ms": DURATION_MS}},
        }}));
    }

    fn position(&mut self, position_ms: u64) {
        self.tell(json!({"type": "position_sync", "position": {
            "position_ms": position_ms, "timestamp_ms": 0, "speed": 1.0,
        }}));
    }

    fn status(&mut self, status: &str) {
        self.tell(json!({"type": "playback_changed", "status": status}));
    }

    fn commands(&self) -> Vec<Command> {
        self.commands.try_iter().collect()
    }

    /// Events for the upper layers since the last call, without positions.
    fn events(&self) -> Vec<String> {
        self.events
            .try_iter()
            .filter_map(|event| match event {
                PlayerEvent::Loading { item } => Some(format!("loading {}", item.item_id.id)),
                PlayerEvent::Playing { path, .. } => Some(format!("playing {}", path.item_id.id)),
                PlayerEvent::Pausing { .. } => Some("pausing".into()),
                PlayerEvent::Resuming { .. } => Some("resuming".into()),
                PlayerEvent::Stopped => Some("stopped".into()),
                PlayerEvent::QueueEnding => Some("queue ending".into()),
                PlayerEvent::Loaded { .. } => Some("failed".into()),
                PlayerEvent::SoloistStatus(status) => Some(format!("{status:?}")),
                _ => None,
            })
            .collect()
    }
}

fn track(id: u128) -> PlaybackItem {
    PlaybackItem {
        item_id: ItemId::new(id, ItemIdType::Track),
        norm_level: NormalizationLevel::Track,
    }
}

fn uri(item: PlaybackItem) -> String {
    soloist_uri(item.item_id).unwrap()
}

fn play(id: u128) -> Command {
    Command::Play {
        uri: uri(track(id)),
    }
}

fn enqueue(id: u128) -> Command {
    Command::AddToQueue {
        uri: uri(track(id)),
    }
}

#[test]
fn waits_for_the_session_to_be_restored() {
    let mut fixture = Fixture::new();
    fixture.tell(json!({"type": "auth_state", "logged_in": false}));
    fixture.soloist(SoloistEvent::Tick);
    assert_eq!(fixture.commands(), [Command::GetAuthState]);
    fixture.tell(json!({"type": "auth_state", "logged_in": true}));
    assert_eq!(fixture.events(), ["Ready"]);
}

#[test]
fn starts_the_waiting_track_once_paired() {
    let mut fixture = Fixture::new();
    for _ in 0..TICKS_TO_RESTORE_SESSION {
        fixture.soloist(SoloistEvent::Tick);
    }
    fixture.commands();
    fixture.tell(json!({"type": "auth_state", "logged_in": false}));
    fixture.load(&[track(1), track(2)], 1);
    assert_eq!(fixture.commands(), [Command::Wake]);
    assert_eq!(
        fixture.events(),
        ["NeedsPairing", "loading 2", "NeedsPairing"]
    );

    fixture.tell(json!({"type": "auth_state", "logged_in": true}));
    assert_eq!(fixture.commands(), [Command::GetQueue, play(2)]);
    fixture.track_changed(&uri(track(2)));
    assert_eq!(fixture.events(), ["Ready", "loading 2", "playing 2"]);
}

#[test]
fn sets_soloist_up_only_when_it_is_the_active_device() {
    let mut fixture = Fixture::new();
    fixture.command(PlayerCommand::SetVolume { volume: 0.4 });
    fixture.tell(json!({"type": "auth_state", "logged_in": true}));
    assert_eq!(fixture.commands(), [Command::GetQueue]);

    fixture.tell(json!({"type": "device_changed", "is_active": true}));
    assert_eq!(
        fixture.commands(),
        [
            Command::SetVolume(40),
            Command::SetShuffle(false),
            Command::SetRepeatTrack(false),
            Command::SetRepeatContext(false),
        ]
    );
}

#[test]
fn hands_the_following_track_over_and_goes_on_without_a_gap() {
    let mut fixture = Fixture::playing(&[track(1), track(2)]);
    fixture.position(100_000);
    fixture.soloist(SoloistEvent::Tick);
    assert_eq!(fixture.commands(), []);

    fixture.position(165_000);
    fixture.soloist(SoloistEvent::Tick);
    fixture.soloist(SoloistEvent::Tick);
    assert_eq!(fixture.commands(), [enqueue(2)]);

    fixture.position(179_900);
    fixture.track_changed(&uri(track(2)));
    assert_eq!(fixture.commands(), []);
    assert_eq!(fixture.events(), ["loading 2", "playing 2"]);
}

#[test]
fn does_not_hand_over_behind_a_leftover() {
    let mut fixture = Fixture::playing(&[track(1), track(2)]);
    fixture.tell(json!({"type": "queue_changed", "upcoming": [
        {"source": "queue", "item": {"uri": uri(track(9))}},
    ]}));
    fixture.position(170_000);
    fixture.soloist(SoloistEvent::Tick);
    assert_eq!(fixture.commands(), []);

    // The leftover starts and is replaced.
    fixture.position(179_900);
    fixture.track_changed(&uri(track(9)));
    assert_eq!(fixture.commands(), [play(2)]);
    fixture.track_changed(&uri(track(2)));
    assert_eq!(fixture.events(), ["loading 2", "playing 2"]);
}

#[test]
fn queue_changes_after_the_handover_win() {
    let mut fixture = Fixture::playing(&[track(1), track(2)]);
    fixture.position(170_000);
    fixture.soloist(SoloistEvent::Tick);
    assert_eq!(fixture.commands(), [enqueue(2)]);

    fixture.command(PlayerCommand::AddToQueue { item: track(3) });
    fixture.position(179_900);
    fixture.track_changed(&uri(track(2)));
    assert_eq!(fixture.commands(), [play(3)]);
}

#[test]
fn next_uses_the_track_that_is_already_handed_over() {
    let mut fixture = Fixture::playing(&[track(1), track(2)]);
    fixture.position(170_000);
    fixture.soloist(SoloistEvent::Tick);
    fixture.commands();
    fixture.command(PlayerCommand::Next);
    assert_eq!(fixture.commands(), [Command::SkipNext]);
}

#[test]
fn stops_instead_of_playing_similar_tracks() {
    let mut fixture = Fixture::playing(&[track(1)]);
    fixture.position(160_000);
    fixture.soloist(SoloistEvent::Tick);
    fixture.position(179_500);
    fixture.track_changed("spotify:track:similar");
    // Another report about the same track must not count twice.
    fixture.tell(json!({"type": "playback_state", "status": "playing",
        "item": {"uri": "spotify:track:similar"}}));
    assert_eq!(fixture.commands(), [Command::Pause]);
    assert_eq!(fixture.events(), ["queue ending", "stopped"]);
}

#[test]
fn notices_the_end_without_another_track() {
    for status in ["idle", "paused"] {
        let mut fixture = Fixture::playing(&[track(1), track(2)]);
        fixture.position(179_500);
        fixture.status(status);
        assert_eq!(fixture.commands(), [play(2)]);
    }
    // Soloist may just say nothing.
    let mut fixture = Fixture::playing(&[track(1), track(2)]);
    fixture.position(DURATION_MS + 4_000);
    fixture.soloist(SoloistEvent::Tick);
    assert_eq!(fixture.commands(), [play(2)]);
}

#[test]
fn pausing_right_before_the_end_is_not_the_end() {
    let mut fixture = Fixture::playing(&[track(1), track(2)]);
    fixture.position(179_000);
    fixture.command(PlayerCommand::Pause);
    fixture.status("paused");
    assert_eq!(fixture.commands(), [Command::Pause]);
    assert_eq!(fixture.events(), ["pausing"]);

    fixture.command(PlayerCommand::PauseOrResume);
    fixture.status("playing");
    assert_eq!(fixture.commands(), [Command::Resume]);
    assert_eq!(fixture.events(), ["resuming"]);
}

#[test]
fn accepts_another_release_but_not_old_news() {
    let mut fixture = Fixture::playing(&[track(1), track(2), track(3)]);
    fixture.command(PlayerCommand::Next);
    fixture.command(PlayerCommand::Next);
    assert_eq!(fixture.commands(), [play(2), play(3)]);

    fixture.track_changed(&uri(track(1)));
    fixture.track_changed(&uri(track(2)));
    assert_eq!(fixture.events(), ["loading 2", "loading 3"]);
    fixture.track_changed("spotify:track:other-release-of-3");
    assert_eq!(fixture.events(), ["playing 3"]);
}

#[test]
fn starts_the_same_track_over() {
    let mut fixture = Fixture::playing(&[track(1)]);
    fixture.position(90_000);
    fixture.load(&[track(1)], 0);
    fixture.position(0);
    assert_eq!(fixture.commands(), [play(1)]);
    assert_eq!(fixture.events(), ["loading 1", "playing 1"]);
}

#[test]
fn repeats_a_single_track() {
    let mut fixture = Fixture::playing(&[track(1), track(2)]);
    fixture.command(PlayerCommand::SetQueueBehavior {
        behavior: QueueBehavior::LoopTrack,
    });
    fixture.position(170_000);
    fixture.soloist(SoloistEvent::Tick);
    // Not a new round yet.
    fixture.track_changed(&uri(track(1)));
    assert_eq!(fixture.commands(), [enqueue(1)]);
    assert_eq!(fixture.events(), Vec::<String>::new());

    fixture.position(179_900);
    fixture.track_changed(&uri(track(1)));
    assert_eq!(fixture.events(), ["loading 1", "playing 1"]);
}

#[test]
fn leaves_other_devices_alone() {
    let mut fixture = Fixture::playing(&[track(1), track(2)]);
    fixture.position(60_000);
    fixture.tell(json!({"type": "device_changed", "is_active": false}));
    fixture.command(PlayerCommand::SetVolume { volume: 0.1 });
    assert_eq!(fixture.commands(), []);
    assert_eq!(fixture.events(), ["pausing"]);

    fixture.command(PlayerCommand::Resume);
    assert_eq!(fixture.commands(), [Command::Activate, Command::Resume]);
}

#[test]
fn gives_way_to_another_app() {
    let mut fixture = Fixture::playing(&[track(1), track(2)]);
    fixture.position(60_000);
    fixture.track_changed("spotify:track:from-the-phone");
    assert_eq!(fixture.commands(), []);
    assert_eq!(fixture.events(), ["stopped"]);
}

#[test]
fn plays_episodes_and_skips_local_files() {
    let episode = PlaybackItem {
        item_id: ItemId::new(5, ItemIdType::Podcast),
        ..track(5)
    };
    let local = PlaybackItem {
        item_id: ItemId::new(6, ItemIdType::LocalFile),
        ..track(6)
    };
    let mut fixture = Fixture::playing(&[track(1), local, episode]);
    fixture.command(PlayerCommand::Next);
    // The failure goes through the event loop, for the user to see.
    let failure = fixture
        .events
        .try_iter()
        .find(|event| matches!(event, PlayerEvent::Loaded { .. }))
        .unwrap();
    fixture.player.handle(failure);
    let commands = fixture.commands();
    assert!(
        matches!(&commands[..], [Command::Play { uri }] if uri.starts_with("spotify:episode:")),
        "{commands:?}"
    );
}

#[test]
fn a_failure_stops_the_playback() {
    let mut fixture = Fixture::playing(&[track(1), track(2)]);
    fixture.soloist(SoloistEvent::Failed("gone".into()));
    assert_eq!(fixture.events(), ["Failed(\"gone\")", "stopped"]);
    // The next try starts Soloist again, and waits for it.
    fixture.load(&[track(2)], 0);
    fixture.soloist(SoloistEvent::Starting);
    assert_eq!(fixture.commands(), [Command::Wake]);
    fixture.events();
    fixture.tell(json!({"type": "auth_state", "logged_in": true}));
    assert_eq!(fixture.commands(), [Command::GetQueue, play(2)]);
}

/// Talks to a server in place of a Soloist that is already running.
#[test]
fn connects_and_exchanges_messages() {
    let root = tempfile::tempdir().unwrap();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let data_dir = root.path().join("data");
    fs::create_dir_all(&data_dir).unwrap();
    let port = server.local_addr().unwrap().port();
    fs::write(data_dir.join("ws.port"), format!("{port}\n")).unwrap();

    let soloist = std::thread::spawn(move || {
        let mut socket = tungstenite::accept(server.accept().unwrap().0).unwrap();
        let mut send = |message: serde_json::Value| {
            socket
                .send(tungstenite::Message::Text(message.to_string()))
                .unwrap();
        };
        send(json!({"type": "auth_state", "logged_in": true, "device_name": "Psst"}));
        send(json!({"type": "something_new"}));
        let mut received = Vec::new();
        while let Ok(message) = socket.read() {
            if let Ok(text) = message.to_text() {
                let message: serde_json::Value = serde_json::from_str(text).unwrap();
                let is_play = message["command"] == "play";
                received.push(message);
                if is_play {
                    break;
                }
            }
        }
        received
    });

    let mut player = SoloistPlayer::new(SoloistConfig {
        root: root.path().into(),
        cache_dir: root.path().join("cache"),
        api_key: "test".into(),
        volume: 0.5,
    });
    player.handle(PlayerEvent::Command(PlayerCommand::LoadQueue {
        items: vec![track(1)],
        position: 0,
    }));
    let events = player.receiver();
    while !soloist.is_finished() {
        if let Ok(event) = events.recv_timeout(Duration::from_millis(50)) {
            player.handle(event);
        }
    }
    let received = soloist.join().unwrap();
    assert_eq!(
        received.last().unwrap(),
        &json!({"type": "command", "command": "play", "uri": uri(track(1))})
    );
}
