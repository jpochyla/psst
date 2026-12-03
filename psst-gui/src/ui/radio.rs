use druid::{LensExt, Selector, Widget, WidgetExt};

use crate::{
    data::{AppState, Ctx, SongRadio, TrackId, WithCtx},
    webapi::WebApi,
    widget::{Async, MyWidgetExt},
};

use super::{playable, track, utils};

pub const LOAD_RESULTS: Selector<TrackId> = Selector::new("app.radio.load-results");

pub fn results_widget() -> impl Widget<AppState> {
    Async::new(
        utils::spinner_widget,
        track_results_widget,
        utils::error_widget,
    )
    .lens(Ctx::make(AppState::common_ctx, AppState::song_radio).then(Ctx::in_promise()))
    .on_command_async(
        LOAD_RESULTS,
        |seed| WebApi::global().song_radio(seed),
        |_, data, seed| data.song_radio.defer(seed),
        |_, data, result| data.song_radio.update(result),
    )
}

fn track_results_widget() -> impl Widget<WithCtx<SongRadio>> {
    playable::list_widget(playable::Display {
        track: track::Display {
            title: true,
            artist: true,
            album: true,
            cover: true,
            ..track::Display::empty()
        },
    })
}
