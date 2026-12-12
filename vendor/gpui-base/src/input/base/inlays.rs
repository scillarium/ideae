//! ideae patch (inlays-styled): the pointer over inlays that have an id,
//! and a click on one told to the app.

use gpui::{Context, Pixels, Point, SharedString, point};

use super::{InputBaseState, InputEvent, kind::InputModeKind};

impl<M: InputModeKind> InputBaseState<M> {
    /// The id of the clickable inlay under `position` (window coordinates).
    pub(super) fn inlay_at_mouse_position(&self, position: Point<Pixels>) -> Option<SharedString> {
        if !self.is_multi_line() || !M::inlay_hints(self).iter().any(|inlay| inlay.id.is_some()) {
            return None;
        }
        let (bounds, last_layout) = (self.last_bounds.as_ref()?, self.last_layout.as_ref()?);
        let inner = position - bounds.origin - point(last_layout.text_origin_x, gpui::px(0.));
        let mut top = last_layout.visible_top;
        for (vi, line) in last_layout.lines.iter().enumerate() {
            let (above, below) = last_layout.spacers(vi);
            top += above;
            let height = line.size(last_layout.line_height).height;
            if inner.y >= top && inner.y < top + height {
                return line.inlay_at_position(inner - point(gpui::px(0.), top), last_layout).cloned();
            }
            let ghost = match last_layout.ghost_lines {
                Some((row, height)) if last_layout.visible_buffer_lines.get(vi) == Some(&row) => height,
                _ => gpui::px(0.),
            };
            top += height + ghost + below;
        }
        None
    }

    /// Follows the pointer over clickable inlays: the one under it is drawn
    /// underlined and takes the pointing hand.
    pub(super) fn inlay_hover(&mut self, position: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let hovered = position.and_then(|p| self.inlay_at_mouse_position(p));
        if hovered != self.hovered_inlay {
            self.hovered_inlay = hovered;
            cx.notify();
        }
    }

    /// A press on a clickable inlay is told to the app and goes no further.
    pub(super) fn inlay_press(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.inlay_at_mouse_position(position) else {
            return false;
        };
        cx.emit(InputEvent::InlayClick { id });
        true
    }
}

#[cfg(test)]
#[path = "inlays/tests.rs"]
mod tests;
