//! A newer release or new commits of the checkout: looked for, installed or built; a new build noticed.

use super::*;

impl Workspace {
    pub(super) fn check_build(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(exe) = self.build.check() else { return };
        cx.spawn_in(window, async move |this, cx| {
            let version = cx.background_spawn(async move { crate::build_watch::probe(exe) }).await;
            let _ = this.update(cx, |this, cx| {
                this.build.found(version);
                cx.notify();
            });
        })
        .detach();
    }

    /// A newer release, or new commits for the checkout this was built
    /// from. `asked`: from the menu, so the answer is told either way.
    pub fn check_update(&mut self, asked: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !asked && (!state::settings().check_updates || crate::lsp::POWER_SAVING.load(std::sync::atomic::Ordering::Relaxed)) {
            return;
        }
        let tell = move |window: &mut Window, cx: &mut App, said: String, error: bool| {
            if asked {
                let n = if error { Notification::error(said) } else { Notification::info(said) };
                window.push_notification(n.title("Updates"), cx);
            }
        };
        if crate::update::enabled() {
            cx.spawn_in(window, async move |this, cx| {
                let found = cx.background_spawn(crate::procs::on_thread(crate::update::newer)).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if found.is_none() {
                        tell(window, cx, format!("{} is the latest release.", crate::build_watch::version()), false);
                    }
                    this.updates.update = found;
                    cx.notify();
                });
            })
            .detach();
        } else if let Some(dir) = crate::update::source() {
            cx.spawn_in(window, async move |this, cx| {
                let found = cx.background_spawn(crate::procs::on_thread(move || crate::update::behind(&dir))).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    match &found {
                        Ok(None) => tell(window, cx, format!("This build has all of main ({}).", crate::build_watch::version()), false),
                        Ok(Some(b)) => tell(window, cx, format!("{} new commits on {}: ↓ in the title bar pulls and builds them.", b.commits, b.base), false),
                        Err(e) => tell(window, cx, e.clone(), true),
                    }
                    if let Ok(behind) = found {
                        this.updates.behind = behind;
                    }
                    cx.notify();
                });
            })
            .detach();
        } else {
            tell(
                window,
                cx,
                "This build updates neither from a release nor from a checkout: the folder it was built in is gone, or it is a debug build.".into(),
                false,
            );
        }
    }

    /// Pulls the new commits into the checkout and builds them over this
    /// binary: the new-build notice then offers the restart.
    pub fn rebuild_from_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = crate::update::source() else { return };
        if self.updates.rebuilding {
            return;
        }
        self.updates.rebuilding = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_spawn(crate::procs::on_thread(move || crate::update::rebuild(&dir))).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.updates.rebuilding = false;
                match result {
                    Ok(()) => {
                        this.updates.behind = None;
                        window.push_notification(Notification::info("Built. ↻ new build in the title bar restarts into it.").title("Update"), cx);
                    }
                    Err(e) => window.push_notification(Notification::error(e).title("Update"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Downloads the newer release over this binary and restarts into it.
    pub fn install_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(release) = self.updates.update.clone() else { return };
        if self.updates.updating {
            return;
        }
        self.updates.updating = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_spawn(crate::procs::on_thread(move || { crate::update::install(&release) })).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.updates.updating = false;
                match result {
                    Ok(_) => this.restart(window, cx),
                    Err(e) => window.push_notification(Notification::error(e).title("Update"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
