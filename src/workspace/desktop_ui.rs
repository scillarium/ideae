//! The app with the desktop: listed among its applications, pinned to its dash.

use super::*;

impl Workspace {
    /// A binary downloaded and run is in no list of applications, and
    /// cannot be found there or pinned: said once, with the way to add it.
    /// Not written by itself: files in the home folder are the user's to ask for.
    pub(super) fn tell_unlisted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A run on a scratch state is a test: the launcher is the user's own.
        if self.desk.listed || self.told_unlisted || cfg!(test) || std::env::var_os("IDEAE_STATE").is_some() {
            return;
        }
        self.told_unlisted = true;
        self.save_later(cx);
        let this = cx.weak_entity();
        let note = Notification::info("It is not in the list of applications yet: it cannot be found there or pinned. Window → Add to Applications does the same later.")
            .title("Add ideae to your applications?")
            .autohide(false)
            .action(move |_, _, cx| {
                let (this, me) = (this.clone(), cx.entity().downgrade());
                gpui_kit::component::button::Button::new("list-app").xsmall().outline().label("Add to Applications").on_click(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.list_app(window, cx));
                    let _ = me.update(cx, |note, cx| note.dismiss(window, cx));
                })
            });
        window.push_notification(note, cx);
    }

    /// Lists the app with the applications: a launcher entry and its icon,
    /// or a Start menu shortcut. Off the UI thread, and told how it went.
    pub fn list_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let (done, desk) = cx.background_spawn(async { (crate::desktop::install(), crate::desktop::standing()) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.desk = desk;
                let note = match done {
                    Ok(told) => Notification::info(told),
                    Err(why) => Notification::error(why),
                };
                window.push_notification(note.title("Add to Applications"), cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Pins the app to the GNOME dash, or takes it off; the entry is
    /// written first when there is none.
    pub fn toggle_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pinned = self.desk.pinned;
        cx.spawn_in(window, async move |this, cx| {
            let (done, desk) = cx
                .background_spawn(async move {
                    let done = if pinned { Ok(crate::desktop::unpin()) } else { crate::desktop::pin() };
                    (done, crate::desktop::standing())
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.desk = desk;
                if let Err(why) = done {
                    window.push_notification(Notification::error(why).title("Pin to dash"), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
