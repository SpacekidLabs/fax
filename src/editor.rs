//! FAX's window (fax#5, fax#8): the received pages print on two strips of thermal paper
//! (left and right line) as the sound plays, newest line at the print head on top. Each
//! line is a few milliseconds of the waveform, left to right. Under them the knobs, in
//! three boxes: scanner, line (with the FAX / PHONE switch), out. Preset header:
//! ‹ preset › Save / Random, like the sister plugins.
//!
//! Laid out at 900 × 560 points and zoomed to the window.

use crate::presets::{self, Library, Preset, FACTORY};
use crate::update_check::{BannerStyle, UpdateCheck};
use crate::{FaxParams, LineKind, Shared, PAPER_DOTS};
use nih_plug::prelude::*;
use nih_plug_egui::{create_egui_editor, egui::*, EguiState};
use std::sync::{atomic::Ordering::Relaxed, Arc};
use std::time::Duration;

pub const WIDTH: f32 = 900.;
pub const HEIGHT: f32 = 560.;
const MIN_WIDTH: f32 = 720.;
const MAX_WIDTH: f32 = 1800.;

// Family colours (as GENDY / BIRD).
const BG: Color32 = Color32::from_rgb(251, 247, 229);
const PANEL: Color32 = Color32::from_rgb(240, 237, 226);
const INK: Color32 = Color32::from_rgb(24, 35, 42);
const MUTED: Color32 = Color32::from_rgb(110, 118, 120);
const BLUE: Color32 = Color32::from_rgb(125, 215, 247);
const CORAL: Color32 = Color32::from_rgb(255, 165, 132);
const MINT: Color32 = Color32::from_rgb(166, 244, 183);
const RED: Color32 = Color32::from_rgb(214, 84, 60);
/// The SpaceKidLabs logo's orange.
// Thermal paper and its ink.
const PAPER: Color32 = Color32::from_rgb(246, 245, 240);
const THERMAL: Color32 = Color32::from_rgb(38, 42, 56);

// ---------------------------------------------------------------- layout
/// Top bar: the preset slip centred on the window, FAX | PHONE beside it, Save and Random apart.
const PRESET: [f32; 4] = [300., 13., 300., 44.];
const LINE_SW: [f32; 4] = [628., 21., 144., 28.];
const SAVE: [f32; 4] = [796., 17., 38., 36.];
const RANDOM: [f32; 4] = [842., 17., 38., 36.];
const STRIPS: [[f32; 4]; 2] = [[36., 80., 400., 296.], [464., 80., 400., 296.]];
/// Paper lines shown (each 2 pt tall would be 148; 1.5 pt → about a second of sound).
const SHOWN: usize = 196;
const BOX_Y: f32 = 396.;
const BOX_H: f32 = 148.;
const KNOB_Y: f32 = 462.;

#[derive(Default)]
enum Popup {
    #[default]
    None,
    Menu,
    Save(String),
}

struct View {
    paper: [Option<TextureHandle>; 2],
    pixels: Vec<Color32>,
    line: [bool; PAPER_DOTS],
    library: Library,
    popup: Popup,
    /// The preset as loaded, to tell when a knob has moved since.
    loaded: Option<Preset>,
    rng: crate::fax::Rng,
    #[cfg(feature = "demo")]
    demo_applied: bool,
}

pub fn create(p: Arc<FaxParams>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    let window = p.editor_state.clone();
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(1);
    let view = View {
        paper: [None, None],
        pixels: vec![PAPER; PAPER_DOTS * SHOWN],
        line: [false; PAPER_DOTS],
        library: Library::user(),
        popup: Popup::None,
        loaded: None,
        rng: crate::fax::Rng::new(seed),
        #[cfg(feature = "demo")]
        demo_applied: false,
    };
    create_egui_editor(
        p.editor_state.clone(),
        (
            view,
            UpdateCheck::new("fax", "FAX", env!("CARGO_PKG_VERSION")),
        ),
        |ctx, (view, _)| opened(ctx, view),
        move |ctx, setter, (view, update)| {
            ctx.request_repaint_after(Duration::from_millis(30));
            let zoom = zoom_for(window.size().0);
            if (ctx.zoom_factor() - zoom).abs() > f32::EPSILON {
                ctx.set_zoom_factor(zoom);
            }
            #[cfg(feature = "demo")]
            if !view.demo_applied {
                view.demo_applied = true;
                if let Some(q) = std::env::var("FAX_PRESET")
                    .ok()
                    .and_then(|n| FACTORY.iter().find(|q| q.name == n))
                {
                    presets::apply(setter, &p, q);
                }
            }
            if view.loaded.is_none() {
                let name = p
                    .preset
                    .read()
                    .map(|n| n.trim_end_matches('*').to_string())
                    .unwrap_or_default();
                view.loaded = find(&view.library, &name).or_else(|| Some(presets::capture(&p)));
            }
            paint_paper(ctx, &shared, view);
            CentralPanel::default()
                .frame(Frame::NONE.fill(BG))
                .show(ctx, |ui| show(ui, setter, &p, &shared, view));
            resize_corner(ctx, &window);
            update.show(
                ctx,
                BannerStyle {
                    fill: PANEL,
                    ink: INK,
                    accent: RED,
                    line: MUTED,
                },
            );
        },
    )
}

fn find(library: &Library, name: &str) -> Option<Preset> {
    FACTORY
        .iter()
        .find(|q| q.name == name)
        .cloned()
        .or_else(|| {
            library
                .entries
                .iter()
                .find(|e| e.name == name)
                .map(|e| e.preset.clone())
        })
}

/// Each time the window opens. The host closes it and opens another, with an egui context of its own, but what
/// this plugin keeps for its window stays: pictures made for the old window aren't in the new one, so they are made again.
fn opened(ctx: &Context, view: &mut View) {
    view.paper = [None, None];
    style(ctx);
}

fn style(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "grotesk".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/space-grotesk-latin-700-normal.ttf"
        ))),
    );
    fonts.font_data.insert(
        "jbmono".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/jetbrains-mono-latin-500-normal.ttf"
        ))),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "grotesk".into());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "jbmono".into());
    // Space Mono, only for the SpaceKidLabs logo.
    fonts.font_data.insert(
        "mono".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/space-mono-latin-400-normal.ttf"
        ))),
    );
    fonts
        .families
        .insert(FontFamily::Name("mono".into()), vec!["mono".into()]);
    ctx.set_fonts(fonts);
    let mut style = (*ctx.style()).clone();
    style.visuals = Visuals::light();
    style.visuals.override_text_color = Some(INK);
    style.visuals.panel_fill = BG;
    style.visuals.window_fill = BG;
    style.visuals.window_stroke = Stroke::new(1.5, INK);
    style.visuals.extreme_bg_color = Color32::WHITE;
    style.visuals.selection.bg_fill = BLUE;
    style.visuals.selection.stroke = Stroke::new(1., INK);
    ctx.set_style(style);
}

/// The paper strips as textures: the newest SHOWN lines, newest on top.
fn paint_paper(ctx: &Context, shared: &Shared, view: &mut View) {
    let printed = shared.printed.load(Relaxed);
    for ch in 0..2 {
        for row in 0..SHOWN {
            let px = &mut view.pixels[row * PAPER_DOTS..(row + 1) * PAPER_DOTS];
            if (row as u64) < printed {
                shared.line(ch, printed - 1 - row as u64, &mut view.line);
                for (o, &ink) in px.iter_mut().zip(view.line.iter()) {
                    *o = if ink { THERMAL } else { PAPER };
                }
            } else {
                px.fill(PAPER);
            }
        }
        let image = ColorImage {
            size: [PAPER_DOTS, SHOWN],
            pixels: view.pixels.clone(),
        };
        match &mut view.paper[ch] {
            Some(t) => t.set(image, TextureOptions::NEAREST),
            None => {
                view.paper[ch] =
                    Some(ctx.load_texture(format!("paper{ch}"), image, TextureOptions::NEAREST))
            }
        }
    }
}

/// Points → this frame's screen.
struct At(Vec2);
impl At {
    fn r(&self, [x, y, w, h]: [f32; 4]) -> Rect {
        Rect::from_min_size(pos2(x, y) + self.0, vec2(w, h))
    }
    fn p(&self, x: f32, y: f32) -> Pos2 {
        pos2(x, y) + self.0
    }
}

fn mono(ui: &Ui, pos: Pos2, align: Align2, s: &str, size: f32, color: Color32) -> Rect {
    ui.painter()
        .text(pos, align, s, FontId::monospace(size), color)
}

/// A square icon button: white with an ink edge, Panel on hover, Blue while held.
fn icon_button(ui: &Ui, rect: Rect, id: &str, draw: fn(&Ui, Pos2, f32, Color32)) -> Response {
    let r = ui.interact(rect, Id::new(id), Sense::click());
    let fill = if r.is_pointer_button_down_on() {
        BLUE
    } else if r.hovered() {
        PANEL
    } else {
        Color32::WHITE
    };
    ui.painter()
        .rect(rect, 4, fill, Stroke::new(1.5, INK), StrokeKind::Inside);
    draw(ui, rect.center(), 17., INK);
    if r.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    r
}

/// A floppy disk: Save.
fn floppy_icon(ui: &Ui, c: Pos2, size: f32, col: Color32) {
    let h = size / 2.;
    let pt = |x: f32, y: f32| c + vec2(x, y);
    let st = Stroke::new(1.6, col);
    ui.painter().add(Shape::closed_line(
        vec![
            pt(-h, -h),
            pt(h * 0.45, -h),
            pt(h, -h * 0.45),
            pt(h, h),
            pt(-h, h),
        ],
        st,
    ));
    ui.painter().rect_filled(
        Rect::from_min_size(pt(-h * 0.5, -h), vec2(h * 0.9, h * 0.6)),
        0,
        col,
    );
    ui.painter().rect_stroke(
        Rect::from_min_size(pt(-h * 0.6, h * 0.15), vec2(h * 1.2, h * 0.85)),
        0,
        st,
        StrokeKind::Inside,
    );
}

/// A die showing five: Random.
fn die_icon(ui: &Ui, c: Pos2, size: f32, col: Color32) {
    ui.painter().rect_stroke(
        Rect::from_center_size(c, vec2(size, size)),
        3,
        Stroke::new(1.6, col),
        StrokeKind::Inside,
    );
    let d = size * 0.26;
    for (dx, dy) in [(-d, -d), (d, -d), (0., 0.), (-d, d), (d, d)] {
        ui.painter()
            .circle_filled(c + vec2(dx, dy), size * 0.085, col);
    }
}

fn show(ui: &mut Ui, setter: &ParamSetter, p: &FaxParams, shared: &Shared, view: &mut View) {
    let at = At(ui.max_rect().min.to_vec2());

    // ---- title, a hairline, the SpaceKidLabs logo in one ink colour, nothing after it
    let cy = 33.;
    let fax = ui.painter().text(
        at.p(30., cy),
        Align2::LEFT_CENTER,
        "FAX",
        FontId::proportional(30.),
        INK,
    );
    let rule = fax.max.x - at.0.x + 12.;
    ui.painter().line_segment(
        [at.p(rule, cy - 13.), at.p(rule, cy + 13.)],
        Stroke::new(1., INK.gamma_multiply(0.45)),
    );
    spacekidlabs(ui, at.p(rule + 11., cy), 0.38, INK, INK);

    header(ui, &at, setter, p, view);

    // ---- paper
    let stereo = shared.channels.load(Relaxed) >= 2;
    let strips: Vec<(usize, Rect, &str)> = if stereo {
        vec![
            (0, at.r(STRIPS[0]), "LEFT LINE"),
            (1, at.r(STRIPS[1]), "RIGHT LINE"),
        ]
    } else {
        vec![(
            0,
            Rect::from_center_size(
                at.p(WIDTH / 2., STRIPS[0][1] + STRIPS[0][3] / 2.),
                vec2(STRIPS[0][2], STRIPS[0][3]),
            ),
            "LINE",
        )]
    };
    for (ch, rect, label) in strips {
        mono(
            ui,
            rect.left_top() + vec2(0., -7.),
            Align2::LEFT_BOTTOM,
            label,
            9.,
            MUTED,
        );
        if let Some(t) = &view.paper[ch] {
            ui.painter().image(
                t.id(),
                rect,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        ui.painter()
            .rect_stroke(rect, 0, Stroke::new(1., MUTED), StrokeKind::Outside);
        // The print head: where the newest line comes out.
        ui.painter()
            .line_segment([rect.left_top(), rect.right_top()], Stroke::new(3., INK));
        // Each line is a slice of time, left to right.
        let ms = f32::from_bits(shared.line_ms.load(Relaxed));
        mono(
            ui,
            rect.left_bottom() + vec2(0., 5.),
            Align2::LEFT_TOP,
            "TIME →",
            8.,
            MUTED,
        );
        if ms > 0. {
            mono(
                ui,
                rect.right_bottom() + vec2(0., 5.),
                Align2::RIGHT_TOP,
                &format!("ONE LINE = {ms:.1} ms"),
                8.,
                MUTED,
            );
        }
    }

    // ---- knobs
    let boxes: [(&str, [f32; 2], Color32); 3] = [
        ("SCANNER", [20., 200.], BLUE),
        ("LINE", [232., 436.], CORAL),
        ("OUT", [680., 200.], MINT),
    ];
    for (title, [x, w], _) in boxes {
        let r = at.r([x, BOX_Y, w, BOX_H]);
        ui.painter()
            .rect(r, 6, PANEL, Stroke::new(1.5, INK), StrokeKind::Inside);
        mono(
            ui,
            r.left_top() + vec2(12., 14.),
            Align2::LEFT_CENTER,
            title,
            10.,
            INK,
        );
    }
    let phone = p.line.value() == LineKind::Phone;
    let pct = |f: &FloatParam| format!("{:.0} %", f.value());
    let knobs: [(&FloatParam, &str, f32, Color32, String, &str); 8] = [
        (
            &p.dither,
            "DITHER",
            70.,
            BLUE,
            pct(&p.dither),
            "Hard threshold (0 %) to dotted dither (100 %)",
        ),
        (
            &p.resolution,
            "RESOLUTION",
            170.,
            BLUE,
            resolution_text(p.resolution.value(), phone),
            "Coarse (0 %) to Fine (100 %): dots per line, so fewer dots = a lower sample rate",
        ),
        (
            &p.noise,
            "LINE NOISE",
            287.,
            CORAL,
            pct(&p.noise),
            "Hiss and crackle on the line: flipped dots",
        ),
        (
            &p.dropouts,
            "DROPOUTS",
            396.,
            CORAL,
            pct(&p.dropouts),
            "The line cuts out: blank tears, and the receiver loses its place",
        ),
        (
            &p.skew,
            "SKEW",
            505.,
            CORAL,
            pct(&p.skew),
            "The receiver's clock drifts: each line starts in the wrong place, so the page slants",
        ),
        (
            &p.feed,
            "PAPER FEED",
            614.,
            CORAL,
            pct(&p.feed),
            "The paper motor slips: lines repeat or are skipped",
        ),
        (
            &p.mix,
            "MIX",
            730.,
            MINT,
            pct(&p.mix),
            "Dry (0 %) to what came back (100 %)",
        ),
        (
            &p.output,
            "OUTPUT",
            830.,
            MINT,
            format!("{:+.1} dB", nih_plug::util::gain_to_db(p.output.value())),
            "Output level",
        ),
    ];
    for (param, label, x, color, value, hint) in knobs {
        knob(
            ui,
            setter,
            param,
            at.p(x, KNOB_Y),
            label,
            &value,
            color,
            hint,
        );
    }
}

fn resolution_text(v: f32, phone: bool) -> String {
    let (len, rate) = if phone { (64, 8000.) } else { (256, 48_000.) };
    format!("{}/{len} dots", crate::fax::dots_for(v / 100., len, rate))
}

/// FAX | PHONE: one white panel, the chosen side an inset ink pill. Click anywhere to flip.
fn line_switch(ui: &Ui, setter: &ParamSetter, p: &FaxParams, rect: Rect) {
    let phone = p.line.value() == LineKind::Phone;
    let resp = ui.interact(rect, Id::new("line"), Sense::click());
    let half = rect.width() / 2.;
    let halves = [
        Rect::from_min_size(rect.min, vec2(half, rect.height())),
        Rect::from_min_size(rect.min + vec2(half, 0.), vec2(half, rect.height())),
    ];
    ui.painter().rect(
        rect,
        6,
        if resp.hovered() {
            PANEL
        } else {
            Color32::WHITE
        },
        Stroke::new(1.5, INK),
        StrokeKind::Inside,
    );
    ui.painter()
        .rect_filled(halves[phone as usize].shrink(3.), 4, INK);
    for (i, label) in ["FAX", "PHONE"].into_iter().enumerate() {
        let on = i == phone as usize;
        mono(
            ui,
            halves[i].center(),
            Align2::CENTER_CENTER,
            label,
            10.5,
            if on { BG } else { INK },
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if resp.clicked() {
        let to = if phone {
            LineKind::Fax
        } else {
            LineKind::Phone
        };
        setter.begin_set_parameter(&p.line);
        setter.set_parameter(&p.line, to);
        setter.end_set_parameter(&p.line);
    }
    resp.on_hover_text(if phone {
        "PHONE: squeezed through an 8 kHz phone line first, narrow and gritty. Click for FAX."
    } else {
        "FAX: a wide fax line, the whole sound faxed. Click for PHONE."
    });
}

fn header(ui: &mut Ui, at: &At, setter: &ParamSetter, p: &FaxParams, view: &mut View) {
    let name = p.preset.read().map(|n| n.clone()).unwrap_or_default();
    let clean = name.trim_end_matches('*').to_string();
    let dirty = view
        .loaded
        .as_ref()
        .is_some_and(|q| differs(q, &presets::capture(p)));
    let shown = if clean.is_empty() {
        "(no preset)".to_string()
    } else if dirty {
        format!("{clean} *")
    } else {
        clean.clone()
    };

    let names: Vec<String> = FACTORY
        .iter()
        .map(|q| q.name.to_string())
        .chain(view.library.entries.iter().map(|e| e.name.clone()))
        .collect();
    let idx = names.iter().position(|n| *n == clean);
    let step = |d: isize| {
        (idx.map_or(if d > 0 { -1 } else { 0 }, |i| i as isize) + d)
            .rem_euclid(names.len() as isize) as usize
    };

    // ‹ name ›: the preset slip, centred on the window
    let count = match idx {
        Some(i) if i < FACTORY.len() => format!("FACTORY · {} / {}", i + 1, FACTORY.len()),
        Some(i) => format!(
            "YOURS · {} / {}",
            i + 1 - FACTORY.len(),
            names.len() - FACTORY.len()
        ),
        None => "NO PRESET".to_string(),
    };
    let box_r = at.r(PRESET);
    ui.painter().rect(
        box_r,
        6,
        Color32::WHITE,
        Stroke::new(1.5, INK),
        StrokeKind::Inside,
    );
    let c = box_r.center();
    mono(
        ui,
        pos2(c.x, box_r.min.y + 12.),
        Align2::CENTER_CENTER,
        &count,
        8.5,
        MUTED,
    );
    let prev = ui.interact(
        Rect::from_min_size(box_r.min, vec2(34., box_r.height())),
        Id::new("prev"),
        Sense::click(),
    );
    let next = ui.interact(
        Rect::from_min_size(box_r.right_top() - vec2(34., 0.), vec2(34., box_r.height())),
        Id::new("next"),
        Sense::click(),
    );
    let mid = ui.interact(
        box_r.shrink2(vec2(34., 0.)),
        Id::new("preset"),
        Sense::click(),
    );
    ui.painter().text(
        pos2(c.x, box_r.min.y + 29.),
        Align2::CENTER_CENTER,
        &shown,
        FontId::proportional(17.),
        if mid.hovered() { RED } else { INK },
    );
    for (r, s) in [(&prev, "‹"), (&next, "›")] {
        ui.painter().text(
            r.rect.center(),
            Align2::CENTER_CENTER,
            s,
            FontId::proportional(20.),
            if r.hovered() { RED } else { INK },
        );
    }
    for r in [&prev, &next, &mid] {
        if r.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
    }

    line_switch(ui, setter, p, at.r(LINE_SW));
    if prev.clicked() {
        load(setter, p, view, step(-1));
    }
    if next.clicked() {
        load(setter, p, view, step(1));
    }
    if mid.clicked() {
        view.library.refresh();
        view.popup = if matches!(view.popup, Popup::Menu) {
            Popup::None
        } else {
            Popup::Menu
        };
    }
    if icon_button(ui, at.r(SAVE), "save", floppy_icon)
        .on_hover_text("Save preset")
        .clicked()
    {
        view.popup = Popup::Save(if FACTORY.iter().any(|q| q.name == clean) {
            String::new()
        } else {
            clean.clone()
        });
    }
    if icon_button(ui, at.r(RANDOM), "random", die_icon)
        .on_hover_text("A new line: random scanner and phone line knobs")
        .clicked()
    {
        random(setter, p, view);
    }

    let ctx = ui.ctx().clone();
    match &mut view.popup {
        Popup::None => {}
        Popup::Menu => {
            let mut pick = None;
            let area = Area::new(Id::new("preset_menu"))
                .order(Order::Foreground)
                .fixed_pos(box_r.left_bottom() + vec2(0., 3.))
                .show(&ctx, |ui| {
                    Frame::NONE
                        .fill(Color32::WHITE)
                        .stroke(Stroke::new(1.5, INK))
                        .corner_radius(4)
                        .inner_margin(8.)
                        .show(ui, |ui| {
                            ui.set_width(box_r.width() - 16.);
                            // A long list scrolls instead of running off the bottom of the window.
                            let room = ctx.screen_rect().bottom() - box_r.bottom() - 30.;
                            ScrollArea::vertical()
                                .max_height(room.max(120.))
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    for (i, n) in names.iter().enumerate() {
                                        if i == FACTORY.len() {
                                            ui.separator();
                                            ui.label(
                                                RichText::new("YOURS")
                                                    .family(FontFamily::Monospace)
                                                    .size(9.)
                                                    .color(MUTED),
                                            );
                                        }
                                        let r = ui.add(
                                            Label::new(
                                                RichText::new(n)
                                                    .size(13.)
                                                    .color(if Some(i) == idx { RED } else { INK }),
                                            )
                                            .sense(Sense::click()),
                                        );
                                        if r.hovered() {
                                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                        }
                                        if r.clicked() {
                                            pick = Some(i);
                                        }
                                    }
                                });
                        });
                });
            if let Some(i) = pick {
                load(setter, p, view, i);
                view.popup = Popup::None;
            } else if area.response.clicked_elsewhere() && !mid.clicked() {
                view.popup = Popup::None;
            }
        }
        Popup::Save(text) => {
            let mut done = None;
            Area::new(Id::new("preset-save"))
                .order(Order::Foreground)
                .fixed_pos(at.p(600., 54.))
                .show(&ctx, |ui| {
                    Frame::NONE
                        .fill(Color32::WHITE)
                        .stroke(Stroke::new(1.5, INK))
                        .corner_radius(4)
                        .inner_margin(10.)
                        .show(ui, |ui| {
                            ui.set_width(256.);
                            ui.label(
                                RichText::new("Save preset")
                                    .family(FontFamily::Monospace)
                                    .size(13.),
                            );
                            let edit = ui.add(
                                TextEdit::singleline(text)
                                    .hint_text("Name")
                                    .desired_width(236.),
                            );
                            edit.request_focus();
                            ui.horizontal(|ui| {
                                if ui.button("Save").clicked()
                                    || ui.input(|i| i.key_pressed(Key::Enter))
                                {
                                    done = Some(true);
                                }
                                if ui.button("Cancel").clicked()
                                    || ui.input(|i| i.key_pressed(Key::Escape))
                                {
                                    done = Some(false);
                                }
                            });
                        });
                });
            if let Some(save) = done {
                let name = text.trim().to_string();
                if save && !name.is_empty() {
                    let q = presets::capture(p);
                    if let Some(i) = view.library.save(&name, &q) {
                        let saved = view.library.entries[i].name.clone();
                        if let Ok(mut n) = p.preset.write() {
                            *n = saved;
                        }
                        view.loaded = Some(q);
                    }
                }
                view.popup = Popup::None;
            }
        }
    }
}

fn differs(a: &Preset, b: &Preset) -> bool {
    a.phone != b.phone
        || [
            (a.dither, b.dither),
            (a.resolution, b.resolution),
            (a.noise, b.noise),
            (a.dropouts, b.dropouts),
            (a.skew, b.skew),
            (a.feed, b.feed),
            (a.mix, b.mix),
            (a.output_db, b.output_db),
        ]
        .iter()
        .any(|(x, y)| (x - y).abs() > 0.05)
}

/// Loads entry `i` of the menu (factory first, then the user's).
fn load(setter: &ParamSetter, p: &FaxParams, view: &mut View, i: usize) {
    let (name, q) = if i < FACTORY.len() {
        (FACTORY[i].name.to_string(), FACTORY[i].clone())
    } else if let Some(e) = view.library.entries.get(i - FACTORY.len()) {
        (e.name.clone(), e.preset.clone())
    } else {
        return;
    };
    presets::apply(setter, p, &q);
    if let Ok(mut n) = p.preset.write() {
        *n = name;
    }
    view.loaded = Some(q);
}

/// New scanner and phone line knobs; Mix and Output stay.
fn random(setter: &ParamSetter, p: &FaxParams, view: &mut View) {
    let r = &mut view.rng;
    let mut sometimes = |max: f32, chance: f32| {
        if r.uniform() < chance {
            r.uniform() * max
        } else {
            0.
        }
    };
    let q = Preset {
        name: "",
        phone: p.line.value() == LineKind::Phone,
        dither: 0.,
        resolution: 0.,
        noise: sometimes(70., 0.8),
        dropouts: sometimes(60., 0.4),
        skew: sometimes(90., 0.4),
        feed: sometimes(70., 0.35),
        mix: p.mix.value(),
        output_db: nih_plug::util::gain_to_db(p.output.value()),
    };
    let q = Preset {
        dither: 100. * view.rng.uniform(),
        resolution: 15. + 85. * view.rng.uniform(),
        ..q
    };
    presets::apply(setter, p, &q);
    if let Ok(mut n) = p.preset.write() {
        *n = "Random".into();
    }
    view.loaded = Some(q);
}

#[allow(clippy::too_many_arguments)]
fn knob(
    ui: &mut Ui,
    setter: &ParamSetter,
    p: &FloatParam,
    center: Pos2,
    label: &str,
    value: &str,
    color: Color32,
    hint: &str,
) {
    let rect = Rect::from_center_size(center + vec2(0., 14.), vec2(100., 112.));
    let response = ui.interact(rect, Id::new(("knob", label)), Sense::click_and_drag());
    let drag_id = response.id.with("drag");
    if response.drag_started() {
        setter.begin_set_parameter(p);
        let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(center);
        ui.data_mut(|d| d.insert_temp(drag_id, (p.unmodulated_normalized_value(), origin)));
    }
    if response.dragged() || response.drag_stopped() {
        let sensitivity = if ui.input(|i| i.modifiers.shift) {
            0.0008
        } else {
            0.005
        };
        if let (Some((v, prev)), Some(pos)) = (
            ui.data(|d| d.get_temp::<(f32, Pos2)>(drag_id)),
            response.interact_pointer_pos(),
        ) {
            let d = pos - prev;
            let v = (v + (d.x - d.y) * sensitivity).clamp(0., 1.);
            setter.set_parameter_normalized(p, v);
            ui.data_mut(|data| data.insert_temp(drag_id, (v, pos)));
        }
    }
    if response.drag_stopped() {
        setter.end_set_parameter(p);
        ui.data_mut(|d| d.remove::<(f32, Pos2)>(drag_id));
    }
    if response.hovered() {
        let scroll = ui.input(|i| i.raw_scroll_delta.y);
        if scroll != 0. {
            let s = if ui.input(|i| i.modifiers.shift) {
                0.0001
            } else {
                0.001
            };
            setter.begin_set_parameter(p);
            setter.set_parameter_normalized(
                p,
                (p.unmodulated_normalized_value() + scroll * s).clamp(0., 1.),
            );
            setter.end_set_parameter(p);
        }
        ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
    }
    if response.double_clicked() {
        setter.begin_set_parameter(p);
        setter.set_parameter(p, p.default_plain_value());
        setter.end_set_parameter(p);
    }
    // The dots are the value: up to it they grow and take the section colour, the rest stay faint.
    let v = p.unmodulated_normalized_value();
    let start = std::f32::consts::PI * 0.75;
    let sweep = std::f32::consts::PI * 1.5;
    let r = 26.;
    let painter = ui.painter();
    let at = |a: f32, rr: f32| center + vec2(a.cos(), a.sin()) * rr;
    for i in 0..=24 {
        let f = i as f32 / 24.;
        let dot = at(start + sweep * f, r + 6.);
        if v > 0.005 && f <= v + 0.001 {
            painter.circle(dot, 2.2, color, Stroke::new(0.8, INK));
        } else {
            painter.circle_filled(dot, 1.1, INK.gamma_multiply(0.3));
        }
    }
    painter.circle(center, r - 1., Color32::WHITE, Stroke::new(1.5, INK));
    let a = start + sweep * v;
    painter.line_segment([at(a, 6.), at(a, r - 3.)], Stroke::new(2.5, INK));
    let active = response.dragged() || response.hovered();
    mono(
        ui,
        center + vec2(0., r + 16.),
        Align2::CENTER_CENTER,
        label,
        9.5,
        INK,
    );
    mono(
        ui,
        center + vec2(0., r + 30.),
        Align2::CENTER_CENTER,
        value,
        9.5,
        if active { RED } else { MUTED },
    );
    response.on_hover_text(hint);
}

pub fn zoom_for(window_width: u32) -> f32 {
    (window_width as f32).clamp(MIN_WIDTH, MAX_WIDTH) / WIDTH
}
pub fn window_size_for(width: f32) -> (u32, u32) {
    let width = width.clamp(MIN_WIDTH, MAX_WIDTH);
    (
        width.round() as u32,
        (width * HEIGHT / WIDTH).round() as u32,
    )
}

/// A grip in the bottom-right corner. Dragging shows the new size; letting go asks the host.
fn resize_corner(ctx: &Context, state: &EguiState) {
    let size = 18.;
    let screen = ctx.screen_rect();
    let corner = Rect::from_min_size(screen.max - vec2(size, size), vec2(size, size));
    let zoom = ctx.pixels_per_point() / ctx.native_pixels_per_point().unwrap_or(1.);
    Area::new(Id::new("resize_corner"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let response = ui.interact(corner, Id::new("resize_grip"), Sense::drag());
            let grab = Id::new("resize_grab");
            let mut wanted = None;
            if let Some(pointer) = response.interact_pointer_pos() {
                let pixels = pointer.x * zoom;
                if response.drag_started() {
                    let offset = state.size().0 as f32 - pixels;
                    ctx.data_mut(|d| d.insert_temp(grab, offset));
                }
                let offset = ctx.data(|d| d.get_temp::<f32>(grab)).unwrap_or_default();
                wanted = Some(window_size_for(pixels + offset));
            }
            let painter = ui.painter();
            if let Some((w, h)) = wanted.filter(|_| response.dragged()) {
                let outline = Rect::from_min_size(screen.min, vec2(w as f32, h as f32) / zoom);
                painter.rect_stroke(
                    outline.shrink(1.),
                    4,
                    Stroke::new(1.5, RED),
                    StrokeKind::Inside,
                );
                let label = format!("{w} × {h}  ·  {:.0}%", zoom_for(w) * 100.);
                let at = outline.max.min(screen.max) - vec2(28., 28.);
                let text = painter.layout_no_wrap(label, FontId::monospace(12.), INK);
                let back = Rect::from_min_size(at - text.size(), text.size()).expand(6.);
                painter.rect_filled(back, 4, Color32::WHITE);
                painter.rect_stroke(back, 4, Stroke::new(1., RED), StrokeKind::Inside);
                painter.galley(back.min + vec2(6., 6.), text, INK);
            }
            if response.drag_stopped() {
                if let Some(wanted) = wanted.filter(|&w| w != state.size()) {
                    state.set_requested_size(wanted);
                }
            }
            if response.hovered() || response.dragged() {
                ctx.set_cursor_icon(CursorIcon::ResizeNwSe);
            }
            let color = if response.hovered() || response.dragged() {
                INK
            } else {
                MUTED
            };
            for i in 1..=3 {
                let d = i as f32 * 4.;
                painter.line_segment(
                    [corner.max - vec2(d + 3., 3.), corner.max - vec2(3., d + 3.)],
                    Stroke::new(1.2, color),
                );
            }
        });
}

/// The SpaceKidLabs logo as in brand/logo.svg (as in ALIAS): the 3:2 Lissajous mark,
/// SPACEKID over a spaced-out LABS in Space Mono. `at` is the mark's left edge at its centre
/// height; logo units (mark 48 high) times `s`. The mark and LABS in `accent`, SPACEKID in
/// `ink`. Returns its right edge.
fn spacekidlabs(ui: &Ui, at: Pos2, s: f32, accent: Color32, ink: Color32) -> f32 {
    let p = |x: f32, y: f32| pos2(at.x + (x - 16.) * s, at.y + (y - 40.) * s);
    let mark: Vec<Pos2> = (0..=240)
        .map(|i| {
            let t = std::f32::consts::TAU * i as f32 / 240.;
            p(40. + 24. * (3. * t).cos(), 40. + 24. * (2. * t).sin())
        })
        .collect();
    ui.painter()
        .add(Shape::line(mark, Stroke::new(1.25, accent)));
    let mut right = at.x;
    // (text, size, pitch per letter, baseline, colour), in logo units; Space Mono's advance is 0.612 em.
    for (word, size, track, base, colour) in [
        ("SPACEKID", 32., 0.1, 41.92, ink),
        ("LABS", 16., 1.15, 61.12, accent),
    ] {
        let pitch = size * (0.612 + track);
        for (i, c) in word.chars().enumerate() {
            let g = ui.painter().layout_no_wrap(
                c.to_string(),
                FontId::new(size * s, FontFamily::Name("mono".into())),
                colour,
            );
            let baseline = g
                .rows
                .first()
                .and_then(|r| r.glyphs.first())
                .map_or(0., |gl| gl.pos.y);
            let pos = p(91.2 + pitch * i as f32, base) - vec2(0., baseline);
            right = right.max(pos.x + g.size().x);
            ui.painter().galley(pos, g, colour);
        }
    }
    right
}
