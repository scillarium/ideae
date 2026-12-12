use std::{cell::RefCell, rc::Rc};

use gpui::{
    AppContext as _, Entity, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
    VisualTestContext, Window, div, px,
};

use super::*;
use crate::input::{EditorMode, EditorState, Inlay, InlayBias, InlayStyle, RopeExt as _, kind::sealed::Sealed as _};

struct Root(Entity<InputBaseState<EditorMode>>, Pixels);

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(self.1).h(px(400.)).child(self.0.clone())
    }
}

/// An editor `width` wide, with `text`, drawn once.
fn editor(
    cx: &mut TestAppContext,
    width: f32,
    text: &str,
) -> (Entity<InputBaseState<EditorMode>>, VisualTestContext) {
    cx.update(crate::init);
    let mut input = None;
    let text = text.to_string();
    let window = cx.open_window(gpui::size(px(width), px(400.)), |window, cx| {
        cx.set_global(crate::theme::Theme::default());
        let state = cx.new(|cx| {
            let mut state = EditorState::new(window, cx).soft_wrap(true);
            state.set_value(text, window, cx);
            state
        });
        input = Some(state.clone());
        Root(state, px(width))
    });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    draw(&mut cx);
    (input.unwrap(), cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn set(
    cx: &mut VisualTestContext,
    input: &Entity<InputBaseState<EditorMode>>,
    key: &str,
    inlays: Vec<Inlay>,
) {
    let key = key.to_string();
    cx.update(|_, cx| input.update(cx, |state, cx| state.set_inlays(key, None, inlays, cx)));
    draw(cx);
}

/// The width of one character: the test text system's font is monospaced.
fn char_width(
    input: &Entity<InputBaseState<EditorMode>>,
    cx: &mut VisualTestContext,
) -> Pixels {
    input.read_with(cx, |state, _| {
        state.last_layout.as_ref().unwrap().space_width
    })
}

/// Where the caret at `offset` is drawn: x from the text's left edge and
/// the visual row, counted over all the visible lines.
fn caret(
    input: &Entity<InputBaseState<EditorMode>>,
    cx: &mut VisualTestContext,
    offset: usize,
) -> (Pixels, usize) {
    input.read_with(cx, |state, _| {
        let layout = state.last_layout.as_ref().unwrap();
        let row = state.text.offset_to_point(offset).row;
        let vi = layout
            .visible_buffer_lines
            .iter()
            .position(|&r| r == row)
            .unwrap();
        let rows_above: usize = layout.lines[..vi]
            .iter()
            .map(|l| l.wrapped_lines.len())
            .sum();
        let local = offset - layout.visible_line_byte_offsets[vi];
        let p = layout.lines[vi]
            .position_for_index(local, layout, false)
            .unwrap();
        (
            p.x,
            rows_above + (p.y / layout.line_height).round() as usize,
        )
    })
}

/// The window position of `x` on visual row `row`, both as `caret` gives them.
fn at(
    input: &Entity<InputBaseState<EditorMode>>,
    cx: &mut VisualTestContext,
    x: Pixels,
    row: usize,
) -> Point<Pixels> {
    input.read_with(cx, |state, _| {
        let layout = state.last_layout.as_ref().unwrap();
        state.last_bounds.unwrap().origin
            + point(
                layout.text_origin_x + x,
                layout.visible_top + layout.line_height * (row as f32 + 0.5),
            )
    })
}

#[track_caller]
fn assert_near(actual: Pixels, expected: Pixels) {
    assert!(
        (actual - expected).abs() < px(0.01),
        "{actual:?} != {expected:?}"
    );
}

#[track_caller]
fn assert_caret(
    input: &Entity<InputBaseState<EditorMode>>,
    cx: &mut VisualTestContext,
    offset: usize,
    x: Pixels,
    row: usize,
) {
    let (actual_x, actual_row) = caret(input, cx, offset);
    assert_eq!(actual_row, row, "row of {offset}");
    assert_near(actual_x, x);
}

fn hint(offset: usize, text: &str, bias: InlayBias) -> Inlay {
    Inlay::new(offset, text.to_string()).bias(bias)
}

#[gpui::test]
fn a_click_on_an_inlay_is_its_own_and_beside_it_places_the_caret(cx: &mut TestAppContext) {
    let (input, mut cx) = editor(cx, 800., "let x = 5;\nsecond");
    let w = char_width(&input, &mut cx);
    let clicks = Rc::new(RefCell::new(Vec::new()));
    cx.update(|_, cx| {
        let clicks = clicks.clone();
        cx.subscribe(&input, move |_, event: &InputEvent, _| {
            if let InputEvent::InlayClick { id } = event {
                clicks.borrow_mut().push(id.to_string());
            }
        })
        .detach();
    });
    set(
        &mut cx,
        &input,
        "hints",
        vec![
            hint(5, ": i32", InlayBias::Left),
            Inlay::new(10, "Ann, 2 days ago")
                .style(InlayStyle {
                    margin_left: 3.,
                    ..Default::default()
                })
                .id("abc123"),
        ],
    );
    let none = gpui::Modifiers::default();
    // On a type hint: the caret goes to its offset.
    let p = at(&input, &mut cx, w * 7.5, 0);
    cx.simulate_click(p, none);
    assert_eq!(input.read_with(&cx, |s, _| s.cursor()), 5);
    // On the note at the end of the line: told to the app, the caret stays.
    let p = at(&input, &mut cx, w * (15. + 3. + 4.), 0);
    cx.simulate_mouse_move(p, None, none);
    assert_eq!(
        input.read_with(&cx, |s, _| s.hovered_inlay.clone()),
        Some("abc123".into())
    );
    cx.simulate_click(p, none);
    assert_eq!(*clicks.borrow(), vec!["abc123".to_string()]);
    assert_eq!(input.read_with(&cx, |s, _| s.cursor()), 5);
    // Past it the caret goes to the line's end.
    let p = at(&input, &mut cx, w * 60., 0);
    cx.simulate_click(p, none);
    assert_eq!(input.read_with(&cx, |s, _| s.cursor()), 10);
    assert_eq!(clicks.borrow().len(), 1);
    // Off it, the pointer is no longer on it.
    let p = at(&input, &mut cx, w * 2., 1);
    cx.simulate_mouse_move(p, None, none);
    assert_eq!(input.read_with(&cx, |s, _| s.hovered_inlay.clone()), None);
}

#[gpui::test]
fn each_key_keeps_its_own_inlays_and_new_text_takes_them_all(cx: &mut TestAppContext) {
    let (input, mut cx) = editor(cx, 800., "let x = 5;\nsecond");
    set(&mut cx, &input, "blame", vec![Inlay::new(10, "Ann").id("a")]);
    set(&mut cx, &input, "threads", vec![Inlay::new(10, "2 comments"), Inlay::new(17, "1 comment")]);
    let labels = |cx: &mut VisualTestContext| {
        input.read_with(cx, |s, _| {
            EditorMode::inlay_hints(s).iter().map(|i| (i.offset, i.label.to_string())).collect::<Vec<_>>()
        })
    };
    assert_eq!(labels(&mut cx), [(10, "Ann".into()), (10, "2 comments".into()), (17, "1 comment".into())]);
    // A range replaces only the key's inlays in it.
    cx.update(|_, cx| {
        input.update(cx, |s, cx| s.set_inlays("threads", Some(11..17), vec![Inlay::new(11, "3 comments")], cx))
    });
    assert_eq!(labels(&mut cx), [(10, "Ann".into()), (10, "2 comments".into()), (11, "3 comments".into())]);
    cx.update(|_, cx| input.update(cx, |s, cx| s.clear_inlays("blame", cx)));
    assert_eq!(labels(&mut cx), [(10, "2 comments".into()), (11, "3 comments".into())]);
    cx.update(|window, cx| input.update(cx, |s, cx| s.set_value("other", window, cx)));
    assert_eq!(labels(&mut cx), []);
}

#[gpui::test]
fn a_margin_is_spaces_before_the_label(cx: &mut TestAppContext) {
    let (input, mut cx) = editor(cx, 800., "abc");
    let w = char_width(&input, &mut cx);
    set(&mut cx, &input, "k", vec![Inlay::new(3, "note").style(InlayStyle { margin_left: 2., ..Default::default() })]);
    let width = input.read_with(&cx, |s, _| s.last_layout.as_ref().unwrap().lines[0].wrapped_lines[0].width);
    assert_near(width, w * (3. + 2. + 4.));
}

