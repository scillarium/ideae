/// Chats are tasks of a project the window never shows as one: not in
/// the Spaces dialog, Settings' layers, the project in hand, a project's
/// commands; a chat of All is seen there alone, dragged onto a space it
/// is of that space. Its git is out of sight, its agent's git stops at
/// its folder, its automation never runs.
#[gpui_kit::test]
fn a_chat_is_no_project_and_is_dragged_into_a_space(cx: &mut gpui_kit::TestAppContext) {
    use crate::state::{ProjectState, State, TaskState};
    use crate::workspace::Workspace;
    use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
    use gpui_kit::{AppContext as _, Bounds, MouseButton, Point, WindowBounds, WindowOptions, px, size};
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("ideae-chats-ui-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // SAFETY: set before anything of the app reads them, one window at a time.
    unsafe {
        std::env::set_var("IDEAE_STATE", dir.join("state.json"));
        std::env::set_var("IDEAE_NO_DAEMON", "1");
    }
    let (repo, chats) = (dir.join("repo"), dir.join("chats"));
    let worktrees = crate::git::task_worktrees(&chats);
    let (loose, sorted) = (worktrees.join("chat-1"), worktrees.join("chat-2"));
    let chat = |path: &std::path::Path, title: &str, space: Option<&str>| TaskState { record: crate::state::TaskRecord { path: path.to_path_buf(), branch: path.file_name().unwrap().to_string_lossy().into(), title: title.into(), chat_space: space.map(str::to_string), ..Default::default() }, ..Default::default() };
    let saved = State {
        spaces: vec![crate::workspace::spaces::Space { id: "w".into(), name: "Work".into(), ..Default::default() }],
        projects: vec![
            ProjectState { path: chats.clone(), tasks: vec![chat(&loose, "Loose chat", None), chat(&sorted, "Work chat", Some("w"))], ..Default::default() },
            ProjectState { path: repo.clone(), tasks: vec![TaskState { record: crate::state::TaskRecord { path: repo.clone(), branch: "main".into(), main: true, ..Default::default() }, ..Default::default() }], ..Default::default() },
        ],
        ..Default::default()
    };
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(dir.join("state.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
        crate::theme::init(cx);
    });
    let (handle, workspace) = cx.update(|cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1000.), px(700.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(Vec::new(), Some(None), None, window, cx))).expect("a test window")
    });
    let row = |path: &std::path::Path| gpui_kit::SharedString::from(format!("task-{}", path.display()));
    workspace.update(cx, |w, cx| {
        let ci = w.chats_project().expect("the chats' project");
        assert_eq!(w.projects[ci].name, "No project");
        assert!(!w.in_space(ci) && w.first_project().is_some_and(|pi| !w.projects[pi].chats), "never the project a new task goes to");
        assert!(w.is_chat(&loose) && !w.is_chat(&repo));
        // Settings: kept in its place, not offered.
        let drafts = w.layer_drafts();
        assert_eq!(drafts.projects.iter().map(|p| p.chats).collect::<Vec<_>>(), [true, false]);
        // Its commands: no branch, variants or comparing.
        let hand = crate::commands::InHand { chat: true, ..crate::commands::InHand::basic(&w.projects[ci].tasks[0]) };
        use crate::commands::TaskCommand as T;
        assert!(hand.allows(T::Archive) && hand.allows(T::Rename));
        assert!(!hand.allows(T::AnotherVariant) && !hand.allows(T::CopyBranchName) && !hand.allows(T::CompareWithBranch));
        // Shown in hand, a chat is no project in hand.
        w.active = Some(loose.clone());
        assert_eq!((w.active_project(), w.project_in_hand()), (None, None));
        w.active = None;
        cx.notify();
    });
    // Its agent's and terminals' git stops at the chats' folder; another task's is not told.
    assert_eq!(super::ceiling_env(&loose), Some(("GIT_CEILING_DIRECTORIES".to_string(), worktrees.display().to_string())));
    assert_eq!(super::ceiling_env(&repo.join("t")), None);
    assert!(super::holds(&chats) && super::holds(&loose.join("notes")) && !super::holds(&repo));
    assert_eq!(workspace.update(cx, |w, _| w.add_project(&chats)), None, "the chats' folder is not added as a project");
    // All: both chats, in the block above the projects.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("chats-header").is_some());
        assert!(window.try_find(row(&loose)).is_some() && window.try_find(row(&sorted)).is_some());
        assert!(window.try_find("chat-spaces").is_none(), "the spaces to drop on only while a chat is dragged");
    })
    .unwrap();
    // The Spaces dialog sorts the projects, not the chats.
    cx.update_window(handle.into(), |_, window, cx| {
        workspace.update(cx, |w, cx| w.spaces_dialog(window, cx));
        window.render_frame(cx);
        let ci = workspace.read(cx).chats_project().unwrap();
        assert!(window.try_find(gpui_kit::SharedString::from(format!("sort-{}-all", 1 - ci))).is_some());
        assert!(window.try_find(gpui_kit::SharedString::from(format!("sort-{ci}-all"))).is_none(), "no row for the chats");
        gpui_kit::component::WindowExt::close_all_dialogs(window, cx);
    })
    .unwrap();
    // The loose chat dragged onto Work: of that space then.
    cx.update_window(handle.into(), |_, window, cx| {
        let at = window.find(row(&loose)).bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_move(at + Point { x: px(4.), y: px(20.) }, Some(MouseButton::Left), cx);
        let chip = window.find("chat-space-w").bounds().center();
        window.pointer_move(chip, Some(MouseButton::Left), cx);
        window.pointer_up(chip, MouseButton::Left, cx);
        window.render_frame(cx);
        assert!(window.try_find("chat-spaces").is_none(), "gone with the drag");
    })
    .unwrap();
    workspace.update(cx, |w, _| {
        let (pi, ti) = w.find(&loose).unwrap();
        assert_eq!(w.projects[pi].tasks[ti].chat_space.as_deref(), Some("w"));
    });
    // In Work: both of its chats; the block goes with none to show.
    cx.update_window(handle.into(), |_, window, cx| {
        workspace.update(cx, |w, cx| w.switch_space(Some("w".into()), window, cx));
        window.render_frame(cx);
        assert!(window.try_find(row(&loose)).is_some() && window.try_find(row(&sorted)).is_some());
        workspace.update(cx, |w, cx| {
            for t in w.projects.iter_mut().flat_map(|p| &mut p.tasks) {
                t.chat_space = None;
            }
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("chats-header").is_none(), "no chat of this space: no block");
    })
    .unwrap();
    cx.quit();
    let _ = std::fs::remove_dir_all(&dir);
}
