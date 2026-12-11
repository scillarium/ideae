use super::Tab;
use crate::state::{ProjectState, State};
use crate::task::TaskView;
use crate::workspace::Workspace;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, Bounds, Entity, Modifiers, Point, TestAppContext, WindowBounds, WindowOptions, px, size};

/// Shift twice opens it (the keymap's taps), not with a key or a click between; what is typed is found as a
/// class, a file and a command, each under its heading; Tab narrows it to classes; a file chosen with Enter opens.
#[gpui_kit::test]
fn classes_files_and_commands_are_found_in_one_list(cx: &mut TestAppContext) {
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    cx.executor().allow_parking();
    let dir = std::env::temp_dir().join(format!("ideae-everywhere-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sh = |script: &str| assert!(std::process::Command::new("bash").arg("-ec").arg(script).current_dir(&dir).status().unwrap().success(), "{script}");
    sh("git init -q -b main repo; cd repo; git config user.email t@t; git config user.name t; mkdir src
            printf 'pub struct PaymentFactory;\\n\\nimpl PaymentFactory {\\n    pub fn refusal(&self) {}\\n}\\n' > src/payment_factory.rs
            echo 'fn main() {}' > src/main.rs; git add .; git commit -qm base");
    let repo = dir.join("repo").canonicalize().unwrap();
    // SAFETY: set before anything of the app reads them, one window at a time.
    unsafe {
        std::env::set_var("IDEAE_STATE", dir.join("state.json"));
        std::env::set_var("IDEAE_NO_DAEMON", "1");
    }
    let saved = State { projects: vec![ProjectState { path: repo.clone(), ..Default::default() }], ..Default::default() };
    std::fs::write(dir.join("state.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    crate::state::set_settings(crate::state::Settings { notifications: false, pr_status: false, ..Default::default() });
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
        crate::theme::init(cx);
        crate::keymap::bind_all(cx);
    });
    let (handle, workspace) = cx.update(|cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1200.), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(Vec::new(), Some(None), None, window, cx))).expect("a test window")
    });
    cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| w.open_main(0, window, cx))).unwrap();
    cx.run_until_parked();
    let task: Entity<TaskView> = workspace.update(cx, |w, _| w.active_view().expect("the checkout in view"));
    let wait = |cx: &mut TestAppContext, what: &str, done: &dyn Fn(&mut TestAppContext) -> bool| {
        for _ in 0..1000 {
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            cx.executor().advance_clock(std::time::Duration::from_millis(10));
        }
        panic!("waited in vain for {what}");
    };
    wait(cx, "the task's files", &|cx| task.read_with(cx, |t, _| !t.search_sources().1.is_empty()));

    // A file open, its editor in focus, as one works.
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.open_file_as(repo.join("src/main.rs"), 0, 0, crate::task::OpenAs::Kept, window, cx))).unwrap();
    wait(cx, "main.rs open", &|cx| task.read_with(cx, |t, cx| t.mcp_open_files(cx).contains("main.rs")));
    let (shift, none) = (Modifiers { shift: true, ..Default::default() }, Modifiers::default());
    // Shift held for Shift+Tab, twice: keys, not taps.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        for _ in 0..2 {
            window.change_modifiers(shift, cx);
            window.key_down("shift-tab", false, cx);
            window.key_up("shift-tab", cx);
            window.change_modifiers(none, cx);
        }
        assert!(!window.has_active_dialog(cx), "Shift+Tab twice is no Search everywhere");
    })
    .unwrap();
    cx.run_until_parked();
    // A press of the pointer in the window.
    let press = |window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
        let position = gpui_kit::point(px(600.), px(400.));
        let down = gpui_kit::MouseDownEvent { button: gpui_kit::MouseButton::Left, position, click_count: 1, ..Default::default() };
        window.dispatch_event(gpui_kit::InputEvent::to_platform_input(down), cx);
        let up = gpui_kit::MouseUpEvent { button: gpui_kit::MouseButton::Left, position, click_count: 1, ..Default::default() };
        window.dispatch_event(gpui_kit::InputEvent::to_platform_input(up), cx);
    };
    // Each pair from a clean start (a press of the pointer): what came before is no tap of it.
    let taps = |cx: &mut TestAppContext, between: &dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App)| {
        cx.update_window(handle.into(), |_, window, cx| {
            press(window, cx);
            window.change_modifiers(shift, cx);
            window.change_modifiers(none, cx);
            between(window, cx);
            window.change_modifiers(shift, cx);
            window.change_modifiers(none, cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| window.has_active_dialog(cx)).unwrap()
    };
    // A press of the pointer between two taps (Shift+click twice), and a long pause: no list.
    assert!(!taps(cx, &press), "Shift+click twice is no Search everywhere");
    assert!(!taps(cx, &|_, _| std::thread::sleep(super::TAPS_APART + std::time::Duration::from_millis(100))), "taps far apart");
    // A key an input method took (gpui told of it only as it is let go), and the wheel (Shift+wheel): no list.
    assert!(!taps(cx, &|window, cx| window.key_up("a", cx)), "a key let go between");
    let wheel = |window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
        let event = gpui_kit::ScrollEvent { position: gpui_kit::point(px(600.), px(400.)), delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(-40.), px(0.))), ..Default::default() };
        window.dispatch_event(gpui_kit::InputEvent::to_platform_input(event), cx);
    };
    assert!(!taps(cx, &wheel), "Shift+wheel twice");
    // Shift twice, nothing between: the list opens over the window.
    assert!(taps(cx, &|_, _| {}), "opened by Shift twice");
    cx.update_window(handle.into(), |_, window, cx| window.close_dialog(cx)).unwrap();

    // Opened as the palette opens it, typed into as one types.
    let everywhere = cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| w.search_everywhere(window, cx))).unwrap();
    cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx)).unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| window.input("payment", cx)).unwrap();
    let sections = |cx: &mut TestAppContext| everywhere.read_with(cx, |e, _| e.sections());
    wait(cx, "the class and the file", &|cx| {
        let s = sections(cx);
        s.iter().any(|(kind, _)| *kind == Tab::Classes) && s.iter().any(|(kind, _)| *kind == Tab::Files)
    });
    let found = sections(cx);
    assert_eq!(found[0], (Tab::Classes, vec!["PaymentFactory".to_string()]), "classes first: {found:?}");
    assert_eq!(found[1], (Tab::Files, vec!["src/payment_factory.rs".to_string()]), "then files: {found:?}");
    assert!(found.iter().all(|(kind, _)| *kind != Tab::Text), "the text only when asked for");

    // A command, under its heading.
    everywhere.update(cx, |e, cx| e.query("archived tasks", cx));
    wait(cx, "the command", &|cx| sections(cx).iter().any(|(kind, rows)| *kind == Tab::Actions && rows.iter().any(|r| r == "Archived tasks…")));

    // Tab, pressed in the list's input: classes alone.
    everywhere.update(cx, |e, cx| e.query("payment", cx));
    cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx)).unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.key_down("tab", false, cx);
        window.key_up("tab", cx);
    })
    .unwrap();
    wait(cx, "classes alone", &|cx| sections(cx).iter().map(|(kind, _)| *kind).collect::<Vec<_>>() == [Tab::Classes]);
    everywhere.update(cx, |e, cx| e.set_tab(Tab::Files, cx));
    wait(cx, "files alone", &|cx| sections(cx).first().is_some_and(|(kind, _)| *kind == Tab::Files));
    // Enter: the dialog goes, the file opens in the task.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("enter", cx);
    })
    .unwrap();
    wait(cx, "the file open", &|cx| task.read_with(cx, |t, cx| t.mcp_open_files(cx).contains("payment_factory.rs")));
    assert!(!cx.update_window(handle.into(), |_, window, cx| window.has_active_dialog(cx)).unwrap(), "the list closed");
    task.update(cx, |t, cx| t.shut_down(cx));
    // Quit here, the window lock held: the app saves its state as it quits, which the harness does after the
    // test, when the next one's IDEAE_STATE may be set.
    cx.quit();
    let _ = std::fs::remove_dir_all(&dir);
}
