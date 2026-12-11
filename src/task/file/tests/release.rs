use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Bounds, Entity, Point, Styled as _, TestAppContext, WindowBounds, WindowOptions, px, size};

/// Draws an editor as a file's tab does, its menu built by what it is given.
struct Tab(Option<Entity<EditorState>>, bool);
impl gpui_kit::Render for Tab {
    fn render(&mut self, _: &mut gpui_kit::Window, _: &mut gpui_kit::Context<Self>) -> impl gpui_kit::IntoElement {
        use gpui_kit::ParentElement as _;
        let strong = self.1;
        gpui_kit::div().size_full().children(self.0.clone().map(|e| {
            let (held, weak) = (strong.then(|| e.clone()), e.downgrade());
            Editor::new(&e).context_menu(move |menu, _, cx| {
                let editor = held.clone().or_else(|| weak.upgrade());
                let _ = editor.map(|e| e.read(cx).gutter_press());
                menu
            })
        }))
    }
}

fn let_go(cx: &mut TestAppContext, strong: bool) -> bool {
    let (handle, tab) = cx.update(|cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1200.), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        let mut tab = None;
        let handle = gpui_kit::open_window(options, cx, |_, cx| {
            let t = cx.new(|_| Tab(None, strong));
            tab = Some(t.clone());
            t
        })
        .expect("a test window")
        .0;
        (handle, tab.unwrap())
    });
    let weak = cx
        .update_window(handle, |_, window, cx| {
            let editor = cx.new(|cx| EditorState::new(window, cx).language("rust"));
            editor.update(cx, |state, cx| state.set_value("fn main() {}\n", window, cx));
            tab.update(cx, |t, _| t.0 = Some(editor.clone()));
            window.render_frame(cx);
            editor.downgrade()
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        tab.update(cx, |t, _| t.0 = None);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    weak.upgrade().is_none()
}

/// The editor keeps the menu's builder it is drawn with: one that holds
/// the editor itself keeps it for good, a closed file's text, layout and
/// undo with it (about a megabyte and a half a file). Weak, it goes.
#[gpui_kit::test]
fn a_closed_file_s_editor_is_let_go_of(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    assert!(let_go(cx, false), "an editor whose menu holds it weakly is gone");
    assert!(!let_go(cx, true), "one whose menu holds it is kept: the reason FileView's holds it weakly");
}

/// An editor out of sight lets go of its syntax tree: an edit then (an
/// agent's change reloaded) builds none, drawn again it parses its text
/// again, and what was folded stays folded.
#[gpui_kit::test]
fn an_unseen_editor_s_tree_is_parsed_again_when_drawn(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (handle, tab) = cx.update(|cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1200.), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        let mut tab = None;
        let handle = gpui_kit::open_window(options, cx, |_, cx| {
            let t = cx.new(|_| Tab(None, false));
            tab = Some(t.clone());
            t
        })
        .expect("a test window")
        .0;
        (handle, tab.unwrap())
    });
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
        // Folds are read after a pause in parsing.
        cx.executor().advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    };
    // Past what is parsed while drawing: its tree comes from the background.
    let text: String = (0..10_000).map(|i| format!("fn f{i}() {{\n    let x = {i};\n}}\n")).collect();
    assert!(text.len() > 256 * 1024);
    let editor = cx
        .update_window(handle, |_, window, cx| {
            let editor = cx.new(|cx| EditorState::new(window, cx).language("rust"));
            editor.update(cx, |state, cx| {
                state.set_value(text.clone(), window, cx);
                state.restore_folds(vec![15]);
            });
            tab.update(cx, |t, _| t.0 = Some(editor.clone()));
            editor
        })
        .unwrap();
    draw(cx);
    let folded = |cx: &mut TestAppContext| cx.update(|cx| editor.read(cx).folded_lines());
    assert_eq!(folded(cx), vec![15], "f5 is folded");
    let slept = |cx: &mut TestAppContext| cx.update(|cx| editor.update(cx, |state, _| state.sleep_highlighter()));
    // Out of sight, as a tab not shown.
    cx.update(|cx| tab.update(cx, |t, _| t.0 = None));
    draw(cx);
    assert!(slept(cx), "a drawn editor has a tree to let go of");
    assert!(!slept(cx), "and none once it has");
    cx.update_window(handle, |_, window, cx| {
        editor.update(cx, |state, cx| state.replace_from_outside(0..0, "// a line\n", window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!slept(cx), "an edit out of sight builds no tree");
    cx.update(|cx| tab.update(cx, |t, _| t.0 = Some(editor.clone())));
    draw(cx);
    assert!(slept(cx), "drawn again, it parsed its text again");
    draw(cx);
    assert_eq!(folded(cx), vec![16], "and f5, a line lower, is still folded");
}
