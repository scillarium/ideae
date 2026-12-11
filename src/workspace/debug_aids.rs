//! Debug aids read from `IDEAE_*` variables at the start, for runs nobody types or clicks in (CLAUDE.md lists
//! them).

use super::*;

/// `IDEAE_NOTIFY="title\nbody"`: a notification at the start, for a run nobody can make one in.
pub(super) fn notify_at_start() {
    if let Ok(text) = std::env::var("IDEAE_NOTIFY") {
        let (title, body) = text.split_once('\n').unwrap_or((text.as_str(), ""));
        #[cfg(target_os = "macos")]
        eprintln!("notifications: bundle {:?}, as the app {}", crate::mac_notify::bundle(), crate::mac_notify::as_the_app());
        crate::desktop::notify_with(title, body, || eprintln!("notifications: clicked"));
    }
}

/// `IDEAE_KEYS="wait:8 ctrl-n g r e"` presses those keys in the window, a pause where one is asked.
pub(super) fn press_keys(window: &mut Window, cx: &mut Context<Workspace>) {
    if let Ok(keys) = std::env::var("IDEAE_KEYS") {
        // The parser keeps what it is given: once per run, it may.
        let keys: &'static str = keys.leak();
        cx.spawn_in(window, async move |_, cx| {
            for key in keys.split_whitespace() {
                let pause = key.strip_prefix("wait:").and_then(|secs| secs.parse::<f32>().ok());
                cx.background_executor().timer(std::time::Duration::from_secs_f32(pause.unwrap_or(0.08))).await;
                if let (None, Ok(mut stroke)) = (pause, Keystroke::parse(key)) {
                    // A key alone is also the character it types.
                    if key.chars().count() == 1 {
                        stroke.key_char = Some(key.to_string());
                    } else if key == "space" {
                        stroke.key_char = Some(" ".to_string());
                    }
                    let handled = cx.update(|window, cx| window.dispatch_keystroke(stroke, cx));
                    if std::env::var_os("IDEAE_DEBUG").is_some() {
                        eprintln!("key {key} -> {handled:?}");
                    }
                }
            }
        })
        .detach();
    }
}

impl Workspace {
    /// `IDEAE_OPEN`, `IDEAE_URL` in the task in view, `IDEAE_NEW_TASK`.
    pub(super) fn debug_aids(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.active_view() {
            view.update(cx, |t, cx| {
                // Debug aid for headless screenshots: IDEAE_OPEN=path:line.
                if let Ok(spec) = std::env::var("IDEAE_OPEN") {
                    let (path, line) = spec.rsplit_once(':').unwrap_or((spec.as_str(), "1"));
                    let line = line.parse::<u32>().unwrap_or(1).saturating_sub(1);
                    t.open_file_as(path.into(), line, 0, crate::task::OpenAs::Kept, window, cx);
                }
                // Debug aid for headless screenshots: IDEAE_URL opens a browser tab.
                if let Ok(url) = std::env::var("IDEAE_URL") {
                    t.open_browser(&url, window, cx);
                }
            });
        }
        // Debug aid for runs nobody clicks in: IDEAE_NEW_TASK="title\nprompt"
        // starts a task in the first project, in IDEAE_VARIANTS variants.
        // Several are parted by a line "---"; "project: title" puts one in
        // the project of that name.
        if let (Ok(tasks), false) = (std::env::var("IDEAE_NEW_TASK"), self.projects.is_empty()) {
            for task in tasks.split("\n---\n") {
                let (title, prompt) = task.split_once('\n').unwrap_or((task, ""));
                let (project, title) = match title.split_once(": ") {
                    Some((name, rest)) if let Some(pi) = self.projects.iter().position(|p| p.name == name.trim()) => (pi, rest),
                    _ => (0, title),
                };
                let variants = std::env::var("IDEAE_VARIANTS").ok().and_then(|n| n.parse::<usize>().ok()).unwrap_or(1).clamp(1, variants::MOST);
                // IDEAE_AGENTS="claude,codex": the agent of each, by profile id.
                let agents = std::env::var("IDEAE_AGENTS").map(|a| a.split(',').map(|id| id.trim().to_string()).collect()).unwrap_or_default();
                self.create_task(project, title.trim().to_string(), prompt.trim().to_string(), vec![String::new(); variants], agents, window, cx);
            }
        }
    }
}
