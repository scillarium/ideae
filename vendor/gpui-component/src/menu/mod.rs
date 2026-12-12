use gpui::App;

mod app_menu_bar;
mod context_menu;
mod dropdown_menu;
mod menu_item;
mod popup_menu;

pub use app_menu_bar::{AppMenuBar, MenuSource};
// ideae patch (context-menu-open): `any_open`.
pub use context_menu::{ContextMenu, ContextMenuExt, ContextMenuState, ShowContextMenu, any_open as context_menu_open};
pub(crate) use context_menu::{KeyboardTrigger, open_from_keyboard};
pub use dropdown_menu::DropdownMenu;
pub(crate) use menu_item::MenuItemElement;
pub use popup_menu::{PopupMenu, PopupMenuItem, on_action_chosen};

pub(crate) fn init(cx: &mut App) {
    app_menu_bar::init(cx);
    context_menu::init(cx);
    popup_menu::init(cx);
}
