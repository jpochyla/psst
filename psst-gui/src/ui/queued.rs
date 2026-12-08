use std::sync::Arc;

use crate::{
    cmd,
    data::{AppState, Nav, QueueEntry, RecommendationsRequest},
    ui::Vector,
    widget::{icons, Border, Empty, MyWidgetExt},
};

use druid::{
    widget::prelude::*,
    widget::{CrossAxisAlignment, Either, Flex, Label, LineBreaking, List, Scroll},
    Color, Data, Key, Lens, LensExt, LinearGradient, LocalizedString, Menu, MenuItem, MouseButton,
    Point, Rect, UnitPoint, WidgetExt,
};
use druid_shell::Cursor;

use super::theme;

// Define a struct that includes index for QueueEntry
#[derive(Clone, Data, Lens)]
struct QueueEntryWithIndex {
    entry: QueueEntry,
    index: usize,
}

// Convert Vector<QueueEntry> to Vector<QueueEntryWithIndex>
fn queue_entries_with_index(entries: Vector<QueueEntry>) -> Vector<QueueEntryWithIndex> {
    entries
        .into_iter()
        .enumerate()
        .map(|(i, entry)| QueueEntryWithIndex { entry, index: i })
        .collect()
}

// Widget for the queue
pub fn queue_widget() -> impl Widget<AppState> {
    Either::new(
        |data: &AppState, _env: &Env| {
            data.config.window_size.width >= 700.0
                && data.config.show_queue_view
                && !data.added_queue.is_empty()
        },
        Flex::column()
            .with_child(queue_header_widget())
            .with_flex_child(
                Scroll::new(queue_list_widget())
                    .vertical()
                    .lens(AppState::added_queue.map(
                        |entries| queue_entries_with_index(entries.clone()),
                        |_, _| (),
                    )),
                1.0,
            )
            .fix_width(185.0)
            .background(Border::Left.with_color(theme::GREY_500)),
        Empty,
    )
}

// Widget for the queue header
fn queue_header_widget() -> impl Widget<AppState> {
    Label::new("Queue")
        .with_font(theme::UI_FONT_MEDIUM)
        .with_text_size(theme::TEXT_SIZE_LARGE)
        .padding_left(theme::grid(1.0))
        .align_left()
        .fix_height(32.0)
        .padding(theme::grid(1.0))
        .expand_width()
        .background(Border::Bottom.with_color(theme::GREY_500))
}

/// How far the pointer has to travel before a press turns into a drag.
const DRAG_THRESHOLD: f64 = 5.0;

struct Drag {
    /// Index of the entry that was pressed.
    from: usize,
    start_y: f64,
    /// The pointer went past `DRAG_THRESHOLD`, so this is no longer a click.
    moved: bool,
    /// The gap the entry would be dropped into, counted from the top.
    gap: usize,
    /// The queue changed under the drag, drop nothing.
    cancelled: bool,
}

impl Drag {
    /// Index the entry ends up at, or `None` if dropping would not move it.
    fn target(&self) -> Option<usize> {
        let to = if self.gap > self.from {
            self.gap - 1
        } else {
            self.gap
        };
        (self.is_dragging() && to != self.from).then_some(to)
    }

    /// The entry has been picked up and can still be dropped.
    fn is_dragging(&self) -> bool {
        self.moved && !self.cancelled
    }
}

/// Wraps the list of queue entries and lets them be reordered by dragging.
/// All the rows have to be of the same height.
struct Reorder<W> {
    list: W,
    drag: Option<Drag>,
}

impl<W> Reorder<W> {
    fn new(list: W) -> Self {
        Self { list, drag: None }
    }
}

impl<W: Widget<Vector<QueueEntryWithIndex>>> Widget<Vector<QueueEntryWithIndex>> for Reorder<W> {
    fn event(
        &mut self,
        ctx: &mut EventCtx,
        event: &Event,
        data: &mut Vector<QueueEntryWithIndex>,
        env: &Env,
    ) {
        let row_height = ctx.size().height / data.len().max(1) as f64;
        match event {
            Event::MouseDown(mouse) if mouse.button == MouseButton::Left && !data.is_empty() => {
                let from = ((mouse.pos.y / row_height).max(0.0) as usize).min(data.len() - 1);
                self.drag = Some(Drag {
                    from,
                    start_y: mouse.pos.y,
                    moved: false,
                    gap: from,
                    cancelled: false,
                });
                // Keep receiving the pointer once it leaves the list.
                ctx.set_active(true);
            }
            Event::MouseMove(mouse) => {
                if let Some(drag) = &mut self.drag {
                    let old_target = drag.target();
                    let was_dragging = drag.is_dragging();
                    drag.moved |= (mouse.pos.y - drag.start_y).abs() > DRAG_THRESHOLD;
                    drag.gap =
                        ((mouse.pos.y / row_height).round().max(0.0) as usize).min(data.len());
                    if drag.target() != old_target || drag.is_dragging() != was_dragging {
                        ctx.request_paint();
                    }
                    if drag.is_dragging() {
                        // There is no grabbing hand that works on all platforms.
                        ctx.override_cursor(&Cursor::ResizeUpDown);
                    } else {
                        ctx.clear_cursor();
                    }
                }
            }
            Event::MouseUp(mouse) if mouse.button == MouseButton::Left => {
                if let Some(drag) = self.drag.take() {
                    ctx.set_active(false);
                    ctx.clear_cursor();
                    ctx.request_paint();
                    if let Some(to) = drag.target() {
                        ctx.submit_command(cmd::MOVE_IN_QUEUE.with((drag.from, to)));
                    }
                    if drag.moved {
                        // This was a drag, not a click.  Release the pressed
                        // row somewhere it is not hot, so it does not fire.
                        let mut released = mouse.clone();
                        released.pos = Point::new(f64::MIN, f64::MIN);
                        released.window_pos = released.pos;
                        self.list.event(ctx, &Event::MouseUp(released), data, env);
                        return;
                    }
                }
            }
            _ => {}
        }
        self.list.event(ctx, event, data, env);
    }

    fn lifecycle(
        &mut self,
        ctx: &mut LifeCycleCtx,
        event: &LifeCycle,
        data: &Vector<QueueEntryWithIndex>,
        env: &Env,
    ) {
        self.list.lifecycle(ctx, event, data, env);
    }

    fn update(
        &mut self,
        ctx: &mut UpdateCtx,
        old_data: &Vector<QueueEntryWithIndex>,
        data: &Vector<QueueEntryWithIndex>,
        env: &Env,
    ) {
        // The entries are rebuilt on every app update, so `same` is always false.
        let reordered = old_data.len() != data.len()
            || old_data
                .iter()
                .zip(data.iter())
                .any(|(old, new)| old.entry.item.id() != new.entry.item.id());
        if reordered {
            // Indices no longer mean the same, e.g. the next track started.
            if let Some(drag) = &mut self.drag {
                drag.cancelled = true;
                ctx.request_paint();
            }
        }
        self.list.update(ctx, old_data, data, env);
    }

    fn layout(
        &mut self,
        ctx: &mut LayoutCtx,
        bc: &BoxConstraints,
        data: &Vector<QueueEntryWithIndex>,
        env: &Env,
    ) -> Size {
        self.list.layout(ctx, bc, data, env)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, data: &Vector<QueueEntryWithIndex>, env: &Env) {
        self.list.paint(ctx, data, env);

        let size = ctx.size();
        let row_height = size.height / data.len().max(1) as f64;

        // Dim the entry that is being dragged.
        if let Some(drag) = self.drag.as_ref().filter(|drag| drag.is_dragging()) {
            let top = drag.from as f64 * row_height;
            let row = Rect::new(0.0, top, size.width, top + row_height);
            ctx.fill(row, &env.get(theme::BACKGROUND_DARK).with_alpha(0.6));
        }

        // Mark where the dragged entry would land.
        if let Some(drag) = self.drag.as_ref().filter(|drag| drag.target().is_some()) {
            const THICKNESS: f64 = 2.0;
            let y = (drag.gap as f64 * row_height)
                .clamp(THICKNESS / 2.0, size.height - THICKNESS / 2.0);
            let line = Rect::new(0.0, y - THICKNESS / 2.0, size.width, y + THICKNESS / 2.0);
            ctx.fill(line, &env.get(theme::BLUE_100));
        }
    }
}

const ROW_HOT: Key<bool> = Key::new("app.queue.row-hot");

/// Exposes its own hot state to descendants through `ROW_HOT` while painting.
struct HotScope<W>(W);

impl<T: Data, W: Widget<T>> Widget<T> for HotScope<W> {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event, data: &mut T, env: &Env) {
        self.0.event(ctx, event, data, env);
    }

    fn lifecycle(&mut self, ctx: &mut LifeCycleCtx, event: &LifeCycle, data: &T, env: &Env) {
        if let LifeCycle::HotChanged(_) = event {
            ctx.request_paint();
        }
        self.0.lifecycle(ctx, event, data, env);
    }

    fn update(&mut self, ctx: &mut UpdateCtx, old_data: &T, data: &T, env: &Env) {
        self.0.update(ctx, old_data, data, env);
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints, data: &T, env: &Env) -> Size {
        self.0.layout(ctx, bc, data, env)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, data: &T, env: &Env) {
        let env = env.clone().adding(ROW_HOT, ctx.is_hot());
        self.0.paint(ctx, data, &env);
    }
}

/// Keeps its layout space, but only paints while the enclosing `HotScope` is hot.
struct RevealOnHot<W>(W);

impl<T: Data, W: Widget<T>> Widget<T> for RevealOnHot<W> {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event, data: &mut T, env: &Env) {
        self.0.event(ctx, event, data, env);
    }

    fn lifecycle(&mut self, ctx: &mut LifeCycleCtx, event: &LifeCycle, data: &T, env: &Env) {
        self.0.lifecycle(ctx, event, data, env);
    }

    fn update(&mut self, ctx: &mut UpdateCtx, old_data: &T, data: &T, env: &Env) {
        self.0.update(ctx, old_data, data, env);
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints, data: &T, env: &Env) -> Size {
        self.0.layout(ctx, bc, data, env)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, data: &T, env: &Env) {
        if env.get(ROW_HOT) {
            self.0.paint(ctx, data, env);
        }
    }
}

/// Fills the available width with a single line of text.  If the text does
/// not fit, its right end fades into the background of the row.
struct FadeRight<W> {
    inner: W,
    overflows: bool,
}

impl<W> FadeRight<W> {
    const FADE_LENGTH: f64 = 12.0;

    fn new(inner: W) -> Self {
        Self {
            inner,
            overflows: false,
        }
    }
}

impl<T: Data, W: Widget<T>> Widget<T> for FadeRight<W> {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event, data: &mut T, env: &Env) {
        self.inner.event(ctx, event, data, env);
    }

    fn lifecycle(&mut self, ctx: &mut LifeCycleCtx, event: &LifeCycle, data: &T, env: &Env) {
        self.inner.lifecycle(ctx, event, data, env);
    }

    fn update(&mut self, ctx: &mut UpdateCtx, old_data: &T, data: &T, env: &Env) {
        self.inner.update(ctx, old_data, data, env);
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints, data: &T, env: &Env) -> Size {
        // Let the text take the width it wants, to see whether it fits.
        let unbounded = BoxConstraints::new(
            Size::new(0.0, bc.min().height),
            Size::new(f64::INFINITY, bc.max().height),
        );
        let size = self.inner.layout(ctx, &unbounded, data, env);
        self.overflows = size.width > bc.max().width;
        if bc.max().width.is_finite() {
            Size::new(bc.max().width, size.height)
        } else {
            size
        }
    }

    fn paint(&mut self, ctx: &mut PaintCtx, data: &T, env: &Env) {
        let rect = ctx.size().to_rect();
        ctx.with_save(|ctx| {
            ctx.clip(rect);
            self.inner.paint(ctx, data, env);
        });
        if self.overflows {
            // The row is highlighted while hovered, fade into what is there.
            let mut background = env.get(theme::BACKGROUND_DARK);
            if env.get(ROW_HOT) {
                background = blend(background, env.get(theme::LINK_HOT_COLOR));
            }
            let fade = rect
                .with_origin((rect.x1 - Self::FADE_LENGTH, rect.y0))
                .intersect(rect);
            ctx.fill(
                fade,
                &LinearGradient::new(
                    UnitPoint::LEFT,
                    UnitPoint::RIGHT,
                    (background.with_alpha(0.0), background),
                ),
            );
        }
    }
}

/// The opaque color that results from painting `over` on top of `base`.
fn blend(base: Color, over: Color) -> Color {
    let (br, bg, bb, _) = base.as_rgba();
    let (or, og, ob, alpha) = over.as_rgba();
    let mix = |b: f64, o: f64| b * (1.0 - alpha) + o * alpha;
    Color::rgb(mix(br, or), mix(bg, og), mix(bb, ob))
}

// Widget for displaying a list of queue entries with index
fn queue_list_widget() -> impl Widget<Vector<QueueEntryWithIndex>> {
    Reorder::new(List::new(|| {
        let row = Flex::row()
            .with_flex_child(
                Flex::column()
                    .cross_axis_alignment(CrossAxisAlignment::Start)
                    .with_child(FadeRight::new(
                        Label::new(|item: &QueueEntryWithIndex, _env: &Env| {
                            item.entry.item.name().to_string()
                        })
                        .with_font(theme::UI_FONT_MEDIUM)
                        .with_line_break_mode(LineBreaking::Clip),
                    ))
                    .with_spacer(2.0)
                    .with_child(FadeRight::new(
                        Label::new(|item: &QueueEntryWithIndex, _env: &Env| {
                            item.entry.item.artist().to_string()
                        })
                        .with_text_size(theme::TEXT_SIZE_SMALL)
                        .with_text_color(theme::PLACEHOLDER_COLOR)
                        .with_line_break_mode(LineBreaking::Clip),
                    ))
                    .context_menu(|item: &QueueEntryWithIndex| {
                        queue_entry_context_menu(item.clone())
                    })
                    .on_click(|ctx, data, _| {
                        ctx.submit_command(cmd::SKIP_TO_PLACE_IN_QUEUE.with(data.index));
                    }),
                1.0,
            )
            .with_spacer(theme::grid(0.75))
            // The remove icon is only shown while the row is hovered.
            .with_child(RevealOnHot(
                icons::CLOSE_CIRCLE
                    .scale((16.0, 16.0))
                    .link()
                    .rounded(100.0)
                    .on_click(|ctx, data: &mut QueueEntryWithIndex, _| {
                        ctx.submit_command(cmd::REMOVE_FROM_QUEUE.with(data.index));
                    })
                    .with_cursor(Cursor::Pointer),
            ))
            .padding((
                theme::grid(1.0),
                theme::grid(1.0),
                theme::grid(0.75),
                theme::grid(1.0),
            ))
            .link()
            .rounded(theme::BUTTON_BORDER_RADIUS);
        HotScope(row)
    }))
    .padding(theme::grid(1.0))
}

fn queue_entry_context_menu(item: QueueEntryWithIndex) -> Menu<AppState> {
    let mut menu = Menu::empty();

    menu = menu.entry(
        MenuItem::new("Remove from Queue").on_activate(move |ctx, _, _| {
            ctx.submit_command(cmd::REMOVE_FROM_QUEUE.with(item.index));
        }),
    );

    menu = menu.entry(MenuItem::new("Clear Queue").on_activate(move |ctx, _, _| {
        ctx.submit_command(cmd::CLEAR_QUEUE);
    }));

    menu = menu.entry(
        MenuItem::new(
            LocalizedString::new("menu-item-show-recommended")
                .with_placeholder("Show Similar Tracks"),
        )
        .command(cmd::NAVIGATE.with(Nav::Recommendations(Arc::new(
            RecommendationsRequest::for_track(crate::data::TrackId(item.entry.item.id())),
        )))),
    );

    menu
}
