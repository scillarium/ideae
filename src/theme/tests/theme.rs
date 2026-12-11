use super::{Appearance, BUILT_IN_FONTS, CODE_FONT, FAMILIES, apply_everywhere, choose, family, hex, init, set_code_font, terminal_appearance, terminal_colors};
use gpui_cn::terminal::TerminalColors;
use gpui_kit::{Hsla, TestAppContext};
use gpui_kit::component::{Theme, ThemeRegistry};

/// Every family is in its file under the names it is asked for, has a
/// light and a dark side of its own, and colors for the terminals; Air's
/// ground is darker than its background on either.
#[gpui_kit::test]
fn every_theme_has_both_sides_and_a_terminal_palette(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        init(cx);
        let mut grounds = Vec::new();
        for family in &FAMILIES {
            let themes = ThemeRegistry::global(cx).themes();
            assert!(themes.contains_key(family.light) && themes.contains_key(family.dark), "{}", family.name);
            choose(family.name, family.name, cx);
            assert_eq!(super::family(cx), family.name);
            for appearance in [Appearance::Light, Appearance::Dark] {
                apply_everywhere(appearance, cx);
                let theme = Theme::global(cx);
                assert_eq!(theme.mode.is_dark(), appearance == Appearance::Dark, "{}", family.name);
                let side = if appearance == Appearance::Dark { family.dark } else { family.light };
                assert_eq!(theme.theme_name().as_ref(), side);
                grounds.push(hex(theme.background));
                assert!(super::air_ground(cx).l < theme.background.l, "Air's plates are on a darker ground: {side}");
                let palette = format!("background = {}\nforeground = {}\n", hex(theme.background), hex(theme.foreground));
                assert!(TerminalColors::from_ghostty_theme(&palette).is_ok());
                let _ = terminal_colors(cx);
            }
        }
        assert!(grounds.chunks(2).all(|sides| sides[0] != sides[1]), "the light side and the dark draw on grounds of their own: {grounds:?}");
        choose("No such theme", "Gruvbox", cx);
        apply_everywhere(Appearance::Light, cx);
        assert_eq!(family(cx), "Ayu", "one not known is the first");
        apply_everywhere(Appearance::Dark, cx);
        assert_eq!((family(cx), Theme::global(cx).theme_name().as_ref()), ("Gruvbox", "Gruvbox Dark"), "each side its own family");
    });
}

/// A code font built in is taken as it is; one the machine lacks would
/// be drawn in a stand-in, so Fira Code stays. The look for one ends
/// after another was chosen: that one stays.
#[gpui_kit::test]
fn a_code_font_the_machine_lacks_is_fira_code(cx: &mut TestAppContext) {
    let code_font = |cx: &mut TestAppContext| cx.update(|cx| Theme::global(cx).mono_font_family.to_string());
    cx.update(|cx| {
        gpui_kit::init(cx);
        init(cx);
        set_code_font(BUILT_IN_FONTS[1], cx);
    });
    assert_eq!(code_font(cx), BUILT_IN_FONTS[1]);
    cx.update(|cx| set_code_font("No Such Mono", cx));
    assert_eq!(code_font(cx), CODE_FONT, "Fira Code while it is looked for");
    cx.run_until_parked();
    assert_eq!(code_font(cx), CODE_FONT, "and when it is not found");
    cx.update(|cx| {
        set_code_font("No Such Mono", cx);
        set_code_font(BUILT_IN_FONTS[1], cx);
    });
    cx.run_until_parked();
    assert_eq!(code_font(cx), BUILT_IN_FONTS[1], "the one chosen last");
}

/// What each theme's text is against what it is drawn on (WCAG's contrast), printed: `cargo test contrast_report -- --nocapture`.
#[gpui_kit::test]
fn contrast_report(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        init(cx);
        for family in &FAMILIES {
            choose(family.name, family.name, cx);
            for appearance in [Appearance::Light, Appearance::Dark] {
                apply_everywhere(appearance, cx);
                let t = Theme::global(cx);
                let bg = t.background;
                let pairs = [
                    ("fg", t.foreground, bg),
                    ("muted", t.muted_foreground, bg),
                    ("fg/input", t.foreground, bg.blend(t.input_background())),
                    ("fg/selected", t.foreground, bg.blend(t.list_active)),
                    ("fg/selection", t.foreground, bg.blend(t.selection)),
                    ("sidebar", t.sidebar_foreground, t.sidebar),
                    ("muted/sidebar", t.muted_foreground, t.sidebar),
                    ("primary btn", t.primary_foreground, t.primary),
                    ("danger", t.danger, bg),
                    ("warning", t.warning, bg),
                    ("success", t.success, bg),
                    ("info", t.info, bg),
                    ("red", t.red, bg),
                    ("green", t.green, bg),
                    ("yellow", t.yellow, bg),
                    ("blue", t.blue, bg),
                    ("magenta", t.magenta, bg),
                    ("border", bg.blend(t.border), bg),
                    ("input border", bg.blend(t.input), bg),
                    ("ring", bg.blend(t.ring), bg),
                    ("danger btn", t.danger_foreground, t.danger),
                    ("btn primary", t.button_primary_foreground, t.button_primary),
                    ("tab", t.tab_foreground, bg.blend(t.tab_bar)),
                ];
                let row: Vec<String> = pairs.iter().map(|(name, fg, on)| format!("{name} {:.1}", super::contrast(on.blend(*fg), *on))).collect();
                println!("{:<22} {}", t.theme_name(), row.join("  "));
                let s = super::signals(cx);
                let signals = [("asks", s.asks), ("working", s.working), ("good", s.good), ("bad", s.bad), ("pending", s.pending), ("merged", s.merged), ("accent", s.accent)];
                let row: Vec<String> = signals.iter().map(|(name, c)| format!("{name} {:.1}", super::contrast(*c, bg))).collect();
                println!("{:<22} signals: {}", "", row.join("  "));
            }
        }
    });
}

/// Every theme's text reads as WCAG asks (its signals, quieter text, a tab, a button's words) and a control's
/// edge shows, whatever the theme had them; a color already legible is left as it is.
#[gpui_kit::test]
fn every_theme_reads(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        init(cx);
        for (family, blind) in FAMILIES.iter().flat_map(|family| [(family, false), (family, true)]) {
            choose(family.name, family.name, cx);
            super::set_color_blind(blind);
            for appearance in [Appearance::Light, Appearance::Dark] {
                apply_everywhere(appearance, cx);
                let (s, t) = (super::signals(cx), Theme::global(cx));
                let (name, bg) = (format!("{}{}", t.theme_name(), if blind { " (red and green apart)" } else { "" }), t.background);
                let signal = if family.name == "High Contrast" { 7. } else { 4.5 };
                let on = |fg: Hsla, ground: Hsla| {
                    let ground = bg.blend(ground);
                    super::contrast(ground.blend(fg), ground)
                };
                let mut read = vec![
                    ("asks", on(s.asks, bg), signal),
                    ("working", on(s.working, bg), signal),
                    ("good", on(s.good, bg), signal),
                    ("bad", on(s.bad, bg), signal),
                    ("pending", on(s.pending, bg), signal),
                    ("merged", on(s.merged, bg), signal),
                    ("accent", on(s.accent, bg), signal),
                    ("muted", on(t.muted_foreground, bg), 4.5),
                    ("muted on the sidebar", on(t.muted_foreground, t.sidebar), 4.5),
                    ("a tab", on(t.tab_foreground, t.tab_bar), 4.5),
                    ("a field's edge", on(t.input, bg), 3.),
                    ("the focus ring", on(t.ring, bg), 3.),
                ];
                for (what, fg, fills) in [
                    ("primary", t.primary_foreground, [t.primary, t.primary_hover, t.primary_active]),
                    ("button primary", t.button_primary_foreground, [t.button_primary, t.button_primary_hover, t.button_primary_active]),
                    ("danger", t.danger_foreground, [t.danger, t.danger_hover, t.danger_active]),
                    ("button danger", t.button_danger_foreground, [t.button_danger, t.button_danger_hover, t.button_danger_active]),
                    ("success", t.success_foreground, [t.success, t.success_hover, t.success_active]),
                    ("warning", t.warning_foreground, [t.warning, t.warning_hover, t.warning_active]),
                    ("info", t.info_foreground, [t.info, t.info_hover, t.info_active]),
                ] {
                    read.push((what, fills.iter().map(|fill| on(fg, *fill)).fold(f32::MAX, f32::min), 4.5));
                }
                for (what, contrast, least) in read {
                    assert!(contrast >= least - 0.01, "{name} {what}: {contrast:.2}");
                }
                let mut again = t.colors;
                super::legible_colors(&mut again);
                assert!(again == t.colors, "{name}: a second pass changes nothing, or the theme's observer would never rest");
                if blind {
                    assert!(super::apart(&t.colors).is_none(), "{name}: red and green set apart once are apart");
                    assert!(super::apart(&t.highlight_theme.style.status).is_none(), "{name}: the editor's statuses too");
                    let (bad, good) = (s.bad.h * 360., s.good.h * 360.);
                    assert!(!(75. ..=165.).contains(&good) && (15. ..340.).contains(&bad), "{name}: no green, no red ({good:.0}, {bad:.0})");
                }
            }
        }
        super::set_color_blind(false);
    });
    let (white, red) = (gpui_kit::white(), gpui_kit::hsla(0., 0.8, 0.3, 1.));
    assert_eq!(super::legible(red, white, 4.5), red, "one dark enough on white is kept");
    let pale = gpui_kit::hsla(0.12, 0.9, 0.7, 1.);
    let made = super::legible(pale, white, 4.5);
    assert!((made.h, made.s) == (pale.h, pale.s) && made.l < pale.l && super::contrast(made, white) >= 4.49, "a pale one darkened, its hue kept");
}

/// Percent in Settings, a fraction of the font's cell for the terminal.
#[test]
fn a_terminal_s_cell_is_sized_by_percent() {
    let settings = crate::state::Settings { terminal_letter_spacing: 95, terminal_line_height: 103, ..Default::default() };
    let appearance = terminal_appearance(&settings);
    assert!((appearance.cell_width_adjust() + 0.05).abs() < 1e-6);
    assert!((appearance.cell_height_adjust() - 0.03).abs() < 1e-6);
    let plain = terminal_appearance(&crate::state::Settings::default());
    assert_eq!((plain.cell_width_adjust(), plain.cell_height_adjust()), (0., 0.));
    assert_eq!(plain.padding(), Some(gpui_kit::px(2.)), "as the theme had it");
}
