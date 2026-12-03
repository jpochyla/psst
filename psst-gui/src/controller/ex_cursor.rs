use std::marker::PhantomData;

use druid::{widget::Controller, Data, Env, Event, EventCtx, Widget};
use druid_shell::Cursor;

pub struct ExCursor<T> {
    cursor: Cursor,
    enabled: Option<Box<dyn Fn(&T) -> bool>>,
    phantom: PhantomData<T>,
}

impl<T: Data> ExCursor<T> {
    pub fn new(cursor: Cursor) -> Self {
        Self {
            cursor,
            enabled: None,
            phantom: PhantomData,
        }
    }

    /// Only set the cursor while `predicate` holds.
    pub fn when(mut self, predicate: impl Fn(&T) -> bool + 'static) -> Self {
        self.enabled = Some(Box::new(predicate));
        self
    }
}

impl<T: Data, W: Widget<T>> Controller<T, W> for ExCursor<T> {
    fn event(&mut self, child: &mut W, ctx: &mut EventCtx, event: &Event, data: &mut T, env: &Env) {
        if let Event::MouseMove(_) = event {
            if self.enabled.as_ref().is_none_or(|enabled| enabled(data)) {
                ctx.set_cursor(&self.cursor);
            }
        }

        child.event(ctx, event, data, env);
    }
}
