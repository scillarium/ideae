use super::{Kind, Sheet, is_page, rasterize};

fn cells(sheet: &Sheet) -> Vec<Vec<String>> {
    (0..sheet.lines()).map(|l| (0..sheet.columns).map(|c| sheet.cell(l, c).into_owned()).collect()).collect()
}

#[test]
fn a_csv_is_read_with_its_quotes_and_line_ends() {
    let sheet = Sheet::parse("a,b,c\r\n1,\"x, y\",\"say \"\"hi\"\"\"\n2,\"two\nlines\"\n".into(), None);
    assert_eq!(sheet.separator, b',');
    assert_eq!(cells(&sheet), [["a", "b", "c"], ["1", "x, y", "say \"hi\""], ["2", "two\nlines", ""]]);
    assert_eq!(sheet.rows(), 2);
}

#[test]
fn a_sorted_table_stays_sorted_as_its_text_changes() {
    let mut rows = super::SheetRows::new(std::sync::Arc::new(Sheet::parse("n,name\n10,b\n9,a\n,c\n".into(), None)));
    let names = |rows: &super::SheetRows| rows.order.iter().map(|&l| rows.sheet.cell(l as usize, 1).into_owned()).collect::<Vec<_>>();
    rows.sorted = Some((0, super::ColumnSort::Descending));
    rows.sort(0, super::ColumnSort::Descending);
    assert_eq!(names(&rows), ["b", "a", "c"], "by number, not by text; an empty cell last");
    rows.show(std::sync::Arc::new(Sheet::parse("n,name\n10,b\n9,a\n11,d\n".into(), None)));
    assert_eq!(names(&rows), ["d", "b", "a"]);
    rows.sorted = Some((1, super::ColumnSort::Ascending));
    rows.sort(1, super::ColumnSort::Ascending);
    assert_eq!(names(&rows), ["a", "b", "d"]);
}

#[test]
fn a_csv_s_separator_is_guessed_from_its_first_line() {
    assert_eq!(Sheet::parse("a;b;\"c,d\"\n1;2;3".into(), None).separator, b';');
    assert_eq!(Sheet::parse("one\n".into(), None).separator, b',');
    let tsv = Sheet::parse("a\tb\n1,5\t2".into(), Some(b'\t'));
    assert_eq!(cells(&tsv), [["a", "b"], ["1,5", "2"]]);
}

#[test]
fn a_line_with_fewer_cells_has_empty_ones_and_no_last_newline_is_needed() {
    let sheet = Sheet::parse("a,b,c\n1".into(), None);
    assert_eq!(cells(&sheet), [["a", "b", "c"], ["1", "", ""]]);
    assert_eq!(Sheet::parse(String::new().into(), None).lines(), 0);
}

#[test]
fn an_svg_is_drawn_sharp_and_a_broken_one_says_why() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="8"><rect width="16" height="8" fill="red"/></svg>"#;
    let picture = rasterize(svg, std::path::Path::new("/"), super::PREVIEW_PIXELS, None).unwrap();
    assert_eq!(picture.size, (16., 8.));
    assert_eq!(picture.pixels, (1024, 512), "a small icon is drawn large enough to be shown larger");
    let frame = picture.image.as_bytes(0).unwrap();
    assert_eq!(&frame[..4], &[0, 0, 255, 255], "red, in BGRA");
    assert!(rasterize("<svg", std::path::Path::new("/"), super::PREVIEW_PIXELS, None).is_err());
}

#[test]
fn a_mermaid_diagram_is_drawn_in_the_app_s_colors_and_a_broken_one_says_why() {
    let gray = |n: u8| format!("#{n:02x}{n:02x}{n:02x}");
    let colors = super::DiagramColors {
        dark: true,
        background: "#101010".into(),
        text: gray(0xee),
        muted_text: gray(0x99),
        border: gray(0x33),
        fill: gray(0x22),
        fill_alt: gray(0x2a),
        cluster: gray(0x18),
        note: gray(0x30),
        note_border: gray(0x60),
        charts: ["#ff0000", "#00ff00", "#0000ff", "#ffff00", "#00ffff", "#ff00ff"].map(String::from),
    };
    let svg = super::mermaid_svg("flowchart LR\n  A[Open] --> B{Drawn?}", &colors).unwrap();
    assert!(svg.contains("#101010") && svg.contains("#222222") && svg.contains("Open"), "the app's background and fill: {svg}");
    let pie = super::mermaid_svg("pie\n  \"a\" : 1\n  \"b\" : 2", &colors).unwrap();
    assert!(pie.contains("#ff0000") && pie.contains("#00ff00"), "slices in the theme's chart colors: {pie}");
    let picture = rasterize(&svg, std::path::Path::new(""), super::DIAGRAM_PIXELS, None).unwrap();
    assert!(picture.size.0 > 50. && picture.pixels.0 as f32 >= picture.size.0 * 1.9);
    assert!(super::mermaid_svg("flowchart LR\n  A -->", &colors).is_err());
    // Subgraphs of unconnected nodes of two widths: the narrower ones of all groups once came first, the groups overlapped.
    let groups = "graph TB\n  subgraph \"One Group\"\n    A1[First]\n    A2[Second]\n    A3[Third]\n    A4[Fourth]\n  end\n  subgraph \"Two Group\"\n    B1[First]\n    B2[Second]\n    B3[Third]\n    B4[Fourth]\n    B5[Fifth]\n  end\n  subgraph \"Three Group\"\n    C1[First]\n    C2[Second]\n    C3[Third]\n    C4[Fourth]\n  end\n  subgraph \"Four Group\"\n    D1[First]\n    D2[Second]\n    D3[Third]\n  end\n";
    assert!(super::mermaid_svg(groups, &colors).unwrap().contains("Four Group"));
}

#[test]
fn current_color_is_the_theme_s_text_unless_the_svg_names_its_own() {
    let icon = |root: &str| format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2" {root}><rect width="2" height="2" fill="currentColor"/></svg>"#);
    let first = |svg: &str| rasterize(svg, std::path::Path::new("/"), 2.0..=2.0, Some("#00ff00")).unwrap().image.as_bytes(0).unwrap()[..4].to_vec();
    assert_eq!(first(&icon("")), [0, 255, 0, 255], "the ink, in BGRA");
    assert_eq!(first(&icon(r##"color="#ff0000""##)), [0, 0, 255, 255], "its own");
    assert_eq!(first(&icon(r##"style="color: #ff0000""##)), [0, 0, 255, 255]);
    assert!(!super::names_its_color(&icon(r#"stop-color="red" data-color-x="1""#)));
}

#[gpui_kit::test]
fn a_theme_s_diagram_colors_are_made_once_until_it_changes(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        let (first, a) = super::DiagramColors::current(cx);
        let (again, b) = super::DiagramColors::current(cx);
        assert!(std::sync::Arc::ptr_eq(&first, &again) && a == b);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Light, None, cx);
        let (light, c) = super::DiagramColors::current(cx);
        assert!(light.background != first.background && c != a);
    });
}

#[test]
fn what_is_drawn_and_what_is_a_page() {
    assert_eq!(Kind::of(std::path::Path::new("flow.mmd")), Some(Kind::Mermaid));
    assert_eq!(Kind::of(std::path::Path::new("a/README.MD")), Some(Kind::Markdown));
    assert_eq!(Kind::of(std::path::Path::new("logo.svg")), Some(Kind::Svg));
    assert_eq!(Kind::of(std::path::Path::new("d.tsv")), Some(Kind::Table(Some(b'\t'))));
    assert_eq!(Kind::of(std::path::Path::new("main.rs")), None);
    assert!(is_page(std::path::Path::new("index.html")) && !is_page(std::path::Path::new("a.svg")));
}
