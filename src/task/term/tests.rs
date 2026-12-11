use std::cell::RefCell;
use std::rc::Rc;

use gpui_cn::terminal::input::MouseAction;
use gpui_cn::terminal::{FixtureSource, Terminal, TerminalConfig, TerminalInput, TerminalSnapshot, TerminalState};
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, ScrollDelta, Styled as _, TestAppContext, Window, div, point, px, size};

struct Harness(Entity<TerminalState>);

impl Render for Harness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(Terminal::new("terminal", &self.0))
    }
}

#[gpui_kit::test]
fn a_program_that_takes_the_mouse_is_told_a_scroll_per_whole_line(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
    });
    let source = FixtureSource::new("hello");
    let inputs = source.inputs();
    let source = RefCell::new(Some(source));
    let terminal = Rc::new(RefCell::new(None));
    let handle = cx.open_window(size(px(640.), px(320.)), {
        let terminal = terminal.clone();
        move |window, cx| {
            let state = cx.new(|cx| TerminalState::new(source.borrow_mut().take().unwrap(), TerminalConfig::default(), window, cx));
            terminal.replace(Some(state.clone()));
            let harness = cx.new(|cx| {
                cx.observe(&state, |_, _, cx| cx.notify()).detach();
                Harness(state)
            });
            Root::new(harness, window, cx)
        }
    });
    let terminal = terminal.borrow_mut().take().unwrap();
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx)).unwrap();
        }
    };
    settle(cx);
    cx.update(|cx| {
        terminal.update(cx, |state, cx| {
            let mut frame = (**state.frame()).clone();
            frame.modes = frame.modes.with_mouse_reporting(true);
            state.apply(&TerminalSnapshot::for_frame(std::sync::Arc::new(frame)), cx);
        });
    });
    settle(cx);
    let scale = cx.update_window(handle.into(), |_, window, _| window.scale_factor()).unwrap();
    let line = terminal.read_with(cx, |state, _| state.frame().viewport.cell_height()) as f32 / scale;
    let wheel = |dy: f32, cx: &mut TestAppContext| {
        cx.update_window(handle.into(), |_, window, cx| {
            window.scroll("terminal", ScrollDelta::Pixels(point(px(0.), px(dy))), cx);
        })
        .unwrap();
        settle(cx);
    };
    let reports = || {
        inputs
            .lock()
            .unwrap()
            .iter()
            .filter_map(|input| match input {
                TerminalInput::Mouse(mouse) if mouse.action != MouseAction::Move => Some(mouse.action),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    // A trackpad's small steps: ten of a fifth of a line make two lines.
    for _ in 0..10 {
        wheel(line / 5., cx);
    }
    assert_eq!(reports(), vec![MouseAction::ScrollUp; 2]);
    wheel(-line * 3., cx);
    assert_eq!(reports().len(), 5, "three lines down are three reports");
    assert!(reports()[2..].iter().all(|action| *action == MouseAction::ScrollDown));
    // A wheel's notch, three lines on Linux, is one report as in xterm.
    for lines in [3., -3.] {
        cx.update_window(handle.into(), |_, window, cx| {
            window.scroll("terminal", ScrollDelta::Lines(point(0., lines)), cx);
        })
        .unwrap();
        settle(cx);
    }
    assert_eq!(reports()[5..], [MouseAction::ScrollUp, MouseAction::ScrollDown]);
}

/// Paste with a picture on the clipboard and no text: Ctrl+V, for the
/// program to take the picture itself; with text, the text.
#[gpui_kit::test]
fn a_picture_pasted_is_ctrl_v_and_text_is_itself(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
    });
    let source = FixtureSource::new("");
    let inputs = source.inputs();
    let source = RefCell::new(Some(source));
    let state = Rc::new(RefCell::new(None));
    let handle = cx.open_window(size(px(640.), px(320.)), {
        let state = state.clone();
        move |window, cx| {
            let terminal = cx.new(|cx| TerminalState::new(source.borrow_mut().take().unwrap(), TerminalConfig::default(), window, cx));
            terminal.read(cx).focus_handle().clone().focus(window, cx);
            state.replace(Some(terminal.clone()));
            let view = cx.new(|cx| super::TermView::new("t".into(), terminal, None, 0, false, None, cx));
            Root::new(view, window, cx)
        }
    });
    let paste = |item: gpui_kit::ClipboardItem, cx: &mut TestAppContext| {
        cx.update(|cx| cx.write_to_clipboard(item));
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.dispatch_action(Box::new(gpui_cn::terminal::actions::Paste), cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let sent = || {
        inputs
            .lock()
            .unwrap()
            .iter()
            .filter_map(|input| match input {
                TerminalInput::Text(text) | TerminalInput::Paste(text) => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let picture = gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, vec![0x89, b'P', b'N', b'G']);
    paste(gpui_kit::ClipboardItem::new_image(&picture), cx);
    assert_eq!(sent(), ["\u{16}"]);
    paste(gpui_kit::ClipboardItem::new_string("ünï ✓".into()), cx);
    assert_eq!(sent(), ["\u{16}", "ünï ✓"]);
    assert!(state.borrow().as_ref().unwrap().read_with(cx, |s, _| s.typed_at().is_some()));
}
