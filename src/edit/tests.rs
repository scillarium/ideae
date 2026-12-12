#[test]
fn what_changed_is_cut_at_whole_characters() {
    use super::changed_part;
    let part = |old: &str, new: &str| {
        let (from, to) = changed_part(old, new);
        let mut made = old.to_string();
        made.replace_range(from.clone(), new.get(to.clone()).unwrap());
        assert_eq!(made, new);
        (from, to)
    };
    assert_eq!(part("same", "same"), (4..4, 4..4));
    assert_eq!(part("ab", "aXb"), (1..1, 1..2));
    assert_eq!(part("aa", "aaa"), (2..2, 2..3));
    // Letters that share their first or last byte.
    part("é", "è");
    part("日本", "日木");
    part("😀", "😁");
    part("x😀y", "xy");
    part("Жя", "Ця");
    part("", "新");
    part("新", "");
}

#[test]
fn lines_keep_their_place_around_what_an_agent_wrote() {
    use super::LineShift;
    let shift = LineShift::of("a\nb\nc\nd\n", "a\nnew\nnewer\nb\nc\nd\n");
    assert_eq!((shift.row(0), shift.row(1), shift.row(3)), (0, 3, 5));
    let shift = LineShift::of("a\nb\nc\nd\n", "a\nX\nd\n");
    assert_eq!((shift.row(0), shift.row(3)), (0, 2));
    assert_eq!((shift.row(1), shift.row(2)), (1, 1), "a changed line stays inside what replaced it");
    let shift = LineShift::of("a\nb\nc\n", "a\nc\n");
    assert_eq!((shift.row(1), shift.row(2)), (1, 1));
    let same = LineShift::of("😀\nb", "😀\nb");
    assert_eq!(same.row(1), 1);
}

use super::*;

/// The text after the edit, with `|` at the ends of the selection.
fn after(text: &str, edit: Edit) -> String {
    let mut out = format!("{}{}{}", &text[..edit.range.start], edit.text, &text[edit.range.end..]);
    out.insert(edit.select.end, '|');
    if !edit.select.is_empty() {
        out.insert(edit.select.start, '|');
    }
    out
}

/// The text without its `|` marks, and the selection they mark.
fn marked(text: &str) -> (String, Range<usize>) {
    let start = text.find('|').unwrap();
    let rest = text[start + 1..].find('|').map(|i| start + i);
    (text.replace('|', ""), start..rest.unwrap_or(start))
}

fn run(text: &str, edit: impl Fn(&str, Range<usize>) -> Option<Edit>) -> Option<String> {
    let (text, selection) = marked(text);
    edit(&text, selection).map(|e| after(&text, e))
}

#[test]
fn deletes_lines() {
    let delete = |text: &str| run(text, |t, s| Some(delete_lines(t, s))).unwrap();
    assert_eq!(delete("one\ntw|o\nthree"), "one\nth|ree");
    assert_eq!(delete("one\ntwo long|\n3"), "one\n3|");
    assert_eq!(delete("one\ntw|o"), "on|e", "the last line takes its break with it");
    assert_eq!(delete("on|e"), "|");
    assert_eq!(delete("a\n|b\nc\n|d"), "a\n|d", "a selection ending at a line's start leaves that line");
}

#[test]
fn duplicates() {
    let duplicate = |text: &str| run(text, |t, s| Some(duplicate(t, s))).unwrap();
    assert_eq!(duplicate("one\ntw|o\nthree"), "one\ntwo\ntw|o\nthree");
    assert_eq!(duplicate("a |bc| d"), "a bc|bc| d");
}

#[test]
fn moves_lines() {
    assert_eq!(run("one\ntw|o\nthree", |t, s| move_lines(t, s, true)).as_deref(), Some("tw|o\none\nthree"));
    assert_eq!(run("one\ntw|o\nthree", |t, s| move_lines(t, s, false)).as_deref(), Some("one\nthree\ntw|o"));
    assert_eq!(run("o|ne\ntwo", |t, s| move_lines(t, s, true)), None);
    assert_eq!(run("one\ntw|o", |t, s| move_lines(t, s, false)), None);
    assert_eq!(run("a\n|b\nc|\nd", |t, s| move_lines(t, s, false)).as_deref(), Some("a\nd\n|b\nc|"), "a block moves as one");
}

#[test]
fn joins_lines() {
    assert_eq!(run("foo(|\n    bar,\n    baz)", join_lines).as_deref(), Some("foo(| bar,\n    baz)"));
    assert_eq!(run("on|e  \n\ntwo", join_lines).as_deref(), Some("one|\ntwo"), "nothing to put a space before");
    assert_eq!(run("|a\n  b\n  c|\nd", join_lines).as_deref(), Some("a b| c\nd"), "every line of a selection");
    assert_eq!(run("last|", join_lines), None);
}

#[test]
fn words_and_case() {
    assert_eq!(word_at("let my_var = 1", 6), Some(4..10));
    assert_eq!(word_at("a + b", 2), None);
    assert_eq!(run("let my|Var = 1", toggle_case).as_deref(), Some("let |MYVAR| = 1"));
    assert_eq!(run("let |MYVAR| = 1", toggle_case).as_deref(), Some("let |myvar| = 1"));
}

#[test]
fn rewrites_only_what_differs() {
    let edit = rewrite("let a = foo(a);\nrest", "let total = foo(total);\nrest", 17).unwrap();
    assert_eq!((edit.range.clone(), edit.text.as_str()), (4..13, "total = foo(total"));
    assert_eq!(edit.select, 25..25, "the cursor after the change moves with the text");
    assert_eq!(rewrite("één", "éen", 0).unwrap().range, 2..4, "never inside a character");
    assert_eq!(rewrite("same", "same", 2), None);
    assert_eq!(rewrite("ab", "aXb", 1).unwrap(), Edit { range: 1..1, text: "X".into(), select: 1..1 });
}

#[test]
fn lines_against_the_commit() {
    let committed = "one\ntwo\nthree\nfour\n";
    assert_eq!(line_changes(committed, committed), LineChanges::default());
    assert_eq!(line_changes(committed, "one\nnew\ntwo\nthree\nfour\n"), LineChanges { added: vec![1], ..Default::default() });
    assert_eq!(line_changes(committed, "one\nTWO\nthree\nfour\n"), LineChanges { changed: vec![1], ..Default::default() });
    assert_eq!(line_changes(committed, "one\nfour\n"), LineChanges { gone_before: vec![1], ..Default::default() });
    assert_eq!(line_changes(committed, "one\ntwo\nthree\n"), LineChanges { gone_before: vec![3], ..Default::default() }, "the end is gone");
    assert_eq!(line_changes("", "a\nb\n"), LineChanges { added: vec![0, 1], ..Default::default() });
    // A change knows the rows it had, for the gutter's popup to show them.
    let runs = change_runs(committed, "one\nTWO\nTHREE\nfour\nfive\n");
    assert_eq!(runs, [ChangeRun { old: 1..3, new: 1..3 }, ChangeRun { old: 4..4, new: 4..5 }]);
    let gone = change_runs(committed, "one\nfour\n");
    assert_eq!(gone, [ChangeRun { old: 1..3, new: 1..1 }]);
    assert!(gone[0].is_at(1) && !gone[0].is_at(0));
}

#[test]
fn hump_words() {
    use gpui_kit::base::input::{first_hump_end, last_hump_start};
    let (ends, starts) = (|w: &str| first_hump_end(w), |w: &str| last_hump_start(w));
    assert_eq!((ends("fooBarBaz"), starts("fooBarBaz")), (3, 6));
    assert_eq!((ends("XMLHttpRequest"), starts("XMLHttpRequest")), (3, 7));
    assert_eq!((ends("my_var_name"), starts("my_var_name")), (2, 7), "underscores are between the humps");
    assert_eq!((ends("item2Count"), starts("item2Count")), (5, 5));
    assert_eq!((ends("__init__"), starts("__init__")), (6, 2));
    assert_eq!((ends("plain"), starts("plain")), (5, 0));
    assert_eq!((ends("=>"), starts("=>")), (2, 0), "what is no name is one piece");
}

#[test]
fn next_occurrences() {
    let text = "ab cd ab cd ab";
    assert_eq!(next_occurrence(text, "ab", 2, 0), Some(6..8));
    assert_eq!(next_occurrence(text, "ab", 8, 0), Some(12..14));
    assert_eq!(next_occurrence(text, "ab", 14, 0), None, "back where it began");
    assert_eq!(next_occurrence(text, "ab", 14, 6), Some(0..2), "from the start again");
    assert_eq!(next_occurrence(text, "zz", 0, 0), None);
}

/// On a real editor: an edit goes in as one change and leaves the
/// selection asked for, and with hump words on the word keys stop at
/// the humps.
#[gpui_kit::test]
fn edits_and_hump_words_in_an_editor(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::input::{Editor, EditorState};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Bounds, Focusable as _, IntoElement, ParentElement as _, Point, Render, Styled as _, Window, WindowBounds, WindowOptions, div, px, size};

    struct Host(gpui_kit::Entity<EditorState>);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
            div().size_full().child(Editor::new(&self.0).h_full())
        }
    }
    cx.update(gpui_kit::init);
    let (handle, host) = crate::testing::open_window(cx, |cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(800.), px(400.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        gpui_kit::open_window(options, cx, move |window, cx| {
            let state = cx.new(|cx| EditorState::new(window, cx).language("rust").line_number(true));
            cx.new(|_| Host(state))
        })
    });
    let editor = cx.read(|cx| host.read(cx).0.clone());
    cx.update_window(handle, |_, window, cx| {
        editor.update(cx, |state, cx| state.set_value("let fooBarBaz = my_var;\nsecond\n", window, cx));
        // Duplicate the first line, as the editor's key does.
        let (text, selection) = editor.update(cx, |state, cx| {
            state.set_selected_range(4..4, cx);
            (state.text().to_string(), state.selected_range())
        });
        let edit = duplicate(&text, selection);
        editor.update(cx, |state, cx| {
            state.set_selected_range(edit.range, cx);
            state.replace(edit.text, window, cx);
            state.set_selected_range(edit.select.clone(), cx);
        });
        let state = editor.read(cx);
        assert_eq!(state.text().to_string(), "let fooBarBaz = my_var;\nlet fooBarBaz = my_var;\nsecond\n");
        assert_eq!(state.selected_range(), 28..28, "the cursor in the same column of the copy");

        // By word from the start of the name: whole words, then humps.
        let stops = |window: &mut Window, cx: &mut gpui_kit::App| {
            editor.update(cx, |state, cx| state.set_selected_range(4..4, cx));
            editor.read(cx).focus_handle(cx).focus(window, cx);
            window.render_frame(cx);
            let mut found = Vec::new();
            for _ in 0..3 {
                window.press(if cfg!(target_os = "macos") { "alt-right" } else { "ctrl-right" }, cx);
                found.push(editor.read(cx).selected_range().start);
            }
            found
        };
        gpui_kit::base::input::HUMP_WORDS.store(false, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(stops(window, cx), [13, 15, 22], "fooBarBaz, =, my_var");
        gpui_kit::base::input::HUMP_WORDS.store(true, std::sync::atomic::Ordering::Relaxed);
        let humps = stops(window, cx);
        gpui_kit::base::input::HUMP_WORDS.store(false, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(humps, [7, 10, 13], "foo, Bar, Baz");

        // The gutter and the scrollbar draw with marks on lines, between two and past the end.
        use gpui_kit::base::input::{GutterDecoration, OverviewRulerDecoration};
        let len = editor.read(cx).text().len();
        let marks = [(0..5, gpui_kit::green()), (24..30, gpui_kit::blue()), (48..48, gpui_kit::red()), (len..len, gpui_kit::red())];
        editor.update(cx, |state, cx| {
            state.create_gutter_decorations_collection(marks.iter().map(|(range, color)| GutterDecoration::new(range.clone()).with_color(*color)).collect(), cx);
            state.create_overview_ruler_decorations_collection(marks.iter().map(|(range, color)| OverviewRulerDecoration::new(range.clone()).with_color(*color)).collect(), cx);
        });
        window.render_frame(cx);
    })
    .unwrap();
}

/// How the lines of `now` differ from those of `committed`: by row, the
/// added ones, the changed ones, and the rows before which lines are gone
/// (the row after the last, when the end is gone).
#[derive(Debug, Default, PartialEq)]
struct LineChanges {
    added: Vec<usize>,
    changed: Vec<usize>,
    gone_before: Vec<usize>,
}

fn line_changes(committed: &str, now: &str) -> LineChanges {
    LineChanges::of(&change_runs(committed, now))
}

impl LineChanges {
    fn of(runs: &[ChangeRun]) -> Self {
        let mut found = LineChanges::default();
        for run in runs {
            match (run.old.is_empty(), run.new.is_empty()) {
                (true, _) => found.added.extend(run.new.clone()),
                (false, false) => found.changed.extend(run.new.clone()),
                (false, true) => found.gone_before.push(run.new.start),
            }
        }
        found
    }
}
