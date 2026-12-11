use super::{Pane, TabItem, TabKind, closable, closed_in_bulk, goes_home};
use gpui_kit::TestAppContext;

/// Changes and History close one by one in both styles; Close others, to the right and all leave them where
/// they are drawn apart, first in the left pane (Air), as their place in the list is not where they are seen;
/// moved to another pane, closed there they go back (Air), and close as other tabs in Classic.
#[gpui_kit::test]
fn the_task_s_views_close_one_by_one(cx: &mut TestAppContext) {
    // Its settings written back whole would undo another test's meanwhile.
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    let (changes, history) = (TabItem::new("Changes", TabKind::Changes), TabItem::new("History", TabKind::History));
    assert!(closable(&changes) && closable(&history));
    // The style and the rule at once: other tests change the settings meanwhile.
    let in_bulk = |style: &str, tab: &TabItem, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let mut settings = crate::state::settings();
            settings.style = style.into();
            crate::state::set_settings(settings);
            closed_in_bulk(tab, cx)
        })
    };
    assert!(in_bulk("", &changes, cx) && in_bulk("", &history, cx), "Classic, as before");
    assert!(!in_bulk("air", &changes, cx) && !in_bulk("air", &history, cx), "Air keeps them");
    let right = TabItem { pane: Pane { right: true, below: false }, ..TabItem::new("Changes", TabKind::Changes) };
    let home = |style: &str, tab: &TabItem, cx: &mut TestAppContext| {
        cx.update(|_| {
            let mut settings = crate::state::settings();
            settings.style = style.into();
            crate::state::set_settings(settings);
            goes_home(tab)
        })
    };
    assert!(home("air", &right, cx) && !home("air", &changes, cx), "Air: from the right pane back to the left one");
    assert!(!home("", &right, cx) && in_bulk("", &right, cx), "Classic: closed, as before");
}
