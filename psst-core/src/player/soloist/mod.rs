//! Playback through Spotify Soloist, Spotify's official headless player.
//!
//! Spotify refuses the audio keys our own player needs to more and more
//! accounts.  Soloist brings its own access, so here it decrypts and plays the
//! audio while Psst stays in charge of the queue: Soloist cannot load a list of
//! tracks, nor remove tracks from its queue.  It gets one track at a time, and
//! the following one shortly before the end, which keeps the transition
//! gapless.

mod connection;
mod daemon;
pub mod install;
mod protocol;

use std::{
    fmt,
    thread::JoinHandle,
    time::{Duration, Instant},
};

use crossbeam_channel::{unbounded, Receiver, Sender};

use crate::{
    error::Error,
    item_id::{FileId, ItemId, ItemIdType},
};

use self::protocol::{Command, Entity, Message, Position, QueueEntry, Status};
use super::{
    file::{AudioFormat, MediaPath},
    item::PlaybackItem,
    queue::Queue,
    PlayerCommand, PlayerEvent, PREVIOUS_TRACK_THRESHOLD, STOP_AFTER_CONSECUTIVE_LOADING_FAILURES,
};

pub use self::daemon::{SoloistConfig, DEVICE_NAME};

/// Soloist takes tracks back out of its queue only by playing them, so commit
/// to the following track as late as possible.
const HAND_OVER_BEFORE_END: Duration = Duration::from_secs(20);
const REPORT_QUEUE_ENDING_BEFORE_END: Duration = Duration::from_secs(30);

/// When another track starts this close to the end, the current one was over.
const END_TOLERANCE: Duration = Duration::from_secs(2);

/// Soloist does not always report the end of the last track.
const OVERDUE_AFTER_END: Duration = Duration::from_secs(3);

const ASK_FOR_STATE_AFTER: Duration = Duration::from_secs(2);
const LOADING_TIMEOUT: Duration = Duration::from_secs(15);

/// Soloist says that it is logged out until it has restored its session.
const TICKS_TO_RESTORE_SESSION: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoloistStatus {
    Starting,
    /// Soloist runs, but nobody has picked it in a Spotify app yet.
    NeedsPairing,
    Ready,
    Failed(String),
}

impl fmt::Display for SoloistStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Starting => write!(f, "Starting Spotify Soloist..."),
            Self::NeedsPairing => write!(
                f,
                "Open Spotify on your phone or computer once and pick \"{DEVICE_NAME}\" from its \
                 list of devices."
            ),
            Self::Ready => write!(f, "Spotify Soloist is ready."),
            Self::Failed(reason) => f.write_str(reason),
        }
    }
}

/// What the connection thread tells the player.
#[derive(Debug)]
pub enum SoloistEvent {
    Starting,
    Failed(String),
    Message(Message),
    /// A second has passed.
    Tick,
}

pub struct SoloistPlayer {
    sender: Sender<PlayerEvent>,
    receiver: Receiver<PlayerEvent>,
    /// Dropped first, which ends the connection thread.
    soloist: Option<Sender<Command>>,
    connection: Option<JoinHandle<()>>,
    status: SoloistStatus,
    /// Seconds since Soloist has started without being logged in.
    ticks_logged_out: usize,
    /// Whether Soloist is the device that plays.  Otherwise its commands
    /// control another device, e.g. the phone.
    is_active: bool,
    state: State,
    clock: Clock,
    queue: Queue,
    volume: f64,
    /// Following item that is already in Soloist's queue.
    handed_over: Option<PlaybackItem>,
    /// Tracks in Soloist's queue, no matter who has put them there.
    remote_queue: Vec<String>,
    last_reported: Option<Track>,
    /// Tracks that Soloist may still report from before the latest request.
    superseded: Vec<String>,
    is_pause_requested: bool,
    is_queue_ending_reported: bool,
    consecutive_loading_failures: usize,
}

enum State {
    Stopped,
    Loading {
        item: PlaybackItem,
        uri: String,
        /// None while Soloist is not ready.
        requested_at: Option<Instant>,
    },
    Playing(PlaybackItem, Track),
    Paused(PlaybackItem, Track),
}

/// A track as reported by Soloist.  Spotify may play another release than the
/// one we have asked for, with an URI of its own.
#[derive(Clone, Debug, PartialEq)]
struct Track {
    uri: String,
    /// Zero if unknown.
    duration: Duration,
}

impl SoloistPlayer {
    pub fn new(config: SoloistConfig) -> Self {
        let (soloist, commands) = unbounded();
        let mut player = Self::with_connection(soloist);
        player.volume = config.volume;
        player.connection = Some(connection::spawn(config, commands, player.sender()));
        player
    }

    fn with_connection(soloist: Sender<Command>) -> Self {
        let (sender, receiver) = unbounded();
        Self {
            sender,
            receiver,
            soloist: Some(soloist),
            connection: None,
            status: SoloistStatus::Starting,
            ticks_logged_out: 0,
            is_active: false,
            state: State::Stopped,
            clock: Clock::stopped_at(Duration::ZERO),
            queue: Queue::new(),
            volume: 1.0,
            handed_over: None,
            remote_queue: Vec::new(),
            last_reported: None,
            superseded: Vec::new(),
            is_pause_requested: false,
            is_queue_ending_reported: false,
            consecutive_loading_failures: 0,
        }
    }

    pub fn sender(&self) -> Sender<PlayerEvent> {
        self.sender.clone()
    }

    pub fn receiver(&self) -> Receiver<PlayerEvent> {
        self.receiver.clone()
    }

    pub fn handle(&mut self, event: PlayerEvent) {
        match event {
            PlayerEvent::Command(cmd) => self.handle_command(cmd),
            PlayerEvent::Soloist(event) => self.handle_soloist(event),
            PlayerEvent::Loaded {
                item,
                result: Err(err),
            } => self.handle_loading_failure(item, err),
            _ => {}
        }
    }

    fn handle_command(&mut self, cmd: PlayerCommand) {
        match cmd {
            PlayerCommand::LoadQueue { items, position } => {
                self.queue.fill(items, position);
                self.play_current();
            }
            PlayerCommand::LoadAndPlay { item } => self.load_and_play(item),
            PlayerCommand::Pause => self.pause(),
            PlayerCommand::Resume => self.resume(),
            PlayerCommand::PauseOrResume => match self.state {
                State::Playing(..) => self.pause(),
                State::Paused(..) => self.resume(),
                _ => {}
            },
            PlayerCommand::Previous => self.previous(),
            PlayerCommand::Next => self.next(),
            PlayerCommand::Stop => self.stop(),
            PlayerCommand::Seek { position } => self.seek(position),
            PlayerCommand::SetQueueBehavior { behavior } => self.queue.set_behaviour(behavior),
            PlayerCommand::AddToQueue { item } => self.queue.add(item),
            PlayerCommand::ExtendQueue { items } => self.queue.extend(items),
            PlayerCommand::SetVolume { volume } => {
                self.volume = volume;
                self.send_volume();
            }
            // Soloist looks after these on its own.
            PlayerCommand::Preload { .. } | PlayerCommand::Configure { .. } => {}
        }
    }

    fn handle_soloist(&mut self, event: SoloistEvent) {
        match event {
            SoloistEvent::Starting => {
                self.ticks_logged_out = 0;
                self.set_status(SoloistStatus::Starting);
            }
            SoloistEvent::Failed(reason) => self.set_status(SoloistStatus::Failed(reason)),
            SoloistEvent::Message(message) => self.handle_message(message),
            SoloistEvent::Tick => self.handle_tick(),
        }
    }

    fn handle_message(&mut self, message: Message) {
        match message {
            Message::AuthState { logged_in: true } => self.set_status(SoloistStatus::Ready),
            Message::AuthState { logged_in: false } => {
                let may_be_restoring = self.status == SoloistStatus::Starting
                    && self.ticks_logged_out < TICKS_TO_RESTORE_SESSION;
                if !may_be_restoring {
                    self.set_status(SoloistStatus::NeedsPairing);
                }
            }
            Message::PlaybackState {
                status,
                item,
                position,
                is_active,
            } => {
                if let Some(is_active) = is_active {
                    self.handle_active(is_active);
                }
                // The order matters: whether a track is over depends on the
                // position before this message.
                if let Some(item) = item {
                    self.handle_item(item);
                }
                self.handle_status(status);
                if let Some(position) = position {
                    self.handle_position(position);
                }
            }
            Message::TrackChanged { item } => {
                if let Some(item) = item {
                    self.handle_item(item);
                }
            }
            Message::PlaybackChanged { status } => self.handle_status(status),
            Message::DeviceChanged { is_active } => self.handle_active(is_active),
            Message::PositionSync { position } => self.handle_position(position),
            Message::QueueChanged { upcoming } => {
                self.remote_queue = upcoming
                    .into_iter()
                    .filter_map(QueueEntry::into_queued_uri)
                    .collect();
            }
            Message::Error { message } => log::warn!("soloist: refused a command: {message}"),
            Message::Other => {}
        }
    }

    fn set_status(&mut self, status: SoloistStatus) {
        if self.status == status {
            return;
        }
        self.status = status;
        self.report_status();

        if self.status == SoloistStatus::Ready {
            self.send(Command::GetQueue);
            if let State::Loading {
                item,
                requested_at: None,
                ..
            } = self.state
            {
                self.load_and_play(item);
            }
            return;
        }
        self.is_active = false;
        self.handed_over = None;
        self.remote_queue.clear();
        let has_failed = matches!(self.status, SoloistStatus::Failed(_));
        match self.state {
            State::Stopped => {}
            // Starts once Soloist is ready.
            State::Loading {
                requested_at: None, ..
            } if !has_failed => {}
            _ => self.forget_playback(),
        }
    }

    fn handle_active(&mut self, is_active: bool) {
        if self.is_active == is_active {
            return;
        }
        self.is_active = is_active;
        if is_active {
            self.send_volume();
            // The order of tracks is up to our queue.
            self.send(Command::SetShuffle(false));
            self.send(Command::SetRepeatTrack(false));
            self.send(Command::SetRepeatContext(false));
        } else {
            // Another device has taken over.
            self.show_paused();
        }
    }

    fn handle_item(&mut self, entity: Entity) {
        if entity.uri.is_empty() {
            return;
        }
        let track = Track {
            duration: entity.duration(),
            uri: entity.uri,
        };
        self.last_reported = Some(track.clone());

        match &mut self.state {
            State::Stopped => {}
            State::Loading {
                requested_at: None, ..
            } => {}
            State::Loading { item, uri, .. } => {
                if track.uri == *uri || !self.superseded.contains(&track.uri) {
                    let item = *item;
                    self.start(item, track);
                }
            }
            State::Playing(_, current) | State::Paused(_, current) => {
                let is_same = current.uri == track.uri;
                if is_same && !track.duration.is_zero() {
                    current.duration = track.duration;
                }
                let is_near_end = self.is_near_end();
                let is_handed_over = self
                    .handed_over
                    .and_then(|item| soloist_uri(item.item_id))
                    .is_some_and(|uri| uri == track.uri);
                if is_handed_over && (!is_same || is_near_end) {
                    self.advance(track);
                } else if is_same {
                    // Nothing new.
                } else if is_near_end {
                    // Soloist goes on with similar tracks on its own.
                    self.end_track();
                } else {
                    log::info!("soloist: controlled by another app");
                    self.forget_playback();
                }
            }
        }
    }

    fn handle_status(&mut self, status: Status) {
        match (&self.state, status) {
            (State::Playing(..), Status::Idle | Status::Paused)
                if self.is_near_end() && !self.is_pause_requested =>
            {
                self.end_track();
            }
            (State::Playing(..), Status::Idle | Status::Paused) => self.show_paused(),
            (State::Playing(..), Status::Playing) => self.clock.run(),
            (State::Paused(..), Status::Playing) => self.show_resumed(),
            _ => {}
        }
        if status != Status::Buffering {
            self.is_pause_requested = false;
        }
    }

    fn handle_position(&mut self, position: Position) {
        let now = position.current();
        match &self.state {
            State::Playing(..) => {
                self.clock = if position.is_moving() {
                    Clock::running_from(now)
                } else {
                    Clock::stopped_at(now)
                };
                self.report_position();
            }
            State::Paused(..) if !position.is_moving() => {
                self.clock = Clock::stopped_at(now);
                self.report_position();
            }
            State::Loading {
                item,
                uri,
                requested_at: Some(_),
            } if now < PREVIOUS_TRACK_THRESHOLD => {
                // Starting a track over does not change the track.
                let item = *item;
                if let Some(track) = self.last_reported.clone().filter(|track| track.uri == *uri) {
                    self.start(item, track);
                }
            }
            _ => {}
        }
    }

    fn handle_tick(&mut self) {
        match &self.state {
            State::Playing(_, track) => {
                let duration = track.duration;
                self.report_position();
                if duration.is_zero() {
                    return;
                }
                let position = self.clock.position();
                let remaining = duration.saturating_sub(position);
                if position >= duration + OVERDUE_AFTER_END {
                    self.end_track();
                    return;
                }
                if remaining <= REPORT_QUEUE_ENDING_BEFORE_END
                    && !self.queue.has_following()
                    && !self.is_queue_ending_reported
                {
                    self.is_queue_ending_reported = true;
                    self.emit(PlayerEvent::QueueEnding);
                }
                if remaining <= HAND_OVER_BEFORE_END {
                    self.hand_over_following();
                }
            }
            State::Loading {
                item,
                requested_at: Some(requested_at),
                ..
            } => {
                let item = *item;
                let waiting = requested_at.elapsed();
                if waiting >= LOADING_TIMEOUT {
                    self.fail(item, "Spotify Soloist did not start this track.");
                } else if waiting >= ASK_FOR_STATE_AFTER {
                    self.send(Command::GetState);
                }
            }
            _ => {}
        }
        if let SoloistStatus::Starting | SoloistStatus::NeedsPairing = self.status {
            self.ticks_logged_out += 1;
            self.send(Command::GetAuthState);
        }
    }

    fn play_current(&mut self) {
        if let Some(&item) = self.queue.get_current() {
            self.load_and_play(item);
        } else {
            self.stop();
        }
    }

    fn load_and_play(&mut self, item: PlaybackItem) {
        self.emit(PlayerEvent::Loading { item });
        let Some(uri) = soloist_uri(item.item_id) else {
            self.state = State::Loading {
                item,
                uri: String::new(),
                requested_at: None,
            };
            self.fail(item, "Spotify Soloist cannot play local files.");
            return;
        };

        // From here on, news about earlier tracks is old news.
        if let Some(track) = &self.last_reported {
            self.superseded.push(track.uri.clone());
        }
        if let State::Loading { uri, .. } = &self.state {
            self.superseded.push(uri.clone());
        }

        let is_next_in_soloist =
            self.handed_over.take() == Some(item) && matches!(self.state, State::Playing(..));
        let is_ready = self.status == SoloistStatus::Ready;
        self.state = State::Loading {
            item,
            uri: uri.clone(),
            requested_at: is_ready.then(Instant::now),
        };
        if !is_ready {
            self.send(Command::Wake);
            // Playing seems to do nothing, so tell why.
            self.report_status();
        } else if is_next_in_soloist {
            self.send(Command::SkipNext);
        } else {
            self.send(Command::Play { uri });
        }
    }

    /// Soloist plays the item.
    fn start(&mut self, item: PlaybackItem, track: Track) {
        self.superseded.clear();
        self.handed_over = None;
        self.is_pause_requested = false;
        self.is_queue_ending_reported = false;
        self.consecutive_loading_failures = 0;
        self.clock = Clock::running_from(Duration::ZERO);
        let path = media_path(item, &track);
        self.state = State::Playing(item, track);
        self.emit(PlayerEvent::Playing {
            path,
            position: Duration::ZERO,
        });
    }

    /// Soloist went on with the item we have handed over.
    fn advance(&mut self, track: Track) {
        let expected = self.handed_over.take();
        self.queue.skip_to_following();
        match self.queue.get_current().copied() {
            Some(item) if Some(item) == expected => {
                self.emit(PlayerEvent::Loading { item });
                self.start(item, track);
            }
            // The queue has changed since.
            _ => self.play_current(),
        }
    }

    fn end_track(&mut self) {
        self.queue.skip_to_following();
        self.play_current();
    }

    fn hand_over_following(&mut self) {
        if self.handed_over.is_some() {
            return;
        }
        let Some(&item) = self.queue.get_following() else {
            return;
        };
        // Soloist's queue takes only tracks.  Everything else is started when
        // the current track is over.
        if item.item_id.id_type != ItemIdType::Track {
            return;
        }
        let Some(uri) = soloist_uri(item.item_id) else {
            return;
        };
        match self.remote_queue.first() {
            None => self.send(Command::AddToQueue { uri }),
            Some(first) if *first == uri => {}
            // Something else would come first.
            Some(_) => return,
        }
        self.handed_over = Some(item);
    }

    fn handle_loading_failure(&mut self, item: PlaybackItem, err: Error) {
        if !matches!(self.state, State::Loading { item: loading, .. } if loading == item) {
            return;
        }
        self.consecutive_loading_failures += 1;
        if self.consecutive_loading_failures < STOP_AFTER_CONSECUTIVE_LOADING_FAILURES {
            log::error!("skipping, error while loading: {err}");
            self.next();
        } else {
            log::error!("stopping, error while loading: {err}");
            self.stop();
        }
    }

    /// Report the item as unplayable.  `handle_loading_failure` follows.
    fn fail(&mut self, item: PlaybackItem, reason: &str) {
        if let State::Loading { requested_at, .. } = &mut self.state {
            *requested_at = None;
        }
        self.emit(PlayerEvent::Loaded {
            item,
            result: Err(Error::SoloistError(reason.into())),
        });
    }

    fn pause(&mut self) {
        if let State::Playing(..) = self.state {
            self.is_pause_requested = true;
            self.send(Command::Pause);
        }
    }

    fn resume(&mut self) {
        if let State::Paused(..) = self.state {
            if !self.is_active {
                // Take the playback back from the other device.
                self.send(Command::Activate);
            }
            self.send(Command::Resume);
        }
    }

    fn previous(&mut self) {
        match self.state {
            State::Stopped => {}
            State::Playing(..) | State::Paused(..)
                if self.clock.position() >= PREVIOUS_TRACK_THRESHOLD =>
            {
                self.seek(Duration::ZERO);
            }
            _ => {
                self.queue.skip_to_previous();
                self.play_current();
            }
        }
    }

    fn next(&mut self) {
        if !matches!(self.state, State::Stopped) {
            self.queue.skip_to_next();
            self.play_current();
        }
    }

    fn seek(&mut self, position: Duration) {
        if let State::Playing(..) | State::Paused(..) = self.state {
            self.clock.seek(position);
            self.send(Command::Seek(position));
            self.report_position();
        }
    }

    fn stop(&mut self) {
        if self.is_active && !matches!(self.state, State::Paused(..)) {
            self.send(Command::Pause);
        }
        self.consecutive_loading_failures = 0;
        self.forget_playback();
    }

    /// Show nothing as playing, without telling Soloist.
    fn forget_playback(&mut self) {
        self.state = State::Stopped;
        self.handed_over = None;
        self.queue.clear();
        self.emit(PlayerEvent::Stopped);
    }

    fn show_paused(&mut self) {
        if let State::Playing(item, track) = &self.state {
            self.clock.stop();
            let path = media_path(*item, track);
            self.state = State::Paused(*item, track.clone());
            self.emit(PlayerEvent::Pausing {
                path,
                position: self.clock.position(),
            });
        }
    }

    fn show_resumed(&mut self) {
        if let State::Paused(item, track) = &self.state {
            self.clock.run();
            let path = media_path(*item, track);
            self.state = State::Playing(*item, track.clone());
            self.emit(PlayerEvent::Resuming {
                path,
                position: self.clock.position(),
            });
        }
    }

    fn report_position(&self) {
        if let State::Playing(item, track) | State::Paused(item, track) = &self.state {
            let mut position = self.clock.position();
            if !track.duration.is_zero() {
                position = position.min(track.duration);
            }
            self.emit(PlayerEvent::Position {
                path: media_path(*item, track),
                position,
            });
        }
    }

    fn is_near_end(&self) -> bool {
        match &self.state {
            State::Playing(_, track) => {
                track.duration.is_zero() || self.clock.position() + END_TOLERANCE >= track.duration
            }
            _ => false,
        }
    }

    fn send_volume(&self) {
        if self.is_active {
            self.send(Command::SetVolume(daemon::percent(self.volume)));
        }
    }

    fn send(&self, command: Command) {
        if let Some(soloist) = &self.soloist {
            log::debug!("soloist: {command:?}");
            soloist.send(command).ok();
        }
    }

    fn report_status(&self) {
        self.emit(PlayerEvent::SoloistStatus(self.status.clone()));
    }

    fn emit(&self, event: PlayerEvent) {
        self.sender.send(event).ok();
    }
}

impl Drop for SoloistPlayer {
    fn drop(&mut self) {
        // Wait until Soloist has stopped, so it can be started again.
        self.soloist.take();
        if let Some(connection) = self.connection.take() {
            connection.join().ok();
        }
    }
}

/// Playback position between two reports of Soloist.
struct Clock {
    position: Duration,
    running_since: Option<Instant>,
}

impl Clock {
    fn running_from(position: Duration) -> Self {
        Self {
            position,
            running_since: Some(Instant::now()),
        }
    }

    fn stopped_at(position: Duration) -> Self {
        Self {
            position,
            running_since: None,
        }
    }

    fn position(&self) -> Duration {
        self.position
            + self
                .running_since
                .map(|since| since.elapsed())
                .unwrap_or_default()
    }

    fn seek(&mut self, position: Duration) {
        self.position = position;
        self.running_since = self.running_since.map(|_| Instant::now());
    }

    fn run(&mut self) {
        self.running_since.get_or_insert_with(Instant::now);
    }

    fn stop(&mut self) {
        *self = Self::stopped_at(self.position());
    }
}

fn soloist_uri(item_id: ItemId) -> Option<String> {
    let kind = match item_id.id_type {
        ItemIdType::Track => "track",
        ItemIdType::Podcast => "episode",
        ItemIdType::LocalFile | ItemIdType::Unknown => return None,
    };
    Some(format!("spotify:{kind}:{}", item_id.to_base62()))
}

/// There is no file on our side, but upper layers identify the item by it.
fn media_path(item: PlaybackItem, track: &Track) -> MediaPath {
    MediaPath {
        item_id: item.item_id,
        file_id: FileId([0; 20]),
        file_format: AudioFormat::Unsupported,
        duration: track.duration,
    }
}

#[cfg(test)]
mod tests;
