use gpui_kit::{Menu, MenuItem};

use super::Shown;
use crate::commands::InHand;
use crate::task::{FrontTab, GitCommand};

fn names(menu: &Menu, out: &mut Vec<String>) {
    for item in &menu.items {
        match item {
            MenuItem::Action { name, action, .. } => {
                assert!(action.as_any().downcast_ref::<gpui_kit::NoAction>().is_none(), "{name} does nothing");
                out.push(name.to_string());
            }
            MenuItem::Submenu(sub) => names(sub, out),
            _ => {}
        }
    }
}

fn of(menus: &[Menu], menu: &str) -> Vec<(String, bool)> {
    let menu = menus.iter().find(|m| m.name.as_ref() == menu).unwrap();
    menu.items
        .iter()
        .filter_map(|item| match item {
            MenuItem::Action { name, disabled, .. } => Some((name.to_string(), !disabled)),
            _ => None,
        })
        .collect()
}

fn live(menus: &[Menu], menu: &str, item: &str) -> bool {
    of(menus, menu).into_iter().find(|(name, _)| name == item).unwrap_or_else(|| panic!("no {item} in {menu}")).1
}

/// A binary run as it was downloaded is in no list of applications:
/// Window has the way to add it, and where there is a dash, to pin it.
/// Power Save Mode is the app's, in File.
#[test]
fn the_app_is_added_to_the_applications_and_pinned_from_window() {
    let window = |listed: Option<bool>, pinned: Option<bool>| -> Vec<String> {
        let menus = super::menus(Shown { listed, pinned, ..Default::default() });
        of(&menus, "Window").into_iter().map(|(name, _)| name).filter(|name| name.contains("Applications") || name.contains("Dash")).collect()
    };
    if cfg!(target_os = "macos") {
        assert!(window(Some(false), Some(false)).is_empty(), "the .app in Applications is all it takes");
    } else {
        assert_eq!(window(Some(false), None), ["Add to Applications"], "no dash: listed, and no more to offer");
        assert_eq!(window(Some(false), Some(false)), ["Add to Applications", "Pin to Dash"]);
        assert_eq!(window(Some(true), Some(true)), ["Unpin from Dash"]);
        assert!(window(Some(true), None).is_empty() && window(None, None).is_empty());
    }
    let menus = super::menus(Shown::default());
    assert!(of(&menus, "File").iter().any(|(name, _)| name == "Power Save Mode") && !of(&menus, "View").iter().any(|(name, _)| name == "Power Save Mode"));
}

/// Every item has an action, and no menu says the same thing twice.
#[test]
fn the_menus_are_made() {
    let menus = super::menus(Shown { projects: true, project: true, task: Some(InHand { main: false, remote: false, side: false, chat: false, ready: true, grouped: true, starred: false, review: false, open: true, agent: true, agent_ended: true, closable: true, file: true, back: true, forward: true, reopen: true, servers: false, services: true, services_running: true, services_waiting: true, git: [true; 9], front: Some(FrontTab::Agent), panels: [false; 8] }), spaces: vec![("w".into(), "Work".into())], ..Default::default() });
    let titles: Vec<_> = menus.iter().map(|m| m.name.as_ref()).collect();
    // Linux and Windows have no menu named after the app: its items are in File and Help.
    assert_eq!(titles[usize::from(cfg!(target_os = "macos"))..], ["File", "Edit", "View", "Navigate", "Task", "Git", "Window", "Help"]);
    for id in super::REACHED {
        assert!(crate::keymap::find(id).is_some(), "no shortcut {id}");
    }
    // An item is told its state by its action: no two may share one.
    let mut actions: Vec<Box<dyn gpui_kit::Action>> = Vec::new();
    fn all(items: &[MenuItem], out: &mut Vec<Box<dyn gpui_kit::Action>>) {
        for item in items {
            match item {
                MenuItem::Action { name, action, .. } => {
                    assert!(!out.iter().any(|a| a.partial_eq(action.as_ref())), "{name} has another item's action");
                    out.push(action.boxed_clone());
                }
                MenuItem::Submenu(sub) => all(&sub.items, out),
                _ => {}
            }
        }
    }
    for menu in &menus {
        all(&menu.items, &mut actions);
    }
    for menu in &menus {
        let mut seen = Vec::new();
        names(menu, &mut seen);
        let mut once = seen.clone();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), seen.len(), "{} says something twice", menu.name);
    }
}

/// A grey shortcut item keeps its action, and so its keys.
#[test]
fn a_grey_item_keeps_its_keys() {
    let MenuItem::Action { action, disabled, .. } = super::off(super::key("Save", "save")) else { panic!() };
    assert!(disabled && action.partial_eq(crate::keymap::find("save").unwrap().action().as_ref()));
}

/// The task's items are grey where the task does not allow them, and say what they would do.
#[test]
fn the_task_s_items_follow_the_task() {
    let none = super::menus(Shown::default());
    assert!(!live(&none, "Task", "Rename Task…") && !live(&none, "Git", "Commit…") && !live(&none, "Task", "Star Task"));
    assert!(!live(&none, "File", "Archive Merged Tasks…") && !live(&none, "File", "New Task…") && !live(&none, "View", "Agent Tab"));

    let task = InHand { main: false, remote: false, side: false, chat: false, ready: true, grouped: false, starred: true, review: false, open: true, agent: true, agent_ended: false, closable: true, file: false, back: false, forward: false, reopen: false, servers: false, services: true, services_running: false, services_waiting: true, git: [true; 9], front: Some(FrontTab::Agent), panels: [false; 8] };
    let one = super::menus(Shown { task: Some(task), projects: true, project: true, ..Default::default() });
    assert!(live(&one, "File", "New Task…") && live(&one, "View", "Agent Tab") && live(&one, "Task", "Unstar Task") && live(&one, "Task", "Archive Task") && live(&one, "Git", "Pull"));
    assert!(!live(&one, "Task", "Stop All in Run Panel"));

    // What git has nothing to do for, and what a task at work does not allow.
    let mut git = [false; 9];
    git[GitCommand::ALL.iter().position(|w| *w == GitCommand::Fetch).unwrap()] = true;
    let idle = super::menus(Shown { task: Some(InHand { git, ready: false, ..task }), ..Default::default() });
    assert!(live(&idle, "Git", "Fetch") && !live(&idle, "Git", "Commit…") && !live(&idle, "Task", "Archive Task"));

    // Under a dialog only Edit's, the window's and the app's own but Quit do something.
    let dialog = super::menus(Shown { dialog: true, edit: true, task: Some(task), projects: true, ..Default::default() });
    assert!(!live(&dialog, "File", "New Task…") && !live(&dialog, "Git", "Pull") && !live(&dialog, "Task", "Unstar Task") && !live(&dialog, "View", "Agent Tab"));
    assert!(live(&dialog, "Edit", "Copy") && live(&dialog, "Window", "Minimize"));
    // The question to quit is a dialog too: a second Cmd+Q asks nothing again.
    if cfg!(target_os = "macos") {
        assert!(!live(&dialog, crate::state::APP_ID, &format!("Quit {}", crate::state::APP_ID)));
    } else {
        assert!(!live(&dialog, "File", "Exit") && live(&dialog, "File", "Restart"));
    }

    let main = super::menus(Shown { task: Some(InHand { main: true, starred: false, ..task }), ..Default::default() });
    assert!(live(&main, "Task", "Star Task") && live(&main, "Task", "Pause Task"));
    assert!(live(&main, "Task", "Rename Task…") && !live(&main, "Task", "Archive Task"), "the main thread is named too, never archived");

    // A worktree an agent made for itself is removed, not archived, and has no variants.
    let side = super::menus(Shown { task: Some(InHand { side: true, ..task }), ..Default::default() });
    assert!(live(&side, "Task", "Remove Agent's Worktree") && !live(&side, "Task", "Archive Task") && !live(&one, "Task", "Remove Agent's Worktree"));

    let closed = super::menus(Shown { task: Some(InHand { open: false, ..task }), ..Default::default() });
    assert!(!live(&closed, "Task", "Restart Agent") && !live(&closed, "Git", "Push") && live(&closed, "Task", "Archive Task") && !live(&closed, "Task", "Pause Task"));

    let presenting = super::menus(Shown { presenting: true, ..Default::default() });
    assert!(live(&presenting, "View", "End Presentation") && !live(&presenting, "File", "Add Project…"));
}
