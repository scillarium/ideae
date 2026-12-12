use gpui_kit::component::diff::{Diff, DiffFile, DiffState};
use gpui_kit::{AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, Window, div, px};

struct Host {
    state: Entity<DiffState>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(400.)).h(px(200.)).child(Diff::new(&self.state).size_full())
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
}

/// A file of 200 lines, the first ones changed to `tag`.
fn file(name: &str, tag: &str) -> (DiffFile, u64) {
    let lines: String = (0..200).map(|ix| format!(" line {ix}\n")).collect();
    let patch = format!("diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n@@ -1,201 +1,201 @@\n-old\n+{tag}\n{lines}");
    (DiffFile::parse(&patch).unwrap().remove(0), super::text_hash(&patch) | 1)
}

/// Files in frames: a folded file's header is close to the folded one
/// before it, an open file's further off; both as high (Air's bars).
#[gpui_kit::test]
fn a_folded_file_s_header_is_low_and_close(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
        crate::theme::init(cx);
    });
    let state = cx.new(|cx| DiffState::new([], cx).with_file_frames(true));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    cx.update(|_, cx| state.update(cx, |state, cx| state.update_files([file("a.txt", "one"), file("b.txt", "one"), file("c.txt", "one")], cx)));
    cx.update(|_, cx| {
        state.update(cx, |state, cx| {
            state.set_file_collapsed("a.txt", true, cx);
            state.set_file_collapsed("b.txt", true, cx);
        })
    });
    for _ in 0..3 {
        draw(cx);
    }
    let height = |cx: &mut VisualTestContext, file: usize| cx.update(|window, _| window.within(("diff-file", file)).find("file-header").bounds().size.height);
    assert_eq!(height(cx, 1), px(4. + 32.), "folded after folded: 4 above a band of 32");
    assert_eq!(height(cx, 2), px(10. + 32.), "open after folded: 10 above a band as high, as between Air's cards");
}

/// Lines longer than the view (Unified, unwrapped): the vertical
/// scrollbar stays at the view's right edge, not at that of the longest
/// line, out of sight; a click on its track moves the view there.
#[gpui_kit::test]
fn the_scrollbar_stays_in_view_beside_a_long_line(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
        crate::theme::init(cx);
        // As the app has them on every system (visible_scrollbars), not as the platform's default.
        gpui_kit::component::Theme::set_scrollbar_mode(gpui_kit::base::ScrollbarMode::Always, cx);
    });
    let state = cx.new(|cx| DiffState::new([], cx).with_file_marks(true));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    let long = {
        let lines: String = (0..200).map(|ix| format!(" line {ix}\n")).collect();
        let wide = "x".repeat(400);
        let patch = format!("diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,201 +1,201 @@\n-old\n+{wide}\n{lines}");
        (DiffFile::parse(&patch).unwrap().remove(0), super::text_hash(&patch) | 1)
    };
    let top = |cx: &mut VisualTestContext| cx.update(|_, cx| state.read(cx).top_file().map(|path| path.to_string()));
    let click_low_on_the_track = |cx: &mut VisualTestContext| {
        cx.simulate_click(gpui_kit::point(px(394.), px(160.)), gpui_kit::Modifiers::default());
        draw(cx);
    };
    cx.update(|_, cx| state.update(cx, |state, cx| state.update_files([file("a.txt", "one"), file("b.txt", "one"), file("c.txt", "one")], cx)));
    for _ in 0..3 {
        draw(cx);
    }
    click_low_on_the_track(cx);
    assert_ne!(top(cx).as_deref(), Some("a.txt"), "short lines: a click low on the track moves the view down");
    cx.update(|_, cx| state.update(cx, |state, cx| state.update_files([long, file("b.txt", "two"), file("c.txt", "two")], cx)));
    cx.update(|_, cx| state.update(cx, |state, cx| state.scroll_to_file("a.txt", cx)));
    for _ in 0..3 {
        draw(cx);
    }
    assert_eq!(top(cx).as_deref(), Some("a.txt"));
    click_low_on_the_track(cx);
    assert_ne!(top(cx).as_deref(), Some("a.txt"), "a long line: the track is still at the view's edge");
}

/// Files in frames: a folded file going up out of view leaves the next
/// file's header to show itself, not hidden under its own stuck at the
/// top; a header is as wide as the view however long the lines, its
/// counts and buttons in it.
#[gpui_kit::test]
fn the_next_file_s_header_shows_and_fits_the_view(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
        crate::theme::init(cx);
    });
    let state = cx.new(|cx| DiffState::new([], cx).with_file_frames(true));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    let wide = {
        let long = "x".repeat(300);
        let patch = format!("diff --git a/b.txt b/b.txt\n--- a/b.txt\n+++ b/b.txt\n@@ -1,3 +1,3 @@\n-old\n+{long}\n a\n b\n");
        (DiffFile::parse(&patch).unwrap().remove(0), super::text_hash(&patch) | 1)
    };
    cx.update(|_, cx| state.update(cx, |state, cx| state.update_files([file("a.txt", "one"), wide, file("c.txt", "one")], cx)));
    for _ in 0..3 {
        draw(cx);
    }
    let stuck = |cx: &mut VisualTestContext| cx.update(|window, _| (0..3usize).any(|file| window.try_find(("diff-pinned-header", file)).is_some()));
    cx.update(|_, cx| {
        state.update(cx, |state, cx| {
            state.set_file_collapsed("a.txt", true, cx);
            state.scroll_to_file("a.txt", cx);
            state.scroll_by(px(4.), cx);
        })
    });
    draw(cx);
    draw(cx);
    assert!(!stuck(cx), "a.txt, folded and going up, does not cover b.txt's header");

    cx.update(|_, cx| state.update(cx, |state, cx| state.scroll_to_file("b.txt", cx)));
    draw(cx);
    let header = cx.update(|window, _| window.within(("diff-file", 1usize)).find("file-header").bounds());
    assert!(header.size.width <= px(400.), "b.txt's header is as wide as the view, not as its line: {header:?}");
    cx.update(|_, cx| state.update(cx, |state, cx| state.scroll_by(px(4.), cx)));
    draw(cx);
    assert!(!stuck(cx), "b.txt's band still under the top, the room above it going up: no header sticks over it");
    cx.update(|_, cx| state.update(cx, |state, cx| state.scroll_by(px(16.), cx)));
    draw(cx);
    assert!(stuck(cx), "b.txt's own header sticks once its band goes up");
}

/// The Changes tab while an agent writes: a new patch leaves the view at
/// the file it was reading, where taking it as another diff goes to the top.
#[gpui_kit::test]
fn a_diff_that_changes_stays_where_it_is_read(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
        crate::theme::init(cx);
    });
    let state = cx.new(|cx| DiffState::new([], cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    cx.update(|_, cx| state.update(cx, |state, cx| state.update_files([file("a.txt", "one"), file("b.txt", "one"), file("c.txt", "one")], cx)));
    for _ in 0..3 {
        draw(cx);
    }
    // To a file: its header comes to the top of the view.
    cx.update(|_, cx| state.update(cx, |state, cx| state.scroll_to_file("b.txt", cx)));
    draw(cx);
    let top = |cx: &mut VisualTestContext| cx.update(|_, cx| state.read(cx).top_file().map(|path| path.to_string()));
    assert_eq!(top(cx).as_deref(), Some("b.txt"));

    // b.txt changes again, the others are as they were, d.txt is new.
    cx.update(|_, cx| {
        state.update(cx, |state, cx| state.update_files([file("a.txt", "one"), file("b.txt", "two"), file("c.txt", "one"), file("d.txt", "one")], cx))
    });
    draw(cx);
    assert_eq!(top(cx).as_deref(), Some("b.txt"), "still at the lines being read");
    // And the file before it goes.
    cx.update(|_, cx| state.update(cx, |state, cx| state.update_files([file("b.txt", "two"), file("c.txt", "one"), file("d.txt", "one")], cx)));
    draw(cx);
    assert_eq!(top(cx).as_deref(), Some("b.txt"));

    // Another diff altogether starts at its top.
    cx.update(|_, cx| state.update(cx, |state, cx| state.set_files([file("a.txt", "one").0, file("b.txt", "one").0], cx)));
    draw(cx);
    assert_eq!(top(cx).as_deref(), Some("a.txt"));
}
