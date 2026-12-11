use super::{Appearance, FAMILIES, apply_everywhere, choose, init, set_color_blind, signals};
use gpui_kit::{Hsla, TestAppContext, component::Theme};

/// A color as eyes without red (protan) or green (deutan) cones see it: Machado, Oliveira and Fernandes (2009)
/// at full severity, in OKLab.
fn seen(color: Hsla, cones: [[f32; 3]; 3]) -> [f32; 3] {
    let c = color.to_rgb();
    let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let rgb = [linear(c.r), linear(c.g), linear(c.b)];
    let [r, g, b] = cones.map(|row| (row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2]).clamp(0., 1.));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_99 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s, 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s]
}

const DEUTAN: [[f32; 3]; 3] = [[0.367_322, 0.860_646, -0.227_968], [0.280_085, 0.672_501, 0.047_413], [-0.011_820, 0.042_940, 0.968_881]];
const PROTAN: [[f32; 3]; 3] = [[0.152_286, 1.052_583, -0.204_868], [0.114_503, 0.786_281, 0.099_216], [-0.003_882, -0.048_116, 1.051_998]];

/// How far apart two colors look to the eyes that tell them apart worse of the two.
fn apart(a: Hsla, b: Hsla) -> f32 {
    [DEUTAN, PROTAN]
        .map(|cones| {
            let (a, b) = (seen(a, cones), seen(b, cones));
            ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
        })
        .into_iter()
        .fold(f32::MAX, f32::min)
}

/// With Red and green apart, the signals that are drawn side by side (an agent's states; a check's or a
/// request's outcomes; what needs the user and what failed) differ as protan and deutan eyes see them, in every
/// theme; without it, the theme's own colors confuse them (0.002–0.01 apart where they are nearest).
#[gpui_kit::test]
fn red_and_green_apart(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        init(cx);
        set_color_blind(true);
        for family in &FAMILIES {
            choose(family.name, family.name, cx);
            for appearance in [Appearance::Light, Appearance::Dark] {
                apply_everywhere(appearance, cx);
                let (s, name) = (signals(cx), Theme::global(cx).theme_name().to_string());
                for (what, a, b, least) in [
                    ("idle and working", s.idle, s.working, 0.06),
                    ("idle and asks", s.idle, s.asks, 0.06),
                    ("idle and done", s.idle, s.good, 0.06),
                    ("working and asks", s.working, s.asks, 0.06),
                    ("working and done", s.working, s.good, 0.06),
                    ("asks and done", s.asks, s.good, 0.06),
                    ("passed and failed", s.good, s.bad, 0.1),
                    ("passed and pending", s.good, s.pending, 0.1),
                    ("failed and pending", s.bad, s.pending, 0.1),
                    ("asks and failed", s.asks, s.bad, 0.1),
                ] {
                    let seen = apart(a, b);
                    assert!(seen >= least, "{name}: {what} look alike to protan or deutan eyes ({seen:.3})");
                }
                let text = super::terminal_theme(cx);
                let color = |n: &str| -> Hsla {
                    let line = text.lines().find(|line| line.starts_with(&format!("palette = {n}="))).unwrap();
                    serde_json::from_value(serde_json::Value::String(line.rsplit('=').next().unwrap().to_string())).unwrap()
                };
                let (bg, least) = (Theme::global(cx).background, if family.name == "High Contrast" { 7. } else { 4.5 });
                for n in ["1", "2", "9", "10"] {
                    let read = super::contrast(color(n), bg);
                    assert!(read >= least - 0.01, "{name}: the terminal's color {n} reads at {read:.2}");
                }
                for (green, blue) in [("2", "4"), ("10", "12")] {
                    let seen = apart(color(green), color(blue));
                    assert!(seen >= 0.06, "{name}: the terminal's {green} and {blue} look alike to protan or deutan eyes ({seen:.3})");
                }
            }
        }
        set_color_blind(false);
    });
}
