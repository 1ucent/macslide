//! Application state machine: idle (parked off-screen) -> intro -> interactive
//! slider -> acting (shutdown / restart) -> outro -> idle.
//!
//! The overlay window is created once, hidden off-screen, and parked there
//! whenever the menu is not shown, so the shell thread can wake it with
//! `Context::request_repaint()` and the desktop can be captured without the
//! overlay photobombing itself.

use std::path::PathBuf;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;

use eframe::egui;
use egui::{Context, TextureHandle, TextureOptions, ViewportCommand};

use crate::blur;
use crate::capture;
use crate::hotkey::Hotkey;
use crate::logline;
use crate::platform::{self, Shared};
use crate::ui::{self, Action, FrameView, SliderView};

/// Intro fade/pop duration (seconds).
pub const INTRO_DUR: f64 = 0.30;
/// Outro fade duration.
pub const LEAVE_DUR: f64 = 0.17;
/// Snap-back animation after an early release.
pub const BACK_DUR: f64 = 0.22;
/// Release the knob beyond this fraction of the travel to trigger the action.
pub const COMPLETE_AT: f32 = 0.88;
/// Pause between releasing the knob and running the shutdown command, so the
/// "Shutting down…" state is visible for a beat.
pub const ACT_DELAY: f64 = 0.60;
/// How long an error message stays up before the overlay resets.
pub const ERROR_RESET: f64 = 2.4;
/// How long the dry-run "busy" state stays visible.
pub const DRY_RUN_LINGER: f64 = 1.1;
/// Wait this long after the overlay settled before taking a `--shot`.
pub const SHOT_SETTLE: f64 = 0.9;

/// Dev-only: freeze the overlay in a specific visual state for `--shot`.
#[derive(Clone, Copy, Default, Debug)]
pub struct Demo {
    pub active: bool,
    pub progress: [f32; 2],
    pub hover_knob: [f32; 2],
    pub hover_close: f32,
    pub busy: Option<Action>,
}

#[derive(Clone, Default)]
pub struct Options {
    /// Never run the real shutdown command.
    pub dry_run: bool,
    /// Show the menu as soon as the app starts.
    pub show_on_start: bool,
    /// `--shot` mode: no tray icon, no hotkey, no single-instance check.
    pub standalone: bool,
    /// Save a screenshot of the visible overlay to this path, then exit.
    pub shot: Option<PathBuf>,
    pub demo: Demo,
    pub hotkey: Option<Hotkey>,
}

enum Phase {
    Hidden,
    Shown,
    Leaving { since: f64 },
    Acting {
        since: f64,
        action: Action,
        executed: bool,
        dry_done_at: Option<f64>,
        error: Option<String>,
    },
}

enum ActingOutcome {
    Idle,
    Leave,
    FailReset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseOutcome {
    Trigger,
    SnapBack,
}

/// Maps a pointer x position to knob progress (0..1). `grab_offset` keeps the
/// knob from jumping to the cursor when the grab did not start dead-centre.
pub fn progress_from_pointer(pointer_x: f32, grab_offset: f32, knob_start_x: f32, travel: f32) -> f32 {
    if travel <= 0.0 {
        return 0.0;
    }
    ((pointer_x - grab_offset - knob_start_x) / travel).clamp(0.0, 1.0)
}

/// Decides what happens when the knob is released at the given progress.
pub fn release_outcome(progress: f32) -> ReleaseOutcome {
    if progress >= COMPLETE_AT {
        ReleaseOutcome::Trigger
    } else {
        ReleaseOutcome::SnapBack
    }
}

fn approach(current: f32, target: f32, dt: f32, rate: f32) -> f32 {
    current + (target - current) * (1.0 - (-rate * dt.max(0.0)).exp())
}

pub struct MacSlideApp {
    shared: Arc<Shared>,
    opts: Options,
    phase: Phase,
    shown_at: f64,
    pending_show: bool,
    bg: Option<TextureHandle>,
    hwnd: isize,
    prev_foreground: isize,
    dragging: Option<Action>,
    grab_offset: f32,
    progress: [f32; 2],
    back_anim: [Option<(f64, f32)>; 2],
    hover: [f32; 2],
    close_hover: f32,
    shot_done: bool,
}

impl MacSlideApp {
    pub fn new(cc: &eframe::CreationContext<'_>, shared: Arc<Shared>, opts: Options) -> Self {
        ui::install_fonts(&cc.egui_ctx);
        cc.egui_ctx.style_mut(|style| {
            // all animation is driven by hand, keep egui's own animations off
            style.animation_time = 0.0;
        });
        let _ = shared.ctx.set(cc.egui_ctx.clone());

        let app = Self {
            shared,
            opts,
            phase: Phase::Hidden,
            shown_at: 0.0,
            pending_show: false,
            bg: None,
            hwnd: 0,
            prev_foreground: 0,
            dragging: None,
            grab_offset: 0.0,
            progress: [0.0; 2],
            back_anim: [None; 2],
            hover: [0.0; 2],
            close_hover: 0.0,
            shot_done: false,
        };

        if !app.opts.standalone {
            let hotkey = app
                .opts
                .hotkey
                .clone()
                .unwrap_or_else(Hotkey::default_power_menu);
            logline!("starting shell (hotkey {})", hotkey.label);
            if let Err(err) = platform::start_shell(app.shared.clone(), hotkey) {
                logline!("shell start failed: {err}");
            }
        }
        app
    }

    fn tick(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.05);

        // ---- requests from the tray thread / forwarded from other instances ----
        if self.shared.quit_requested.swap(false, SeqCst) {
            logline!("quit requested; closing window");
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let want_show = self.shared.show_requested.swap(false, SeqCst) || self.pending_show;
        self.pending_show = false;
        if want_show {
            match self.phase {
                Phase::Hidden => self.begin_show(ctx, now),
                Phase::Leaving { .. } => self.pending_show = true,
                _ => logline!("show requested while overlay is already up; ignoring"),
            }
        }

        // ---- phase ticks ----
        match self.phase {
            Phase::Acting { .. } => match self.tick_acting(now) {
                ActingOutcome::Leave => self.begin_leave(now),
                ActingOutcome::FailReset => self.reset_after_failure(now),
                ActingOutcome::Idle => {}
            },
            Phase::Leaving { since } => {
                if now - since >= LEAVE_DUR {
                    self.finish_leave();
                }
            }
            _ => {}
        }

        // ---- --shot: grab the composited screen once the overlay has settled ----
        if let Some(path) = self.opts.shot.clone() {
            if !self.shot_done
                && !matches!(self.phase, Phase::Hidden | Phase::Leaving { .. })
                && now - self.shown_at >= SHOT_SETTLE
            {
                self.shot_done = true;
                take_shot(&path);
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
        }

        if matches!(self.phase, Phase::Hidden) {
            return; // parked: stay completely idle until woken again
        }

        // ---- animations / input ----
        if matches!(self.phase, Phase::Shown) {
            self.tick_snap_back(now);
            self.handle_input(ctx, now, dt);
        } else {
            self.decay_hovers(dt);
        }

        // ---- paint ----
        let (fade, appear) = self.visual_progress(now);
        let acting = match &self.phase {
            Phase::Acting { action, .. } => Some(*action),
            _ => None,
        };
        let error = match &self.phase {
            Phase::Acting { error: Some(err), .. } => Some(err.as_str()),
            _ => None,
        };
        let sliders = [
            SliderView {
                progress: self.progress[0],
                hover: self.hover[0],
            },
            SliderView {
                progress: self.progress[1],
                hover: self.hover[1],
            },
        ];
        let screen = ctx.screen_rect();
        let bg = self.bg.as_ref();
        let close_hover = self.close_hover;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let view = FrameView {
                    fade,
                    appear,
                    bg,
                    sliders,
                    acting,
                    close_hover,
                    time: now,
                    error,
                };
                ui::draw_overlay(ui.painter(), screen, &view);
            });

        // keep animating (spinner, hovers, intro) while the overlay is visible
        ctx.request_repaint();
    }

    fn tick_acting(&mut self, now: f64) -> ActingOutcome {
        let Phase::Acting {
            since,
            action,
            executed,
            dry_done_at,
            error,
        } = &mut self.phase
        else {
            return ActingOutcome::Idle;
        };
        let since = *since;
        let action = *action;

        if !*executed && now - since >= ACT_DELAY {
            *executed = true;
            if self.opts.dry_run {
                logline!("dry-run: {action:?} would run now");
                *dry_done_at = Some(now);
            } else {
                let restart = action == Action::Restart;
                match platform::spawn_shutdown(restart) {
                    Ok(()) => logline!("{action:?}: shutdown command started"),
                    Err(err) => {
                        logline!("{action:?} failed: {err}");
                        *error = Some(err);
                    }
                }
            }
        }

        if let Some(done_at) = *dry_done_at {
            if now - done_at >= DRY_RUN_LINGER {
                return ActingOutcome::Leave;
            }
        } else if error.is_some() && now - since >= ACT_DELAY + ERROR_RESET {
            return ActingOutcome::FailReset;
        }
        ActingOutcome::Idle
    }

    fn tick_snap_back(&mut self, now: f64) {
        for i in 0..2 {
            if let Some((t0, from)) = self.back_anim[i] {
                let t = ((now - t0) / BACK_DUR) as f32;
                if t >= 1.0 {
                    self.back_anim[i] = None;
                    self.progress[i] = 0.0;
                } else {
                    self.progress[i] = from * (1.0 - ui::ease_out_cubic(t));
                }
            }
        }
    }

    fn decay_hovers(&mut self, dt: f32) {
        for hover in &mut self.hover {
            *hover = approach(*hover, 0.0, dt, 12.0);
        }
        self.close_hover = approach(self.close_hover, 0.0, dt, 12.0);
    }

    fn handle_input(&mut self, ctx: &Context, now: f64, dt: f32) {
        if self.opts.demo.active {
            return; // frozen demo state for screenshots
        }
        let (pos, pressed, down, released, esc) = ctx.input(|i| {
            (
                i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()),
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.key_pressed(egui::Key::Escape),
            )
        });

        if esc && self.dragging.is_none() {
            logline!("escape pressed");
            self.begin_leave(now);
            return;
        }

        let intro_ready = now - self.shown_at >= INTRO_DUR * 0.45;
        let lay = ui::compute_layout(ctx.screen_rect());

        // safety: if the button went up without us seeing the release event
        if let Some(action) = self.dragging {
            if !down {
                self.release_drag(action, now);
            }
        }

        if pressed && self.dragging.is_none() && intro_ready {
            if let Some(pos) = pos {
                if let Some(action) = ui::knob_hit(&lay, pos, self.progress) {
                    let i = action.index();
                    self.dragging = Some(action);
                    self.back_anim[i] = None;
                    self.grab_offset = pos.x - lay.knob_center_x(action, self.progress[i]);
                    logline!("drag started on {action:?}");
                } else if ui::close_hit(&lay, pos) {
                    logline!("close button pressed");
                    self.begin_leave(now);
                    return;
                }
            }
        }

        if let (Some(action), Some(pos)) = (self.dragging, pos) {
            let i = action.index();
            let start_x = lay.pills[i].left() + lay.knob_inset + lay.knob_radius;
            self.progress[i] = progress_from_pointer(pos.x, self.grab_offset, start_x, lay.knob_travel);
        }

        if released {
            if let Some(action) = self.dragging {
                self.release_drag(action, now);
            }
        }

        // hover targets + cursor
        let mut targets = [0.0f32; 2];
        let mut close_target = 0.0f32;
        let mut cursor = egui::CursorIcon::Default;
        if let Some(action) = self.dragging {
            targets[action.index()] = 1.0;
            cursor = egui::CursorIcon::Grabbing;
        } else if let Some(pos) = pos {
            if let Some(action) = ui::knob_hit(&lay, pos, self.progress) {
                targets[action.index()] = 1.0;
                cursor = egui::CursorIcon::PointingHand;
            } else if ui::close_hit(&lay, pos) {
                close_target = 1.0;
                cursor = egui::CursorIcon::PointingHand;
            }
        }
        for i in 0..2 {
            self.hover[i] = approach(self.hover[i], targets[i], dt, 18.0);
        }
        self.close_hover = approach(self.close_hover, close_target, dt, 18.0);
        ctx.set_cursor_icon(cursor);
    }

    fn release_drag(&mut self, action: Action, now: f64) {
        self.dragging = None;
        let i = action.index();
        let progress = self.progress[i];
        if release_outcome(progress) == ReleaseOutcome::Trigger {
            logline!("{action:?} armed at {progress:.2}; acting");
            self.progress[i] = 1.0;
            self.back_anim[i] = None;
            self.phase = Phase::Acting {
                since: now,
                action,
                executed: false,
                dry_done_at: None,
                error: None,
            };
        } else {
            logline!("{action:?} released early at {progress:.2}; snapping back");
            self.back_anim[i] = Some((now, progress));
        }
    }

    /// Captures + blurs the desktop and brings the overlay to the front.
    fn begin_show(&mut self, ctx: &Context, now: f64) {
        logline!("begin_show");

        // 1. Grab the desktop *before* our window is on screen.
        let pic = match capture::capture_screen() {
            Some(cap) => {
                let pic = blur::process_screenshot(&cap.rgba, cap.width, cap.height, blur::TARGET_WIDTH);
                if blur::mean_luminance(&pic) < 1.5 {
                    logline!("capture of {}x{} looked black; using fallback backdrop", cap.width, cap.height);
                    blur::fallback_backdrop(160, 90)
                } else {
                    logline!("captured {}x{} and blurred to {}x{}", cap.width, cap.height, pic.width, pic.height);
                    pic
                }
            }
            None => {
                logline!("screen capture failed; using fallback backdrop");
                blur::fallback_backdrop(160, 90)
            }
        };
        let rgba = blur::to_rgba(&pic);
        let image = egui::ColorImage::from_rgba_unmultiplied([pic.width, pic.height], &rgba);
        self.bg = Some(ctx.load_texture("macslide-backdrop", image, TextureOptions::LINEAR));

        // 2. Pop the overlay over the primary monitor and take focus.
        self.hwnd = platform::find_overlay_window();
        if self.hwnd != 0 {
            self.prev_foreground = platform::present_overlay(self.hwnd);
        } else {
            logline!("overlay window handle not found");
        }

        // 3. Reset interaction state.
        self.dragging = None;
        self.progress = [0.0; 2];
        self.back_anim = [None; 2];
        self.hover = [0.0; 2];
        self.close_hover = 0.0;
        self.shot_done = false;
        self.shown_at = now;
        self.phase = Phase::Shown;

        // 4. Frozen demo state for `--shot` (dev only).
        if self.opts.demo.active {
            self.progress = self.opts.demo.progress;
            self.hover = self.opts.demo.hover_knob;
            self.close_hover = self.opts.demo.hover_close;
            if let Some(action) = self.opts.demo.busy {
                self.progress[action.index()] = 1.0;
                self.phase = Phase::Acting {
                    since: now,
                    action,
                    executed: true,
                    dry_done_at: None,
                    error: None,
                };
            }
        }
        ctx.request_repaint();
    }

    fn begin_leave(&mut self, now: f64) {
        if matches!(self.phase, Phase::Leaving { .. } | Phase::Hidden) {
            return;
        }
        self.dragging = None;
        self.phase = Phase::Leaving { since: now };
    }

    fn finish_leave(&mut self) {
        if self.hwnd != 0 {
            platform::park_overlay(self.hwnd, self.prev_foreground);
        }
        self.phase = Phase::Hidden;
        self.bg = None; // free the backdrop texture while idle
        self.dragging = None;
        self.progress = [0.0; 2];
        self.back_anim = [None; 2];
        self.hover = [0.0; 2];
        self.close_hover = 0.0;
        logline!("overlay parked off-screen");
    }

    fn reset_after_failure(&mut self, now: f64) {
        logline!("resetting overlay after failed action");
        self.phase = Phase::Shown;
        self.shown_at = now;
        self.progress = [0.0; 2];
        self.back_anim = [None; 2];
        self.dragging = None;
    }

    /// Returns `(fade, appear)` for the current frame.
    fn visual_progress(&self, now: f64) -> (f32, f32) {
        if self.opts.demo.active {
            return (1.0, 1.0);
        }
        match self.phase {
            Phase::Hidden => (0.0, 0.0),
            Phase::Shown | Phase::Acting { .. } => {
                let t = now - self.shown_at;
                let appear = ui::ease_out_cubic((t / INTRO_DUR).clamp(0.0, 1.0) as f32);
                let fade = (t / (INTRO_DUR * 0.72)).clamp(0.0, 1.0) as f32;
                (fade, appear)
            }
            Phase::Leaving { since } => {
                let t = ((now - since) / LEAVE_DUR).clamp(0.0, 1.0) as f32;
                (1.0 - t * t, 1.0)
            }
        }
    }
}

impl eframe::App for MacSlideApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.tick(ctx);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 1.0]
    }
}

/// Grabs the (composited) screen — including our own overlay — and saves it.
fn take_shot(path: &std::path::Path) {
    match capture::capture_screen() {
        Some(cap) => match image::save_buffer(
            path,
            &cap.rgba,
            cap.width as u32,
            cap.height as u32,
            image::ExtendedColorType::Rgba8,
        ) {
            Ok(()) => logline!("shot saved to {} ({}x{})", path.display(), cap.width, cap.height),
            Err(err) => logline!("shot save failed: {err}"),
        },
        None => logline!("shot capture failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_maps_linearly_to_progress() {
        let start = 100.0;
        let travel = 400.0;
        assert_eq!(progress_from_pointer(100.0, 0.0, start, travel), 0.0);
        assert_eq!(progress_from_pointer(300.0, 0.0, start, travel), 0.5);
        assert_eq!(progress_from_pointer(500.0, 0.0, start, travel), 1.0);
        // clamping outside the track
        assert_eq!(progress_from_pointer(0.0, 0.0, start, travel), 0.0);
        assert_eq!(progress_from_pointer(9999.0, 0.0, start, travel), 1.0);
        // a grab that starts 20px off-centre must not make the knob jump
        assert_eq!(progress_from_pointer(120.0, 20.0, start, travel), 0.0);
        assert_eq!(progress_from_pointer(520.0, 20.0, start, travel), 1.0);
        // degenerate travel
        assert_eq!(progress_from_pointer(50.0, 0.0, start, 0.0), 0.0);
    }

    #[test]
    fn threshold_decides_trigger_or_snap_back() {
        assert_eq!(release_outcome(0.0), ReleaseOutcome::SnapBack);
        assert_eq!(release_outcome(0.5), ReleaseOutcome::SnapBack);
        assert_eq!(release_outcome(COMPLETE_AT - 0.001), ReleaseOutcome::SnapBack);
        assert_eq!(release_outcome(COMPLETE_AT), ReleaseOutcome::Trigger);
        assert_eq!(release_outcome(1.0), ReleaseOutcome::Trigger);
    }

    #[test]
    fn approach_converges_monotonically() {
        let mut v = 0.0;
        for _ in 0..60 {
            let next = approach(v, 1.0, 1.0 / 60.0, 12.0);
            assert!(next >= v && next <= 1.0);
            v = next;
        }
        assert!(v > 0.98);
        assert_eq!(approach(0.3, 0.3, 0.016, 12.0), 0.3);
    }
}
