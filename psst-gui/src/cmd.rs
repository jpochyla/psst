use crate::data::{AutoplayRequest, Playable, Track, TrackId};
use druid::{im::Vector, Selector, WidgetId};
use psst_core::{
    item_id::ItemId,
    oauth::WebApiToken,
    player::{item::PlaybackItem, soloist::SoloistStatus},
};
use std::sync::Arc;
use std::time::Duration;

use crate::{
    data::{Nav, PlaybackPayload, QueueBehavior, QueueEntry},
    ui::find::Find,
};

// Widget IDs
pub const WIDGET_SEARCH_INPUT: WidgetId = WidgetId::reserved(1);
pub const WIDGET_PLAYBACK: WidgetId = WidgetId::reserved(2);

// Common
pub const SHOW_MAIN: Selector = Selector::new("app.show-main");
pub const SHOW_ACCOUNT_SETUP: Selector = Selector::new("app.show-initial");
pub const CLOSE_ALL_WINDOWS: Selector = Selector::new("app.close-all-windows");
pub const QUIT_APP_WITH_SAVE: Selector = Selector::new("app.quit-with-save");
pub const SET_FOCUS: Selector = Selector::new("app.set-focus");
pub const COPY: Selector<String> = Selector::new("app.copy-to-clipboard");
pub const GO_TO_URL: Selector<String> = Selector::new("app.go-to-url");

// Find
pub const TOGGLE_FINDER: Selector = Selector::new("app.show-finder");
pub const FIND_IN_PLAYLIST: Selector<Find> = Selector::new("find-in-playlist");
pub const FIND_IN_SAVED_TRACKS: Selector<Find> = Selector::new("find-in-saved-tracks");

// Session
pub const SESSION_CONNECT: Selector = Selector::new("app.session-connect");
pub const LOG_OUT: Selector = Selector::new("app.log-out");
// A refreshed Web API token, or `None` when the login expired.
pub const STORE_WEBAPI_TOKEN: Selector<Option<WebApiToken>> =
    Selector::new("app.store-webapi-token");

// Navigation
pub const NAVIGATE: Selector<Nav> = Selector::new("app.navigates");
pub const NAVIGATE_BACK: Selector<usize> = Selector::new("app.navigate-back");
pub const NAVIGATE_REFRESH: Selector = Selector::new("app.navigate-refresh");
pub const TOGGLE_LYRICS: Selector = Selector::new("app.toggle-lyrics");

// Playback state
pub const PLAYBACK_LOADING: Selector<ItemId> = Selector::new("app.playback-loading");
pub const PLAYBACK_PLAYING: Selector<(ItemId, Duration)> = Selector::new("app.playback-playing");
pub const PLAYBACK_PROGRESS: Selector<Duration> = Selector::new("app.playback-progress");
pub const PLAYBACK_PAUSING: Selector = Selector::new("app.playback-pausing");
pub const PLAYBACK_RESUMING: Selector = Selector::new("app.playback-resuming");
pub const PLAYBACK_BLOCKED: Selector = Selector::new("app.playback-blocked");
pub const PLAYBACK_STOPPED: Selector = Selector::new("app.playback-stopped");
pub const PLAYBACK_QUEUE_ENDING: Selector = Selector::new("app.playback-queue-ending");
pub const AUTOPLAY_FETCH: Selector<AutoplayRequest> = Selector::new("app.autoplay-fetch");
pub const AUTOPLAY_LOADED: Selector<Vector<Arc<Track>>> = Selector::new("app.autoplay-loaded");
pub const PLAYBACK_LOAD_FAILED: Selector<String> = Selector::new("app.playback-load-failed");
pub const PLAYBACK_UNPLAYABLE: Selector<ItemId> = Selector::new("app.playback-unplayable");
pub const PLAYBACK_SOLOIST_STATUS: Selector<SoloistStatus> =
    Selector::new("app.playback-soloist-status");
/// Start the player anew, e.g. with another Soloist.
pub const PLAYBACK_RESTART_PLAYER: Selector = Selector::new("app.playback-restart-player");

// Playback restore
pub const RESTORE_LAST_TRACK: Selector<TrackId> = Selector::new("app.restore-last-track");
pub const PLAYBACK_RESTORED: Selector<Playable> = Selector::new("app.playback-restored");

// Playback control
pub const PLAY: Selector<usize> = Selector::new("app.play-index");
pub const PLAY_TRACKS: Selector<PlaybackPayload> = Selector::new("app.play-tracks");
pub const PLAY_PREVIOUS: Selector = Selector::new("app.play-previous");
pub const PLAY_PAUSE: Selector = Selector::new("app.play-pause");
pub const PLAY_RESUME: Selector = Selector::new("app.play-resume");
pub const PLAY_NEXT: Selector = Selector::new("app.play-next");
pub const PLAY_STOP: Selector = Selector::new("app.play-stop");
pub const ADD_TO_QUEUE: Selector<(QueueEntry, PlaybackItem)> = Selector::new("app.add-to-queue");
pub const PLAY_QUEUE_BEHAVIOR: Selector<QueueBehavior> = Selector::new("app.play-queue-behavior");
pub const PLAY_SEEK: Selector<f64> = Selector::new("app.play-seek");
pub const SKIP_TO_POSITION: Selector<u64> = Selector::new("app.skip-to-position");

// Sorting control
pub const SORT_BY_DATE_ADDED: Selector = Selector::new("app.sort-by-date-added");
pub const SORT_BY_TITLE: Selector = Selector::new("app.sort-by-title");
pub const SORT_BY_ARTIST: Selector = Selector::new("app.sort-by-artist");
pub const SORT_BY_ALBUM: Selector = Selector::new("app.sort-by-album");
pub const SORT_BY_DURATION: Selector = Selector::new("app.sort-by-duration");

// Sort direction control
pub const TOGGLE_SORT_ORDER: Selector = Selector::new("app.toggle-sort-order");

// Track credits
pub const SHOW_CREDITS_WINDOW: Selector<Arc<Track>> = Selector::new("app.credits-show-window");
pub const LOAD_TRACK_CREDITS: Selector<Arc<Track>> = Selector::new("app.credits-load");

// Artwork
pub const SHOW_ARTWORK: Selector = Selector::new("app.show-artwork");
