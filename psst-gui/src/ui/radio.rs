use std::sync::Arc;

use druid::{
    im::Vector,
    lens::Map,
    widget::{CrossAxisAlignment, Either, Flex, Label, LineBreaking, List},
    LensExt, Selector, Size, Widget, WidgetExt,
};

use crate::{
    data::{AppState, ArtistLink, Ctx, SongRadio, Track, TrackId, WithCtx},
    webapi::WebApi,
    widget::{Async, Empty, Maybe, MyWidgetExt, RemoteImage},
};

use super::{artist, playable, theme, track, utils};

pub const LOAD_RESULTS: Selector<TrackId> = Selector::new("app.radio.load-results");

pub fn results_widget() -> impl Widget<AppState> {
    Async::new(utils::spinner_widget, loaded_widget, utils::error_widget)
        .lens(Ctx::make(AppState::common_ctx, AppState::song_radio).then(Ctx::in_promise()))
        .on_command_async(
            LOAD_RESULTS,
            |seed| WebApi::global().song_radio(seed),
            |_, data, seed| data.song_radio.defer(seed),
            |_, data, result| data.song_radio.update(result),
        )
}

fn loaded_widget() -> impl Widget<WithCtx<SongRadio>> {
    let seed = Maybe::or_empty(|| seed_widget().padding(theme::grid(1.0)))
        .lens(Ctx::data().then(SongRadio::seed_track));

    let tracks = playable::list_widget(playable::Display {
        track: track::Display {
            title: true,
            artist: true,
            album: true,
            cover: true,
            ..track::Display::empty()
        },
    });

    Flex::column()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacer(theme::grid(1.0))
        .with_child(seed)
        .with_spacer(theme::grid(1.0))
        .with_child(tracks)
}

/// The track the station was generated from, laid out like the top of a
/// playlist page.
fn seed_widget() -> impl Widget<Arc<Track>> {
    let size = theme::grid(10.0);
    let cover = RemoteImage::new(utils::placeholder_widget(), move |track: &Arc<Track>, _| {
        let album = track.album.as_ref()?;
        album.image(size, size).map(|image| image.url.clone())
    })
    .fix_size(size, size)
    .clip(Size::new(size, size).to_rounded_rect(4.0));

    let caption = Label::new("Based on")
        .with_text_size(theme::TEXT_SIZE_SMALL)
        .with_text_color(theme::PLACEHOLDER_COLOR);

    let name = Label::dynamic(|track: &Arc<Track>, _| track.name.to_string())
        .with_line_break_mode(LineBreaking::Clip)
        .with_font(theme::UI_FONT_MEDIUM);

    // Every artist is a link of its own, with a comma after all but the last.
    let artists = List::new(|| {
        Flex::row()
            .with_child(artist::link_widget().lens(druid::lens!((ArtistLink, bool), 0)))
            .with_child(Either::new(
                |(_, is_last): &(ArtistLink, bool), _| *is_last,
                Empty,
                // Pull the comma over the label margins, right after the name.
                Label::new(",")
                    .with_font(theme::UI_FONT_MEDIUM)
                    .padding((-4.0, 0.0, 0.0, 0.0)),
            ))
    })
    .horizontal()
    .lens(Map::new(
        |track: &Arc<Track>| -> Vector<(ArtistLink, bool)> {
            let last = track.artists.len().saturating_sub(1);
            track
                .artists
                .iter()
                .enumerate()
                .map(|(i, artist)| (artist.clone(), i == last))
                .collect()
        },
        |_, _| {},
    ));

    let album = Label::dynamic(|track: &Arc<Track>, _| track.album_name().to_string())
        .with_line_break_mode(LineBreaking::Clip)
        .with_text_size(theme::TEXT_SIZE_SMALL)
        .with_text_color(theme::PLACEHOLDER_COLOR);

    let info = Flex::column()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .with_child(caption)
        .with_default_spacer()
        .with_child(name)
        .with_default_spacer()
        .with_child(artists)
        .with_default_spacer()
        .with_child(album);

    Flex::row()
        .with_child(cover)
        .with_default_spacer()
        .with_flex_child(info, 1.0)
}
