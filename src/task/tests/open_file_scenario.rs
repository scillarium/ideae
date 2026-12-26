use super::panes::Pane;
use super::{FileView, TabKind, TaskView};
use crate::state::{ProjectState, State};
use crate::workspace::Workspace;
use gpui_kit::{App, AppContext as _, Bounds, Entity, Point, TestAppContext, WindowBounds, WindowOptions, point, px, size};
use gpui_kit::test::TestWindowExt as _;
use std::time::Duration;

/// A file open in a task of a real repository: typing, saving, the
/// agent writing it meanwhile, the app quitting mid-save.
#[gpui_kit::test]
#[ignore]
fn an_open_file_is_saved_and_follows_the_disk(cx: &mut TestAppContext) {
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    // The task's terminal is real: its threads wake the app when they like.
    cx.executor().allow_parking();
    let dir = crate::testing::fresh("open-file");
    let script = "git init -q -b main repo; cd repo; git config user.email t@t; git config user.name t; echo one > f.txt; git add f.txt; git commit -qm base";
    assert!(std::process::Command::new("sh").arg("-ec").arg(script).current_dir(&dir).status().unwrap().success());
    let repo = dir.join("repo").canonicalize().unwrap();
    let path = repo.join("f.txt");
    // SAFETY: set before anything of the app reads them.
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
    });
    let (handle, workspace) = crate::testing::open_window(cx, |cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1300.), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(Vec::new(), Some(None), None, window, cx)))
    });
    cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| w.open_main(0, window, cx))).unwrap();
    cx.run_until_parked();
    let task: Entity<TaskView> = workspace.update(cx, |w, _| w.active_view().expect("the main checkout in view"));
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.open_file(path.clone(), 0, window, cx))).unwrap();
    cx.run_until_parked();
    let file: Entity<FileView> = task.update(cx, |t, _| {
        t.tabs.iter().find_map(|tab| match &tab.kind {
            TabKind::File(f) => Some(f.clone()),
            _ => None,
        })
        .expect("the file's tab")
    });
    let typed = |cx: &mut TestAppContext, text: &str| {
        cx.update_window(handle.into(), |_, window, cx| file.update(cx, |f, cx| f.editor.update(cx, |e, cx| e.insert(text, window, cx)))).unwrap();
        cx.run_until_parked();
    };
    // The refresh a file event starts, and its pause for more of them.
    let refreshed = |cx: &mut TestAppContext| {
        task.update(cx, |t, _| t.refresh_tx.try_send(()).unwrap());
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
    };
    let on_disk = || std::fs::read_to_string(&path).unwrap();
    let shown = |cx: &mut TestAppContext| file.update(cx, |f, cx| f.editor.read(cx).value().to_string());

    typed(cx, "zero\n");
    file.update(cx, |f, cx| {
        assert!(f.dirty, "typed in");
        f.save(cx);
        assert!(f.dirty && f.saving.is_some() && f.disk_known().is_none(), "being written, off this thread");
    });
    assert_eq!(on_disk(), "one\n");
    cx.run_until_parked();
    assert_eq!(on_disk(), "zero\none\n");
    file.update(cx, |f, _| assert!(!f.dirty && f.saving.is_none() && f.error.is_none() && f.disk_mtime == super::mtime(&path)));
    refreshed(cx);
    task.update(cx, |t, _| {
        assert_eq!(t.diffs.files.len(), 1, "one changed file");
        assert_eq!((t.diffs.uncommitted.files.len(), t.diffs.uncommitted.lines.get("f.txt")), (1, Some(&1)));
    });
    // The Changes panel draws it: a list of rows of which those in view are laid out.
    cx.update_window(handle.into(), |_, window, cx| {
        task.update(cx, |t, cx| {
            t.open_panel(super::RightPane::Changes, cx);
        });
        window.render_frame(cx);
        let row = window.find(("file", 0usize));
        assert!(row.visible() && row.bounds().size.height <= px(super::git_ui::CHANGE_ROW), "the changed file's row, whole in the room every row has: {:?}", row.bounds());
    })
    .unwrap();
    // The side: a strip of marks, a panel in each half, and one that comes over the task from its mark.
    use super::RightPane::{Changes, Structure};
    let frame = |cx: &mut TestAppContext, then: &mut dyn FnMut(&mut gpui_kit::Window, &mut gpui_kit::App)| {
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            then(window, cx)
        })
        .unwrap()
    };
    frame(cx, &mut |window, _| assert!(window.find(("side-mark", Changes as usize)).visible() && window.try_find("side-peek").is_none()));
    let whole = cx.update_window(handle.into(), |_, window, _| window.find(("file", 0usize)).bounds()).unwrap();
    cx.update_window(handle.into(), |_, _, cx| task.update(cx, |t, cx| t.move_panel(Structure, true, cx))).unwrap();
    task.update(cx, |t, cx| {
        assert_eq!(t.side, [Some(Changes), Some(Structure)], "moved to the lower half, it is shown there");
        let session = t.session(cx);
        assert_eq!((session.side_closed, session.side_panel, session.side_below), (false, 0, Some(2)));
    });
    frame(cx, &mut |window, _| assert_eq!(window.find(("file", 0usize)).bounds().origin, whole.origin, "and Changes is above it, where it was"));
    // Both put away, the strip is all there is of the side.
    cx.update_window(handle.into(), |_, _, cx| {
        task.update(cx, |t, cx| {
            t.close_panel(Changes, cx);
            t.close_panel(Structure, cx);
        })
    })
    .unwrap();
    frame(cx, &mut |window, _| assert!(window.try_find(("file", 0usize)).is_none() && window.find(("side-mark", Structure as usize)).visible()));
    task.update(cx, |t, cx| assert!(t.session(cx).side_closed && t.session(cx).side_below.is_none()));
    // Not while the side holds a panel: one put there by a click is not taken over by one the pointer passed.
    cx.update_window(handle.into(), |_, window, cx| {
        task.update(cx, |t, cx| {
            t.open_panel(Structure, cx);
            t.peek_panel(Some(Changes), window, cx);
        })
    })
    .unwrap();
    cx.executor().advance_clock(Duration::from_millis(800));
    cx.run_until_parked();
    task.update(cx, |t, cx| {
        assert_eq!((t.side, t.side_peek), ([None, Some(Structure)], None));
        t.close_panel(Structure, cx);
    });
    // The pointer rests on a mark: after a while its panel is over the task, and goes a while after the pointer has.
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.peek_panel(Some(Changes), window, cx))).unwrap();
    frame(cx, &mut |window, _| assert!(window.try_find("side-peek").is_none(), "not at once"));
    cx.executor().advance_clock(Duration::from_millis(800));
    cx.run_until_parked();
    frame(cx, &mut |window, _| assert!(window.find("side-peek").visible() && window.find(("file", 0usize)).visible()));
    task.update(cx, |t, _| assert_eq!((t.side, t.side_peek), ([None, None], Some(Changes)), "over the task, not held"));
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.peek_panel(None, window, cx))).unwrap();
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    frame(cx, &mut |window, _| assert!(window.try_find("side-peek").is_none()));
    // A click on the mark holds it, in the half it belongs to.
    cx.update_window(handle.into(), |_, _, cx| {
        task.update(cx, |t, cx| {
            t.move_panel(Structure, false, cx);
            t.close_panel(Structure, cx);
            t.open_panel(Changes, cx);
        })
    })
    .unwrap();
    task.update(cx, |t, _| assert_eq!(t.side, [Some(Changes), None]));
    // Structure is of the file in view: with a terminal in front it is of none, not of the file that was.
    let at = |t: &TaskView, file: bool| t.tabs.iter().position(|tab| matches!(tab.kind, TabKind::File(_)) == file).unwrap();
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.activate(at(t, true), window, cx))).unwrap();
    frame(cx, &mut |_, _| {});
    task.update(cx, |t, _| assert_eq!(t.structure_panel.structure_file, Some(t.tabs[at(t, true)].id)));
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.activate(at(t, false), window, cx))).unwrap();
    frame(cx, &mut |_, _| {});
    task.update(cx, |t, _| assert_eq!(t.structure_panel.structure_file, None));
    // The tree shows the file in the editor on asking, and closes every folder.
    cx.update_window(handle.into(), |_, window, cx| {
        task.update(cx, |t, cx| {
            t.activate(at(t, true), window, cx);
            t.open_panel(super::RightPane::Files, cx);
        })
    })
    .unwrap();
    frame(cx, &mut |window, _| assert!(window.find("tree-locate").visible() && window.find("tree-collapse").visible()));
    assert_eq!(shown(cx), "zero\none\n", "its own save is no change on disk");

    // The agent writes the file: a clean buffer follows.
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&path, "agent\n").unwrap();
    refreshed(cx);
    assert_eq!(shown(cx), "agent\n");
    file.update(cx, |f, _| assert!(!f.dirty && !f.conflict));

    // And again while there are edits: a choice, and neither side lost.
    typed(cx, "mine ");
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&path, "theirs\n").unwrap();
    refreshed(cx);
    file.update(cx, |f, cx| {
        assert!(f.dirty && f.conflict);
        f.autosave(cx);
        f.save_now(cx);
    });
    cx.run_until_parked();
    // The cursor was on a line the agent replaced: it stays in what replaced it.
    assert_eq!((shown(cx), on_disk()), ("mine agent\n".to_string(), "theirs\n".to_string()));

    // Quitting right after a save, with more typed since: all of it is on disk at once.
    file.update(cx, |f, cx| {
        f.conflict = false;
        f.save(cx);
    });
    cx.update_window(handle.into(), |_, window, cx| file.update(cx, |f, cx| f.editor.update(cx, |e, cx| e.insert("and ", window, cx)))).unwrap();
    file.update(cx, |f, cx| f.save_now(cx));
    let last = shown(cx);
    assert!(last.contains("and ") && last.contains("mine "));
    assert_eq!(on_disk(), last);
    cx.run_until_parked();
    assert_eq!(on_disk(), last, "the earlier write does not come after");
    file.update(cx, |f, _| assert!(!f.dirty && f.saving.is_none()));

    // The Changes tab in front has the diff as it is; behind the file's
    // tab it is left as it was, and given the new one when it comes to
    // the front again, however it does: here by the file's tab closing.
    let shown = |cx: &mut TestAppContext| task.update(cx, |t, cx| t.changes.read(cx).diff.read(cx).files().len());
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.show_tab(|k| matches!(k, TabKind::Changes), window, cx))).unwrap();
    refreshed(cx);
    task.update(cx, |t, _| assert!(!t.diffs.diff_stale));
    assert_eq!(shown(cx), 1, "the one changed file");
    // Another file's tab, opened after it and so to its right, comes in front.
    std::fs::write(repo.join("new.txt"), "new\n").unwrap();
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.open_file(repo.join("new.txt"), 0, window, cx))).unwrap();
    refreshed(cx);
    task.update(cx, |t, _| assert!(t.diffs.diff_stale && t.diffs.files.len() == 2, "read, and not laid out behind the file's tab"));
    assert_eq!(shown(cx), 1);
    cx.update_window(handle.into(), |_, window, cx| {
        task.update(cx, |t, cx| {
            let ix = t.tabs.iter().rposition(|tab| matches!(tab.kind, TabKind::File(_))).unwrap();
            t.remove_tab(ix, window, cx);
        })
    })
    .unwrap();
    task.update(cx, |t, _| assert!(!t.diffs.diff_stale, "in front again, with the diff of now"));
    assert_eq!(shown(cx), 2);

    // Out of view its changes are counted, no diff made of them; in view again, the diff of now.
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.set_visible(false, window, cx))).unwrap();
    std::fs::write(repo.join("hidden.txt"), "h\n").unwrap();
    task.update(cx, |t, _| t.refresh_tx.try_send(()).unwrap());
    for _ in 0..super::HIDDEN_REFRESH_WAITS + 2 {
        cx.executor().advance_clock(Duration::from_millis(150));
        cx.run_until_parked();
    }
    task.update(cx, |t, _| assert!(t.light.is_some() && t.change_count() == 3 && t.diffs.files.len() == 2, "counted, the diff of before kept"));
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.set_visible(true, window, cx))).unwrap();
    refreshed(cx);
    task.update(cx, |t, _| assert!(t.light.is_none() && t.diffs.files.len() == 3 && t.change_count() == 3 && !t.diffs.diff_stale));
    assert_eq!(shown(cx), 3);
    std::fs::remove_file(repo.join("hidden.txt")).unwrap();
    refreshed(cx);

    // Files opened to look at share one tab; one opened to keep, or
    // edited, has its own; past the limit, the one left longest closes.
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(repo.join(name), "x\n").unwrap();
    }
    let open = |cx: &mut TestAppContext, name: &str, how: super::OpenAs| {
        cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.open_file_as(repo.join(name), 0, 0, how, window, cx))).unwrap();
        cx.run_until_parked();
    };
    let open_files = |cx: &mut TestAppContext| {
        task.update(cx, |t, cx| {
            t.tabs
                .iter()
                .filter_map(|tab| match &tab.kind {
                    TabKind::File(f) => Some(format!("{}{}", f.read(cx).path.file_name().unwrap().to_string_lossy(), if tab.preview { "?" } else { "" })),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(open_files(cx), ["f.txt"], "edited, so kept");
    open(cx, "a.txt", super::OpenAs::Preview);
    open(cx, "b.txt", super::OpenAs::Preview);
    assert_eq!(open_files(cx), ["f.txt", "b.txt?"]);
    open(cx, "b.txt", super::OpenAs::Kept);
    open(cx, "a.txt", super::OpenAs::Preview);
    assert_eq!(open_files(cx), ["f.txt", "b.txt", "a.txt?"]);
    crate::state::set_settings(crate::state::Settings { notifications: false, pr_status: false, tab_limit: 2, ..Default::default() });
    open(cx, "c.txt", super::OpenAs::Kept);
    assert_eq!(open_files(cx), ["a.txt?", "c.txt"], "f.txt, then b.txt, were left longest");
    crate::state::set_settings(crate::state::Settings { notifications: false, pr_status: false, ..Default::default() });
    // Pinned, a tab stays through Close others; a closed one comes back.
    open(cx, "b.txt", super::OpenAs::Kept);
    cx.update_window(handle.into(), |_, window, cx| {
        task.update(cx, |t, cx| {
            let id = |t: &TaskView, cx: &App, name: &str| t.tabs.iter().find(|tab| matches!(&tab.kind, TabKind::File(f) if f.read(cx).path.ends_with(name))).unwrap().id;
            let (a, b) = (id(t, cx, "a.txt"), id(t, cx, "b.txt"));
            t.toggle_pin(a, cx);
            t.close_many(Pane::MAIN, |_, tab| tab.id != b, window, cx);
        })
    })
    .unwrap();
    assert_eq!(open_files(cx), ["a.txt", "b.txt"], "a.txt pinned, so no longer the preview either");
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.reopen_closed(window, cx))).unwrap();
    cx.run_until_parked();
    assert_eq!(open_files(cx), ["a.txt", "b.txt", "c.txt"]);

    // Set to follow, the tree goes to each file that comes to the front, not to the first only.
    let before = crate::state::settings();
    crate::state::set_settings(crate::state::Settings { tree_follows: true, ..before.clone() });
    cx.update_window(handle.into(), |_, _, cx| task.update(cx, |t, cx| t.open_panel(super::RightPane::Files, cx))).unwrap();
    let chosen = |cx: &mut TestAppContext| task.update(cx, |t, cx| t.tree.read(cx).selected_item().map(|item| item.id.to_string()));
    refreshed(cx);
    for name in ["b.txt", "a.txt", "c.txt", "a.txt"] {
        let file = repo.join(name);
        cx.update_window(handle.into(), |_, window, cx| {
            task.update(cx, |t, cx| t.open_file(file.clone(), 0, window, cx));
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(chosen(cx).as_deref(), Some(name));
    }
    crate::state::set_settings(before);

    // Panes: a tab split down opens the left column's lower pane, the
    // right column comes beside, the session keeps them, and a pane's
    // last tab gone, its tabs' column or floor closes up.
    let pane_of = |cx: &mut TestAppContext, name: &str| {
        task.update(cx, |t, cx| t.tabs.iter().find(|tab| matches!(&tab.kind, TabKind::File(f) if f.read(cx).path.ends_with(name))).map(|tab| tab.pane))
    };
    let move_file = |cx: &mut TestAppContext, name: &str, label: &str| {
        cx.update_window(handle.into(), |_, window, cx| {
            task.update(cx, |t, cx| {
                let ix = t.tabs.iter().position(|tab| matches!(&tab.kind, TabKind::File(f) if f.read(cx).path.ends_with(name))).unwrap();
                let moves = t.moves_of(ix);
                let (_, to) = moves.iter().find(|(l, _)| l == label).unwrap_or_else(|| panic!("{label} not in {moves:?}"));
                t.move_to(ix, *to, window, cx);
            })
        })
        .unwrap();
    };
    let lower_left = Pane { right: false, below: true };
    let upper_right = Pane { right: true, below: false };
    move_file(cx, "a.txt", "Split down");
    assert_eq!(pane_of(cx, "a.txt"), Some(lower_left));
    task.update(cx, |t, _| assert_eq!(t.current, lower_left, "the pane it went to is worked in"));
    move_file(cx, "c.txt", "Split right");
    assert_eq!(pane_of(cx, "c.txt"), Some(upper_right));
    let saved = task.update(cx, |t, cx| t.session(cx));
    assert!(saved.tabs.iter().any(|tab| tab.below && !tab.right) && saved.left_below_active.is_some());
    // a.txt back up: the lower pane closes.
    move_file(cx, "a.txt", "Move to the upper left pane");
    assert_eq!(pane_of(cx, "a.txt"), Some(Pane::MAIN));
    task.update(cx, |t, _| assert!(!t.has(lower_left)));
    // The left column emptied of all but the agent's tab, the right one stays.
    assert_eq!(pane_of(cx, "c.txt"), Some(upper_right));

    task.update(cx, |t, cx| t.shut_down(cx));
    cx.update_window(handle.into(), |_, window, _| window.remove_window()).ok();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Markdown, an SVG and a CSV drawn beside their text and instead of
/// it, the drawing following what is typed once typing pauses.
#[gpui_kit::test]
#[ignore]
fn an_open_file_is_drawn_beside_its_text(cx: &mut TestAppContext) {
    use super::preview::{Drawn, Look};
    use gpui_kit::test::TestWindowExt as _;
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    cx.executor().allow_parking();
    let dir = crate::testing::fresh("drawn-file");
    let base = dir.join("repo");
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(base.join("a.md"), "# Title\n\ntext\n\n```mermaid\nflowchart LR\n  A --> B\n```\n").unwrap();
    std::fs::write(base.join("f.mmd"), "flowchart LR\n  A --> B\n").unwrap();
    image::RgbaImage::new(300, 200).save(base.join("p.png")).unwrap();
    let long: String = (0..120).map(|i| format!("## Part {i}\n\nText of part {i}.\n\n")).collect();
    std::fs::write(base.join("long.md"), long).unwrap();
    std::fs::write(base.join("t.csv"), "n,v\n1,\"x, y\"\n2,3\n").unwrap();
    std::fs::write(base.join("i.svg"), r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="12"/>"#).unwrap();
    let script = "cd repo; git init -q -b main; git config user.email t@t; git config user.name t; git add .; git commit -qm base";
    assert!(std::process::Command::new("sh").arg("-ec").arg(script).current_dir(&dir).status().unwrap().success());
    let repo = dir.join("repo").canonicalize().unwrap();
    // SAFETY: set before anything of the app reads them.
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
    });
    let (handle, workspace) = crate::testing::open_window(cx, |cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1300.), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(Vec::new(), Some(None), None, window, cx)))
    });
    cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| w.open_main(0, window, cx))).unwrap();
    cx.run_until_parked();
    let task: Entity<TaskView> = workspace.update(cx, |w, _| w.active_view().expect("the main checkout in view"));
    let open = |cx: &mut TestAppContext, name: &str, look: Look| -> Entity<FileView> {
        let path = repo.join(name);
        cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.open_file(path.clone(), 0, window, cx))).unwrap();
        cx.run_until_parked();
        let file = task.update(cx, |t, _| {
            t.tabs.iter().find_map(|tab| match &tab.kind {
                TabKind::File(f) => Some(f.clone()),
                _ => None,
            })
        });
        let file = task.update(cx, |t, cx| t.file_view(&path, cx)).or(file).expect("the file's tab");
        cx.update_window(handle.into(), |_, _, cx| file.update(cx, |f, cx| f.set_look(look, cx))).unwrap();
        cx.run_until_parked();
        file
    };
    let frame = |cx: &mut TestAppContext, check: &dyn Fn(&mut gpui_kit::Window)| {
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            check(window);
        })
        .unwrap();
    };

    let svg = open(cx, "i.svg", Look::Split);
    frame(cx, &|window| {
        let (editor, picture) = (window.find("file-editor"), window.find("svg-picture"));
        assert!(editor.visible() && picture.visible(), "the text and the picture");
        assert!(editor.bounds().right() <= picture.bounds().left(), "side by side: {:?} {:?}", editor.bounds(), picture.bounds());
    });
    svg.update(cx, |f, _| assert!(matches!(&f.preview.drawn, Some((0, Drawn::Svg(Some(p), None))) if p.size == (24., 12.))));
    // Broken while typing: the last picture stays, with why.
    cx.update_window(handle.into(), |_, window, cx| svg.update(cx, |f, cx| f.editor.update(cx, |e, cx| e.insert("<", window, cx)))).unwrap();
    cx.run_until_parked();
    svg.update(cx, |f, _| assert!(matches!(&f.preview.drawn, Some((0, _))), "not drawn again while typing"));
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    svg.update(cx, |f, _| assert!(matches!(&f.preview.drawn, Some((1, Drawn::Svg(Some(_), Some(_)))))));

    // The line between them dragged: the share kept for SVGs, a double click puts it back in the middle.
    cx.update_window(handle.into(), |_, window, cx| {
        let (split, line) = (window.find("file-split").bounds(), window.find("split-handle").bounds());
        let to = point(split.left() + split.size.width * 0.3, line.center().y);
        window.drag(line.center(), to, cx);
        window.render_frame(cx);
        let share = window.find("file-editor").bounds().size.width / split.size.width;
        assert!((share - 0.3).abs() < 0.02, "the text takes what it was dragged to: {share}");
        window.double_click("split-handle", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(crate::state::with_settings(|s| s.split_shares.get("svg").copied()), Some(0.5));

    // Zoomed and moved back to fit.
    frame(cx, &|window| assert!(window.find("picture-zoom").visible()));
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("picture-actual", cx);
        window.render_frame(cx);
        assert_eq!(window.find("picture").bounds().size.width, px(24.), "an SVG at its own size");
        window.click("picture-fit", cx);
        window.render_frame(cx);
        assert!(window.find("picture").bounds().size.width > px(100.), "fit, larger than it is");
    })
    .unwrap();

    // An image file: fit no larger than it is, and at its own size, once its size is read.
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.open_file(repo.join("p.png"), 0, window, cx))).unwrap();
    cx.run_until_parked();
    frame(cx, &|window| assert!(window.find("picture").bounds().size.width <= px(300.)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("picture-actual", cx);
        window.render_frame(cx);
        assert_eq!(window.find("picture").bounds().size, size(px(300.), px(200.)));
        // Its keys are its zoom while it has the keyboard, over Fold and Unfold, which are the editor's.
        crate::keymap::bind_all(cx);
        window.click("picture", cx);
        window.press(if cfg!(target_os = "macos") { "cmd--" } else { "ctrl--" }, cx);
        window.render_frame(cx);
        assert!(window.find("picture").bounds().size.width < px(300.), "smaller by its key");
        window.press(if cfg!(target_os = "macos") { "cmd-9" } else { "ctrl-9" }, cx);
        window.render_frame(cx);
        assert_eq!(window.find("picture").bounds().size.width, px(300.), "fit by its key: no larger than it is, as the room is larger");
        // Larger than the room: its left edge can be reached, and its right one by scrolling.
        for _ in 0..30 {
            window.click("picture-larger", cx);
        }
        window.render_frame(cx);
        let (room, picture) = (window.find("picture-scroll").bounds(), window.find("picture").bounds());
        assert!(picture.size.width > room.size.width, "wider than its room");
        assert!((picture.center().x - room.center().x).abs() < px(1.), "from its middle: {picture:?} in {room:?}");
        for back in [point(px(9000.), px(0.)), point(px(0.), px(9000.))] {
            window.scroll("picture-scroll", gpui_kit::ScrollDelta::Pixels(back), cx);
            window.render_frame(cx);
        }
        let picture = window.find("picture").bounds();
        assert!(picture.left() >= room.left() && picture.top() >= room.top(), "nothing out of reach: {picture:?} in {room:?}");
        let left = picture.left();
        window.scroll("picture-scroll", gpui_kit::ScrollDelta::Pixels(point(px(-500.), px(0.))), cx);
        window.render_frame(cx);
        assert_eq!(window.find("picture").bounds().left(), left - px(500.), "scrolled sideways");
        // Shift and the wheel of a mouse, which only turns one way.
        window.dispatch_event(
            gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent {
                position: room.center(),
                delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-100.))),
                modifiers: gpui_kit::Modifiers::shift(),
                ..Default::default()
            }),
            cx,
        );
        window.render_frame(cx);
        let moved = window.find("picture").bounds();
        assert_eq!((moved.left(), moved.top()), (left - px(600.), picture.top()), "Shift+wheel goes sideways only");
        // The wheel zooms around the pointer; held, the picture goes with it.
        let at = room.origin + point(px(90.), px(70.));
        let share = |b: gpui_kit::Bounds<gpui_kit::Pixels>| ((at.x - b.left()) / b.size.width, (at.y - b.top()) / b.size.height);
        let wheel = |lines: f32| gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent { position: at, delta: gpui_kit::ScrollDelta::Lines(point(0., lines)), ..Default::default() });
        for lines in [-1., -1., 1.] {
            window.dispatch_event(wheel(lines), cx);
            window.render_frame(cx);
        }
        let zoomed = window.find("picture").bounds();
        assert!(zoomed.size.width < moved.size.width, "smaller by the wheel");
        let (was, is) = (share(moved), share(zoomed));
        assert!((was.0 - is.0).abs() < 0.002 && (was.1 - is.1).abs() < 0.002, "the same place under the pointer: {was:?}, {is:?}");
        let to = at - point(px(40.), px(30.));
        window.dispatch_event(gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent { button: gpui_kit::MouseButton::Left, position: at, click_count: 1, ..Default::default() }), cx);
        window.dispatch_event(gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent { position: to, pressed_button: Some(gpui_kit::MouseButton::Left), modifiers: Default::default() }), cx);
        window.dispatch_event(gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent { button: gpui_kit::MouseButton::Left, position: to, click_count: 1, ..Default::default() }), cx);
        window.render_frame(cx);
        let dragged = window.find("picture").bounds();
        assert!((dragged.left() - zoomed.left() + px(40.)).abs() < px(1.) && (dragged.top() - zoomed.top() + px(30.)).abs() < px(1.), "dragged: {zoomed:?} to {dragged:?}");
        window.click("picture-fit", cx);
        window.render_frame(cx);
    })
    .unwrap();

    let csv = open(cx, "t.csv", Look::Preview);
    frame(cx, &|window| {
        assert!(window.try_find("file-editor").is_none_or(|e| !e.visible()), "the table only");
        assert!(window.find("sheet").visible());
    });
    csv.update(cx, |f, _| match &f.preview.drawn {
        Some((_, Drawn::Table(sheet))) => assert_eq!((sheet.rows(), sheet.cell(1, 1).as_ref()), (2, "x, y")),
        _ => panic!("a table"),
    });

    let mmd = open(cx, "f.mmd", Look::Split);
    frame(cx, &|window| assert!(window.find("svg-picture").visible(), "a Mermaid file drawn as a picture"));
    mmd.update(cx, |f, _| assert!(matches!(&f.preview.drawn, Some((_, Drawn::Svg(Some(_), None))))));

    let md = open(cx, "a.md", Look::Preview);
    frame(cx, &|window| assert!(window.find("file-preview").visible()));
    // Its diagram is drawn off this thread, then shown.
    cx.run_until_parked();
    frame(cx, &|_| {});
    frame(cx, &|window| assert!(window.find("diagram").visible(), "the Markdown's diagram as a picture"));
    let saved = task.update(cx, |t, cx| t.session(cx));
    let look_of = |name: &str| saved.tabs.iter().find(|tab| tab.path.as_deref() == Some(name)).and_then(|tab| tab.look.clone());
    assert_eq!((look_of("a.md").as_deref(), look_of("i.svg").as_deref()), (Some("preview"), Some("split")), "kept with the session");
    // Its keys work while the text is not shown: Ctrl+Shift+V goes on to the text.
    cx.update_window(handle.into(), |_, window, cx| {
        md.update(cx, |f, cx| f.pick_look(Look::Preview, window, cx));
        window.dispatch_action(Box::new(super::CycleLook), cx);
    })
    .unwrap();
    md.update(cx, |f, _| assert_eq!(f.preview.look, Look::Code));
    md.update(cx, |f, _| assert!(f.preview.drawn.is_none(), "nothing kept for the text alone"));
    let saved = task.update(cx, |t, cx| t.session(cx));
    assert!(saved.tabs.iter().any(|tab| tab.path.as_deref() == Some("a.md") && tab.look.is_none()));
    frame(cx, &|window| assert!(window.try_find("file-preview").is_none_or(|p| !p.visible())));

    // Markdown beside its text follows it as it scrolls: the line at its top, at the drawing's top.
    let long = open(cx, "long.md", Look::Split);
    frame(cx, &|_| {});
    cx.update_window(handle.into(), |_, window, cx| {
        window.scroll("file-editor", gpui_kit::ScrollDelta::Lines(point(0., -60.)), cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    frame(cx, &|_| {});
    let (top, block) = long.update(cx, |f, cx| {
        let top = f.preview.followed.expect("followed");
        let (state, _) = f.preview.markdown.clone().expect("Markdown's view");
        (top, state.read(cx).list_state().logical_scroll_top().item_ix)
    });
    // Four lines a part, two blocks a part (its heading, its text).
    assert!(top > 20, "the text scrolled: {top}");
    assert!(block.abs_diff(top / 2) <= 1, "the drawing at the text's line {top}: block {block}");

    // And the other way: the drawing scrolled by hand, the text follows it.
    cx.update_window(handle.into(), |_, window, cx| {
        window.scroll("file-preview", gpui_kit::ScrollDelta::Lines(point(0., -40.)), cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    frame(cx, &|_| {});
    let (block, line) = long.update(cx, |f, cx| {
        let (state, _) = f.preview.markdown.clone().expect("Markdown's view");
        let editor = f.editor.read(cx);
        let line = (-editor.scroll_offset().y / editor.line_height().unwrap()).round() as usize;
        (state.read(cx).list_state().logical_scroll_top().item_ix, line)
    });
    assert!(block > top / 2 + 3, "the drawing scrolled on: block {block}");
    assert!(line.abs_diff(block * 2) <= 2, "the text at the drawing's block {block}: line {line}");

    // By its scrollbar, which sends no wheel: the text follows too.
    long.update(cx, |f, cx| {
        let (state, _) = f.preview.markdown.clone().expect("Markdown's view");
        state.read(cx).list_state().scroll_to(gpui_kit::ListOffset { item_ix: 10, offset_in_item: px(0.) });
        cx.notify();
    });
    for _ in 0..3 {
        frame(cx, &|_| {});
        cx.run_until_parked();
    }
    let line = long.update(cx, |f, cx| {
        let editor = f.editor.read(cx);
        (-editor.scroll_offset().y / editor.line_height().unwrap()).round() as usize
    });
    assert!(line.abs_diff(20) <= 2, "the text at the drawing's block 10: line {line}");

    // The look chosen is what the next file of the kind opens in, and is not what a restored tab has.
    std::fs::write(repo.join("next.md"), "# next\n").unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        long.update(cx, |f, cx| f.pick_look(Look::Split, window, cx));
        long.update(cx, |f, cx| f.pick_look(Look::Preview, window, cx));
        task.update(cx, |t, cx| t.open_file(repo.join("next.md"), 0, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    let next = task.update(cx, |t, cx| t.tabs.iter().find_map(|tab| match &tab.kind {
        TabKind::File(f) if f.read(cx).path.ends_with("next.md") => Some(f.read(cx).preview.look),
        _ => None,
    }));
    assert_eq!(next, Some(Look::Preview));
    crate::state::set_settings(crate::state::Settings { file_looks: Default::default(), ..crate::state::settings() });

    task.update(cx, |t, cx| t.shut_down(cx));
    cx.update_window(handle.into(), |_, window, _| window.remove_window()).ok();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A commit box holding its ticket's key alone is empty: Amend fills it
/// with the last message, Commit asks for one, the key comes back after.
#[gpui_kit::test]
#[ignore]
fn an_open_file_s_task_commits_with_its_key(cx: &mut TestAppContext) {
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    cx.executor().allow_parking();
    let dir = std::env::temp_dir().join(format!("ideae-commit-key-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("repo")).unwrap();
    let script = "cd repo; git init -q -b main; git config user.email t@t; git config user.name t; echo a > f; git add .; git commit -qm 'DEV-1 First' -m 'Its body'; echo b >> f";
    assert!(std::process::Command::new("sh").arg("-ec").arg(script).current_dir(&dir).status().unwrap().success());
    let repo = dir.join("repo").canonicalize().unwrap();
    // SAFETY: set before anything of the app reads them.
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
    });
    let (handle, workspace) = crate::testing::open_window(cx, |cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1300.), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(Vec::new(), Some(None), None, window, cx)))
    });
    cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| w.open_main(0, window, cx))).unwrap();
    cx.run_until_parked();
    let task: Entity<TaskView> = workspace.update(cx, |w, _| w.active_view().expect("the main checkout in view"));
    let typed = |cx: &mut TestAppContext| task.update(cx, |t, cx| t.commit_input.read(cx).value().to_string());
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.set_commit_key(Some("DEV-1".into()), window, cx))).unwrap();
    assert_eq!(typed(cx), "DEV-1 ");
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.commit(window, cx))).unwrap();
    assert_eq!(task.update(cx, |t, _| t.job.action.clone()), Some((false, "Write a commit message first".into())), "the key alone is no message");
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.toggle_amend(window, cx))).unwrap();
    cx.run_until_parked();
    assert_eq!(typed(cx).trim(), "DEV-1 First\n\nIts body", "Amend: the last message, not the key");
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.toggle_amend(window, cx))).unwrap();
    assert_eq!(typed(cx), "DEV-1 ", "Amend off: the key again");
    cx.update_window(handle.into(), |_, window, _| window.remove_window()).unwrap();
    cx.run_until_parked();
    let _ = std::fs::remove_dir_all(&dir);
}
