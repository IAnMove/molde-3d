use eframe::egui::*;

pub const CANVAS: Color32 = Color32::from_rgb(15, 18, 23);
pub const PANEL: Color32 = Color32::from_rgb(23, 27, 34);
pub const FIELD: Color32 = Color32::from_rgb(32, 38, 47);
pub const HOVER: Color32 = Color32::from_rgb(43, 52, 63);
pub const LINE: Color32 = Color32::from_rgb(49, 56, 66);
pub const TEXT: Color32 = Color32::from_rgb(235, 240, 245);
pub const DIM: Color32 = Color32::from_rgb(160, 172, 189);
pub const MUTED: Color32 = Color32::from_rgb(132, 146, 164);
pub const ACCENT: Color32 = Color32::from_rgb(91, 222, 184);
pub const DARK: Color32 = Color32::from_rgb(10, 43, 38);
pub const TEAL: Color32 = Color32::from_rgb(29, 61, 58);
pub const GOLD: Color32 = Color32::from_rgb(244, 181, 99);
pub const SILVER: Color32 = Color32::from_rgb(186, 201, 222);

pub fn style(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let mut strong = fonts.families[&FontFamily::Proportional].clone();
    for file in [
        "C:/Windows/Fonts/seguisb.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/liberation2/LiberationSans-Bold.ttf",
    ] {
        if let Ok(data) = std::fs::read(file) {
            fonts
                .font_data
                .insert("Semibold".into(), FontData::from_owned(data).into());
            strong.insert(0, "Semibold".into());
            break;
        }
    }
    fonts
        .families
        .insert(FontFamily::Name("heading".into()), strong);
    ctx.set_fonts(fonts);
    let mut v = Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = CANVAS;
    v.widgets.inactive.bg_fill = FIELD;
    v.widgets.inactive.weak_bg_fill = FIELD;
    v.widgets.hovered.bg_fill = HOVER;
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.active.fg_stroke = Stroke::new(1.5, ACCENT);
    v.selection.bg_fill = TEAL;
    v.selection.stroke = Stroke::new(1.5, ACCENT);
    v.window_stroke = Stroke::new(1., LINE);
    v.override_text_color = Some(TEXT);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(8., 7.);
        s.spacing.button_padding = vec2(9., 6.);
        s.animation_time = 0.1;
    });
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
pub fn border(p: &Painter, r: Rect, radius: u8, col: Color32) {
    p.rect_stroke(r, radius, Stroke::new(1., col), StrokeKind::Inside);
}
pub fn line(p: &Painter, a: Pos2, b: Pos2, color: Color32) {
    p.line_segment([a, b], Stroke::new(1., color));
}
pub fn label(
    p: &Painter,
    xy: Pos2,
    align: Align2,
    value: impl ToString,
    size: f32,
    color: Color32,
) {
    p.text(
        xy,
        align,
        value.to_string(),
        FontId::proportional(size),
        color,
    );
}
pub fn bold(p: &Painter, xy: Pos2, align: Align2, value: impl ToString, size: f32, color: Color32) {
    p.text(
        xy,
        align,
        value.to_string(),
        FontId::new(size, FontFamily::Name("heading".into())),
        color,
    );
}
pub fn num(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(if super::english() { ',' } else { '.' });
        }
        out.push(c);
    }
    out
}
pub fn dec(x: f64, places: usize) -> String {
    let digits = format!("{x:.places$}");
    if super::english() {
        digits
    } else {
        digits.replace('.', ",")
    }
}
pub fn pct(x: f64, places: usize) -> String {
    format!(
        "{}{}",
        dec(x, places),
        if super::english() { "%" } else { " %" }
    )
}
pub fn bytes(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{} MB", dec(n as f64 / 1e6, 2))
    } else {
        format!("{} kB", dec(n as f64 / 1e3, 1))
    }
}
pub fn ellipsis(p: &Painter, s: &str, width: f32, size: f32) -> String {
    if p.layout_no_wrap(s.to_owned(), FontId::proportional(size), TEXT)
        .size()
        .x
        <= width
    {
        return s.into();
    }
    let mut short = String::new();
    for c in s.chars() {
        short.push(c);
        if p.layout_no_wrap(short.clone(), FontId::proportional(size), TEXT)
            .size()
            .x
            > width - 18.
        {
            short.pop();
            break;
        }
    }
    short.push('…');
    short
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Open,
    Export,
    Cube,
    Wire,
    Texture,
    Heat,
    Regions,
    Link,
    Unlink,
    Frame,
    Grid,
    Chevron,
    Play,
    Info,
    Check,
    Chart,
    Sliders,
    Camera,
    Warning,
    More,
    Layers,
}
/// Trazos en una cuadrícula de 24 unidades. No se requieren fuentes de iconos.
pub fn glyph(p: &Painter, icon: Icon, c: Pos2, size: f32, col: Color32) {
    let pt = |x: f32, y: f32| c + vec2(x - 12., y - 12.) * (size / 24.);
    let stroke = Stroke::new((size / 12.).max(1.3), col);
    let path = |a: &[(u8, u8)]| {
        p.add(Shape::line(
            a.iter().map(|&(x, y)| pt(x as f32, y as f32)).collect(),
            stroke,
        ));
    };
    let circle = |x: f32, y: f32, r: f32| {
        p.circle_stroke(pt(x, y), r * size / 24., stroke);
    };
    let dot = |x: f32, y: f32| {
        p.circle_filled(pt(x, y), size / 13., col);
    };
    match icon {
        Icon::Cube | Icon::Wire | Icon::Layers => {
            path(&[
                (12, 2),
                (21, 7),
                (21, 17),
                (12, 22),
                (3, 17),
                (3, 7),
                (12, 2),
            ]);
            path(&[(3, 7), (12, 12), (21, 7)]);
            path(&[(12, 12), (12, 22)]);
            if icon == Icon::Wire {
                path(&[(3, 17), (12, 12), (21, 17)]);
                path(&[(12, 2), (12, 12)]);
            }
        }
        Icon::Texture => {
            circle(12., 12., 9.);
            path(&[(3, 12), (21, 12)]);
            path(&[
                (12, 3),
                (8, 7),
                (8, 17),
                (12, 21),
                (16, 17),
                (16, 7),
                (12, 3),
            ]);
        }
        Icon::Heat => {
            path(&[(9, 14), (9, 5), (10, 3), (14, 3), (15, 5), (15, 14)]);
            circle(12., 17., 4.5);
            path(&[(12, 17), (12, 9)]);
            dot(12., 17.);
        }
        Icon::Regions => {
            path(&[(3, 3), (10, 3), (10, 10), (3, 10), (3, 3)]);
            path(&[(14, 3), (21, 3), (21, 10), (14, 10), (14, 3)]);
            path(&[(3, 14), (10, 14), (10, 21), (3, 21), (3, 14)]);
            circle(17.5, 17.5, 3.5);
        }
        Icon::Open => {
            path(&[(2, 18), (2, 5), (9, 5), (11, 8), (20, 8), (20, 11)]);
            path(&[(2, 19), (5, 11), (22, 11), (19, 19), (2, 19)]);
        }
        Icon::Export => {
            path(&[(4, 14), (4, 20), (20, 20), (20, 14)]);
            path(&[(12, 3), (12, 15)]);
            path(&[(6, 9), (12, 3), (18, 9)]);
        }
        Icon::Link | Icon::Unlink => {
            path(&[(10, 7), (14, 3), (18, 3), (21, 6), (21, 10), (16, 15)]);
            path(&[(14, 17), (10, 21), (6, 21), (3, 18), (3, 14), (8, 9)]);
            if icon == Icon::Link {
                path(&[(8, 16), (16, 8)]);
            } else {
                path(&[(4, 3), (21, 20)]);
            }
        }
        Icon::Grid => {
            for q in [5, 12, 19] {
                path(&[(q, 2), (q, 22)]);
                path(&[(2, q), (22, q)]);
            }
        }
        Icon::Frame => {
            path(&[(3, 9), (3, 3), (9, 3)]);
            path(&[(15, 3), (21, 3), (21, 9)]);
            path(&[(21, 15), (21, 21), (15, 21)]);
            path(&[(9, 21), (3, 21), (3, 15)]);
            circle(12., 12., 3.);
        }
        Icon::Chevron => path(&[(5, 9), (12, 16), (19, 9)]),
        Icon::Play => {
            p.add(Shape::convex_polygon(
                vec![pt(6., 3.), pt(21., 12.), pt(6., 21.)],
                col,
                Stroke::NONE,
            ));
        }
        Icon::Info => {
            circle(12., 12., 9.);
            path(&[(12, 11), (12, 17)]);
            dot(12., 7.5);
        }
        Icon::Check => path(&[(3, 12), (9, 18), (21, 5)]),
        Icon::Chart => {
            path(&[(4, 4), (4, 20), (21, 20)]);
            path(&[(8, 16), (8, 10)]);
            path(&[(13, 16), (13, 4)]);
            path(&[(18, 16), (18, 7)]);
        }
        Icon::Sliders => {
            for (x, y) in [(7, 6), (16, 12), (10, 18)] {
                path(&[(2, y), (x - 2, y)]);
                circle(x as f32, y as f32, 2.);
                path(&[(x + 2, y), (22, y)]);
            }
        }
        Icon::Camera => {
            path(&[
                (2, 7),
                (7, 7),
                (9, 4),
                (15, 4),
                (17, 7),
                (22, 7),
                (22, 20),
                (2, 20),
                (2, 7),
            ]);
            circle(12., 13., 4.);
        }
        Icon::Warning => {
            path(&[(12, 2), (22, 20), (2, 20), (12, 2)]);
            path(&[(12, 8), (12, 14)]);
            dot(12., 17.);
        }
        Icon::More => {
            for x in [5., 12., 19.] {
                dot(x, 12.);
            }
        }
    }
}

pub fn logo(p: &Painter, origin: Pos2, size: f32) {
    let at = |x: f32, y: f32| origin + vec2(x, y) * size / 32.;
    let poly = |points: &[(f32, f32)], color| {
        p.add(Shape::convex_polygon(
            points.iter().map(|&(x, y)| at(x, y)).collect(),
            color,
            Stroke::NONE,
        ));
    };
    poly(&[(16., 0.), (31., 8.), (16., 16.), (1., 8.)], ACCENT);
    poly(
        &[(1., 11.), (14.5, 18.3), (14.5, 32.), (1., 24.5)],
        Color32::from_rgb(50, 165, 144),
    );
    poly(
        &[(17.5, 18.3), (31., 11.), (31., 24.5), (17.5, 32.)],
        Color32::from_rgb(125, 245, 208),
    );
    poly(&[(16., 6.), (21., 8.5), (16., 11.), (11., 8.5)], DARK);
}
pub fn icon_data() -> IconData {
    let mut rgba = vec![];
    for y in 0..64 {
        for x in 0..64 {
            let dx = (x as f32 - 31.5).abs();
            let dy = y as f32;
            let c = if dy < 32.
                && dx * 0.55 < (dy - 1.).min(31. - dy)
                && dx * 0.55 >= (dy - 12.).min(22. - dy)
            {
                ACCENT
            } else if dx > 3. && dx < 29. && dy > 37. - dx * 0.55 && dy < 65. - dx * 0.55 {
                if x > 32 {
                    ACCENT
                } else {
                    Color32::from_rgb(50, 165, 144)
                }
            } else {
                PANEL
            };
            rgba.extend(c.to_array());
        }
    }
    IconData {
        rgba,
        width: 64,
        height: 64,
    }
}
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Secondary,
    Ghost,
    Selected,
    Off,
}
pub fn button(
    ui: &mut Ui,
    r: Rect,
    id: impl std::hash::Hash,
    icon: Option<Icon>,
    title: &str,
    kind: Kind,
) -> Response {
    let response = ui.interact(
        r,
        ui.id().with(id),
        if kind == Kind::Off {
            Sense::hover()
        } else {
            Sense::click()
        },
    );
    let hot = response.hovered() && kind != Kind::Off;
    let (bg, fg) = match kind {
        Kind::Primary => (
            if hot {
                Color32::from_rgb(120, 235, 201)
            } else {
                ACCENT
            },
            DARK,
        ),
        Kind::Secondary => (if hot { HOVER } else { FIELD }, TEXT),
        Kind::Ghost => (
            if hot { FIELD } else { Color32::TRANSPARENT },
            if hot { TEXT } else { DIM },
        ),
        Kind::Selected => (TEAL, ACCENT),
        Kind::Off => (FIELD, MUTED),
    };
    let p = ui.painter();
    p.rect_filled(r, 6, bg);
    if kind == Kind::Secondary {
        border(p, r, 6, LINE);
    }
    let size = if r.height() < 31. { 12.5 } else { 14. };
    let text_width = p
        .layout_no_wrap(title.into(), FontId::proportional(size), fg)
        .size()
        .x;
    if let Some(i) = icon {
        glyph(
            p,
            i,
            r.center()
                - vec2(
                    if title.is_empty() {
                        0.
                    } else {
                        text_width * 0.5 + 5.
                    },
                    0.,
                ),
            17.,
            fg,
        );
    }
    if !title.is_empty() {
        let center = r.center() + vec2(if icon.is_some() { 12. } else { 0. }, 0.);
        if kind == Kind::Primary {
            bold(p, center, Align2::CENTER_CENTER, title, size - 0.5, fg);
        } else {
            label(p, center, Align2::CENTER_CENTER, title, size, fg);
        }
    }
    if hot {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}
