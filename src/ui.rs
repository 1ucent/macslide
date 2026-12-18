//! Everything that is painted on screen: the frosted backdrop tint, the
//! macOS-style glass card, the two iOS-style "slide" pills and the close
//! button. All geometry is derived from the monitor's logical size so the
//! menu stays centred and readable on any laptop panel.

use std::sync::Arc;

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontFamily, FontId, Painter, Pos2, Rect, Stroke,
    StrokeKind, TextureHandle, Vec2,
};

/// Index 0 = shut down, index 1 = restart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Shutdown,
    Restart,
}

impl Action {
    pub const ALL: [Action; 2] = [Action::Shutdown, Action::Restart];

    pub fn index(self) -> usize {
        match self {
            Action::Shutdown => 0,
            Action::Restart => 1,
        }
    }

    pub fn pill_label(self) -> &'static str {
        match self {
            Action::Shutdown => "slide to power off",
            Action::Restart => "slide to restart",
        }
    }

    pub fn release_label(self) -> &'static str {
        match self {
            Action::Shutdown => "release to power off",
            Action::Restart => "release to restart",
        }
    }

    pub fn busy_label(self) -> &'static str {
        match self {
            Action::Shutdown => "Shutting down\u{2026}",
            Action::Restart => "Restarting\u{2026}",
        }
    }

    pub fn caption(self) -> &'static str {
        match self {
            Action::Shutdown => "Closes your apps and shuts down Windows",
            Action::Restart => "Closes your apps and restarts Windows",
        }
    }
}

// ---------------------------------------------------------------------------
// Geometry (all numbers are "design pixels" at scale 1.0, roughly a 1600x1000
// logical-pixel display; everything is multiplied by `Layout::scale`).
// ---------------------------------------------------------------------------

pub const PILL_W: f32 = 520.0;
pub const PILL_H: f32 = 96.0;
pub const KNOB_INSET: f32 = 12.0;
pub const KNOB_R: f32 = 36.0;
pub const CARD_PAD_X: f32 = 38.0;
pub const CARD_PAD_TOP: f32 = 38.0;
pub const CARD_PAD_BOTTOM: f32 = 32.0;
pub const CAP_GAP: f32 = 9.0;
pub const CAP_H: f32 = 18.0;
pub const PILL_GAP: f32 = 24.0;
pub const CLOSE_GAP: f32 = 34.0;
pub const CLOSE_R: f32 = 34.0;

pub const LABEL_SIZE: f32 = 25.5;
pub const CAPTION_SIZE: f32 = 14.0;

#[derive(Clone, Debug)]
pub struct Layout {
    /// Layout scale derived from the screen size.
    pub scale: f32,
    pub card: Rect,
    pub pills: [Rect; 2],
    pub captions: [Pos2; 2],
    pub close_center: Pos2,
    pub close_radius: f32,
    pub knob_radius: f32,
    pub knob_inset: f32,
    /// How far the knob centre travels from progress 0 to progress 1.
    pub knob_travel: f32,
}

impl Layout {
    pub fn knob_center_x(&self, action: Action, progress: f32) -> f32 {
        let pill = self.pills[action.index()];
        pill.left() + self.knob_inset + self.knob_radius + progress.clamp(0.0, 1.0) * self.knob_travel
    }

    pub fn knob_center(&self, action: Action, progress: f32) -> Pos2 {
        let pill = self.pills[action.index()];
        pos2(self.knob_center_x(action, progress), pill.center().y)
    }
}

/// Computes a centred, laptop-friendly layout for the given screen rect.
pub fn compute_layout(screen: Rect) -> Layout {
    let scale = (screen.width() / 1600.0)
        .min(screen.height() / 1000.0)
        .clamp(0.62, 1.3);
    let s = scale;

    let pill_w = PILL_W * s;
    let pill_h = PILL_H * s;
    let pad_x = CARD_PAD_X * s;
    let pad_top = CARD_PAD_TOP * s;
    let pad_bottom = CARD_PAD_BOTTOM * s;
    let cap_gap = CAP_GAP * s;
    let cap_h = CAP_H * s;
    let pill_gap = PILL_GAP * s;
    let close_gap = CLOSE_GAP * s;
    let close_r = CLOSE_R * s;

    let card_w = pill_w + 2.0 * pad_x;
    let card_h = pad_top + pill_h + cap_gap + cap_h + pill_gap + pill_h + cap_gap + cap_h + pad_bottom;
    let total_h = card_h + close_gap + 2.0 * close_r;

    let top = (screen.center().y - total_h / 2.0).round();
    let card = Rect::from_min_size(pos2(screen.center().x - card_w / 2.0, top), vec2(card_w, card_h));

    let pill_x = screen.center().x - pill_w / 2.0;
    let mut y = card.top() + pad_top;
    let pill0 = Rect::from_min_size(pos2(pill_x, y), vec2(pill_w, pill_h));
    y += pill_h + cap_gap;
    let cap0 = pos2(screen.center().x, y + cap_h / 2.0);
    y += cap_h + pill_gap;
    let pill1 = Rect::from_min_size(pos2(pill_x, y), vec2(pill_w, pill_h));
    y += pill_h + cap_gap;
    let cap1 = pos2(screen.center().x, y + cap_h / 2.0);

    let knob_radius = KNOB_R * s;
    let knob_inset = KNOB_INSET * s;
    let knob_travel = pill_w - 2.0 * (knob_inset + knob_radius);

    Layout {
        scale: s,
        card,
        pills: [pill0, pill1],
        captions: [cap0, cap1],
        close_center: pos2(screen.center().x, card.bottom() + close_gap + close_r),
        close_radius: close_r,
        knob_radius,
        knob_inset,
        knob_travel,
    }
}

// ---------------------------------------------------------------------------
// Fonts: Segoe UI (regular + semibold) from the Windows font directory, with
// egui's built-in fonts kept as fallback. Gives the San-Francisco-like feel
// on Windows without shipping any font files.
// ---------------------------------------------------------------------------

pub const SEMIBOLD: &str = "semibold";

pub fn semibold_family() -> FontFamily {
    FontFamily::Name(Arc::from(SEMIBOLD))
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    let regular = std::fs::read(format!("{root}\\Fonts\\segoeui.ttf")).ok();
    let semibold = std::fs::read(format!("{root}\\Fonts\\seguisb.ttf")).ok();

    let mut proportional = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut semibold_chain: Vec<String> = Vec::new();

    if let Some(bytes) = regular {
        fonts.font_data.insert(
            "segoe".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        proportional.insert(0, "segoe".to_owned());
        semibold_chain.push("segoe".to_owned());
    }
    if let Some(bytes) = semibold {
        fonts.font_data.insert(
            "segoe-semibold".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        semibold_chain.insert(0, "segoe-semibold".to_owned());
    }
    semibold_chain.extend(proportional.iter().cloned());
    if semibold_chain.is_empty() {
        semibold_chain = proportional.clone();
    }

    fonts.families.insert(FontFamily::Proportional, proportional);
    fonts.families.insert(semibold_family(), semibold_chain);
    ctx.set_fonts(fonts);
}

// ---------------------------------------------------------------------------
// Small colour / animation helpers
// ---------------------------------------------------------------------------

/// Lets [`rgba`] take either integer literals (`206`) or computed floats
/// (`a * glow`) for the alpha channel.
pub trait IntoAlpha {
    fn into_alpha(self) -> f32;
}
impl IntoAlpha for u8 {
    fn into_alpha(self) -> f32 {
        self as f32
    }
}
impl IntoAlpha for i32 {
    fn into_alpha(self) -> f32 {
        self as f32
    }
}
impl IntoAlpha for f32 {
    fn into_alpha(self) -> f32 {
        self
    }
}

fn rgba<A: IntoAlpha>(r: u8, g: u8, b: u8, a: A) -> Color32 {
    let a = a.into_alpha();
    Color32::from_rgba_unmultiplied(r, g, b, a.round().clamp(0.0, 255.0) as u8)
}

/// Multiplies a colour's alpha by `fade` (and rounds).
fn faded(c: Color32, fade: f32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, ((a as f32) * fade).round().clamp(0.0, 255.0) as u8)
}

/// Mixes two colours (`t = 0` -> `a`, `t = 1` -> `b`).
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let a = a.to_srgba_unmultiplied();
    let b = b.to_srgba_unmultiplied();
    let lerp = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        lerp(a[0], b[0]),
        lerp(a[1], b[1]),
        lerp(a[2], b[2]),
        lerp(a[3], b[3]),
    )
}

pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if edge0 == edge1 {
        return if x < edge0 { 0.0 } else { 1.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Affine "pop" transform applied to the whole menu block during the intro:
/// scales around the screen centre and slides vertically.
#[derive(Clone, Copy)]
pub struct Anim {
    pub center: Pos2,
    pub k: f32,
    pub dy: f32,
}

impl Anim {
    pub fn pt(&self, p: Pos2) -> Pos2 {
        self.center + (p - self.center) * self.k + vec2(0.0, self.dy)
    }

    pub fn rect(&self, r: Rect) -> Rect {
        Rect::from_two_pos(self.pt(r.min), self.pt(r.max))
    }

    pub fn len(&self, v: f32) -> f32 {
        v * self.k
    }
}

// ---------------------------------------------------------------------------
// Shape helpers
// ---------------------------------------------------------------------------

fn corner(radius: f32) -> CornerRadius {
    CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8)
}

/// Soft drop shadow built from stacked translucent rounded rects. (The stacked
/// rects also cover the rect interior, so draw this behind an opaque or
/// dark-enough fill.)
pub fn paint_soft_shadow(p: &Painter, rect: Rect, radius: f32, spread: f32, offset: Vec2, fade: f32) {
    if fade <= 0.0 || spread <= 0.5 {
        return;
    }
    let layers = 14;
    for i in 0..layers {
        let t = i as f32 / (layers - 1) as f32; // 0 = outermost, 1 = innermost
        let grow = spread * (1.0 - t);
        let r = rect.expand(grow).translate(offset);
        let a = (10.0 * fade).round().clamp(0.0, 255.0) as u8;
        p.rect_filled(r, corner(radius + grow), Color32::from_black_alpha(a));
    }
}

/// Soft radial glow around a circle, built from many evenly spaced translucent
/// discs so the falloff reads as a smooth halo instead of visible rings.
fn paint_glow(p: &Painter, center: Pos2, base_radius: f32, color: (u8, u8, u8), strength: f32, fade: f32) {
    if strength <= 0.01 || fade <= 0.01 {
        return;
    }
    const LAYERS: usize = 14;
    let per_layer = 8.0 * strength;
    for i in (0..LAYERS).rev() {
        let t = (i as f32 + 1.0) / LAYERS as f32; // small = close to the knob
        let radius = base_radius * (1.03 + 0.72 * t);
        let alpha = per_layer * (1.0 - 0.35 * t);
        p.circle_filled(center, radius, faded(rgba(color.0, color.1, color.2, alpha), fade));
    }
}

fn vertex(pos: Pos2, color: Color32) -> egui::epaint::Vertex {
    egui::epaint::Vertex {
        pos,
        uv: egui::epaint::WHITE_UV,
        color,
    }
}

/// Quad with a vertical colour gradient.
fn paint_v_gradient(p: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.vertices.push(vertex(rect.left_top(), top));
    mesh.vertices.push(vertex(rect.right_top(), top));
    mesh.vertices.push(vertex(rect.right_bottom(), bottom));
    mesh.vertices.push(vertex(rect.left_bottom(), bottom));
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    p.add(egui::Shape::mesh(mesh));
}

/// Quad with a horizontal colour gradient.
fn paint_h_gradient(p: &Painter, rect: Rect, left: Color32, right: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.vertices.push(vertex(rect.left_top(), left));
    mesh.vertices.push(vertex(rect.right_top(), right));
    mesh.vertices.push(vertex(rect.right_bottom(), right));
    mesh.vertices.push(vertex(rect.left_bottom(), left));
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    p.add(egui::Shape::mesh(mesh));
}

/// Darkens the screen edges a little, like the vignette of a phone power menu.
fn paint_vignette(p: &Painter, screen: Rect, fade: f32) {
    let w = screen.width();
    let h = screen.height();
    let top = Rect::from_min_max(screen.left_top(), pos2(screen.right(), screen.top() + h * 0.22));
    paint_v_gradient(p, top, Color32::from_black_alpha((96.0 * fade) as u8), Color32::TRANSPARENT);
    let bottom = Rect::from_min_max(pos2(screen.left(), screen.bottom() - h * 0.28), screen.right_bottom());
    paint_v_gradient(p, bottom, Color32::TRANSPARENT, Color32::from_black_alpha((110.0 * fade) as u8));
    let left = Rect::from_min_max(screen.left_top(), pos2(screen.left() + w * 0.14, screen.bottom()));
    paint_h_gradient(p, left, Color32::from_black_alpha((64.0 * fade) as u8), Color32::TRANSPARENT);
    let right = Rect::from_min_max(pos2(screen.right() - w * 0.14, screen.top()), screen.right_bottom());
    paint_h_gradient(p, right, Color32::TRANSPARENT, Color32::from_black_alpha((64.0 * fade) as u8));
}

// ---------------------------------------------------------------------------
// Glyphs (all vector-drawn so they stay crisp at every DPI)
// ---------------------------------------------------------------------------

pub fn draw_arc(p: &Painter, center: Pos2, radius: f32, a0: f32, a1: f32, width: f32, color: Color32) {
    if width <= 0.0 || color.a() == 0 {
        return;
    }
    let n = (((a1 - a0).abs() * radius / 5.0).ceil() as usize).clamp(10, 96);
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let a = a0 + (a1 - a0) * t;
        pts.push(center + vec2(a.cos() * radius, a.sin() * radius));
    }
    p.add(egui::Shape::line(pts, Stroke::new(width, color)));
    // round caps
    p.circle_filled(center + vec2(a0.cos(), a0.sin()) * radius, width * 0.5, color);
    p.circle_filled(center + vec2(a1.cos(), a1.sin()) * radius, width * 0.5, color);
}

fn round_line(p: &Painter, a: Pos2, b: Pos2, width: f32, color: Color32) {
    p.line_segment([a, b], Stroke::new(width, color));
    p.circle_filled(a, width * 0.5, color);
    p.circle_filled(b, width * 0.5, color);
}

/// The classic standby glyph: a ring with a gap at the top and a vertical stem.
pub fn draw_power_glyph(p: &Painter, c: Pos2, r: f32, w: f32, color: Color32) {
    let top = -std::f32::consts::FRAC_PI_2;
    let gap = 0.62;
    draw_arc(p, c, r, top + gap, top + std::f32::consts::TAU - gap, w, color);
    round_line(p, c + vec2(0.0, -r * 1.42), c + vec2(0.0, r * 0.06), w, color);
}

/// A clockwise circular arrow used for "restart".
pub fn draw_restart_glyph(p: &Painter, c: Pos2, r: f32, w: f32, color: Color32) {
    let top = -std::f32::consts::FRAC_PI_2;
    let gap = 0.58;
    let a_start = top + gap; // upper right, travelling clockwise ...
    let a_end = top + std::f32::consts::TAU - gap; // ... around to the upper left
    draw_arc(p, c, r, a_start, a_end, w, color);
    let end = c + vec2(a_end.cos(), a_end.sin()) * r;
    let tangent = vec2(-a_end.sin(), a_end.cos()); // direction of travel at the arc end
    let normal = vec2(tangent.y, -tangent.x);
    let tip = end + tangent * (w * 2.5);
    let base = end - tangent * (w * 0.35);
    let left = base + normal * (w * 1.85);
    let right = base - normal * (w * 1.85);
    p.add(egui::Shape::convex_polygon(
        vec![tip, left, right],
        color,
        Stroke::NONE,
    ));
}

/// A spinning arc shown inside the knob while the action is being carried out.
pub fn draw_spinner(p: &Painter, c: Pos2, r: f32, w: f32, time: f64, color: Color32) {

    let top = -std::f32::consts::FRAC_PI_2;
    p.circle_stroke(c, r, Stroke::new(w, faded(color, 0.28)));
    let start = top + (time * 5.4) as f32;
    draw_arc(p, c, r, start, start + 1.85, w, color);
}

/// A round "x" button glyph.
pub fn draw_close_glyph(p: &Painter, c: Pos2, half: f32, w: f32, color: Color32) {
    round_line(p, c + vec2(-half, -half), c + vec2(half, half), w, color);
    round_line(p, c + vec2(-half, half), c + vec2(half, -half), w, color);
}

pub fn draw_action_glyph(p: &Painter, action: Action, c: Pos2, r: f32, w: f32, color: Color32) {
    match action {
        Action::Shutdown => draw_power_glyph(p, c, r, w, color),
        Action::Restart => draw_restart_glyph(p, c, r, w, color),
    }
}

// ---------------------------------------------------------------------------
// Per-frame view model
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default, Debug)]
pub struct SliderView {
    /// 0 = knob parked on the left, 1 = knob at the far right ("armed").
    pub progress: f32,
    /// Animated hover strength of the knob, 0..1.
    pub hover: f32,
}

pub struct FrameView<'a> {
    /// Global opacity 0..1 (intro fade-in / outro fade-out).
    pub fade: f32,
    /// Eased 0..1 intro value driving the "pop" scale/slide of the block.
    pub appear: f32,
    /// Blurred backdrop texture (fallback colour is used when `None`).
    pub bg: Option<&'a TextureHandle>,
    pub sliders: [SliderView; 2],
    /// When set, that slider shows its busy state (spinner + label).
    pub acting: Option<Action>,
    pub close_hover: f32,
    /// Seconds since app start; drives the spinner rotation.
    pub time: f64,
    pub error: Option<&'a str>,
}

struct PillStyle {
    pill: Color32,
    pill_hover: Color32,
    pill_hot: Color32,
    stroke: Color32,
    stroke_hot: Color32,
    knob: Color32,
    knob_hover: Color32,
    knob_hot: Color32,
    knob_stroke: Color32,
    label: Color32,
    glow: (u8, u8, u8),
    glow_strength: f32,
}

fn style_for(action: Action) -> PillStyle {
    match action {
        Action::Shutdown => PillStyle {
            pill: rgba(58, 58, 66, 206),
            pill_hover: rgba(68, 68, 77, 214),
            pill_hot: rgba(80, 80, 91, 228),
            stroke: rgba(255, 255, 255, 22),
            stroke_hot: rgba(255, 255, 255, 96),
            knob: rgba(82, 82, 92, 255),
            knob_hover: rgba(96, 96, 108, 255),
            knob_hot: rgba(114, 114, 128, 255),
            knob_stroke: rgba(255, 255, 255, 48),
            label: rgba(244, 244, 249, 244),
            glow: (255, 255, 255),
            glow_strength: 0.20,
        },
        Action::Restart => PillStyle {
            pill: rgba(19, 68, 148, 214),
            pill_hover: rgba(23, 80, 170, 222),
            pill_hot: rgba(28, 98, 200, 232),
            stroke: rgba(112, 176, 255, 62),
            stroke_hot: rgba(165, 208, 255, 165),
            knob: rgba(28, 122, 248, 255),
            knob_hover: rgba(42, 136, 255, 255),
            knob_hot: rgba(60, 152, 255, 255),
            knob_stroke: rgba(185, 222, 255, 130),
            label: rgba(174, 212, 255, 246),
            glow: (36, 130, 255),
            glow_strength: 1.0,
        },
    }
}

/// Paints the complete overlay for one frame.
pub fn draw_overlay(p: &Painter, screen: Rect, view: &FrameView) {
    let fade = view.fade.clamp(0.0, 1.0);
    if fade <= 0.001 {
        return;
    }

    // 1. Blurred desktop backdrop + dark glass tint + vignette.
    if let Some(tex) = view.bg {
        p.image(
            tex.id(),
            screen,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::from_white_alpha((255.0 * fade).round() as u8),
        );
    } else {
        p.rect_filled(screen, 0.0, faded(rgba(10, 12, 22, 255), fade));
    }
    p.rect_filled(screen, 0.0, Color32::from_black_alpha((122.0 * fade).round() as u8));
    paint_vignette(p, screen, fade);

    let lay = compute_layout(screen);
    let appear = view.appear.clamp(0.0, 1.0);
    let anim = Anim {
        center: screen.center(),
        k: 0.945 + 0.055 * appear,
        dy: (1.0 - appear) * 16.0,
    };

    // 2. The frosted glass card.
    let card = anim.rect(lay.card);
    let s = lay.scale;
    let card_r = anim.len(40.0 * s);
    paint_soft_shadow(p, card, card_r, anim.len(46.0 * s), vec2(0.0, anim.len(20.0 * s)), fade * appear);
    p.rect(
        card,
        corner(card_r),
        faded(rgba(33, 33, 40, 178), fade),
        Stroke::new(anim.len(1.4), faded(rgba(255, 255, 255, 30), fade)),
        StrokeKind::Inside,
    );

    // 3. Sliders.
    for action in Action::ALL {
        let dim = match view.acting {
            Some(a) if a != action => 0.22,
            _ => 1.0,
        };
        let sv = view.sliders[action.index()];
        draw_pill(p, &anim, &lay, action, &sv, view.acting == Some(action), dim, fade, view.time);
    }

    // 4. Close button.
    draw_close(p, &anim, &lay, view.close_hover, fade);

    // 5. Error line (only after a failed shutdown/restart call).
    if let Some(err) = view.error {
        let pos = anim.pt(lay.close_center) + vec2(0.0, anim.len(lay.close_radius) + anim.len(28.0 * s));
        p.text(
            pos,
            Align2::CENTER_CENTER,
            err,
            FontId::new(anim.len(15.0 * s), semibold_family()),
            faded(rgba(255, 122, 112, 255), fade),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_pill(
    p: &Painter,
    anim: &Anim,
    lay: &Layout,
    action: Action,
    sv: &SliderView,
    acting: bool,
    dim: f32,
    fade: f32,
    time: f64,
) {
    let style = style_for(action);
    let s = lay.scale;
    let f = fade * dim;
    let i = action.index();
    let pill_rect = anim.rect(lay.pills[i]);
    let radius = pill_rect.height() / 2.0;

    // "Hot" factor: rises as the knob approaches the release threshold.
    let hot = smoothstep(0.78, 0.88, sv.progress);
    let hover = sv.hover.clamp(0.0, 1.0);

    // ---- pill body ----
    let fill = mix(mix(style.pill, style.pill_hover, hover), style.pill_hot, hot * 0.85);
    let stroke_col = mix(style.stroke, style.stroke_hot, hot.max(hover * 0.35));
    p.rect(
        pill_rect,
        corner(radius),
        faded(fill, f),
        Stroke::new(anim.len(1.5 * s).max(1.0), faded(stroke_col, f)),
        StrokeKind::Inside,
    );

    // ---- knob ----
    let knob_r = anim.len(lay.knob_radius) * (1.0 + 0.045 * hover);
    let kc = anim.pt(lay.knob_center(action, sv.progress));

    // soft halo around the knob (azure for restart, a faint sheen for shutdown)
    let glow = 0.55 + 0.40 * hover + 0.35 * hot;
    paint_glow(p, kc, knob_r, style.glow, glow * style.glow_strength, f);

    // knob drop shadow
    p.circle_filled(kc + vec2(0.0, anim.len(3.0 * s)), knob_r, Color32::from_black_alpha((64.0 * f) as u8));

    // knob body
    let knob_fill = mix(mix(style.knob, style.knob_hover, hover), style.knob_hot, hot);
    p.circle_filled(kc, knob_r, faded(knob_fill, f));
    // top-light sheen inside the knob
    p.circle_filled(
        kc - vec2(0.0, knob_r * 0.09),
        knob_r * 0.88,
        faded(Color32::from_rgba_unmultiplied(255, 255, 255, 9), f),
    );
    p.circle_stroke(kc, knob_r - anim.len(0.8 * s), Stroke::new(anim.len(1.6 * s).max(1.0), faded(style.knob_stroke, f)));

    // icon / spinner
    if acting {
        draw_spinner(p, kc, knob_r * 0.36, knob_r * 0.11, time, faded(rgba(255, 255, 255, 250), f));
    } else {
        draw_action_glyph(
            p,
            action,
            kc + vec2(0.0, knob_r * 0.03),
            knob_r * 0.40,
            knob_r * 0.098,
            faded(rgba(255, 255, 255, 250), f),
        );
    }

    // ---- label ----
    let pill = lay.pills[i];
    let label_center = anim.pt(pill.center());
    let font = FontId::new(anim.len(LABEL_SIZE * s), semibold_family());
    if acting {
        p.text(label_center, Align2::CENTER_CENTER, action.busy_label(), font, faded(rgba(255, 255, 255, 255), f));
    } else {
        // Base label: centred, but nudged to the right so the knob slides past
        // it instead of straight over the letters; it fades out as the knob
        // approaches the end of the track.
        let base_alpha = (1.0 - hot) * (1.0 - smoothstep(0.58, 0.74, sv.progress));
        if base_alpha > 0.01 {
            let color = faded(style.label, f * base_alpha);
            let galley = p.layout_no_wrap(action.pill_label().to_string(), font.clone(), color);
            let half_w = galley.size().x * 0.5;
            let knob_x = lay.knob_center_x(action, sv.progress);
            let knob_right = knob_x + lay.knob_radius * (1.0 + 0.045 * hover);
            let wanted = knob_right + 15.0 * s + half_w - pill.center().x;
            let max_shift = pill.right() - 26.0 * s - half_w - pill.center().x;
            let shift = wanted.clamp(0.0, max_shift.max(0.0));
            let center = anim.pt(pos2(pill.center().x + shift, pill.center().y));
            p.galley(center - vec2(half_w, galley.size().y * 0.5), galley, color);
        }
        if hot > 0.01 {
            p.text(
                label_center,
                Align2::CENTER_CENTER,
                action.release_label(),
                font,
                faded(rgba(255, 255, 255, 255), f * hot),
            );
        }
    }

    // ---- caption ----
    let cap_font = FontId::new(anim.len(CAPTION_SIZE * s), FontFamily::Proportional);
    p.text(
        anim.pt(lay.captions[i]),
        Align2::CENTER_CENTER,
        action.caption(),
        cap_font,
        faded(rgba(255, 255, 255, 122), f),
    );
}

fn draw_close(p: &Painter, anim: &Anim, lay: &Layout, hover: f32, fade: f32) {
    let hover = hover.clamp(0.0, 1.0);
    let s = lay.scale;
    let c = anim.pt(lay.close_center);
    let r = anim.len(lay.close_radius) * (1.0 + 0.065 * hover);

    paint_soft_shadow(
        p,
        Rect::from_center_size(c, vec2(2.0 * r, 2.0 * r)),
        r,
        anim.len(15.0 * s),
        vec2(0.0, anim.len(5.0 * s)),
        fade * 0.55,
    );

    let fill = mix(rgba(60, 60, 68, 226), rgba(92, 92, 103, 246), hover);
    p.circle_filled(c, r, faded(fill, fade));
    p.circle_stroke(c, r - anim.len(0.8 * s), Stroke::new(anim.len(1.5 * s).max(1.0), faded(rgba(255, 255, 255, 36), fade)));
    draw_close_glyph(p, c, r * 0.29, r * 0.115, faded(rgba(246, 246, 251, 250), fade));
}

// ---------------------------------------------------------------------------
// Hit-testing helpers used by the interaction logic
// ---------------------------------------------------------------------------

/// Which knob (if any) is under `pos`? The hit area is a little larger than
/// the knob so it is comfortable to grab with a mouse or touchpad.
pub fn knob_hit(lay: &Layout, pos: Pos2, progress: [f32; 2]) -> Option<Action> {
    let mut best: Option<(Action, f32)> = None;
    for action in Action::ALL {
        let kc = lay.knob_center(action, progress[action.index()]);
        let d = (pos - kc).length();
        if d <= lay.knob_radius * 1.25 {
            if best.map_or(true, |(_, bd)| d < bd) {
                best = Some((action, d));
            }
        }
    }
    best.map(|(a, _)| a)
}

/// Is `pos` over the round close button?
pub fn close_hit(lay: &Layout, pos: Pos2) -> bool {
    (pos - lay.close_center).length() <= lay.close_radius * 1.25
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(w: f32, h: f32) -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h))
    }

    #[test]
    fn layout_is_centred_on_common_laptop_screens() {
        for (w, h) in [
            (1280.0, 720.0),
            (1366.0, 768.0),
            (1440.0, 900.0),
            (1536.0, 1024.0),
            (1920.0, 1080.0),
            (2560.0, 1600.0),
            (800.0, 600.0),
        ] {
            let scr = screen(w, h);
            let lay = compute_layout(scr);

            // horizontally centred
            assert!((lay.card.center().x - scr.center().x).abs() < 0.51, "{w}x{h}");
            assert!((lay.close_center.x - scr.center().x).abs() < 0.51, "{w}x{h}");

            // whole block vertically centred
            let block_top = lay.card.top();
            let block_bottom = lay.close_center.y + lay.close_radius;
            assert!(
                ((block_top + block_bottom) / 2.0 - scr.center().y).abs() < 1.01,
                "block not centred at {w}x{h}"
            );

            // everything fits on screen
            assert!(lay.card.top() >= 0.0 && block_bottom <= h, "clipped at {w}x{h}");
            assert!(lay.card.left() >= 0.0 && lay.card.right() <= w, "clipped at {w}x{h}");

            // pills sit inside the card, stacked in order
            let p0 = lay.pills[0];
            let p1 = lay.pills[1];
            assert!(p0.left() >= lay.card.left() && p0.right() <= lay.card.right());
            assert!(p1.left() >= lay.card.left() && p1.right() <= lay.card.right());
            assert!(p0.bottom() < p1.top());
            assert!(lay.captions[0].y > p0.bottom() && lay.captions[0].y < p1.top());
            assert!(lay.captions[1].y > p1.bottom() && lay.captions[1].y < lay.card.bottom());
            assert!(lay.close_center.y - lay.close_radius > lay.card.bottom());

            // knob geometry
            assert!(lay.knob_travel > 100.0);
            let k0 = lay.knob_center(Action::Shutdown, 0.0);
            let k1 = lay.knob_center(Action::Shutdown, 1.0);
            assert!((k0.x - (p0.left() + lay.knob_inset + lay.knob_radius)).abs() < 0.01);
            assert!((k1.x - (p0.right() - lay.knob_inset - lay.knob_radius)).abs() < 0.01);
            // knob (including its radius) stays inside the pill at both ends
            assert!(k0.x - lay.knob_radius >= p0.left() - 0.01);
            assert!(k1.x + lay.knob_radius <= p0.right() + 0.01);
        }
    }

    #[test]
    fn scale_is_clamped_for_extremes() {
        let small = compute_layout(screen(640.0, 480.0));
        assert!((small.scale - 0.62).abs() < 1e-6);
        let huge = compute_layout(screen(7680.0, 4320.0));
        assert!((huge.scale - 1.3).abs() < 1e-6);
    }

    #[test]
    fn knob_progress_is_clamped_and_monotonic() {
        let lay = compute_layout(screen(1920.0, 1080.0));
        let a = lay.knob_center(Action::Restart, -1.0);
        let b = lay.knob_center(Action::Restart, 0.5);
        let c = lay.knob_center(Action::Restart, 2.0);
        assert!((a.x - lay.knob_center(Action::Restart, 0.0).x).abs() < 0.001);
        assert!((c.x - lay.knob_center(Action::Restart, 1.0).x).abs() < 0.001);
        assert!(a.x < b.x && b.x < c.x);
        assert!((b.x - (a.x + c.x) / 2.0).abs() < 0.01);
    }

    #[test]
    fn hit_testing() {
        let lay = compute_layout(screen(1536.0, 1024.0));
        let prog = [0.0, 0.0];

        for action in Action::ALL {
            let kc = lay.knob_center(action, 0.0);
            assert_eq!(knob_hit(&lay, kc, prog), Some(action));
            assert_eq!(knob_hit(&lay, kc + vec2(lay.knob_radius * 1.1, 0.0), prog), Some(action));
        }
        // far away from any knob
        assert_eq!(knob_hit(&lay, lay.card.left_top() + vec2(2.0, 2.0), prog), None);
        // centre of the shutdown pill (not on the knob)
        assert_eq!(knob_hit(&lay, lay.pills[0].center(), prog), None);

        assert!(close_hit(&lay, lay.close_center));
        assert!(close_hit(&lay, lay.close_center + vec2(lay.close_radius, 0.0)));
        assert!(!close_hit(&lay, lay.card.center()));
    }

    #[test]
    fn easing_sanity() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.5);
        assert_eq!(smoothstep(0.0, 1.0, -1.0), 0.0);
        assert_eq!(smoothstep(0.0, 1.0, 2.0), 1.0);
        assert!((smoothstep(0.0, 1.0, 0.5) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn action_metadata() {
        assert_eq!(Action::Shutdown.index(), 0);
        assert_eq!(Action::Restart.index(), 1);
        for a in Action::ALL {
            assert!(!a.pill_label().is_empty());
            assert!(!a.release_label().is_empty());
            assert!(!a.busy_label().is_empty());
            assert!(!a.caption().is_empty());
        }
    }
}
