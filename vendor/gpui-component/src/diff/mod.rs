//! Readonly, virtualized patch display inspired by Diffs from Pierre.
//! Parse an externally supplied patch into [`DiffFile`]s, retain one
//! [`DiffState`] for all of them in the owner, and build [`Diff`] during rendering.
mod conflict;
mod decoration;
mod document;
mod parser;
#[cfg(test)]
mod parser_tests;
mod presentation;
mod selection;
mod state;

pub use conflict::{DiffConflict, DiffConflictResolution};
pub use decoration::{DiffDecoration, DiffGutterMarker, DiffSpanHighlight};
pub use document::{
    DiffFile, DiffFileStatus, DiffLinePosition, DiffLineRange, DiffSide, DiffTextPosition,
};
pub use parser::{DiffParseError, DiffParseOptions};
// ideae patch (diff-review)
pub use presentation::{DiffDeclaration, DiffInlineUnit, DiffStructureSource};
pub use state::{DiffEvent, DiffExpansionLines, DiffState, FileMark, MoreContext};

use std::{collections::HashMap, rc::Rc, sync::Arc};

use gpui::{
    AnyElement, App, Axis, ClickEvent, ClipboardItem, Context, Div, ElementId, Entity,
    Focusable as _, HighlightStyle, Hsla, InteractiveElement as _, IntoElement, KeyBinding,
    ListOffset, ListState, MouseButton, ParentElement as _, Pixels, RenderOnce, SharedString,
    Stateful, StatefulInteractiveElement as _, StyleRefinement, Styled, TextRun, Window, div, list,
    point, prelude::FluentBuilder as _, px,
};
use gpui_base::TestSupportExt as _;
use rust_i18n::t;

use crate::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Copy, SelectAll},
    scroll::{ScrollableMask, Scrollbar, ScrollbarMode},
    v_flex,
};
use actions::*;
use conflict::ConflictPart;
use decoration::{Decorations, GutterMarkers, SpanHighlights};
use presentation::FilePresentation;
use selection::{CodeText, SelectionLayer};
// ideae patch (diff-review)
use state::{DisplayRow, FileFrame, FoldExpansion, LayoutKey, SelectedLines};

// Private: bindings serve the focused code body only.
mod actions {
    gpui::actions!(
        diff,
        [
            ScrollUp,
            ScrollDown,
            ScrollLeft,
            ScrollRight,
            PageUp,
            PageDown,
            First,
            Last,
            ExtendUp,
            ExtendDown
        ]
    );
}

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", ScrollUp, Some("Diff")),
        KeyBinding::new("down", ScrollDown, Some("Diff")),
        KeyBinding::new("left", ScrollLeft, Some("Diff")),
        KeyBinding::new("right", ScrollRight, Some("Diff")),
        KeyBinding::new("pageup", PageUp, Some("Diff")),
        KeyBinding::new("pagedown", PageDown, Some("Diff")),
        KeyBinding::new("home", First, Some("Diff")),
        KeyBinding::new("end", Last, Some("Diff")),
        KeyBinding::new("shift-up", ExtendUp, Some("Diff")),
        KeyBinding::new("shift-down", ExtendDown, Some("Diff")),
        KeyBinding::new(
            if cx.platform_info().is_mac() {
                "cmd-c"
            } else {
                "ctrl-c"
            },
            Copy,
            Some("Diff"),
        ),
        KeyBinding::new(
            if cx.platform_info().is_mac() {
                "cmd-a"
            } else {
                "ctrl-a"
            },
            SelectAll,
            Some("Diff"),
        ),
    ]);
}

/// How a [`Diff`] presents the two sides of each file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiffMode {
    /// The original and modified source side by side.
    Split,
    /// One column, with deleted lines before added lines.
    #[default]
    Unified,
}

/// Which part of a row is emphasized while the pointer is over it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiffHoverHighlight {
    #[default]
    None,
    /// The whole line.
    Line,
    /// The line-number gutter.
    LineNumber,
    /// The line and its line number.
    Both,
}

/// How the start of each hunk is marked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiffHunkSeparator {
    /// The `@@` header, including the enclosing scope Git reports.
    #[default]
    Metadata,
    /// The count of lines the patch does not supply before the hunk.
    LineInfo,
    /// A thin divider.
    Simple,
}

/// How changed lines are marked beside the code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiffChangeIndicator {
    /// `+` and `−` signs.
    #[default]
    Signs,
    /// A colored bar.
    Bars,
    /// No marker.
    None,
}

/// Application-owned content attached to a source line or to a whole file.
///
/// The stable ID belongs to the annotation itself, while the target uses the
/// file path and, for a line, its side and one-based source line, independent
/// of folding.
#[derive(Clone)]
pub struct DiffAnnotation {
    id: ElementId,
    path: SharedString,
    position: Option<DiffLinePosition>,
}

impl DiffAnnotation {
    /// Attaches content beneath a source line.
    pub fn line(id: impl Into<ElementId>, position: DiffLinePosition) -> Self {
        Self {
            id: id.into(),
            path: position.path().clone(),
            position: Some(position),
        }
    }
    /// Attaches content beneath the header of the file at `path`.
    pub fn file(id: impl Into<ElementId>, path: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            path: path.into(),
            position: None,
        }
    }
    pub fn id(&self) -> &ElementId {
        &self.id
    }
    /// The [`DiffFile::path`] of the annotated file.
    pub fn path(&self) -> &SharedString {
        &self.path
    }
    /// The annotated line, or `None` for a file annotation.
    pub fn position(&self) -> Option<&DiffLinePosition> {
        self.position.as_ref()
    }
}

type FileRenderer = Rc<dyn Fn(&DiffFile, &mut Window, &mut App) -> AnyElement>;
type AnnotationRenderer = Rc<dyn Fn(&DiffAnnotation, &mut Window, &mut App) -> AnyElement>;
type MarkerRenderer = Rc<dyn Fn(&DiffGutterMarker, &mut Window, &mut App) -> AnyElement>;
type RangeHandler = Rc<dyn Fn(&DiffLineRange, &mut Window, &mut App)>;
type ClickHandler = Rc<dyn Fn(&DiffLinePosition, &ClickEvent, &mut Window, &mut App)>;
type HoverHandler = Rc<dyn Fn(Option<&DiffLinePosition>, &mut Window, &mut App)>;
type TextHoverHandler =
    Rc<dyn Fn(Option<&DiffTextPosition>, gpui::Modifiers, &mut Window, &mut App)>;
type TextClickHandler = Rc<dyn Fn(&DiffTextPosition, &ClickEvent, &mut Window, &mut App) -> bool>;
/// ideae patch: what a binary file shows in place of the notice, told whether
/// the diff is side by side; None keeps the notice. Asked of a text file too,
/// for what is shown under its header.
type BinaryRenderer = Rc<dyn Fn(&DiffFile, bool, &mut Window, &mut App) -> Option<AnyElement>>;
type StatusRenderer = Rc<dyn Fn(&DiffFile, &mut Window, &mut App) -> Option<SharedString>>;
type HunkRenderer = Rc<
    dyn Fn(&DiffFile, std::ops::Range<usize>, std::ops::Range<usize>, &mut Window, &mut App) -> Option<AnyElement>,
>;

#[derive(Default)]
struct HeaderSlots {
    content: Option<FileRenderer>,
    prefix: Option<FileRenderer>,
    title_suffix: Option<FileRenderer>,
    suffix: Option<FileRenderer>,
    // ideae patch: the word for how the file changed, and what goes at the
    // end of a hunk's metadata row.
    status: Option<StatusRenderer>,
    hunk_suffix: Option<HunkRenderer>,
}

#[derive(Default)]
struct Annotations {
    items: Vec<DiffAnnotation>,
    lines: HashMap<DiffLinePosition, Vec<usize>>,
    files: HashMap<SharedString, Vec<usize>>,
}

/// A themed readonly code-review surface in split or unified mode.
///
/// All files of the supplied state share one virtualized list, each introduced
/// by its header. The component owns its scrolling, so give it a bounded
/// height. Long lines scroll horizontally unless [`Diff::soft_wrap`] is set;
/// file headers and review annotations are explicit slots, and application
/// commands remain owned by the application.
#[derive(IntoElement)]
pub struct Diff {
    state: Entity<DiffState>,
    style: StyleRefinement,
    line_number: bool,
    syntax_highlight: bool,
    header_visible: bool,
    sticky_header: bool,
    hover_highlight: DiffHoverHighlight,
    hunk_separator: DiffHunkSeparator,
    change_indicator: DiffChangeIndicator,
    change_background: bool,
    // ideae patch (diff-review)
    change_tint: f32,
    change_colors: Option<(Hsla, Hsla)>,
    change_fills: Option<(Hsla, Hsla)>,
    soft_wrap: bool,
    horizontal_scrollbar_mode: Option<ScrollbarMode>,
    split_ratio: f32,
    header: HeaderSlots,
    annotations: Rc<Annotations>,
    annotation_content: Option<AnnotationRenderer>,
    decorations: Rc<Decorations>,
    span_highlights: Rc<SpanHighlights>,
    gutter_markers: Rc<GutterMarkers>,
    gutter_marker_content: Option<MarkerRenderer>,
    // ideae patch (diff-review)
    code_font_size: Option<Pixels>,
    binary_content: Option<BinaryRenderer>,
    on_add_annotation: Option<RangeHandler>,
    on_line_click: Option<ClickHandler>,
    on_line_hover: Option<HoverHandler>,
    on_text_hover: Option<TextHoverHandler>,
    on_text_click: Option<TextClickHandler>,
    text_cursor: Option<gpui::CursorStyle>,
}

fn file_renderer<F, E>(render: F) -> FileRenderer
where
    F: Fn(&DiffFile, &mut Window, &mut App) -> E + 'static,
    E: IntoElement,
{
    Rc::new(move |file, window, cx| render(file, window, cx).into_any_element())
}

impl Diff {
    pub fn new(state: &Entity<DiffState>) -> Self {
        Self {
            state: state.clone(),
            style: StyleRefinement::default(),
            line_number: true,
            syntax_highlight: true,
            header_visible: true,
            sticky_header: true,
            hover_highlight: DiffHoverHighlight::default(),
            hunk_separator: DiffHunkSeparator::default(),
            change_indicator: DiffChangeIndicator::default(),
            change_background: true,
            // ideae patch (diff-review)
            change_tint: 0.12,
            change_colors: None,
            change_fills: None,
            soft_wrap: false,
            horizontal_scrollbar_mode: None,
            split_ratio: 0.5,
            header: HeaderSlots::default(),
            annotations: Rc::default(),
            annotation_content: None,
            decorations: Rc::default(),
            span_highlights: Rc::default(),
            gutter_markers: Rc::default(),
            gutter_marker_content: None,
            code_font_size: None,
            binary_content: None,
            on_add_annotation: None,
            on_line_click: None,
            on_line_hover: None,
            on_text_hover: None,
            on_text_click: None,
            text_cursor: None,
        }
    }
    /// Shows the original and modified line-number lanes. Default is true.
    pub fn line_number(mut self, value: bool) -> Self {
        self.line_number = value;
        self
    }
    /// Emphasizes syntax once the state has prepared it. Default is true.
    pub fn syntax_highlight(mut self, value: bool) -> Self {
        self.syntax_highlight = value;
        self
    }
    /// Shows a header above each file. Default is true.
    pub fn header_visible(mut self, visible: bool) -> Self {
        self.header_visible = visible;
        self
    }
    /// Keeps the top file's header pinned over the list while its content
    /// scrolls; the next file's header pushes it out. Default is true.
    pub fn sticky_header(mut self, sticky: bool) -> Self {
        self.sticky_header = sticky;
        self
    }
    /// Emphasizes the line, its number, or both under the pointer. Default is none.
    pub fn hover_highlight(mut self, highlight: DiffHoverHighlight) -> Self {
        self.hover_highlight = highlight;
        self
    }
    /// Marks the start of each hunk. Default is [`DiffHunkSeparator::Metadata`].
    pub fn hunk_separator(mut self, separator: DiffHunkSeparator) -> Self {
        self.hunk_separator = separator;
        self
    }
    /// Marks changed lines beside the code. Default is [`DiffChangeIndicator::Signs`].
    pub fn change_indicator(mut self, indicator: DiffChangeIndicator) -> Self {
        self.change_indicator = indicator;
        self
    }
    /// Tints changed lines. Default is true. Inline changes stay emphasized.
    pub fn change_background(mut self, value: bool) -> Self {
        self.change_background = value;
        self
    }
    /// ideae patch: how strongly changed lines are tinted, as the opacity of
    /// their color; 0.12 by default.
    pub fn change_tint(mut self, opacity: f32) -> Self {
        self.change_tint = opacity;
        self
    }
    /// ideae patch: the colors of lines added and removed, for their bars,
    /// tint and changed words; the theme's success and danger by default.
    pub fn change_colors(mut self, added: Hsla, removed: Hsla) -> Self {
        self.change_colors = Some((added, removed));
        self
    }
    /// ideae patch: the colors the lines added and removed and their changed
    /// words are tinted in, where not those of their bars.
    pub fn change_fills(mut self, added: Hsla, removed: Hsla) -> Self {
        self.change_fills = Some((added, removed));
        self
    }
    /// Wraps long lines at the column width instead of scrolling horizontally.
    /// Default is false.
    pub fn soft_wrap(mut self, value: bool) -> Self {
        self.soft_wrap = value;
        self
    }
    /// ideae patch: draws code at this size instead of the theme's `mono_font_size`,
    /// scaled by the rem size as the theme's is.
    pub fn code_font_size(mut self, size: Pixels) -> Self {
        self.code_font_size = Some(size);
        self
    }

    /// When the horizontal scrollbar shows. Default follows the theme.
    pub fn horizontal_scrollbar_mode(mut self, mode: ScrollbarMode) -> Self {
        self.horizontal_scrollbar_mode = Some(mode);
        self
    }
    /// Gives the original column this share of the width in split mode,
    /// clamped to 0.1..=0.9. Default is 0.5. Without soft wrap, each column
    /// keeps its share and clips its long lines, and the code of both columns
    /// scrolls horizontally together.
    pub fn split_ratio(mut self, ratio: f32) -> Self {
        self.split_ratio = if ratio.is_finite() {
            ratio.clamp(0.1, 0.9)
        } else {
            0.5
        };
        self
    }
    /// Supplies annotations with stable identities and targets.
    ///
    /// Rows re-measure when annotations are added, removed or replaced, and
    /// whenever they are visible, so annotation content may change height freely.
    pub fn annotations(mut self, annotations: impl IntoIterator<Item = DiffAnnotation>) -> Self {
        let mut index = Annotations {
            items: annotations.into_iter().collect(),
            ..Annotations::default()
        };
        for (ix, annotation) in index.items.iter().enumerate() {
            match &annotation.position {
                Some(position) => index.lines.entry(position.clone()).or_default().push(ix),
                None => index
                    .files
                    .entry(annotation.path.clone())
                    .or_default()
                    .push(ix),
            }
        }
        self.annotations = Rc::new(index);
        self
    }
    /// Renders each supplied annotation. Application state and commands stay with the owner.
    pub fn render_annotation<F, E>(mut self, render: F) -> Self
    where
        F: Fn(&DiffAnnotation, &mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.annotation_content = Some(Rc::new(move |annotation, window, cx| {
            render(annotation, window, cx).into_any_element()
        }));
        self
    }
    /// Supplies line backgrounds that mark source ranges, such as diagnostics or
    /// references, without changing the selection.
    pub fn decorations(mut self, decorations: impl IntoIterator<Item = DiffDecoration>) -> Self {
        self.decorations = Rc::new(Decorations::new(decorations));
        self
    }
    /// Emphasizes character spans inside lines, such as search matches, over
    /// decorations and inline emphasis.
    pub fn span_highlights(
        mut self,
        highlights: impl IntoIterator<Item = DiffSpanHighlight>,
    ) -> Self {
        self.span_highlights = Rc::new(SpanHighlights::new(highlights));
        self
    }
    /// Supplies markers for the marker lane, shown once both markers and
    /// [`Self::render_gutter_marker`] are set.
    ///
    /// The lane holds one marker per line; when several target the same line,
    /// the first supplied is shown.
    pub fn gutter_markers(mut self, markers: impl IntoIterator<Item = DiffGutterMarker>) -> Self {
        self.gutter_markers = Rc::new(GutterMarkers::new(markers));
        self
    }
    /// Renders each gutter marker within a lane one row high and wide.
    ///
    /// Return a focusable control such as a small ghost button labeled with
    /// [`DiffGutterMarker::label`], so the marker works with the pointer and
    /// keyboard. Presses inside the lane do not start a selection.
    pub fn render_gutter_marker<F, E>(mut self, render: F) -> Self
    where
        F: Fn(&DiffGutterMarker, &mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.gutter_marker_content = Some(Rc::new(move |marker, window, cx| {
            render(marker, window, cx).into_any_element()
        }));
        self
    }
    /// Replaces the content of each file header, keeping its shell, separator
    /// and collapse control.
    pub fn render_header<F, E>(mut self, render: F) -> Self
    where
        F: Fn(&DiffFile, &mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.header.content = Some(file_renderer(render));
        self
    }
    /// Inserts content before the path in the default header.
    pub fn render_header_prefix<F, E>(mut self, render: F) -> Self
    where
        F: Fn(&DiffFile, &mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.header.prefix = Some(file_renderer(render));
        self
    }
    /// Inserts compact content immediately after the path in the default header.
    pub fn render_header_title_suffix<F, E>(mut self, render: F) -> Self
    where
        F: Fn(&DiffFile, &mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.header.title_suffix = Some(file_renderer(render));
        self
    }
    /// Inserts trailing content after the change statistics in the default header.
    /// ideae patch: what a binary file shows instead of saying it is binary
    /// (an image's two versions); told whether the diff is side by side.
    pub fn binary_content<F>(mut self, render: F) -> Self
    where
        F: Fn(&DiffFile, bool, &mut Window, &mut App) -> Option<AnyElement> + 'static,
    {
        self.binary_content = Some(Rc::new(render));
        self
    }
    pub fn render_header_suffix<F, E>(mut self, render: F) -> Self
    where
        F: Fn(&DiffFile, &mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.header.suffix = Some(file_renderer(render));
        self
    }
    /// ideae patch: names how a file changed in its default header in place
    /// of the word for its status (`None` keeps that word): the patch alone
    /// cannot tell a file git does not know from one added to the index.
    pub fn render_header_status<F>(mut self, render: F) -> Self
    where
        F: Fn(&DiffFile, &mut Window, &mut App) -> Option<SharedString> + 'static,
    {
        self.header.status = Some(Rc::new(render));
        self
    }
    /// ideae patch: content at the end of each hunk's metadata row, given the
    /// one-based lines the hunk covers on the original and modified sides
    /// (empty where it has none): actions on the hunk without a row of their own.
    pub fn render_hunk_suffix<F, E>(mut self, render: F) -> Self
    where
        F: Fn(&DiffFile, std::ops::Range<usize>, std::ops::Range<usize>, &mut Window, &mut App) -> Option<E>
            + 'static,
        E: IntoElement,
    {
        self.header.hunk_suffix = Some(Rc::new(move |file, original, modified, window, cx| {
            render(file, original, modified, window, cx).map(IntoElement::into_any_element)
        }));
        self
    }
    /// Compatibility alias for [`Self::render_annotation`].
    pub fn annotation_content<F, E>(self, render: F) -> Self
    where
        F: Fn(&DiffAnnotation, &mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.render_annotation(render)
    }

    /// Compatibility alias for [`Self::render_header`].
    pub fn header<F, E>(self, render: F) -> Self
    where
        F: Fn(&DiffFile, &mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.render_header(render)
    }

    /// Compatibility alias for [`Self::render_header_prefix`].
    pub fn header_prefix<F, E>(self, render: F) -> Self
    where
        F: Fn(&DiffFile, &mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.render_header_prefix(render)
    }

    /// Compatibility alias for [`Self::render_header_title_suffix`].
    pub fn header_title_suffix<F, E>(self, render: F) -> Self
    where
        F: Fn(&DiffFile, &mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.render_header_title_suffix(render)
    }

    /// Compatibility alias for [`Self::render_header_suffix`].
    pub fn header_suffix<F, E>(self, render: F) -> Self
    where
        F: Fn(&DiffFile, &mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.render_header_suffix(render)
    }

    /// Shows an add button beside the hovered line and at the end of the
    /// selected lines. The handler receives the selected range when the line
    /// is part of it, or that line alone.
    pub fn on_add_annotation<F>(mut self, handler: F) -> Self
    where
        F: Fn(&DiffLineRange, &mut Window, &mut App) + 'static,
    {
        self.on_add_annotation = Some(Rc::new(handler));
        self
    }
    /// Handles a click on a line's code, outside a text-selection drag.
    /// A click that [`Self::on_text_click`] claims does not reach this
    /// handler.
    pub fn on_line_click<F>(mut self, handler: F) -> Self
    where
        F: Fn(&DiffLinePosition, &ClickEvent, &mut Window, &mut App) + 'static,
    {
        self.on_line_click = Some(Rc::new(handler));
        self
    }
    /// Reports the line under the pointer, or `None` when the pointer leaves it.
    pub fn on_line_hover<F>(mut self, handler: F) -> Self
    where
        F: Fn(Option<&DiffLinePosition>, &mut Window, &mut App) + 'static,
    {
        self.on_line_hover = Some(Rc::new(handler));
        self
    }
    /// Reports the character under the pointer and the held modifiers, or
    /// `None` when the pointer is over no source text. Fires as the pointer
    /// moves and, while the diff has focus, when a modifier goes down or up
    /// with the pointer at rest - so a link can light up on the key alone.
    pub fn on_text_hover<F>(mut self, handler: F) -> Self
    where
        F: Fn(Option<&DiffTextPosition>, gpui::Modifiers, &mut Window, &mut App) + 'static,
    {
        self.on_text_hover = Some(Rc::new(handler));
        self
    }
    /// Handles a click on a character of source text, outside a
    /// text-selection drag. The text handler runs first and its return
    /// value decides who wins: true claims the click and
    /// [`Self::on_line_click`] is not called for it; false lets the click
    /// fall through to the line handler. A click that lands on no
    /// character goes to the line handler directly.
    pub fn on_text_click<F>(mut self, handler: F) -> Self
    where
        F: Fn(&DiffTextPosition, &ClickEvent, &mut Window, &mut App) -> bool + 'static,
    {
        self.on_text_click = Some(Rc::new(handler));
        self
    }
    /// The pointer shown over source text, such as a pointing hand while
    /// the hovered span is a link.
    pub fn text_cursor(mut self, cursor: gpui::CursorStyle) -> Self {
        self.text_cursor = Some(cursor);
        self
    }
}
impl Styled for Diff {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Diff {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self.state.clone();
        state.update(cx, |state, cx| render_diff(self, state, window, cx))
    }
}

fn render_diff(
    props: Diff,
    state: &mut DiffState,
    window: &mut Window,
    cx: &mut Context<DiffState>,
) -> AnyElement {
    state.set_window(window.window_handle().window_id());
    state.ensure_presentation(cx);
    let rem = window.rem_size();
    // ideae patch (diff-review): code_font_size
    let code_size = props.code_font_size.unwrap_or(cx.theme().mono_font_size);
    let font_size = rem * (f32::from(code_size) / 16.);
    let font_family = cx.theme().mono_font_family.clone();
    let row_height = font_size * 1.6;
    let digits = state
        .files()
        .iter()
        .map(|file| file.line_number_digits())
        .max()
        .unwrap_or(1);
    let gutter_width = if props.line_number {
        font_size * 0.7 * digits as f32 + rem
    } else {
        px(0.)
    };
    let mode = state.mode();
    let soft_wrap = props.soft_wrap;
    let horizontal_scrollbar_mode = props.horizontal_scrollbar_mode;
    let marker_lane = !props.gutter_markers.is_empty() && props.gutter_marker_content.is_some();
    let lane_width = if marker_lane { row_height } else { px(0.) };
    let layout = LayoutKey::new(
        rem,
        font_size,
        font_family.clone(),
        mode,
        props.line_number,
        marker_lane,
        soft_wrap,
        props.split_ratio,
    );
    if state.update_layout(layout, row_height) {
        // Wrapped rows take the viewport width instead of their longest line.
        let width = if soft_wrap {
            px(0.)
        } else {
            measure_code_width(
                state.files(),
                font_size,
                &font_family,
                gutter_width,
                lane_width,
                mode,
                window,
                cx,
            )
        };
        state.set_content_width(width);
    }
    state.sync_annotations(&props.annotations.items);
    let viewport_width = state.viewport().width;
    let (content_width, column_width, modified_width, split_offset) = if mode == DiffMode::Split {
        let original = viewport_width * props.split_ratio;
        let modified = viewport_width * (1. - props.split_ratio);
        let overflow = (state.content_width() / 2. - original.min(modified)).max(px(0.));
        let offset = (!soft_wrap).then(|| {
            (-state.horizontal_scroll().offset().x)
                .max(px(0.))
                .min(overflow)
        });
        (original + modified + overflow, original, modified, offset)
    } else {
        let width = state.content_width().max(viewport_width);
        (width, width, width, None)
    };
    let code = Rc::new(CodePresentation {
        files: state.files().to_vec(),
        presentations: state.presentations().to_vec(),
        mode,
        content_width,
        column_width,
        // ideae patch (diff-review)
        viewport_width: state.viewport().width,
        modified_width,
        split_offset,
        font_size,
        row_height,
        gutter_width,
        rem,
        expansion_lines: state.expansion_lines_in(cx),
        more_context: state.more_context(),
        line_number: props.line_number,
        syntax_highlight: props.syntax_highlight,
        header_visible: props.header_visible,
        hover_highlight: props.hover_highlight,
        hunk_separator: props.hunk_separator,
        change_indicator: props.change_indicator,
        change_background: props.change_background,
        change_tint: props.change_tint,
        change_colors: props.change_colors,
        change_fills: props.change_fills,
        soft_wrap,
        header: props.header,
        annotations: props.annotations.clone(),
        annotation_content: props.annotation_content,
        binary_content: props.binary_content, // ideae patch (diff-review)
        decorations: props.decorations,
        span_highlights: props.span_highlights,
        gutter_markers: props.gutter_markers,
        gutter_marker_content: props.gutter_marker_content.filter(|_| marker_lane),
        lane_width,
        on_add_annotation: props.on_add_annotation,
        on_line_click: props.on_line_click,
        on_line_hover: props.on_line_hover,
        on_text_click: props.on_text_click,
        text_cursor: props.text_cursor,
        selection: state.selection().clone(),
        selected_lines: state.selected_lines(),
        selected: state.selected_span(),
        current: state.current_span(),
        geometry: state.geometry().clone(),
        state: cx.entity(),
        frames: state.frames().clone(),
        framed: state.file_frames(),
        scrolled: (-state.horizontal_scroll().offset().x).max(px(0.)),
    });
    let rows = state.rows().clone();
    let scrollbar = state.list().clone();
    // ideae patch: each file's start on the scrollbar.
    let file_marks = state.file_marks();
    // ideae patch: room past the end, so the last file's header can come up
    // to the top, where scroll_to_file puts it. Less than the whole view: a
    // list padded all the way down draws no rows.
    let tail = (state.viewport().height - px(48.)).max(px(0.));
    let horizontal = state.horizontal_scroll().clone();
    let has_rows = !rows.is_empty();
    // The header of the file whose content meets the viewport top stays
    // pinned over the list, so a long file keeps its name and controls in
    // view; the next file's header pushes it out.
    let sticky_file = (props.sticky_header && props.header_visible && has_rows)
        .then(|| {
            pinned_file(
                rows.as_slice(),
                state.header_rows(),
                scrollbar.logical_scroll_top(),
            )
        })
        .flatten()
        // ideae patch (diff-review): framed, a folded file is its header alone and pins
        // nothing, and the room above a header goes up before the header does.
        .filter(|&file| {
            let top = scrollbar.logical_scroll_top();
            state.frames().get(file).filter(|_| state.file_frames()).is_none_or(|frame| {
                !frame.collapsed && (top.item_ix != frame.header || top.offset_in_item > frame.gap)
            })
        });
    let pinned = sticky_file.map(|file| {
            let next_header = state.header_rows().get(file + 1).copied();
            let slide = pinned_slide(next_header, state.pinned_bar_height(), &scrollbar);
            let placement = HeaderPlacement { pinned: true, ..HeaderPlacement::resolve(state, code.files[file].path()) };
            // The bar must be opaque over the rows it covers, with whatever
            // background the application gave the Diff itself.
            let background = if state.file_frames() {
                // ideae patch (diff-review): framed, on the frames' ground.
                cx.theme().muted.into()
            } else {
                props
                    .style
                    .background
                    .clone()
                    .unwrap_or_else(|| cx.theme().background.into())
            };
            let entity = cx.entity();
            render_pinned_header(
                file,
                content_width,
                slide,
                placement,
                background,
                entity,
                &code,
                window,
                cx,
            )
        });
    // ideae patch: the files' frames, drawn over the list where its rows are.
    let framed = state.file_frames() && has_rows;
    let frames = state.frames().clone();
    let framed_rows = rows.clone();
    let label = match state.files() {
        [file] => t!("Diff.Viewer", name = file.path().as_str()).to_string(),
        files => t!("Diff.ViewerFiles", count = files.len()).to_string(),
    };
    let underlay = framed.then(|| {
        let (list, rows, frames) = (scrollbar.clone(), framed_rows.clone(), frames.clone());
        let theme = cx.theme();
        let (ground, inside) = (theme.muted, theme.background);
        gpui::canvas(|_, _, _| (), move |bounds, _, window, _| paint_grounds(&frame_boxes(&list, &rows, &frames, sticky_file, bounds), bounds, ground, inside, window))
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right_0()
    });
    let body = div()
        .id("diff-body")
        .relative()
        .min_h_0()
        .min_w_0()
        .flex_1()
        // ideae patch: framed, the files' boxes on a darker ground, under the rows.
        .children(underlay)
        .child(SelectionLayer::new(
            div()
                .id("diff-horizontal")
                .size_full()
                // Preserve offset tracking and clipping without GPUI's
                // single-axis wheel remapping. The sibling mask owns X input.
                .when(!soft_wrap, |this| this.overflow_x_hidden())
                .track_scroll(&horizontal)
                .child({
                    // The bounce wrapper owns the wheel input for the list
                    // (it claims the gesture in the capture phase and moves
                    // the offset itself), so a wheel scroll reaches the owner
                    // only as the render the wrapper asks for. Observers of
                    // the state are told here, with [`DiffEvent::Scrolled`].
                    let entity = cx.entity();
                    gpui_base::ScrollBounce::new(
                        "diff-bounce",
                        &scrollbar,
                        list(scrollbar.clone(), move |ix, window, cx| {
                            let row = &rows[ix];
                            div()
                                .id(("diff-file", row.file()))
                                .w_full()
                                .child(render_row(row, code.clone(), window, cx))
                                .into_any_element()
                        })
                        .w(content_width)
                        .h_full()
                        // ideae patch (diff-review): room past the end
                        .pb(tail),
                    )
                    .on_scroll(move |_, cx| {
                        entity.update(cx, |_, cx| cx.emit(DiffEvent::Scrolled));
                    })
                })
                .children(pinned)
                .into_any_element(),
            scrollbar.clone(),
            horizontal.clone(),
            state.selection().clone(),
            state.geometry().clone(),
            props.on_text_hover.clone(),
        ))
        .when(has_rows && !soft_wrap, |this| {
            this.child(
                ScrollableMask::new(Axis::Horizontal, &horizontal).id("diff-horizontal-wheel"),
            )
        })
        // ideae patch: each file in a frame of its own, its sides where the
        // view's are whatever the code's width, the scrollbar's lane past it.
        .when(framed, |this| {
            let list = scrollbar.clone();
            let rows = framed_rows.clone();
            let frames = frames.clone();
            let theme = cx.theme();
            // The sidebar's blocks' line (`air_frame`): every frame of Air one.
            let (line, ground) = (theme.foreground.opacity(0.14), theme.muted);
            this.child(
                gpui::canvas(|_, _, _| (), move |bounds, _, window, _| paint_frames(&frame_boxes(&list, &rows, &frames, sticky_file, bounds), bounds, line, ground, window))
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .right_0(),
            )
        })
        // ideae patch: in the thumb's column under it, as an editor marks its
        // changes, a pixel wider each side so as to show beside the thumb too,
        // taking no clicks: a viewed file a bar of the accent's color as long
        // as its rows (viewed ones in a row are one bar), any other a dash
        // where it starts. The thumb is then always shown, for where you are
        // among them.
        .when(!file_marks.is_empty(), |this| {
            let (ink, accent) = (cx.theme().muted_foreground, cx.theme().primary);
            this.child(
                div().absolute().top_0().bottom_0().right(px(3.)).w(px(8.)).children(file_marks.iter().map(|mark| {
                    let place = div().absolute().left_0().right_0().top(gpui::relative(mark.start));
                    match mark.marked {
                        true => place.h(gpui::relative(mark.end - mark.start)).min_h(px(3.)).bg(accent),
                        false => place.h(px(3.)).bg(ink.opacity(if mark.folded { 0.5 } else { 0.9 })),
                    }
                })),
            )
        })
        .when(has_rows, |this| {
            // ideae patch (diff-review): the thumb always shown over the files' marks
            let mode = (!file_marks.is_empty()).then_some(crate::scroll::ScrollbarMode::Always);
            this.child(
                div()
                    .absolute()
                    .inset_0()
                    .child(Scrollbar::vertical(&scrollbar).viewport_from_layout().when_some(mode, |bar, mode| bar.mode(mode))),
            )
            .when(!soft_wrap, |this| {
                this.child(
                    Scrollbar::horizontal(&horizontal)
                        .when_some(horizontal_scrollbar_mode, Scrollbar::mode),
                )
            })
        })
        // A line-number drag may finish anywhere, including outside the body.
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| this.end_line_selection(cx)),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| this.end_line_selection(cx)),
        )
        .on_action(cx.listener(|this, _: &ScrollUp, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_by(-window.rem_size() * 1.5);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ScrollDown, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_by(window.rem_size() * 1.5);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ScrollLeft, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            let offset = this.horizontal_scroll().offset();
            this.horizontal_scroll()
                .set_offset(point(offset.x + window.rem_size() * 3., offset.y));
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ScrollRight, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            let offset = this.horizontal_scroll().offset();
            this.horizontal_scroll()
                .set_offset(point(offset.x - window.rem_size() * 3., offset.y));
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &PageUp, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_by(-this.viewport().height * 0.9);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &PageDown, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_by(this.viewport().height * 0.9);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &First, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_to(ListOffset::default());
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &Last, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_to_end();
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ExtendUp, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.keyboard_select(-1, true, window, cx)
        }))
        .on_action(cx.listener(|this, _: &ExtendDown, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.keyboard_select(1, true, window, cx)
        }))
        .on_action(cx.listener(|this, _: &SelectAll, window, cx| {
            if body_focused(this, window, cx) {
                this.select_all(window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &Copy, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            let text = this.selected_text(cx);
            if text.is_empty() {
                cx.propagate();
            } else {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        }))
        .child(
            gpui::canvas(
                {
                    let state = cx.entity();
                    let sticky = props.sticky_header && props.header_visible;
                    // ideae patch (diff-review): the relayout on the next frame
                    move |bounds, window, cx| {
                        let relayout = state.update(cx, |state, _| {
                            // Runs after the list's prepaint, which drops
                            // every row height when its width changes.
                            let rehinted = state.keep_row_height_hint();
                            // The estimate shapes the widest candidates only;
                            // grow to fit any wider line once it is painted.
                            let painted = if soft_wrap {
                                px(0.)
                            } else {
                                let painted = state.geometry().borrow().painted_width();
                                code_width(painted, gutter_width, lane_width, rem, mode)
                            };
                            state.record_paint(bounds.size, painted, sticky) || rehinted
                        });
                        // ideae patch: asked for during a draw, a redraw is
                        // dropped, and the new width waited for whatever drew
                        // the window next; the next frame's is not.
                        if relayout {
                            let state = state.clone();
                            window.on_next_frame(move |_, cx| state.update(cx, |_, cx| cx.notify()));
                        }
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .test_support()
        .track_focus(&state.focus_handle(cx))
        .key_context("Diff")
        // A key alone changes what the pointer is over: with it held, the
        // word beneath may be a link. Heard only while the diff has focus.
        .when_some(props.on_text_hover, |this, handler| {
            let geometry = state.geometry().clone();
            this.on_modifiers_changed(move |event, window, cx| {
                // The borrow ends before the handler runs: it may repaint,
                // which rebuilds the geometry.
                let hover = geometry
                    .borrow()
                    .text_hover_after(window.mouse_position(), event.modifiers);
                if let Some(hit) = hover {
                    handler(hit.as_ref(), event.modifiers, window, cx);
                }
            })
        })
        .role(gpui::accesskit::Role::Document)
        .aria_label(label);
    v_flex()
        .id(("diff", cx.entity_id()))
        .size_full()
        .min_w_0()
        .min_h_0()
        .bg(cx.theme().background)
        .text_color(cx.theme().foreground)
        .text_sm()
        // ideae patch: framed, no line round the whole: each file has its frame.
        .when(!state.file_frames(), |this| this.border_1().border_color(cx.theme().border))
        .child(body)
        .refine_style(&props.style)
        .into_any_element()
}

fn body_focused(state: &DiffState, window: &Window, cx: &mut Context<DiffState>) -> bool {
    if state.focus_handle(cx).is_focused(window) {
        true
    } else {
        cx.propagate();
        false
    }
}

struct CodePresentation {
    files: Vec<DiffFile>,
    presentations: Vec<Option<Arc<FilePresentation>>>,
    /// ideae patch: each file's frame, when files are framed.
    frames: Rc<Vec<FileFrame>>,
    framed: bool,
    /// ideae patch: how far the code is scrolled to the left: a framed
    /// file's header and gaps are moved back by it, to stay in its frame.
    scrolled: Pixels,
    mode: DiffMode,
    content_width: Pixels,
    /// The original column in split mode; the whole width in unified mode.
    column_width: Pixels,
    viewport_width: Pixels,
    /// The modified column in split mode.
    modified_width: Pixels,
    split_offset: Option<Pixels>,
    font_size: Pixels,
    row_height: Pixels,
    gutter_width: Pixels,
    rem: Pixels,
    expansion_lines: usize,
    // ideae patch: hunk rows offer the unchanged lines above them.
    more_context: bool,
    line_number: bool,
    syntax_highlight: bool,
    header_visible: bool,
    hover_highlight: DiffHoverHighlight,
    hunk_separator: DiffHunkSeparator,
    change_indicator: DiffChangeIndicator,
    change_background: bool,
    // ideae patch (diff-review)
    change_tint: f32,
    change_colors: Option<(Hsla, Hsla)>,
    change_fills: Option<(Hsla, Hsla)>,
    soft_wrap: bool,
    header: HeaderSlots,
    annotations: Rc<Annotations>,
    annotation_content: Option<AnnotationRenderer>,
    binary_content: Option<BinaryRenderer>,
    decorations: Rc<Decorations>,
    span_highlights: Rc<SpanHighlights>,
    gutter_markers: Rc<GutterMarkers>,
    /// Set only while the marker lane is shown.
    gutter_marker_content: Option<MarkerRenderer>,
    lane_width: Pixels,
    on_add_annotation: Option<RangeHandler>,
    on_line_click: Option<ClickHandler>,
    on_line_hover: Option<HoverHandler>,
    on_text_click: Option<TextClickHandler>,
    text_cursor: Option<gpui::CursorStyle>,
    selection: gpui_base::TextSelectionHandle,
    selected_lines: Option<DiffLineRange>,
    selected: Option<SelectedLines>,
    current: Option<SelectedLines>,
    geometry: Rc<std::cell::RefCell<selection::SelectionGeometry>>,
    state: Entity<DiffState>,
}

impl CodePresentation {
    fn position(&self, file: usize, side: DiffSide, ix: usize) -> DiffLinePosition {
        let document = &self.files[file];
        DiffLinePosition::new(
            document.path().clone(),
            side,
            document.line_number(side, ix),
        )
    }

    // ideae patch (diff-review): current change
    fn is_current(&self, file: usize, side: DiffSide, ix: usize) -> bool {
        self.current
            .as_ref()
            .is_some_and(|current| current.contains(&self.files, file, side, ix))
    }

    fn is_selected(&self, file: usize, side: DiffSide, ix: usize) -> bool {
        self.selected
            .as_ref()
            .is_some_and(|selected| selected.contains(&self.files, file, side, ix))
    }
}

/// Total row width for code of `width` in the current mode.
fn code_width(
    width: Pixels,
    gutter_width: Pixels,
    lane_width: Pixels,
    rem: Pixels,
    mode: DiffMode,
) -> Pixels {
    if mode == DiffMode::Split {
        (width + gutter_width + lane_width + rem * 2.) * 2.
    } else {
        width + gutter_width * 2. + lane_width + rem * 2.
    }
}

/// Estimates content width from the lines widest in display cells, then
/// shapes those candidates with the code font for resolved geometry.
#[allow(clippy::too_many_arguments)]
fn measure_code_width(
    files: &[DiffFile],
    font_size: Pixels,
    family: &SharedString,
    gutter_width: Pixels,
    lane_width: Pixels,
    mode: DiffMode,
    window: &mut Window,
    cx: &App,
) -> Pixels {
    // Glyph widths vary within a font, so shape several candidates rather
    // than trusting the single widest by cell count.
    const CANDIDATES: usize = 8;
    let mut candidates: Vec<(usize, &SharedString)> = Vec::with_capacity(CANDIDATES + 1);
    for file in files {
        for side in [DiffSide::Original, DiffSide::Modified] {
            for line in file.lines(side) {
                let cells = unicode_width::UnicodeWidthStr::width(line.display().as_str());
                if candidates.len() == CANDIDATES
                    && candidates
                        .last()
                        .is_some_and(|(widest, _)| *widest >= cells)
                {
                    continue;
                }
                let ix = candidates.partition_point(|(widest, _)| *widest >= cells);
                candidates.insert(ix, (cells, line.display()));
                candidates.truncate(CANDIDATES);
            }
        }
    }
    let font = gpui::Font {
        family: family.clone(),
        ..Default::default()
    };
    let width = candidates
        .into_iter()
        .map(|(_, text)| {
            window
                .text_system()
                .shape_line(
                    text.clone(),
                    font_size,
                    &[TextRun {
                        len: text.len(),
                        font: font.clone(),
                        color: cx.theme().foreground,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                )
                .width
        })
        .fold(px(0.), Pixels::max);
    code_width(width, gutter_width, lane_width, window.rem_size(), mode)
}

fn render_row(
    row: &DisplayRow,
    code: Rc<CodePresentation>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    match row {
        DisplayRow::File(file) => render_file_header(*file, &code, window, cx),
        DisplayRow::Notice(file) => {
            // ideae patch: a binary file the application can show.
            // As wide as the view, not as the widest line: unified rows are wider, and a picture centred in one goes off the right edge.
            let shown = code.files[*file].is_binary().then(|| code.binary_content.clone()).flatten().and_then(|render| render(&code.files[*file], code.mode == DiffMode::Split, window, cx));
            shown.map(|shown| div().w(code.viewport_width).child(shown).into_any_element()).unwrap_or_else(|| render_notice(&code.files[*file], cx))
        }
        DisplayRow::Hunk { file, hunk } => render_hunk_separator(*file, *hunk, &code, window, cx),
        DisplayRow::Fold { file, pairs } => render_fold(*file, pairs.clone(), &code, cx),
        DisplayRow::Tail { file } => render_tail(*file, &code, cx),
        DisplayRow::Conflict {
            file,
            conflict,
            part,
        } => render_conflict(*file, *conflict, *part, &code, cx),
        DisplayRow::Code {
            file,
            original,
            modified,
            changed,
        } => {
            // ideae patch (diff-review)
            if code.mode == DiffMode::Split && !code.files[*file].is_one_column() {
                h_flex()
                    .items_stretch()
                    .w_full()
                    .when_some(code.split_offset, |this, offset| {
                        this.relative().left(offset)
                    })
                    .child(render_cell(
                        *file,
                        DiffSide::Original,
                        *original,
                        *modified,
                        *changed,
                        code.clone(),
                        window,
                        cx,
                    ))
                    .child(render_cell(
                        *file,
                        DiffSide::Modified,
                        *modified,
                        *original,
                        *changed,
                        code,
                        window,
                        cx,
                    ))
                    .into_any_element()
            } else {
                let (side, ix) = match (original, modified) {
                    (_, Some(modified)) => (DiffSide::Modified, *modified),
                    (Some(original), None) => (DiffSide::Original, *original),
                    (None, None) => unreachable!("a code row shows at least one side"),
                };
                render_unified_cell(
                    *file,
                    side,
                    ix,
                    (*original, *modified),
                    *changed,
                    code,
                    window,
                    cx,
                )
            }
        }
    }
}

fn render_hunk_separator(
    file: usize,
    hunk: usize,
    code: &CodePresentation,
    // ideae patch (diff-review)
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let document = &code.files[file];
    let hunks = document.hunks();
    let row = h_flex()
        .w_full()
        .px_3()
        .bg(cx.theme().muted.opacity(0.35))
        .text_xs()
        .text_color(cx.theme().muted_foreground);
    match code.hunk_separator {
        DiffHunkSeparator::Metadata => {
            // ideae patch: the hunk's actions at the end of its row.
            let suffix = code.header.hunk_suffix.as_ref().and_then(|render| {
                let lines = |side| {
                    let ixs = hunks[hunk].lines(side);
                    if ixs.is_empty() {
                        return 0..0;
                    }
                    document.line_number(side, ixs.start)..document.line_number(side, ixs.end - 1) + 1
                };
                let (original, modified) = (lines(DiffSide::Original), lines(DiffSide::Modified));
                render(document, original, modified, window, cx)
            });
            // ideae patch: the unchanged lines above the hunk the patch does
            // not have, asked for: the lines below the change before, those
            // above this one, all of them when they are few.
            let hidden = hunks[hunk].hidden_lines_before(hunk.checked_sub(1).map(|ix| &hunks[ix]));
            let offered = code.more_context && hidden > 0;
            let lines = code.expansion_lines;
            let (path, line) = (document.path().clone(), hunks[hunk].original_start());
            let ask = |how: MoreContext| -> Rc<dyn Fn(&mut App)> {
                let (state, path) = (code.state.clone(), path.clone());
                Rc::new(move |cx: &mut App| state.update(cx, |_, cx| cx.emit(DiffEvent::MoreContext { path: path.clone(), line, how })))
            };
            let mut arrows = Vec::new();
            if offered && hidden > lines {
                let upper = (hunk > 0).then(|| (ElementId::from(("more-context-down", hunk)), format!("{lines} more lines below the change before"), ask(MoreContext::Down)));
                let lower = Some((ElementId::from(("more-context-up", hunk)), format!("{lines} more lines above this change"), ask(MoreContext::Up)));
                arrows = gap_arrows(upper, lower, code.framed);
            } else if offered {
                arrows.push(GapArrow { id: ("more-context-all", hunk).into(), icon: IconName::ChevronsUpDown, told: format!("The {hidden} lines between the changes"), open: ask(MoreContext::All) });
            }
            let first = hunks[hunk].lines(DiffSide::Modified);
            let place = (!first.is_empty())
                .then(|| document.line_number(DiffSide::Modified, first.start))
                .and_then(|line| breadcrumb(code, file, line))
                .or_else(|| git_context(hunks[hunk].label()));
            let all = (offered && hidden > lines).then(|| (ElementId::from(("more-context-every", hunk)), ask(MoreContext::All)));
            let whole = offered.then(|| ask(MoreContext::All));
            render_gap(("gap-hunk", hunk).into(), arrows, GapText { place, hidden: (hidden > 0).then_some(hidden), all, whole }, hidden > 0, suffix, code, cx)
        }
        DiffHunkSeparator::LineInfo => {
            let hidden = hunks[hunk].hidden_lines_before(hunk.checked_sub(1).map(|ix| &hunks[ix]));
            if hidden == 0 {
                return div().into_any_element();
            }
            row.h_6()
                .child(t!("Diff.HiddenLines", count = hidden).to_string())
                .into_any_element()
        }
        DiffHunkSeparator::Simple => row.h_1().into_any_element(),
    }
}

fn render_fold(
    file: usize,
    pairs: std::ops::Range<usize>,
    code: &CodePresentation,
    cx: &App,
) -> AnyElement {
    let document = &code.files[file];
    // A fold bordering the hunk start has no source above it, and one
    // bordering the hunk end has none below; offer only the meaningful sides.
    let hunk = document
        .hunks()
        .iter()
        .find(|hunk| hunk.pairs().contains(&pairs.start))
        .map_or(0..document.pairs().len(), |hunk| hunk.pairs());
    let lines = code.expansion_lines;
    let partial = pairs.len() > lines;
    let expand = |expansion: FoldExpansion| -> Rc<dyn Fn(&mut App)> {
        let (state, pairs) = (code.state.clone(), pairs.clone());
        Rc::new(move |cx: &mut App| state.update(cx, |state, cx| state.expand_fold(file, pairs.clone(), expansion, cx)))
    };
    // ideae patch: as a gap between changes: its arrows one over another,
    // where the source below it is, how many lines it holds (all of them at
    // a click on that).
    let (down, up) = (partial && pairs.start > hunk.start, partial && pairs.end < hunk.end);
    let upper = down.then(|| (ElementId::from(("expand-down", pairs.start)), t!("Diff.ExpandBelow", count = lines).to_string(), expand(FoldExpansion::Down)));
    let lower = up.then(|| (ElementId::from(("expand-up", pairs.start)), t!("Diff.ExpandAbove", count = lines).to_string(), expand(FoldExpansion::Up)));
    let mut arrows = gap_arrows(upper, lower, code.framed);
    if !down && !up {
        arrows.push(GapArrow { id: ("expand", pairs.start).into(), icon: IconName::ChevronsUpDown, told: t!("Diff.ExpandLines", count = pairs.len()).to_string(), open: expand(FoldExpansion::All) });
    }
    let below = document.pairs().get(pairs.end..).into_iter().flatten().take(lines.max(1)).find_map(|pair| pair.modified());
    let place = below.map(|ix| document.line_number(DiffSide::Modified, ix)).and_then(|line| breadcrumb(code, file, line));
    let all = (down || up).then(|| (ElementId::from(("expand", pairs.start)), expand(FoldExpansion::All)));
    let whole = Some(expand(FoldExpansion::All));
    render_gap(("gap-fold", pairs.start).into(), arrows, GapText { place, hidden: Some(pairs.len()), all, whole }, true, None, code, cx)
}

/// ideae patch: past the last change, where lines may follow that the patch
/// does not have: an arrow for those below it.
fn render_tail(file: usize, code: &CodePresentation, cx: &App) -> AnyElement {
    let document = &code.files[file];
    let Some(last) = document.hunks().last() else { return div().into_any_element() };
    let (state, path, line) = (code.state.clone(), document.path().clone(), last.original_end());
    let ask = |how: MoreContext| -> Rc<dyn Fn(&mut App)> {
        let (state, path) = (state.clone(), path.clone());
        Rc::new(move |cx: &mut App| state.update(cx, |_, cx| cx.emit(DiffEvent::MoreContext { path: path.clone(), line, how })))
    };
    let told = format!("{} more lines below the last change", code.expansion_lines);
    let arrows = gap_arrows(Some((ElementId::from(("more-context-below", file)), told, ask(MoreContext::Down))), None, code.framed);
    render_gap(("gap-tail", file).into(), arrows, GapText { place: None, hidden: None, all: None, whole: Some(ask(MoreContext::All)) }, true, None, code, cx)
}

/// ideae patch: the width of a file's frame.
const FRAME_LINE: Pixels = px(1.);
/// ideae patch: the corners of a frame's boxes and of its header's surface.
const FRAME_RADIUS: Pixels = px(5.);
/// ideae patch: a framed file's header, open and folded alike: as high as the
/// application's bars.
const HEAD_HEIGHT: Pixels = px(32.);
/// ideae patch: the scrollbar's lane right of the frames, the view's ground: code scrolled under it is not seen.
const SCROLLBAR_LANE: Pixels = px(16.);

/// ideae patch: where each framed file's box is in the view, as the list laid them out this frame, top and
/// bottom: from its header (or the top of the view, its header stuck there) to its last row.
fn frame_boxes(list: &gpui::ListState, rows: &[DisplayRow], frames: &[FileFrame], sticky: Option<usize>, view: gpui::Bounds<Pixels>) -> Vec<(Pixels, Pixels)> {
    let mut boxes = Vec::new();
    let top = list.logical_scroll_top();
    let Some(first) = rows.get(top.item_ix).map(DisplayRow::file) else { return boxes };
    for (file, frame) in frames.iter().enumerate().skip(first) {
        let stuck = sticky == Some(file);
        let listed = list.bounds_for_item(frame.header).map(|header| header.top() + frame.gap);
        let begins = match listed {
            Some(at) if !stuck || at >= view.top() => at,
            _ if stuck => view.top(),
            Some(at) => at,
            None if frame.header <= top.item_ix => view.top() - FRAME_RADIUS - FRAME_LINE,
            None => break,
        };
        if begins >= view.bottom() {
            break;
        }
        let ends = match list.bounds_for_item(frame.last) {
            Some(last) => last.bottom(),
            None if frame.last < top.item_ix => continue,
            None => view.bottom() + FRAME_RADIUS + FRAME_LINE,
        };
        if ends > begins {
            boxes.push((begins, ends));
        }
    }
    boxes
}

/// ideae patch: under the rows, the view's ground and each file's box on it, round.
fn paint_grounds(boxes: &[(Pixels, Pixels)], view: gpui::Bounds<Pixels>, ground: Hsla, inside: Hsla, window: &mut Window) {
    window.paint_quad(gpui::fill(view, ground));
    let right = view.right() - SCROLLBAR_LANE;
    let clip = gpui::ContentMask { bounds: gpui::Bounds::from_corners(view.origin, point(right, view.bottom())) };
    window.with_content_mask(Some(clip), |window| {
        for &(from, to) in boxes {
            let bounds = gpui::Bounds::from_corners(point(view.left(), from), point(right, to));
            window.paint_quad(gpui::quad(bounds, FRAME_RADIUS, inside, px(0.), gpui::transparent_black(), gpui::BorderStyle::Solid));
        }
    });
}

/// ideae patch: over the rows, each file's frame, round, cut where the view ends; the
/// scrollbar's lane its ground.
fn paint_frames(boxes: &[(Pixels, Pixels)], view: gpui::Bounds<Pixels>, line: Hsla, ground: Hsla, window: &mut Window) {
    let right = view.right() - SCROLLBAR_LANE;
    window.paint_quad(gpui::fill(gpui::Bounds::from_corners(point(right, view.top()), view.bottom_right()), ground));
    let clip = gpui::ContentMask { bounds: gpui::Bounds::from_corners(view.origin, point(right, view.bottom())) };
    window.with_content_mask(Some(clip), |window| {
        for &(from, to) in boxes {
            let bounds = gpui::Bounds::from_corners(point(view.left(), from), point(right, to));
            window.paint_quad(gpui::quad(bounds, FRAME_RADIUS, gpui::transparent_black(), FRAME_LINE, line, gpui::BorderStyle::Solid));
        }
    });
}

/// ideae patch: a gap's arrows, top to bottom: `upper` gives the piece above the gap
/// more of what follows it, `lower` the piece below more of what comes before it. In a
/// frame each points at the piece it gives more to (↑ the upper, ↓ the lower); else
/// where that piece grows (↓ the upper, over ↑ the lower).
fn gap_arrows(upper: Option<(ElementId, String, Rc<dyn Fn(&mut App)>)>, lower: Option<(ElementId, String, Rc<dyn Fn(&mut App)>)>, framed: bool) -> Vec<GapArrow> {
    let (up_icon, down_icon) = if framed { (IconName::ArrowUp, IconName::ArrowDown) } else { (IconName::ArrowDown, IconName::ArrowUp) };
    [upper.map(|a| (a, up_icon)), lower.map(|a| (a, down_icon))]
        .into_iter()
        .flatten()
        .map(|((id, told, open), icon)| GapArrow { id, icon, told, open })
        .collect()
}

/// ideae patch: a way into a gap: an arrow in the line numbers' column.
struct GapArrow {
    id: ElementId,
    icon: IconName,
    told: String,
    open: Rc<dyn Fn(&mut App)>,
}

/// ideae patch: what a gap says: where the source after it is, how many
/// lines it holds, and a click on that count opening them all.
struct GapText {
    place: Option<String>,
    hidden: Option<usize>,
    all: Option<(ElementId, Rc<dyn Fn(&mut App)>)>,
    /// A click on the gap itself, away from its arrows and actions: all of it.
    whole: Option<Rc<dyn Fn(&mut App)>>,
}

/// ideae patch: a gap between the pieces of a file shown, or past the last
/// one: its arrows one over another in the line numbers' column, a wavy line
/// across the rest, broken by what it says, and the application's actions of
/// the hunk below it at the end. `cut`: lines are left out there; two hunks
/// that touch have a row of their actions without a wave.
fn render_gap(id: ElementId, arrows: Vec<GapArrow>, text: GapText, cut: bool, suffix: Option<AnyElement>, code: &CodePresentation, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (ink, background, hover, strong) = (theme.muted_foreground, theme.background, theme.list_hover, theme.foreground);
    let numbers = if code.mode == DiffMode::Unified { code.gutter_width * 2. } else { code.gutter_width };
    // Framed: a row of a hunk's actions alone, nothing left out above it,
    // lower. Else as high as its arrows. Their order is `gap_arrows`'.
    let framed = code.framed;
    let height = match framed {
        true if cut => px(34.),
        true => px(26.),
        false if arrows.len() > 1 => px(30.),
        false => px(22.),
    };
    // ideae patch: one arrow alone takes the gap's whole height, a target as large as the row.
    let alone = arrows.len() == 1;
    let arrows = arrows.into_iter().map(|arrow| {
        let GapArrow { id, icon, told, open } = arrow;
        div()
            .id(id)
            .w_full()
            .map(|arrow| if alone { arrow.h_full() } else { arrow.h(px(15.)) })
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_color(ink)
            .hover(|this| this.bg(hover).text_color(strong))
            .child(Icon::new(icon).xsmall())
            .tooltip(move |window, cx| crate::tooltip::Tooltip::new(told.clone()).build(window, cx))
            .on_click(move |_, _, cx| open(cx))
    });
    let wave = cut.then(|| {
        let color = if framed { background.blend(strong.opacity(0.22)) } else { ink.opacity(0.6) };
        gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
            let mid = bounds.top() + bounds.size.height / 2.;
            let (half, rise) = (px(3.), px(2.));
            let mut path = gpui::PathBuilder::stroke(px(1.));
            path.move_to(point(bounds.left(), mid));
            let (mut x, mut up) = (bounds.left(), true);
            while x < bounds.right() {
                let next = x + half * 2.;
                path.curve_to(point(next, mid), point(x + half, if up { mid - rise * 2. } else { mid + rise * 2. }));
                (x, up) = (next, !up);
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        })
        .absolute()
        .top_0()
        .bottom_0()
        .left_0()
        .right_0()
    });
    let GapText { place, hidden, all, whole } = text;
    // ideae patch: framed and split, what it says again at the start of the
    // right half, over its own code: the place is the newer side's anyway.
    let again = (framed && code.mode == DiffMode::Split).then(|| (place.clone(), hidden, whole.clone())).and_then(|(place, hidden, whole)| {
        let place = place?;
        Some(
            h_flex()
                .id("gap-again")
                .absolute()
                .top_0()
                .bottom_0()
                .left(gpui::relative(0.5))
                .right_0()
                .pl(code.gutter_width + px(24.))
                .min_w_0()
                .items_center()
                .child(div().min_w_0().truncate().px_1().bg(background).child(place))
                .children(hidden.map(|hidden| div().flex_none().px_1().bg(background).text_color(strong.opacity(0.75)).child(format!("{hidden} lines"))))
                .when_some(whole, |again, open| again.cursor_pointer().on_click(move |_, _, cx| open(cx))),
        )
    });
    let count = hidden.map(|hidden| {
        let words = format!("{hidden} lines");
        match all {
            Some((id, open)) => div()
                .id(id)
                .flex_none()
                .px_1()
                .bg(background)
                .when(framed, |this| this.text_color(strong.opacity(0.75)))
                .cursor_pointer()
                .hover(|this| this.text_color(strong))
                .child(words)
                .tooltip(move |window, cx| crate::tooltip::Tooltip::new(format!("All the {hidden} lines")).build(window, cx))
                // Not again by the gap's own click, under it.
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    open(cx)
                })
                .into_any_element(),
            None => div().flex_none().px_1().bg(background).when(framed, |this| this.text_color(strong.opacity(0.75))).child(words).into_any_element(),
        }
    });
    // Framed, the wave a little way before what it says, as after it.
    let says = h_flex()
        .relative()
        .h_full()
        .min_w_0()
        .items_center()
        .map(|row| if framed { row.pl(px(24.)) } else { row.pl_2() })
        .when_some(place, |row, place| row.child(div().min_w_0().truncate().px_1().bg(background).child(place)))
        .children(count);
    h_flex()
        .id(id)
        .relative()
        .w_full()
        .when(code.framed && code.viewport_width > px(0.), |row| row.ml(code.scrolled).max_w(code.viewport_width - SCROLLBAR_LANE - FRAME_LINE))
        .h(height)
        .text_xs()
        .text_color(ink)
        .when(framed, |row| row.hover(|row| row.bg(hover.opacity(0.35))))
        .child(v_flex().flex_none().w(numbers).h_full().justify_center().children(arrows))
        .child(
            div()
                .id("gap-body")
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .children(wave)
                .child(says)
                // ideae patch: a click on the gap, not on an arrow, opens both ways: all of it.
                .when_some(whole, |body, open| {
                    body.cursor_pointer()
                        .tooltip(|window, cx| crate::tooltip::Tooltip::new("Show the lines hidden here").build(window, cx))
                        .on_click(move |_, _, cx| open(cx))
                }),
        )
        // Under the hunk's actions, which keep their place at the end.
        .children(again)
        .when_some(suffix, |row, suffix| row.child(h_flex().flex_none().h_full().items_center().pl_1().pr_3().bg(background).child(suffix)))
        .into_any_element()
}

/// ideae patch: the declarations holding the one-based `line` of the newer
/// side, once the file's are known.
fn breadcrumb(code: &CodePresentation, file: usize, line: usize) -> Option<String> {
    code.presentations.get(file)?.as_ref()?.breadcrumb(line.checked_sub(1)? as u32)
}

/// ideae patch: what git says after a hunk's `@@ … @@`: the line its
/// heuristics take for the one holding it.
fn git_context(label: &str) -> Option<String> {
    let context = label.splitn(3, "@@").nth(2)?.trim();
    (!context.is_empty()).then(|| context.to_string())
}

/// The heading of one part of a conflict, with the resolution commands on
/// the current part; a resolved conflict shows its choice and Undo instead.
fn render_conflict(
    file: usize,
    ix: usize,
    part: ConflictPart,
    code: &CodePresentation,
    cx: &App,
) -> AnyElement {
    let document = &code.files[file];
    let conflict = &document.conflicts()[ix];
    let resolution = code.state.read(cx).conflict_resolution(document.path(), ix);
    let choose = |id: &'static str, label: String, resolution: Option<DiffConflictResolution>| {
        let state = code.state.clone();
        Button::new((id, ix))
            .ghost()
            .xsmall()
            .w_auto()
            .label(label)
            .on_click(move |_, _, cx| {
                state.update(cx, |state, cx| {
                    state.choose_conflict(file, ix, resolution, cx)
                })
            })
    };
    let row = h_flex()
        .w_full()
        .h_6()
        .px_3()
        .gap_2()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .bg(conflict_tint(Some(part), cx).opacity(0.25));
    if let Some(resolution) = resolution {
        let label = match resolution {
            DiffConflictResolution::Current => t!("Diff.AcceptedCurrent"),
            DiffConflictResolution::Incoming => t!("Diff.AcceptedIncoming"),
            _ => t!("Diff.AcceptedBoth"),
        };
        return row
            .bg(cx.theme().muted.opacity(0.35))
            .child(label.to_string())
            .child(choose(
                "undo-resolution",
                t!("Diff.UndoResolution").to_string(),
                None,
            ))
            .into_any_element();
    }
    let title = match part {
        ConflictPart::Current => t!("Diff.CurrentChange"),
        ConflictPart::Base => t!("Diff.BaseChange"),
        ConflictPart::Incoming => t!("Diff.IncomingChange"),
    };
    let label = conflict.label(part).clone();
    row.child(div().font_medium().child(title.to_string()))
        .when(!label.is_empty(), |this| this.child(label))
        .when(part == ConflictPart::Current, |this| {
            this.child(div().flex_1())
                .child(choose(
                    "accept-current",
                    t!("Diff.AcceptCurrent").to_string(),
                    Some(DiffConflictResolution::Current),
                ))
                .child(choose(
                    "accept-incoming",
                    t!("Diff.AcceptIncoming").to_string(),
                    Some(DiffConflictResolution::Incoming),
                ))
                .child(choose(
                    "accept-both",
                    t!("Diff.AcceptBoth").to_string(),
                    Some(DiffConflictResolution::Both),
                ))
        })
        .into_any_element()
}

/// The color that marks lines of a conflict part.
fn conflict_tint(part: Option<ConflictPart>, cx: &App) -> Hsla {
    match part {
        Some(ConflictPart::Current) => cx.theme().success,
        Some(ConflictPart::Incoming) => cx.theme().info,
        _ => cx.theme().muted_foreground,
    }
}

fn render_file_header(
    file: usize,
    code: &CodePresentation,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if !code.header_visible {
        return div()
            .children(file_annotations(file, code, window, cx))
            .into_any_element();
    }
    let placement = HeaderPlacement::resolve(code.state.read(cx), code.files[file].path());
    let document = &code.files[file];
    // ideae patch (diff-review): a text file the application also shows drawn (an SVG's two versions), while it is open.
    let shown = (!placement.collapsed && !document.is_binary())
        .then(|| code.binary_content.clone())
        .flatten()
        .and_then(|render| render(document, code.mode == DiffMode::Split, window, cx));
    // Only the row is observed; the pinned copy shares its id and would
    // make the header ambiguous to test queries.
    file_header_bar(file, code, placement, window, cx)
        .children(file_annotations(file, code, window, cx))
        .children(shown.map(|shown| div().w(code.viewport_width).child(shown)))
        .test_support()
        .into_any_element()
}

/// What the header bar reads from the diff state, resolved by the caller: the
/// bar renders both inside the list, where the state entity is readable, and
/// inside the state's own render pass, where reading the entity would panic.
#[derive(Clone, Copy)]
struct HeaderPlacement {
    /// Cancels the horizontal strip's offset so the bar stays in the viewport.
    pin: Pixels,
    viewport: Pixels,
    collapsed: bool,
    /// ideae patch (diff-review): the copy pinned over the list, not the row.
    pinned: bool,
}

impl HeaderPlacement {
    fn resolve(state: &DiffState, path: &str) -> Self {
        Self {
            pin: -state.horizontal_scroll().offset().x,
            viewport: state.viewport().width,
            collapsed: state.is_file_collapsed(path),
            pinned: false,
        }
    }
}

/// The file whose header is pinned over the viewport: the owner of the row at
/// the viewport top, once its own header row has scrolled out above it.
fn pinned_file(rows: &[DisplayRow], header_rows: &[usize], top: ListOffset) -> Option<usize> {
    let file = rows.get(top.item_ix)?.file();
    let header_ix = *header_rows.get(file)?;
    (top.item_ix > header_ix || top.offset_in_item > px(0.)).then_some(file)
}

/// How far the next file's header has pushed the pinned bar up and out. The
/// push spans the bar's own painted height, not the header row's, which the
/// file's annotation cards can stretch far below the bar; until a bar has
/// been painted the pinned bar swaps without the slide.
fn pinned_slide(next_header: Option<usize>, bar: Option<Pixels>, list: &ListState) -> Pixels {
    let (Some(bounds), Some(bar)) = (next_header.and_then(|ix| list.bounds_for_item(ix)), bar)
    else {
        return px(0.);
    };
    let gap = bounds.top() - list.viewport_bounds().top();
    if gap < bar { gap - bar } else { px(0.) }
}

/// The pinned copy of `file`'s header bar, without the file's annotation
/// cards.
#[allow(clippy::too_many_arguments)]
fn render_pinned_header(
    file: usize,
    strip_width: Pixels,
    slide: Pixels,
    placement: HeaderPlacement,
    background: gpui::Fill,
    state: Entity<DiffState>,
    code: &Rc<CodePresentation>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    // The clip box spans the strip and hides the part the slide pushes above
    // the viewport; without it the bar would paint over whatever sits there.
    div()
        .id(("diff-pinned-header", file))
        .absolute()
        .top_0()
        .left_0()
        .w(strip_width)
        .overflow_hidden()
        .child(
            file_header_bar(file, code, placement, window, cx)
                .mt(slide)
                .bg(background)
                .child(
                    // The slide and the scroll clearance span the bar's
                    // painted height, which only the frame knows.
                    gpui::canvas(
                        move |bounds, _, cx| {
                            state.update(cx, |state, _| {
                                state.record_pinned_bar(bounds.size.height);
                            });
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                ),
        )
        // ideae patch (diff-review): found by tests, by its own id.
        .test_support()
        .into_any_element()
}

/// The header strip shared between a file's header row and its pinned copy;
/// the row appends the file's annotation cards, the pinned copy must not
/// repeat them.
fn file_header_bar(
    file: usize,
    code: &CodePresentation,
    placement: HeaderPlacement,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let document = &code.files[file];
    let foreground = cx.theme().muted_foreground;
    let border = cx.theme().border;
    let collapsed = placement.collapsed;
    let content = if let Some(render) = &code.header.content {
        render(document, window, cx)
    } else {
        let (name, renamed): (SharedString, bool) = match (document.original_path(), document.modified_path()) {
            (Some(old), Some(new)) if old != new => (format!("{old} → {new}").into(), true),
            _ => (document.path().clone(), false),
        };
        // ideae patch: framed, the file's name stands out of its folder: the folder muted, the name bright.
        let title = match name.rfind('/') {
            Some(slash) if code.framed && !renamed => {
                let runs = vec![
                    (0..slash + 1, HighlightStyle { color: Some(foreground), ..Default::default() }),
                    (slash + 1..name.len(), HighlightStyle { color: Some(cx.theme().foreground), ..Default::default() }),
                ];
                div().min_w_0().truncate().font_medium().child(gpui::StyledText::new(name).with_highlights(runs))
            }
            _ => div().min_w_0().truncate().font_medium().child(name),
        };
        let slot = |render: &Option<FileRenderer>, window: &mut Window, cx: &mut App| {
            render.as_ref().map(|render| render(document, window, cx))
        };
        let prefix = slot(&code.header.prefix, window, cx);
        let title_suffix = slot(&code.header.title_suffix, window, cx);
        let suffix = slot(&code.header.suffix, window, cx);
        let named = code.header.status.as_ref().and_then(|render| render(document, window, cx));
        let status = match document.status() {
            _ if named.is_some() => named.map(|named| named.to_string().into()),
            DiffFileStatus::Added => Some(t!("Diff.AddedFile")),
            DiffFileStatus::Deleted => Some(t!("Diff.DeletedFile")),
            DiffFileStatus::Renamed => Some(t!("Diff.RenamedFile")),
            DiffFileStatus::Copied => Some(t!("Diff.CopiedFile")),
            DiffFileStatus::Conflicted => Some(t!("Diff.ConflictedFile")),
            _ => None,
        };
        let statistics = !document.is_single_column();
        h_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .children(prefix)
            .child(
                h_flex()
                    .min_w_0()
                    .flex_1()
                    .gap_2()
                    // ideae patch (diff-review)
                    .child(title)
                    .when_some(title_suffix, |this, suffix| {
                        this.child(div().flex_shrink_0().child(suffix))
                    }),
            )
            .when(statistics, |this| {
                this.child(div().text_xs().text_color(foreground).child(format!(
                    "+{} −{}",
                    document.additions(),
                    document.deletions()
                )))
            })
            .when_some(status, |this, status| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(foreground)
                        .child(status.to_string()),
                )
            })
            .children(suffix)
            .into_any_element()
    };
    let state = code.state.clone();
    let name = document.path().clone();
    // The row lives inside the horizontally scrolled strip, but the header
    // and the file's annotations must never leave the viewport: they take
    // the viewport's width and cancel the strip's offset. Before the first
    // paint the viewport is unknown; the row's own width stands in.
    let pin = placement.pin;
    let viewport = placement.viewport;
    v_flex()
        .id("file-header")
        // ideae patch (diff-review): framed, short of the scrollbar's lane.
        .map(|this| {
            let lane = if code.framed { SCROLLBAR_LANE } else { px(0.) };
            if viewport > px(0.) {
                this.w(viewport - lane).ml(pin)
            } else {
                this.w_full()
            }
        })
        // ideae patch (diff-review): framed, the room its frame says above it (a folded file's lower), its header on a band of
        // its own, the step of every head of Air: a project's, a card's; the line under it as faint as the frame's.
        .map(|this| match code.frames.get(file).filter(|_| code.framed) {
            Some(frame) => this.when(!placement.pinned, |this| this.pt(frame.gap)),
            None => this
                .when(file > 0 && !placement.pinned, |this| this.border_t_1())
                .border_b_1()
                .border_color(border),
        })
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap_1()
                .map(|band| match code.framed {
                    true => band
                        .h(HEAD_HEIGHT)
                        .px_3()
                        .bg(cx.theme().background.blend(cx.theme().foreground.opacity(0.06)))
                        .rounded_t(FRAME_RADIUS)
                        .border_color(cx.theme().foreground.opacity(0.14))
                        .map(|band| if collapsed { band.rounded_b(FRAME_RADIUS) } else { band.border_b_1() }),
                    false => band.pl_1().pr_3().py_1(),
                })
                .child(
                    Button::new("collapse-file")
                        .ghost()
                        .xsmall()
                        .icon(if collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .accessibility_label(
                            if collapsed {
                                t!("Diff.ExpandFile", name = name.as_str())
                            } else {
                                t!("Diff.CollapseFile", name = name.as_str())
                            }
                            .to_string(),
                        )
                        .on_click(move |_, _, cx| {
                            state.update(cx, |state, cx| state.toggle_file_collapsed(file, cx))
                        }),
                )
                .child(div().flex_1().min_w_0().child(content)),
        )
}

fn file_annotations(
    file: usize,
    code: &CodePresentation,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let path = code.files[file].path();
    let ixs = code
        .annotations
        .files
        .get(path)
        .cloned()
        .unwrap_or_default();
    // No placement: file cards already sit inside the pinned header bar,
    // which takes the viewport's width and cancels the offset itself.
    annotation_elements(&ixs, code, None, window, cx)
}

/// Summarizes a file without source rows: binary, metadata-only or empty.
fn render_notice(file: &DiffFile, cx: &App) -> AnyElement {
    let message = if !file.has_changes() {
        t!("Diff.NoChanges")
    } else if file.is_binary() {
        t!("Diff.BinaryChanges")
    } else if !file.extended_headers().is_empty() {
        t!("Diff.NoTextChanges")
    } else {
        t!("Diff.EmptyFile")
    };
    v_flex()
        .w_full()
        .px_3()
        .py_2()
        .gap_1()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .children(
            file.extended_headers()
                .iter()
                .cloned()
                .map(|line| div().child(line)),
        )
        .child(div().text_sm().child(message.to_string()))
        .into_any_element()
}

fn render_gutter(
    file: usize,
    side: DiffSide,
    ix: Option<usize>,
    code: &CodePresentation,
    cx: &App,
) -> AnyElement {
    let hover = matches!(
        code.hover_highlight,
        DiffHoverHighlight::LineNumber | DiffHoverHighlight::Both
    );
    div()
        .id(if side == DiffSide::Original {
            "old-gutter"
        } else {
            "new-gutter"
        })
        .flex_shrink_0()
        .w(code.gutter_width)
        .pr_1()
        .when(hover, |this| {
            this.hover(|this| this.bg(cx.theme().list_hover))
        })
        .when_some(ix, |this, ix| {
            let position = code.position(file, side, ix);
            let down = code.state.clone();
            let moved = code.state.clone();
            let dragged = position.clone();
            // A plain hit target: line numbers need no button chrome or state.
            this.child(
                div()
                    .id(("line", ix))
                    .test_support()
                    .w_full()
                    .h(code.row_height)
                    .px_1()
                    .flex()
                    .items_center()
                    .justify_end()
                    .text_size(code.font_size)
                    .text_color(cx.theme().muted_foreground)
                    .hover(|this| this.text_color(cx.theme().foreground))
                    .role(gpui::accesskit::Role::Button)
                    .aria_label(
                        t!(
                            "Diff.SelectLine",
                            side = side_label(side),
                            line = position.line()
                        )
                        .to_string(),
                    )
                    .child(position.line().to_string())
                    .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                        down.update(cx, |state, cx| {
                            state.begin_line_selection(
                                position.clone(),
                                event.modifiers.shift,
                                window,
                                cx,
                            )
                        })
                    })
                    .on_mouse_move(move |event, _, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            moved.update(cx, |state, cx| {
                                state.drag_line_selection(dragged.clone(), cx)
                            })
                        }
                    }),
            )
        })
        .into_any_element()
}

fn side_label(side: DiffSide) -> std::borrow::Cow<'static, str> {
    if side == DiffSide::Original {
        t!("Diff.Original")
    } else {
        t!("Diff.Modified")
    }
}

#[allow(clippy::too_many_arguments)]
fn render_cell(
    file: usize,
    side: DiffSide,
    ix: Option<usize>,
    other_ix: Option<usize>,
    changed: bool,
    code: Rc<CodePresentation>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let cell = v_flex()
        .w(if side == DiffSide::Original {
            code.column_width
        } else {
            code.modified_width
        })
        .min_w_0()
        .flex_shrink_0()
        .when(side == DiffSide::Original, |this| {
            this.border_r_1().border_color(cx.theme().border)
        })
        .when(ix.is_none(), |this| {
            this.bg(cx.theme().muted.opacity(0.3))
                .child(div().h(code.row_height))
        });
    let Some(ix) = ix else {
        return cell.into_any_element();
    };
    cell.id((
        if side == DiffSide::Original {
            "old"
        } else {
            "new"
        },
        ix,
    ))
    .child(code_line(
        file,
        side,
        ix,
        changed,
        code.clone(),
        [Some((side, Some(ix))), None],
        window,
        cx,
    ))
    .children(line_extras(
        file, side, ix, other_ix, changed, &code, window, cx,
    ))
    .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_unified_cell(
    file: usize,
    side: DiffSide,
    ix: usize,
    pair: (Option<usize>, Option<usize>),
    changed: bool,
    code: Rc<CodePresentation>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (original, modified) = pair;
    let single_column = code.files[file].is_single_column();
    // ideae patch: a file added or deleted, in split mode, takes the whole row.
    let one_column = single_column || (code.mode == DiffMode::Split && code.files[file].is_one_column());
    let counterpart = code.files[file].lines(side)[ix].counterpart();
    let other_ix = if side == DiffSide::Original {
        modified
    } else {
        original
    };
    let mut extras = line_extras(file, side, ix, counterpart, changed, &code, window, cx);
    if !changed && let Some(other_ix) = other_ix {
        extras.extend(line_annotations(
            file,
            side.other(),
            other_ix,
            &code,
            window,
            cx,
        ));
    }
    let gutters = if single_column {
        [Some((DiffSide::Modified, modified)), None]
    } else if one_column {
        // ideae patch (diff-review)
        [Some((side, if side == DiffSide::Original { original } else { modified })), None]
    } else {
        [
            Some((DiffSide::Original, original)),
            Some((DiffSide::Modified, modified)),
        ]
    };
    v_flex()
        // ideae patch (diff-review)
        .w(if one_column {
            code.content_width
        } else {
            code.column_width
        })
        .id((
            if side == DiffSide::Original {
                "old"
            } else {
                "new"
            },
            ix,
        ))
        .child(code_line(
            file,
            side,
            ix,
            changed,
            code.clone(),
            gutters,
            window,
            cx,
        ))
        .children(extras)
        .into_any_element()
}

/// Syntax colors with inline-change and selection emphasis layered over them.
#[allow(clippy::too_many_arguments)]
fn line_highlights(
    file: usize,
    side: DiffSide,
    ix: usize,
    changed: bool,
    selected: bool,
    // ideae patch (diff-review): tints
    tint: Hsla,
    code: &CodePresentation,
    cx: &App,
) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    let line = &code.files[file].lines(side)[ix];
    let presentation = code.presentations.get(file).and_then(Option::as_ref);
    let mut highlights = match presentation {
        Some(presentation) if code.syntax_highlight => {
            presentation.syntax_highlights(line, side, ix, cx.theme().highlight_theme.as_ref())
        }
        _ => Vec::new(),
    };
    if changed && let Some(presentation) = presentation {
        highlights.extend(presentation.inline_changes(line, side, ix).map(|range| {
            (
                range,
                HighlightStyle {
                    // ideae patch (diff-review): tints
                    background_color: Some(tint.opacity(0.3)),
                    ..Default::default()
                },
            )
        }));
    }
    if selected {
        highlights.push((
            0..line.display().len(),
            HighlightStyle {
                background_color: Some(cx.theme().selection),
                ..Default::default()
            },
        ));
    }
    // Supplied last so a span's fill and text color win over syntax, inline
    // emphasis and the selected-line fill; a live text selection is layered
    // later still, in CodeText.
    if let Some(spans) = code.span_highlights.at(&code.position(file, side, ix)) {
        for span in spans {
            let range = line.display_range(span.span());
            if range.is_empty() {
                continue;
            }
            highlights.push((
                range,
                HighlightStyle {
                    background_color: Some(
                        span.background()
                            .unwrap_or_else(|| cx.theme().warning.opacity(0.5)),
                    ),
                    color: span.foreground(),
                    underline: span.is_underlined().then(|| gpui::UnderlineStyle {
                        thickness: px(1.),
                        color: span.foreground(),
                        wavy: false,
                    }),
                    ..Default::default()
                },
            ));
        }
    }
    highlights
}

/// The add-annotation button, shown on hover and at the end of the selection.
fn add_annotation_button(
    file: usize,
    side: DiffSide,
    ix: usize,
    left: Pixels,
    code: &CodePresentation,
    cx: &App,
) -> Option<AnyElement> {
    let handler = code.on_add_annotation.clone()?;
    let position = code.position(file, side, ix);
    let range = code
        .selected_lines
        .clone()
        .filter(|_| code.is_selected(file, side, ix))
        .unwrap_or_else(|| {
            DiffLineRange::new(
                position.path().clone(),
                side,
                position.line(),
                position.line(),
            )
        });
    let at_selection_end = code
        .selected
        .as_ref()
        .is_some_and(|selected| selected.is_last(&code.files, file, side, ix));
    Some(
        div()
            .id(("add-annotation", ix))
            .test_support()
            .absolute()
            .top_0()
            .left(left)
            .size(code.row_height)
            .flex()
            .items_center()
            .justify_center()
            .rounded(cx.theme().radius)
            .bg(cx.theme().primary)
            .text_color(cx.theme().primary_foreground)
            .when(!at_selection_end, |this| {
                this.opacity(0.)
                    .group_hover("diff-line", |this| this.opacity(1.))
            })
            .role(gpui::accesskit::Role::Button)
            .aria_label(t!("Diff.AddAnnotation", line = position.line()).to_string())
            .child(Icon::new(IconName::Plus).xsmall())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| handler(&range, window, cx))
            .into_any_element(),
    )
}

#[allow(clippy::too_many_arguments)]
fn code_line(
    file: usize,
    side: DiffSide,
    ix: usize,
    changed: bool,
    code: Rc<CodePresentation>,
    gutters: [Option<(DiffSide, Option<usize>)>; 2],
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let document = &code.files[file];
    let line = &document.lines(side)[ix];
    let conflict_part = (document.status() == DiffFileStatus::Conflicted && changed)
        .then(|| {
            document
                .conflicts()
                .iter()
                .find(|conflict| conflict.source_lines().contains(&ix))
                .and_then(|conflict| conflict.part_of(ix))
        })
        .flatten();
    let status = if conflict_part.is_some() {
        conflict_tint(conflict_part, cx)
    } else if side == DiffSide::Original {
        code.change_colors.map_or(cx.theme().danger, |(_, removed)| removed)
    } else {
        code.change_colors.map_or(cx.theme().success, |(added, _)| added)
    };
    // ideae patch: the line's tint and its changed words', of a color of its
    // own where one is given.
    let fill = match code.change_fills {
        Some((added, removed)) if conflict_part.is_none() => if side == DiffSide::Original { removed } else { added },
        _ => status,
    };
    let selected = code.is_selected(file, side, ix)
        || (code.mode == DiffMode::Unified
            && !changed
            && gutters
                .iter()
                .flatten()
                .any(|(side, ix)| ix.is_some_and(|ix| code.is_selected(file, *side, ix))));
    // ideae patch (diff-review): tints
    let highlights = line_highlights(file, side, ix, changed, selected, fill, &code, cx);
    // An unchanged Unified row shows one source line for both sides; follow
    // the side a text selection started on so its offsets stay consistent.
    let (text_side, text_ix) = if code.mode == DiffMode::Unified
        && !changed
        && let Some((selected_file, selected_side, _)) =
            selection::selected_source_range(&code.selection, cx)
        && selected_file == file
        && selected_side != side
        && let Some(other_ix) = line.counterpart()
    {
        (selected_side, other_ix)
    } else {
        (side, ix)
    };
    let position = code.position(file, text_side, text_ix);
    let source_line = &document.lines(text_side)[text_ix];
    // Wrapped text must be one run to break across the column; unwrapped
    // long lines stay chunked to bound shaping and selection projection.
    let ranges: Vec<_> = if code.soft_wrap {
        vec![0..source_line.display().len()]
    } else {
        source_line.chunk_ranges().collect()
    };
    let split_offset = code
        .split_offset
        .filter(|_| code.mode == DiffMode::Split && !document.is_single_column());
    // A block container gives wrapped text a definite width to break at.
    let text = div()
        .map(|this| {
            if code.soft_wrap {
                this.w_full()
            } else {
                this.flex().flex_row().flex_shrink_0()
            }
        })
        .children(ranges.into_iter().enumerate().map(|(chunk_ix, range)| {
            CodeText::new(
                ("code", chunk_ix).into(),
                document.clone(),
                file,
                text_side,
                text_ix,
                range,
                highlights.clone(),
                code.selection.clone(),
                code.geometry.clone(),
            )
        }));
    let gutters_width = if code.line_number {
        code.gutter_width * gutters.iter().flatten().count() as f32
    } else {
        px(0.)
    };
    let indicator = match code.change_indicator {
        DiffChangeIndicator::Signs => div()
            .w_4()
            .flex_shrink_0()
            .text_color(if changed {
                status
            } else {
                cx.theme().muted_foreground
            })
            .child(match (changed && conflict_part.is_none(), side) {
                (false, _) => " ",
                (true, DiffSide::Original) => "−",
                (true, DiffSide::Modified) => "+",
            }),
        DiffChangeIndicator::Bars => div().w_4().h_full().flex_shrink_0().when(changed, |this| {
            this.child(div().w(px(3.)).h_full().bg(status))
        }),
        DiffChangeIndicator::None => div().w_2().flex_shrink_0(),
    };
    let hover_line = matches!(
        code.hover_highlight,
        DiffHoverHighlight::Line | DiffHoverHighlight::Both
    );
    let add_button = add_annotation_button(
        file,
        side,
        ix,
        gutters_width + code.lane_width + code.rem / 2.,
        &code,
        cx,
    );
    // Unified rows of unchanged lines carry both sides; either may be targeted.
    let positions: Vec<_> = gutters
        .iter()
        .flatten()
        .filter_map(|(side, ix)| ix.map(|ix| code.position(file, *side, ix)))
        .collect();
    let decoration = positions
        .iter()
        .find_map(|position| code.decorations.at(position))
        .filter(|_| !selected)
        .map(|decoration| {
            decoration
                .background()
                .unwrap_or_else(|| cx.theme().warning.opacity(0.2))
        });
    let marker_lane = code.gutter_marker_content.clone().map(|render| {
        let marker = positions
            .iter()
            .find_map(|position| code.gutter_markers.at(position));
        div()
            .id("marker-lane")
            .flex_shrink_0()
            .size(code.row_height)
            .flex()
            .items_center()
            .justify_center()
            // Keep presses on a marker from starting a text or line selection.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when_some(marker, |this, marker| {
                this.child(render(marker, window, cx))
            })
    });
    let source = div()
        .id("source")
        .test_support()
        .map(|this| {
            if code.soft_wrap {
                this.flex_1().min_w_0()
            } else {
                this.flex_shrink_0()
            }
        })
        .when_some(split_offset, |this, offset| this.relative().left(-offset))
        // A `Label` node is named by its value, not its label.
        .role(gpui::accesskit::Role::Label)
        .aria_value(source_line.text().clone())
        .aria_description(
            t!(
                if changed {
                    if side == DiffSide::Original {
                        "Diff.RemovedLine"
                    } else {
                        "Diff.AddedLine"
                    }
                } else {
                    "Diff.SourceLine"
                },
                side = side_label(text_side),
                line = position.line()
            )
            .to_string(),
        )
        .when_some(code.text_cursor, |this, cursor| this.cursor(cursor))
        .when(
            code.on_line_click.is_some() || code.on_text_click.is_some(),
            |this| {
                let position = position.clone();
                let line_click = code.on_line_click.clone();
                let text_click = code.on_text_click.clone();
                let geometry = code.geometry.clone();
                this.on_click(move |event, window, cx| {
                    // A drag selects text; only a stationary press is a click.
                    if let ClickEvent::Mouse(mouse) = event {
                        let moved = mouse.up.position - mouse.down.position;
                        if moved.x.abs() > px(3.) || moved.y.abs() > px(3.) {
                            return;
                        }
                        // The borrow ends before the handler runs: it
                        // may repaint, which rebuilds the geometry.
                        let hit = geometry.borrow().text_at(mouse.up.position);
                        if let (Some(handler), Some(hit)) = (&text_click, hit)
                            && handler(&hit, event, window, cx)
                        {
                            return;
                        }
                    }
                    if let Some(handler) = &line_click {
                        handler(&position, event, window, cx)
                    }
                })
            },
        )
        .child(text);
    h_flex()
        .id("line-row")
        .group("diff-line")
        .relative()
        .w_full()
        .px_2()
        .map(|this| {
            if code.soft_wrap {
                this.min_h(code.row_height)
                    .items_start()
                    .whitespace_normal()
            } else {
                this.h(code.row_height).whitespace_nowrap()
            }
        })
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(code.font_size)
        .line_height(code.row_height)
        .when(changed && code.change_background && !code.framed, |this| {
            this.bg(fill.opacity(code.change_tint))
        })
        // ideae patch: in a frame, the fill under the code alone, the line's
        // number bare and its bar before it, short of the row's right end.
        .when(changed && code.change_background && code.framed, |this| {
            this.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(8.) + gutters_width + px(6.))
                    .right(px(8.))
                    .bg(fill.opacity(code.change_tint)),
            )
        })
        // An overlay, so the change background shows through a translucent fill.
        .when_some(decoration, |this, background| {
            this.child(div().absolute().inset_0().bg(background))
        })
        .when(selected, |this| this.bg(cx.theme().selection))
        // ideae patch: the change at hand, a bar at the row's left edge.
        .when(code.is_current(file, side, ix), |this| {
            this.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(px(3.))
                    .bg(cx.theme().primary),
            )
        })
        .when(hover_line && !selected, |this| {
            this.hover(|this| this.bg(cx.theme().list_hover))
        })
        .when_some(code.on_line_hover.clone(), |this, handler| {
            let position = position.clone();
            this.on_hover(move |hovered, window, cx| {
                handler(hovered.then_some(&position), window, cx)
            })
        })
        .when(code.line_number, |this| {
            this.children(
                gutters
                    .into_iter()
                    .flatten()
                    .map(|(side, ix)| render_gutter(file, side, ix, &code, cx)),
            )
        })
        .children(marker_lane)
        .child(indicator)
        .map(|this| {
            if split_offset.is_some() {
                this.child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(source),
                )
            } else {
                this.child(source)
            }
        })
        .children(add_button)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn line_extras(
    file: usize,
    side: DiffSide,
    ix: usize,
    other_ix: Option<usize>,
    changed: bool,
    code: &CodePresentation,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let mut extras = Vec::new();
    let document = &code.files[file];
    let line = &document.lines(side)[ix];
    let ending = &document.source(side)[line.content_end()..line.source().end];
    let ending_only = changed && has_line_ending_change(document, side, ix, other_ix);
    if ending.is_empty() || ending_only {
        let label = if ending.is_empty() {
            t!("Diff.NoNewline").to_string()
        } else {
            format!("\\ {}", if ending == "\r\n" { "CRLF" } else { "LF" })
        };
        extras.push(
            div()
                .h_6()
                .px_3()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(label)
                .into_any_element(),
        );
    }
    extras.extend(line_annotations(file, side, ix, code, window, cx));
    extras
}

fn line_annotations(
    file: usize,
    side: DiffSide,
    ix: usize,
    code: &CodePresentation,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let position = code.position(file, side, ix);
    let ixs = code
        .annotations
        .lines
        .get(&position)
        .cloned()
        .unwrap_or_default();
    annotation_elements(&ixs, code, CardPlacement::resolve(code, cx), window, cx)
}

/// Keeps a line's annotation cards in the viewport, as [`HeaderPlacement`]
/// does for the header bar: in unified mode the row strip is as wide as the
/// longest line, and a full-width card would stretch with it and scroll
/// sideways. `None` while nothing scrolls sideways, or before the viewport
/// is measured; the card then fills its container.
#[derive(Clone, Copy)]
struct CardPlacement {
    /// Cancels the horizontal strip's offset so the card stays in the viewport.
    pin: Pixels,
    viewport: Pixels,
}

impl CardPlacement {
    fn resolve(code: &CodePresentation, cx: &App) -> Option<Self> {
        if code.mode != DiffMode::Unified || code.soft_wrap {
            return None;
        }
        let state = code.state.read(cx);
        let viewport = state.viewport().width;
        (viewport > px(0.)).then(|| Self {
            pin: -state.horizontal_scroll().offset().x,
            viewport,
        })
    }
}

fn annotation_elements(
    ixs: &[usize],
    code: &CodePresentation,
    placement: Option<CardPlacement>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let Some(render) = &code.annotation_content else {
        return Vec::new();
    };
    ixs.iter()
        .map(|ix| {
            let annotation = &code.annotations.items[*ix];
            // ideae patch: the row of a change's own buttons is no note to
            // read: it takes the height of its buttons and no frame.
            let slim = matches!(&annotation.id, ElementId::NamedInteger(name, _) if name.as_ref() == "hunk");
            // Nor is it as wide as the longest line, which would put its
            // buttons out of view: as wide as the column's share of the view.
            let in_view = code.viewport_width / if code.mode == DiffMode::Split { 2. } else { 1. };
            div()
                .id(annotation.id.clone())
                .map(|this| match placement {
                    Some(placement) => this.w(placement.viewport).ml(placement.pin),
                    // ideae patch (diff-review): a change's row of buttons as wide as its column's share of the view
                    None => this.w_full().when(slim && in_view > px(0.), |row| row.max_w(in_view)),
                })
                .px_3()
                .when(!slim, |row| {
                    row.py_3()
                        .border_t_1()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().muted.opacity(0.18))
                })
                .child(render(annotation, window, cx))
                .into_any_element()
        })
        .collect()
}

fn has_line_ending_change(
    file: &DiffFile,
    side: DiffSide,
    ix: usize,
    counterpart: Option<usize>,
) -> bool {
    counterpart.is_some_and(|counterpart| {
        let other_side = side.other();
        let line = &file.lines(side)[ix];
        let other = &file.lines(other_side)[counterpart];
        line.text() == other.text()
            && file.source(side)[line.content_end()..line.source().end]
                != file.source(other_side)[other.content_end()..other.source().end]
    })
}

#[cfg(test)]
mod copy_tests;
#[cfg(test)]
mod decoration_tests;
#[cfg(test)]
mod header_tests;
#[cfg(test)]
mod newline_tests;
#[cfg(test)]
mod pointer_tests;
#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod scroll_tests;
#[cfg(test)]
mod selection_tests;
#[cfg(test)]
mod tests;
