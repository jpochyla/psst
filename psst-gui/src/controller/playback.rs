use std::{
    mem,
    sync::Arc,
    thread::{self, JoinHandle},
    time::Duration,
};

use crossbeam_channel::{Receiver, Sender};
use druid::{
    im::Vector,
    widget::{prelude::*, Controller},
    Code, ExtEventSink, KbKey, WindowHandle,
};
use psst_core::{
    audio::{normalize::NormalizationLevel, output::DefaultAudioOutput},
    cache::Cache,
    cdn::Cdn,
    error::Error,
    item_id::{ItemId, ItemIdType},
    lastfm::LastFmClient,
    player::{
        item::PlaybackItem,
        soloist::{SoloistPlayer, SoloistStatus},
        Player, PlayerCommand, PlayerEvent,
    },
};
use rustfm_scrobble::Scrobbler;
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{
    cmd,
    data::Nav,
    data::{
        AppState, AutoplayRequest, Config, NowPlaying, Playable, Playback, PlaybackOrigin,
        PlaybackState, QueueBehavior, QueueEntry, Track, TrackId,
    },
    ui::lyrics,
};

pub struct PlaybackController {
    sender: Option<Sender<PlayerEvent>>,
    thread: Option<JoinHandle<()>>,
    output: Option<DefaultAudioOutput>,
    media_controls: Option<MediaControls>,
    has_scrobbled: bool,
    scrobbler: Option<Scrobbler>,
    startup: bool,
    restored: bool,
    resume_at: Option<(ItemId, Duration)>,
    autoplay_pending: bool,
}
fn init_scrobbler_instance(data: &AppState) -> Option<Scrobbler> {
    if data.config.lastfm_enable {
        if let (Some(api_key), Some(api_secret), Some(session_key)) = (
            data.config.lastfm_api_key.as_deref(),
            data.config.lastfm_api_secret.as_deref(),
            data.config.lastfm_session_key.as_deref(),
        ) {
            match LastFmClient::create_scrobbler(Some(api_key), Some(api_secret), Some(session_key))
            {
                Ok(scr) => {
                    log::info!("Last.fm Scrobbler instance created/updated.");
                    return Some(scr);
                }
                Err(e) => {
                    log::warn!("Failed to create/update Last.fm Scrobbler instance: {e}");
                }
            }
        } else {
            log::info!("Last.fm credentials incomplete or removed, clearing Scrobbler instance.");
        }
    } else {
        log::info!("Last.fm scrobbling is disabled, clearing Scrobbler instance.");
    }
    None
}

impl PlaybackController {
    pub fn new() -> Self {
        Self {
            sender: None,
            thread: None,
            output: None,
            media_controls: None,
            has_scrobbled: false,
            scrobbler: None,
            startup: true,
            restored: false,
            resume_at: None,
            autoplay_pending: false,
        }
    }

    /// Start the player, replacing one that is already running.
    fn start_player(
        &mut self,
        data: &AppState,
        event_sink: ExtEventSink,
        widget_id: WidgetId,
        window: &WindowHandle,
    ) {
        self.shut_down_player();

        let sender = if let Some(mut config) = data.config.soloist() {
            log::info!("playing through Spotify Soloist");
            config.volume = data.playback.volume;
            let mut player = SoloistPlayer::new(config);
            let (sender, receiver) = (player.sender(), player.receiver());
            self.thread = Some(thread::spawn(move || {
                Self::service_events(
                    receiver,
                    |event| player.handle(event),
                    event_sink,
                    widget_id,
                );
            }));
            sender
        } else {
            let output = DefaultAudioOutput::open().unwrap();
            let cache_dir = Config::cache_dir().unwrap();
            let proxy_url = Config::proxy();
            let mut player = Player::new(
                data.session.clone(),
                Cdn::new(data.session.clone(), proxy_url.as_deref()).unwrap(),
                Cache::new(cache_dir).unwrap(),
                data.config.playback(),
                &output,
            );
            self.output.replace(output);
            let (sender, receiver) = (player.sender(), player.receiver());
            self.thread = Some(thread::spawn(move || {
                Self::service_events(
                    receiver,
                    |event| player.handle(event),
                    event_sink,
                    widget_id,
                );
            }));
            sender
        };

        self.media_controls = Self::create_media_controls(sender.clone(), window)
            .map_err(|err| log::error!("failed to connect to media control interface: {err:?}"))
            .ok();
        self.sender = Some(sender);

        // Initialize values loaded from the config.
        self.set_volume(data.playback.volume);
        self.set_queue_behavior(data.playback.queue_behavior);
    }

    fn shut_down_player(&mut self) {
        // The controls keep sending to the old player.
        self.media_controls.take();
        self.stop();
        self.send(PlayerEvent::Shutdown);
        self.sender.take();
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
        self.output.take();
    }

    fn service_events(
        receiver: Receiver<PlayerEvent>,
        mut handle: impl FnMut(PlayerEvent),
        event_sink: ExtEventSink,
        widget_id: WidgetId,
    ) {
        for event in receiver {
            // Forward events that affect the UI state to the UI thread.
            match &event {
                PlayerEvent::Loading { item } => {
                    event_sink
                        .submit_command(cmd::PLAYBACK_LOADING, item.item_id, widget_id)
                        .unwrap();
                }
                PlayerEvent::Playing { path, position } => {
                    let progress = position.to_owned();
                    event_sink
                        .submit_command(cmd::PLAYBACK_PLAYING, (path.item_id, progress), widget_id)
                        .unwrap();
                }
                PlayerEvent::Pausing { .. } => {
                    event_sink
                        .submit_command(cmd::PLAYBACK_PAUSING, (), widget_id)
                        .unwrap();
                }
                PlayerEvent::Resuming { .. } => {
                    event_sink
                        .submit_command(cmd::PLAYBACK_RESUMING, (), widget_id)
                        .unwrap();
                }
                PlayerEvent::Position { position, .. } => {
                    let progress = position.to_owned();
                    event_sink
                        .submit_command(cmd::PLAYBACK_PROGRESS, progress, widget_id)
                        .unwrap();
                }
                PlayerEvent::Blocked { .. } => {
                    event_sink
                        .submit_command(cmd::PLAYBACK_BLOCKED, (), widget_id)
                        .unwrap();
                }
                PlayerEvent::QueueEnding => {
                    event_sink
                        .submit_command(cmd::PLAYBACK_QUEUE_ENDING, (), widget_id)
                        .unwrap();
                }
                PlayerEvent::Stopped => {
                    event_sink
                        .submit_command(cmd::PLAYBACK_STOPPED, (), widget_id)
                        .unwrap();
                }
                PlayerEvent::Loaded {
                    item,
                    result: Err(err),
                } => {
                    // No audio file, retrying will not help.
                    if matches!(err, Error::MediaFileNotFound) {
                        event_sink
                            .submit_command(cmd::PLAYBACK_UNPLAYABLE, item.item_id, widget_id)
                            .unwrap();
                    }
                    event_sink
                        .submit_command(cmd::PLAYBACK_LOAD_FAILED, err.to_string(), widget_id)
                        .unwrap();
                }
                PlayerEvent::SoloistStatus(status) => {
                    event_sink
                        .submit_command(cmd::PLAYBACK_SOLOIST_STATUS, status.clone(), widget_id)
                        .unwrap();
                }
                PlayerEvent::Shutdown => {
                    event_sink
                        .submit_command(cmd::PLAYBACK_STOPPED, (), widget_id)
                        .unwrap();
                    break;
                }
                _ => {}
            }

            // Let the player react to its internal events.
            handle(event);
        }
    }

    fn create_media_controls(
        sender: Sender<PlayerEvent>,
        #[allow(unused_variables)] window: &WindowHandle,
    ) -> Result<MediaControls, souvlaki::Error> {
        let hwnd = {
            #[cfg(target_os = "windows")]
            {
                use raw_window_handle::{HasRawWindowHandle, RawWindowHandle};
                let handle = match window.raw_window_handle() {
                    RawWindowHandle::Win32(h) => h,
                    _ => unreachable!(),
                };
                Some(handle.hwnd)
            }
            #[cfg(not(target_os = "windows"))]
            None
        };

        let mut media_controls = MediaControls::new(PlatformConfig {
            dbus_name: format!("com.jpochyla.psst.{}", random_lowercase_string(8)).as_str(),
            display_name: "Psst",
            hwnd,
        })?;

        media_controls.attach(move |event| {
            Self::handle_media_control_event(event, &sender);
        })?;

        Ok(media_controls)
    }

    fn handle_media_control_event(event: MediaControlEvent, sender: &Sender<PlayerEvent>) {
        let cmd = match event {
            MediaControlEvent::Play => PlayerEvent::Command(PlayerCommand::Resume),
            MediaControlEvent::Pause => PlayerEvent::Command(PlayerCommand::Pause),
            MediaControlEvent::Toggle => PlayerEvent::Command(PlayerCommand::PauseOrResume),
            MediaControlEvent::Next => PlayerEvent::Command(PlayerCommand::Next),
            MediaControlEvent::Previous => PlayerEvent::Command(PlayerCommand::Previous),
            MediaControlEvent::SetPosition(MediaPosition(duration)) => {
                PlayerEvent::Command(PlayerCommand::Seek { position: duration })
            }
            _ => {
                return;
            }
        };
        sender.send(cmd).unwrap();
    }

    fn update_media_control_playback(&mut self, playback: &Playback) {
        if let Some(media_controls) = self.media_controls.as_mut() {
            let progress = playback
                .now_playing
                .as_ref()
                .map(|now_playing| MediaPosition(now_playing.progress));
            media_controls
                .set_playback(match playback.state {
                    PlaybackState::Loading | PlaybackState::Stopped => MediaPlayback::Stopped,
                    PlaybackState::Playing => MediaPlayback::Playing { progress },
                    PlaybackState::Paused => MediaPlayback::Paused { progress },
                })
                .unwrap_or_default();
        }
    }

    fn update_media_control_metadata(&mut self, playback: &Playback) {
        if let Some(media_controls) = self.media_controls.as_mut() {
            let title = playback.now_playing.as_ref().map(|p| p.item.name().clone());
            let album = playback
                .now_playing
                .as_ref()
                .and_then(|p| p.item.track())
                .map(|t| t.album_name());
            let artist = playback
                .now_playing
                .as_ref()
                .and_then(|p| p.item.track())
                .map(|t| t.artist_name());
            let duration = playback.now_playing.as_ref().map(|p| p.item.duration());
            let cover_url = playback
                .now_playing
                .as_ref()
                .and_then(|p| p.cover_image_url(512.0, 512.0));
            media_controls
                .set_metadata(MediaMetadata {
                    title: title.as_deref(),
                    album: album.as_deref(),
                    artist: artist.as_deref(),
                    duration,
                    cover_url,
                })
                .unwrap();
        }
    }

    fn send(&mut self, event: PlayerEvent) {
        if let Some(s) = &self.sender {
            s.send(event)
                .map_err(|e| log::error!("error sending message: {e:?}"))
                .ok();
        }
    }

    fn report_now_playing(&mut self, playback: &Playback) {
        if let Some(now_playing) = playback.now_playing.as_ref() {
            if let Playable::Track(track) = &now_playing.item {
                if let Some(scrobbler) = &self.scrobbler {
                    let artist = track.artist_name();
                    let title = track.name.clone();
                    let album = track.album.clone();

                    if let Err(e) = LastFmClient::now_playing_song(
                        scrobbler,
                        artist.as_ref(),
                        title.as_ref(),
                        album.as_ref().map(|a| a.name.as_ref()),
                    ) {
                        log::warn!("failed to report 'Now Playing' to Last.fm: {e}");
                    } else {
                        log::info!("reported 'Now Playing' to Last.fm: {artist} - {title}");
                    }
                } else {
                    log::debug!("Last.fm not configured, skipping now_playing report.");
                }
            }
        }
    }

    fn report_scrobble(&mut self, playback: &Playback) {
        if let Some(now_playing) = playback.now_playing.as_ref() {
            if let Playable::Track(track) = &now_playing.item {
                if now_playing.progress >= track.duration / 2 && !self.has_scrobbled {
                    if let Some(scrobbler) = &self.scrobbler {
                        let artist = track.artist_name();
                        let title = track.name.clone();
                        let album = track.album.clone();

                        if let Err(e) = LastFmClient::scrobble_song(
                            scrobbler,
                            artist.as_ref(),
                            title.as_ref(),
                            album.as_ref().map(|a| a.name.as_ref()),
                        ) {
                            log::warn!("failed to scrobble track to Last.fm: {e}");
                        } else {
                            log::info!("scrobbled track to Last.fm: {artist} - {title}");
                            self.has_scrobbled = true;
                        }
                    } else {
                        log::debug!("Last.fm not configured, skipping scrobble.");
                    }
                }
            }
        }
    }

    fn play(&mut self, items: &Vector<QueueEntry>, position: usize) {
        let playback_items = items.iter().map(|queued| PlaybackItem {
            item_id: queued.item.id(),
            norm_level: match queued.origin {
                PlaybackOrigin::Album(_) => NormalizationLevel::Album,
                _ => NormalizationLevel::Track,
            },
        });
        let playback_items_vec: Vec<PlaybackItem> = playback_items.collect();

        // Make sure position is within bounds
        let position = if position >= playback_items_vec.len() {
            0
        } else {
            position
        };

        self.send(PlayerEvent::Command(PlayerCommand::LoadQueue {
            items: playback_items_vec,
            position,
        }));
    }

    fn pause(&mut self) {
        self.send(PlayerEvent::Command(PlayerCommand::Pause));
    }

    fn resume(&mut self) {
        self.send(PlayerEvent::Command(PlayerCommand::Resume));
    }

    fn pause_or_resume(&mut self) {
        self.send(PlayerEvent::Command(PlayerCommand::PauseOrResume));
    }

    fn play_restored(&mut self, data: &AppState) -> bool {
        let restored = std::mem::take(&mut self.restored);
        if restored {
            self.resume_at = data
                .playback
                .now_playing
                .as_ref()
                .filter(|now_playing| !now_playing.progress.is_zero())
                .map(|now_playing| (now_playing.item.id(), now_playing.progress));
            self.play(&data.playback.queue, 0);
        }
        restored
    }

    fn previous(&mut self) {
        self.send(PlayerEvent::Command(PlayerCommand::Previous));
    }

    fn next(&mut self) {
        self.send(PlayerEvent::Command(PlayerCommand::Next));
    }

    fn stop(&mut self) {
        self.send(PlayerEvent::Command(PlayerCommand::Stop));
    }

    fn seek(&mut self, position: Duration) {
        self.send(PlayerEvent::Command(PlayerCommand::Seek { position }));
    }

    fn seek_relative(&mut self, data: &AppState, forward: bool) {
        if let Some(now_playing) = &data.playback.now_playing {
            let seek_duration = Duration::from_secs(data.config.seek_duration as u64);

            // Calculate new position, ensuring it does not exceed duration for forward seeks.
            let seek_position = if forward {
                now_playing.progress + seek_duration
            } else {
                now_playing.progress.saturating_sub(seek_duration)
            }
            .min(now_playing.item.duration());

            self.seek(seek_position);
        }
    }

    fn set_volume(&mut self, volume: f64) {
        self.send(PlayerEvent::Command(PlayerCommand::SetVolume { volume }));
    }

    fn add_to_queue(&mut self, item: &PlaybackItem) {
        self.send(PlayerEvent::Command(PlayerCommand::AddToQueue {
            item: *item,
        }));
    }

    /// Ask for tracks to continue with, based on what is playing right now.
    fn request_autoplay(&mut self, ctx: &mut EventCtx, data: &AppState) {
        if !data.config.autoplay {
            return;
        }
        let Some(now_playing) = &data.playback.now_playing else {
            return;
        };
        let Playable::Track(track) = &now_playing.item else {
            return;
        };
        let context_uri = match &now_playing.origin {
            PlaybackOrigin::Album(link) => format!("spotify:album:{}", link.id),
            PlaybackOrigin::Playlist(link) => format!("spotify:playlist:{}", link.id),
            _ => track_uri(track),
        };
        const MAX_RECENT: usize = 100;
        let recent_uris = data
            .playback
            .queue
            .iter()
            .rev()
            .filter_map(|queued| queued.item.track())
            .take(MAX_RECENT)
            .map(|track| track_uri(track).into())
            .collect();
        self.autoplay_pending = true;
        ctx.submit_command(cmd::AUTOPLAY_FETCH.with(AutoplayRequest {
            context_uri: context_uri.into(),
            recent_uris,
        }));
    }

    /// Continue the queue with the tracks an autoplay request came back with.
    fn continue_with_autoplay(&mut self, data: &mut AppState, tracks: &Vector<Arc<Track>>) {
        if !mem::take(&mut self.autoplay_pending) {
            // Something else was started or playback was stopped in the meantime.
            return;
        }
        let entries: Vector<QueueEntry> = tracks
            .iter()
            .filter(|track| {
                track.is_playable != Some(false) && data.queued_entry(track.id.0).is_none()
            })
            .map(|track| QueueEntry {
                item: Playable::Track(track.clone()),
                origin: PlaybackOrigin::Autoplay,
            })
            .collect();
        if entries.is_empty() {
            return;
        }
        let start = data.playback.queue.len();
        data.playback.queue.append(entries.clone());
        if data.playback.now_playing.is_none() {
            // The last track ended before the request came back.
            self.play(&data.playback.queue, start);
        } else {
            self.send(PlayerEvent::Command(PlayerCommand::ExtendQueue {
                items: entries
                    .iter()
                    .map(|queued| PlaybackItem {
                        item_id: queued.item.id(),
                        norm_level: NormalizationLevel::Track,
                    })
                    .collect(),
            }));
        }
    }

    fn set_queue_behavior(&mut self, behavior: QueueBehavior) {
        self.send(PlayerEvent::Command(PlayerCommand::SetQueueBehavior {
            behavior: match behavior {
                QueueBehavior::Sequential => psst_core::player::queue::QueueBehavior::Sequential,
                QueueBehavior::Random => psst_core::player::queue::QueueBehavior::Random,
                QueueBehavior::LoopTrack => psst_core::player::queue::QueueBehavior::LoopTrack,
                QueueBehavior::LoopAll => psst_core::player::queue::QueueBehavior::LoopAll,
            },
        }));
    }

    fn update_lyrics(&mut self, ctx: &mut EventCtx, data: &AppState, now_playing: &NowPlaying) {
        if matches!(data.nav, Nav::Lyrics) {
            ctx.submit_command(lyrics::SHOW_LYRICS.with(now_playing.clone()));
        }
    }
}

impl<W> Controller<AppState, W> for PlaybackController
where
    W: Widget<AppState>,
{
    fn event(
        &mut self,
        child: &mut W,
        ctx: &mut EventCtx,
        event: &Event,
        data: &mut AppState,
        env: &Env,
    ) {
        match event {
            Event::Command(cmd) if cmd.is(cmd::SET_FOCUS) => {
                ctx.request_focus();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAYBACK_LOADING) => {
                let item = cmd.get_unchecked(cmd::PLAYBACK_LOADING);
                self.restored = false;

                if let Some(queued) = data.queued_entry(*item) {
                    data.loading_playback(queued.item, queued.origin);
                    self.update_media_control_playback(&data.playback);
                    self.update_media_control_metadata(&data.playback);
                } else {
                    log::warn!("loaded item not found in playback queue");
                }
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAYBACK_PLAYING) => {
                let (item, progress) = cmd.get_unchecked(cmd::PLAYBACK_PLAYING);

                // The player always starts at the beginning, so a restored
                // item is moved to where it was left once it plays.
                let progress = match self.resume_at.take() {
                    Some((resumed, position)) if resumed == *item => {
                        self.seek(position);
                        position
                    }
                    _ => progress.to_owned(),
                };

                // Song has changed, so we reset the has_scrobbled value
                self.has_scrobbled = false;
                self.report_now_playing(&data.playback);

                if let Some(queued) = data.queued_entry(*item) {
                    data.start_playback(queued.item, queued.origin, progress);
                    self.update_media_control_playback(&data.playback);
                    self.update_media_control_metadata(&data.playback);
                    if let Some(now_playing) = &data.playback.now_playing {
                        self.update_lyrics(ctx, data, now_playing);
                    }
                } else {
                    log::warn!("played item not found in playback queue");
                }
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAYBACK_PROGRESS) => {
                let progress = cmd.get_unchecked(cmd::PLAYBACK_PROGRESS);
                data.progress_playback(progress.to_owned());

                self.report_scrobble(&data.playback);
                self.update_media_control_playback(&data.playback);
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAYBACK_PAUSING) => {
                data.pause_playback();
                self.update_media_control_playback(&data.playback);
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAYBACK_RESUMING) => {
                data.resume_playback();
                self.update_media_control_playback(&data.playback);
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAYBACK_BLOCKED) => {
                data.block_playback();
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAYBACK_LOAD_FAILED) => {
                data.error_alert(cmd.get_unchecked(cmd::PLAYBACK_LOAD_FAILED));
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAYBACK_SOLOIST_STATUS) => {
                let status = cmd.get_unchecked(cmd::PLAYBACK_SOLOIST_STATUS);
                let previous =
                    mem::replace(&mut data.preferences.soloist.status, status.to_string());
                match status {
                    SoloistStatus::NeedsPairing => data.info_alert(status),
                    SoloistStatus::Failed(_) => data.error_alert(status),
                    // Only news right after pairing.
                    SoloistStatus::Ready if previous == SoloistStatus::NeedsPairing.to_string() => {
                        data.info_alert(status)
                    }
                    SoloistStatus::Starting | SoloistStatus::Ready => {}
                }
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAYBACK_RESTART_PLAYER) => {
                self.start_player(
                    data,
                    ctx.get_external_handle(),
                    ctx.widget_id(),
                    ctx.window(),
                );
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAYBACK_UNPLAYABLE) => {
                let item_id = *cmd.get_unchecked(cmd::PLAYBACK_UNPLAYABLE);
                if item_id.id_type == ItemIdType::Track {
                    data.mark_unplayable(TrackId(item_id));
                }
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAYBACK_STOPPED) => {
                self.restored = false;
                data.stop_playback();
                self.update_media_control_playback(&data.playback);
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAYBACK_RESTORED) => {
                // Whatever was started in the meantime wins.
                if data.playback.now_playing.is_none() {
                    let item = cmd.get_unchecked(cmd::PLAYBACK_RESTORED);
                    data.restore_playback(item.clone(), data.config.last_position);
                    self.restored = true;
                    self.update_media_control_playback(&data.playback);
                    self.update_media_control_metadata(&data.playback);
                }
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAY_TRACKS) => {
                let payload = cmd.get_unchecked(cmd::PLAY_TRACKS);
                self.autoplay_pending = false;
                data.playback.queue = payload
                    .items
                    .iter()
                    .map(|item| QueueEntry {
                        origin: payload.origin.to_owned(),
                        item: item.to_owned(),
                    })
                    .collect();

                self.play(&data.playback.queue, payload.position);
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAY_PAUSE) => {
                self.pause();
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAY_RESUME) => {
                if !self.play_restored(data) {
                    self.resume();
                }
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAY_PREVIOUS) => {
                self.previous();
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAY_NEXT) => {
                self.next();
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAYBACK_QUEUE_ENDING) => {
                self.request_autoplay(ctx, data);
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::AUTOPLAY_LOADED) => {
                let tracks = cmd.get_unchecked(cmd::AUTOPLAY_LOADED);
                self.continue_with_autoplay(data, tracks);
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAY_STOP) => {
                self.autoplay_pending = false;
                self.stop();
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::ADD_TO_QUEUE) => {
                log::info!("adding to queue");
                let (entry, item) = cmd.get_unchecked(cmd::ADD_TO_QUEUE);

                self.add_to_queue(item);
                data.add_queued_entry(entry.clone());
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAY_QUEUE_BEHAVIOR) => {
                let behavior = cmd.get_unchecked(cmd::PLAY_QUEUE_BEHAVIOR);
                data.set_queue_behavior(behavior.to_owned());
                self.set_queue_behavior(behavior.to_owned());
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::PLAY_SEEK) => {
                if let Some(now_playing) = &data.playback.now_playing {
                    let fraction = cmd.get_unchecked(cmd::PLAY_SEEK);
                    let position = Duration::from_secs_f64(
                        now_playing.item.duration().as_secs_f64() * fraction,
                    );
                    self.seek(position);
                }
                ctx.set_handled();
            }
            Event::Command(cmd) if cmd.is(cmd::SKIP_TO_POSITION) => {
                let location = cmd.get_unchecked(cmd::SKIP_TO_POSITION);
                self.seek(Duration::from_millis(*location));
                ctx.set_handled();
            }
            // Keyboard shortcuts.
            Event::KeyDown(key) if key.code == Code::Space => {
                if !self.play_restored(data) {
                    self.pause_or_resume();
                }
                ctx.set_handled();
            }
            Event::KeyDown(key) if key.code == Code::ArrowRight => {
                if key.mods.shift() {
                    self.next();
                } else {
                    self.seek_relative(data, true);
                }
                ctx.set_handled();
            }
            Event::KeyDown(key) if key.code == Code::ArrowLeft => {
                if key.mods.shift() {
                    self.previous();
                } else {
                    self.seek_relative(data, false);
                }
                ctx.set_handled();
            }
            Event::KeyDown(key) if key.key == KbKey::Character("+".to_string()) => {
                data.playback.volume = (data.playback.volume + 0.1).min(1.0);
                ctx.set_handled();
            }
            Event::KeyDown(key) if key.key == KbKey::Character("-".to_string()) => {
                data.playback.volume = (data.playback.volume - 0.1).max(0.0);
                ctx.set_handled();
            }
            _ => child.event(ctx, event, data, env),
        }
    }

    fn lifecycle(
        &mut self,
        child: &mut W,
        ctx: &mut LifeCycleCtx,
        event: &LifeCycle,
        data: &AppState,
        env: &Env,
    ) {
        if let LifeCycle::WidgetAdded = event {
            self.start_player(
                data,
                ctx.get_external_handle(),
                ctx.widget_id(),
                ctx.window(),
            );

            if let Some(track_id) = data.config.last_track {
                ctx.submit_command(cmd::RESTORE_LAST_TRACK.with(track_id));
            } else if let Some(episode) = data.config.last_episode.clone() {
                let item = Playable::Episode(Arc::new(episode.into()));
                ctx.submit_command(cmd::PLAYBACK_RESTORED.with(item));
            }

            // Request focus so we can receive keyboard events.
            ctx.submit_command(cmd::SET_FOCUS.to(ctx.widget_id()));
        }
        if self.startup {
            self.startup = false;
            self.scrobbler = init_scrobbler_instance(data);
        }
        child.lifecycle(ctx, event, data, env);
    }

    fn update(
        &mut self,
        child: &mut W,
        ctx: &mut UpdateCtx,
        old_data: &AppState,
        data: &AppState,
        env: &Env,
    ) {
        if old_data.config.soloist_api_key != data.config.soloist_api_key {
            self.start_player(
                data,
                ctx.get_external_handle(),
                ctx.widget_id(),
                ctx.window(),
            );
        }

        if !old_data.playback.volume.same(&data.playback.volume) {
            self.set_volume(data.playback.volume);
        }

        let lastfm_changed = old_data.config.lastfm_api_key != data.config.lastfm_api_key
            || old_data.config.lastfm_api_secret != data.config.lastfm_api_secret
            || old_data.config.lastfm_session_key != data.config.lastfm_session_key
            || old_data.config.lastfm_enable != data.config.lastfm_enable;

        if lastfm_changed {
            self.scrobbler = init_scrobbler_instance(data);
        }

        child.update(ctx, old_data, data, env);
    }
}

// This uses the current system time to generate a random lowercase string of a given length.
fn random_lowercase_string(len: usize) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();

    let mut n = now;
    let mut chars = Vec::new();
    while n > 0 && chars.len() < len {
        let c = ((n % 26) as u8 + b'a') as char;
        chars.push(c);
        n /= 26;
    }
    while chars.len() < len {
        chars.push('a');
    }
    chars.into_iter().rev().collect()
}

fn track_uri(track: &Track) -> String {
    format!("spotify:track:{}", track.id.0.to_base62())
}
