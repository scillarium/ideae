//! This machine: kept awake while agents work, its battery, power saving, the load readout.

use super::*;

impl Workspace {
    /// The load readout is in the title bar: chosen, and not while saving
    /// power (its numbers are not read then) nor presenting with readouts hidden.
    pub fn load_shown(&self, settings: &state::Settings) -> bool {
        settings.show_load
            && !(self.is_presenting() && settings.present_hide_readouts)
            && !crate::lsp::POWER_SAVING.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The readout samples only while it is seen in a window in use.
    pub fn sync_sysmon(&self, settings: &state::Settings, window: &Window, cx: &mut App) {
        let (seen, active) = (self.load_shown(settings), window.is_window_active());
        self.sysmon.update(cx, |m, _| m.show(seen, active));
    }

    /// The system kept from sleeping while a task works, as the settings say.
    pub(super) fn keep_awake(&mut self, cx: &mut Context<Self>) {
        let (on, battery) = state::with_settings(|s| (s.keep_awake, s.keep_awake_on_battery));
        // Agents of this machine: another's keeps itself up (its daemon), this one need not.
        let working = on && self.projects.iter().flat_map(|p| &p.tasks).any(|t| !crate::hosts::is_remote(&t.path) && t.live.view.as_ref().is_some_and(|v| v.read(cx).at_work()));
        self.power.awake.want(working, !battery);
    }

    /// The battery low and in use, and power not saved: said once as it
    /// runs down, with the way to save. Read off the UI thread.
    pub(super) fn look_at_battery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !state::with_settings(|s| s.battery_hint) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let read = cx.background_spawn(async { crate::battery::read() }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let (tell, told) = crate::battery::tell(read, this.power.battery_told);
                this.power.battery_told = told;
                if !tell || crate::lsp::POWER_SAVING.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                let full = read.map_or(0, |(full, _)| full);
                let this = cx.weak_entity();
                let note = Notification::info(format!("The battery is at {full}%. Power save mode stops the language servers, the background fetch, the pull request status and the load readout; File → Power Save Mode, or the battery in the title bar."))
                    .title("Save power?")
                    .autohide(false)
                    .action(move |_, _, cx| {
                        let (this, me) = (this.clone(), cx.entity().downgrade());
                        gpui_kit::component::button::Button::new("battery-save").xsmall().outline().label("Turn it on").on_click(move |_, window, cx| {
                            let _ = this.update(cx, |this, cx| {
                                if !crate::lsp::POWER_SAVING.load(std::sync::atomic::Ordering::Relaxed) {
                                    this.toggle_power_saving(cx);
                                }
                            });
                            let _ = me.update(cx, |note, cx| note.dismiss(window, cx));
                        })
                    });
                window.push_notification(note, cx);
            });
        })
        .detach();
    }

    /// Power saving: stops every language server and starts none until
    /// turned off, when the open files get theirs again.
    pub fn toggle_power_saving(&mut self, cx: &mut Context<Self>) {
        let on = !crate::lsp::POWER_SAVING.load(std::sync::atomic::Ordering::Relaxed);
        crate::lsp::POWER_SAVING.store(on, std::sync::atomic::Ordering::Relaxed);
        for view in self.views() {
            view.update(cx, |t, cx| t.set_language_servers(!on, cx));
        }
        crate::predict::power_saving(on, cx);
        cx.notify();
    }
}

/// The machine kept up while agents work, and whether a low battery was told.
#[derive(Default)]
pub(super) struct Power {
    /// Told that the battery runs low, this time it runs down.
    pub(super) battery_told: bool,
    pub(super) awake: crate::awake::Awake,
}
