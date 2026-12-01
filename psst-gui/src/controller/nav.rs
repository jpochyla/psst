use crate::{
    cmd,
    data::{AppState, Nav, SpotifyUrl},
    ui::{album, artist, library, lyrics, playlist, recommend, search, show},
};
use druid::widget::{prelude::*, Controller};
use druid::{
    commands, Code, Command, HotKey, InternalLifeCycle, KeyEvent, SysMods, WindowId,
};

pub struct NavController;

/// The shortcuts of the main menu in `ui::menu`.  Only macOS gets that menu,
/// so on the other platforms its hotkeys would not exist; they are matched
/// here instead.  Keep the two in sync.
fn menu_shortcut(key: &KeyEvent, window: WindowId) -> Option<Command> {
    if cfg!(target_os = "macos") {
        return None;
    }
    let pressed = |character: &str| HotKey::new(SysMods::Cmd, character).matches(key);

    Some(if pressed("1") {
        cmd::NAVIGATE.with(Nav::Home)
    } else if pressed("2") {
        cmd::NAVIGATE.with(Nav::SavedTracks)
    } else if pressed("3") {
        cmd::NAVIGATE.with(Nav::SavedAlbums)
    } else if pressed("4") {
        cmd::NAVIGATE.with(Nav::Shows)
    } else if pressed("l") {
        cmd::SET_FOCUS.to(cmd::WIDGET_SEARCH_INPUT)
    } else if pressed("f") {
        cmd::TOGGLE_FINDER.with(())
    } else if pressed("q") {
        // Closing the main window saves the config and then quits.
        commands::CLOSE_WINDOW.to(window)
    } else {
        return None;
    })
}

impl NavController {
    fn load_route_data(&self, ctx: &mut EventCtx, data: &mut AppState) {
        match &data.nav {
            Nav::Home => {}
            Nav::Lyrics => {}
            Nav::SavedTracks => {
                if !data.library.saved_tracks.is_resolved() {
                    ctx.submit_command(library::LOAD_TRACKS);
                }
            }
            Nav::SavedAlbums => {
                if !data.library.saved_albums.is_resolved() {
                    ctx.submit_command(library::LOAD_ALBUMS);
                }
            }
            Nav::Shows => {
                if !data.library.saved_shows.is_resolved() {
                    ctx.submit_command(library::LOAD_SHOWS);
                }
            }
            Nav::SearchResults(query) => {
                if let Some(link) = SpotifyUrl::parse(query) {
                    ctx.submit_command(search::OPEN_LINK.with(link));
                } else if !data
                    .search
                    .results
                    .contains(&(query.clone(), data.search.topic))
                {
                    ctx.submit_command(
                        search::LOAD_RESULTS.with((query.to_owned(), data.search.topic)),
                    );
                }
            }
            Nav::AlbumDetail(link, _) => {
                if !data.album_detail.album.contains(link) {
                    ctx.submit_command(album::LOAD_DETAIL.with(link.to_owned()));
                }
            }
            Nav::ArtistDetail(link) => {
                if !data.artist_detail.artist.contains(link) {
                    ctx.submit_command(artist::LOAD_DETAIL.with(link.to_owned()));
                }
            }
            Nav::PlaylistDetail(link) => {
                if !data.playlist_detail.playlist.contains(link) {
                    ctx.submit_command(
                        playlist::LOAD_DETAIL.with((link.to_owned(), data.to_owned())),
                    );
                }
            }
            Nav::ShowDetail(link) => {
                if !data.show_detail.show.contains(link) {
                    ctx.submit_command(show::LOAD_DETAIL.with(link.to_owned()));
                }
            }
            Nav::Recommendations(request) => {
                if !data.recommend.results.contains(request) {
                    ctx.submit_command(recommend::LOAD_RESULTS.with(request.clone()));
                }
            }
        }
    }
}

impl<W> Controller<AppState, W> for NavController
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
            Event::Command(cmd) if cmd.is(cmd::NAVIGATE) => {
                let nav = cmd.get_unchecked(cmd::NAVIGATE);
                data.navigate(nav);
                ctx.set_handled();
                self.load_route_data(ctx, data);
            }
            Event::Command(cmd) if cmd.is(cmd::NAVIGATE_BACK) => {
                let count = cmd.get_unchecked(cmd::NAVIGATE_BACK);
                for _ in 0..*count {
                    data.navigate_back();
                }
                ctx.set_handled();
                self.load_route_data(ctx, data);
            }
            Event::Command(cmd) if cmd.is(cmd::NAVIGATE_REFRESH) => {
                data.refresh_playlist();
                ctx.set_handled();
                self.load_route_data(ctx, data);
            }
            Event::Command(cmd) if cmd.is(cmd::TOGGLE_LYRICS) => {
                match data.nav {
                    Nav::Lyrics => data.navigate_back(),
                    _ => {
                        data.navigate(&Nav::Lyrics);
                        if let Some(np) = data.playback.now_playing.as_ref() {
                            ctx.submit_command(lyrics::SHOW_LYRICS.with(np.clone()));
                        }
                    }
                }
                ctx.set_handled();
                self.load_route_data(ctx, data);
            }
            Event::MouseDown(cmd) if cmd.button.is_x1() => {
                data.navigate_back();
                ctx.set_handled();
                self.load_route_data(ctx, data);
            }
            Event::KeyDown(key) if key.mods.ctrl() && key.code == Code::KeyR => {
                data.refresh_all();
                ctx.set_handled();
                self.load_route_data(ctx, data);
            }
            Event::KeyDown(key) => {
                if let Some(command) = menu_shortcut(key, ctx.window_id()) {
                    ctx.submit_command(command);
                    ctx.set_handled();
                } else {
                    child.event(ctx, event, data, env);
                }
            }
            _ => {
                child.event(ctx, event, data, env);
            }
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
            // Loads the library's saved tracks without the user needing to click on the tab.
            ctx.submit_command(cmd::NAVIGATE.with(Nav::SavedTracks));
            // Load the last route, or the default.
            ctx.submit_command(
                cmd::NAVIGATE.with(data.config.last_route.to_owned().unwrap_or_default()),
            );
        }
        if let LifeCycle::Internal(InternalLifeCycle::RouteFocusChanged { new: None, .. }) = event {
            // Druid has no "ambient focus", and without a focused widget it
            // drops key events before they reach anyone, shortcuts included.
            // So when a text box gives the focus up, hand it to the playback
            // bar.  This has to be caught here at the root: a focus change is
            // only routed towards the widgets involved, so the playback bar
            // does not get to see one that happens elsewhere.
            ctx.submit_command(cmd::SET_FOCUS.to(cmd::WIDGET_PLAYBACK));
        }
        child.lifecycle(ctx, event, data, env)
    }
}
