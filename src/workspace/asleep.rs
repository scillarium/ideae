//! Language servers of tasks out of view put to sleep, lost ones started again.

use super::*;

impl Workspace {
    /// Language servers of tasks out of view this long go to sleep;
    /// IDEAE_LSP_IDLE_SECS shortens it for tests.
    fn lsp_idle() -> std::time::Duration {
        let secs = std::env::var("IDEAE_LSP_IDLE_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(u64::from(state::settings().lsp_idle_minutes.max(1)) * 60);
        std::time::Duration::from_secs(secs)
    }

    /// Chat agents of tasks out of view this long stop; IDEAE_AGENT_IDLE_SECS
    /// shortens it for tests. Zero: they run on.
    fn agent_idle() -> std::time::Duration {
        let secs = std::env::var("IDEAE_AGENT_IDLE_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(u64::from(state::settings().agent_idle_minutes) * 60);
        std::time::Duration::from_secs(secs)
    }

    /// A server that ended by itself starts again, as the files that had it ask.
    pub(super) fn restart_lost_language_servers(&mut self, cx: &mut Context<Self>) {
        for view in self.views() {
            if view.read(cx).lost_a_language_server() {
                view.update(cx, |t, cx| t.restart_lost_language_servers(cx));
            }
        }
    }

    pub(super) fn sleep_idle_language_servers(&mut self, cx: &mut Context<Self>) {
        for view in self.views() {
            view.update(cx, |t, cx| t.drop_unused_language_servers(Self::lsp_idle(), cx));
        }
        // The window left as long: the task in view sleeps too, a rust-analyzer
        // holds gigabytes for nobody. Not while its agent works: it may ask them of problems.
        if self.window_left.is_some_and(|left| left.elapsed() >= Self::lsp_idle())
            && let Some(view) = self.active_view()
            && !view.read(cx).agent_busy()
            && !view.read(cx).question_busy()
            && !view.read(cx).asked_of_lately(Self::lsp_idle())
            && view.read(cx).has_language_servers()
        {
            view.update(cx, |t, cx| t.put_language_servers_to_sleep(cx));
        }
        for p in &self.projects {
            for t in &p.tasks {
                let (Some(view), Some(left)) = (&t.live.view, t.live.left_view) else { continue };
                if self.active.as_deref() != Some(t.path.as_path()) && left.elapsed() >= Self::lsp_idle() {
                    if view.read(cx).has_language_servers() && !view.read(cx).asked_of_lately(Self::lsp_idle()) {
                        view.update(cx, |t, cx| t.put_language_servers_to_sleep(cx));
                    }
                    // Its browser too, unless its agent may be driving a page right now.
                    if !view.read(cx).agent_busy() && !view.read(cx).question_busy() {
                        view.update(cx, |t, cx| t.put_pages_to_sleep(cx));
                    }
                }
                let agent_idle = Self::agent_idle();
                if !agent_idle.is_zero() && self.active.as_deref() != Some(t.path.as_path()) && left.elapsed() >= agent_idle {
                    view.update(cx, |t, cx| t.put_agent_to_sleep(cx));
                }
            }
        }
    }
}
