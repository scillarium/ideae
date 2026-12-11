//! A list over the window to type into and choose from: the palette, Search
//! everywhere, the finder.

use std::{cell::Cell, rc::Rc};

use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _,
    command::{Command, CommandState},
    dialog::DialogContent,
    h_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};

/// Opens it `width` wide, without × or padding; its input takes the keyboard
/// once it is drawn. `content` fills it at each draw.
pub fn open(
    command: Entity<CommandState>,
    width: f32,
    window: &mut Window,
    cx: &mut App,
    content: impl Fn(DialogContent, &Entity<CommandState>, &mut Window, &mut App) -> DialogContent + 'static,
) {
    let focused = Rc::new(Cell::new(false));
    let content = Rc::new(content);
    window.open_dialog(cx, move |dialog, _, _| {
        let (command, focused, content) = (command.clone(), focused.clone(), content.clone());
        dialog.close_button(false).p_0().w(px(width)).content(move |inner, window, cx| {
            if !focused.replace(true) {
                let command = command.clone();
                window.defer(cx, move |window, cx| command.read(cx).focus_handle(cx).focus(window, cx));
            }
            content(inner, &command, window, cx)
        })
    });
}

/// Its list, filtered by its owner, and as tall as what it holds up to `most`.
pub fn list(command: &Entity<CommandState>, placeholder: impl Into<SharedString>, most: f32) -> Command {
    Command::new(command).bordered(false).filterable(false).placeholder(placeholder).max_h(px(most))
}

/// The row of kinds over the list.
pub fn kinds(cx: &App) -> Div {
    h_flex().gap_1().px_2().py_1p5().border_b_1().border_color(cx.theme().border)
}

/// A kind in that row, the one shown or one to click.
pub fn kind(id: impl Into<ElementId>, label: impl Into<SharedString>, current: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    div()
        .id(id)
        .px_2()
        .py_0p5()
        .rounded_md()
        .text_sm()
        .when(current, |d| d.bg(theme.accent).text_color(theme.foreground))
        .when(!current, |d| {
            let fg = theme.foreground;
            d.text_color(theme.muted_foreground).cursor_pointer().hover(move |d| d.text_color(fg))
        })
        .child(label.into())
}
