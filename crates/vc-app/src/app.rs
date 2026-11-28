//! The main window: top bar (app name, mic, status), pitch lane, note readout, input level, footer.

use crate::engine::{Engine, Event, Frame, Phase};
use crate::lane::{PitchLane, SPAN_S};
use crate::theme;
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use std::collections::VecDeque;
use vc_core::Note;
use vc_dsp::setup::SilenceReport;

/// How long the last note stays on the readout after the voice stops.
const HOLD_S: f64 = 0.6;
/// Level meter range in dBFS.
const METER_MIN_DB: f32 = -70.0;

pub struct VocalCoachApp {
    engine: Engine,
    phase: Phase,
    room: Option<SilenceReport>,
    history: VecDeque<Frame>,
    now: f64,
    lane: PitchLane,
    last_voiced: Option<(f64, f32)>,
    level_dbfs: f32,
}

impl VocalCoachApp {
    pub fn new(cc: &eframe::CreationContext<'_>, mic: Option<String>) -> Self {
        theme::install(&cc.egui_ctx);
        Self {
            engine: Engine::start(cc.egui_ctx.clone(), mic.as_deref()),
            phase: Phase::Starting,
            room: None,
            history: VecDeque::new(),
            now: 0.0,
            lane: PitchLane::default(),
            last_voiced: None,
            level_dbfs: METER_MIN_DB,
        }
    }

    fn handle_events(&mut self) {
        for e in self.engine.poll() {
            match e {
                Event::Phase(p) => {
                    if p == Phase::MeasuringRoom {
                        self.history.clear();
                        self.last_voiced = None;
                    }
                    self.phase = p;
                }
                Event::Room(r) => self.room = Some(r),
                Event::Frames { frames, now } => {
                    self.now = now;
                    for f in frames {
                        self.level_dbfs = f.level_dbfs;
                        if let Some(hz) = f.f0_hz {
                            self.last_voiced = Some((f.t, hz));
                        }
                        self.history.push_back(f);
                    }
                    while self.history.front().is_some_and(|f| f.t < self.now - SPAN_S - 1.0) {
                        self.history.pop_front();
                    }
                }
            }
        }
    }

    fn top_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Vocal Coach").font(theme::bold(20.0)).color(theme::TEXT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (text, colors) = match &self.phase {
                    Phase::Starting => ("STARTING".to_string(), theme::INFO),
                    Phase::MeasuringRoom => ("MEASURING ROOM — STAY QUIET".to_string(), theme::NEAR),
                    Phase::Listening => ("LISTENING".to_string(), theme::GOOD),
                    Phase::Failed(_) => ("NO MICROPHONE".to_string(), theme::OFF),
                };
                pill(ui, &text, colors);
                if let Some(i) = self.engine.input() {
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(&i.description).color(theme::MUTED));
                    if i.is_bluetooth() {
                        pill(ui, "BLUETOOTH MIC — PITCH ONLY", theme::OFF);
                    }
                }
            });
        });
    }

    fn readout(&self, ui: &mut egui::Ui) {
        let current = self.last_voiced.filter(|(t, _)| self.now - t < HOLD_S);
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new("NOTE").font(theme::font(12.0)).color(theme::MUTED));
            match current.and_then(|(_, hz)| Note::nearest(f64::from(hz)).map(|n| (hz, n))) {
                Some((hz, (note, cents))) => {
                    let cents = cents as f32;
                    ui.label(
                        egui::RichText::new(note.to_string()).font(theme::bold(88.0)).color(theme::TEXT),
                    );
                    ui.label(
                        egui::RichText::new(format!("{:+.0} cents", cents))
                            .font(theme::bold(22.0))
                            .color(theme::cents_color(cents)),
                    );
                    ui.add_space(10.0);
                    cents_meter(ui, Some(cents));
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!("{hz:.1} Hz"))
                            .font(theme::mono(14.0))
                            .color(theme::MUTED),
                    );
                }
                None => {
                    // Same height as the note layout, so the card does not jump.
                    ui.label(egui::RichText::new(" ").font(theme::bold(88.0)));
                    ui.label(
                        egui::RichText::new("Waiting for your voice")
                            .font(theme::font(18.0))
                            .color(theme::MUTED),
                    );
                    ui.add_space(10.0);
                    cents_meter(ui, None);
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(" ").font(theme::mono(14.0)));
                }
            }
        });
        ui.add_space(12.0);
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new("INPUT").font(theme::font(12.0)).color(theme::MUTED));
            ui.add_space(6.0);
            level_meter(ui, self.level_dbfs, self.room.as_ref());
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(format!("{:.0} dBFS", self.level_dbfs.max(METER_MIN_DB)))
                    .font(theme::mono(14.0))
                    .color(theme::MUTED),
            );
        });
    }

    fn footer(&self, ui: &mut egui::Ui) -> bool {
        let mut remeasure = false;
        ui.horizontal(|ui| {
            let mut parts = Vec::new();
            if let Some(r) = &self.room {
                parts.push(format!("floor {:.1} dBFS", r.cleaned_floor_dbfs));
                parts.push(format!("gate {:.1} dBFS", r.gate_dbfs()));
                parts.push(match r.hum {
                    Some(h) => format!("hum {:.0} Hz removed", h.mains_hz),
                    None => "no hum".into(),
                });
            }
            if let Some(s) = self.engine.stats() {
                parts.push(format!(
                    "buffer {}",
                    self.engine.buffer_frames().map_or("default".to_string(), |b| b.to_string())
                ));
                parts.push(format!("input latency {:.1} ms", s.reported_latency_us as f64 / 1000.0));
                parts.push(format!("dropouts {}", s.dropped_samples + s.stream_errors));
            }
            ui.label(egui::RichText::new(parts.join("  ·  ")).font(theme::mono(12.0)).color(theme::MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let enabled = self.phase == Phase::Listening;
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(egui::RichText::new("Measure room again").color(theme::SURFACE)),
                    )
                    .clicked()
                {
                    remeasure = true;
                }
            });
        });
        remeasure
    }
}

impl eframe::App for VocalCoachApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.handle_events();
        let bar = egui::Frame::new().fill(theme::CANVAS).inner_margin(egui::Margin::symmetric(24, 14));

        egui::Panel::top("top").frame(bar).show_separator_line(false).show(ui, |ui| self.top_bar(ui));
        let mut remeasure = false;
        egui::Panel::bottom("footer")
            .frame(bar)
            .show_separator_line(false)
            .show(ui, |ui| remeasure = self.footer(ui));
        egui::Panel::right("readout")
            .exact_size(300.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(theme::CANVAS).inner_margin(egui::Margin {
                left: 0,
                right: 24,
                top: 0,
                bottom: 0,
            }))
            .show(ui, |ui| self.readout(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::CANVAS).inner_margin(egui::Margin { left: 24, right: 16, top: 0, bottom: 0 }))
            .show(ui, |ui| {
                if let Phase::Failed(msg) = &self.phase {
                    banner(ui, msg, theme::OFF);
                    return;
                }
                if let Some(r) = self.room.filter(|r| !r.is_steady()) {
                    banner(
                        ui,
                        &format!(
                            "The room was not quiet while measuring (levels varied by {:.0} dB), so soft singing may not register. Measure again when it is quiet.",
                            r.spread_db
                        ),
                        theme::NEAR,
                    );
                    ui.add_space(10.0);
                }
                self.lane.show(ui, &self.history, self.now);
            });
        if remeasure {
            self.engine.request_remeasure();
        }
        // Keep animating smoothly while listening; otherwise only on events.
        if self.phase == Phase::Listening {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
        }
    }
}

fn pill(ui: &mut egui::Ui, text: &str, (fg, bg): (Color32, Color32)) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(255))
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| ui.label(egui::RichText::new(text).font(theme::bold(11.0)).color(fg)));
}

fn banner(ui: &mut egui::Ui, text: &str, (fg, bg): (Color32, Color32)) {
    egui::Frame::new().fill(bg).corner_radius(theme::RADIUS).inner_margin(14).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(text).color(fg));
    });
}

/// Horizontal −50…+50 cent meter with a green in-tune zone.
fn cents_meter(ui: &mut egui::Ui, cents: Option<f32>) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
    let p = ui.painter_at(rect);
    let x = |c: f32| rect.center().x + c.clamp(-50.0, 50.0) / 50.0 * rect.width() / 2.0;
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 6.0));
    p.rect_filled(track, CornerRadius::same(3), theme::GRID_NATURAL);
    let zone = Rect::from_x_y_ranges(x(-theme::IN_TUNE_CENTS)..=x(theme::IN_TUNE_CENTS), track.y_range());
    p.rect_filled(zone, CornerRadius::same(3), theme::GOOD.1);
    p.vline(rect.center().x, rect.y_range(), Stroke::new(1.5, theme::TEXT));
    if let Some(c) = cents {
        p.circle_filled(Pos2::new(x(c), rect.center().y), 7.0, theme::cents_color(c));
    }
}

/// Input level bar with the noise floor and the voicing gate marked.
fn level_meter(ui: &mut egui::Ui, level: f32, room: Option<&SilenceReport>) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 14.0), Sense::hover());
    let p = ui.painter_at(rect);
    let x = |db: f32| rect.left() + ((db - METER_MIN_DB) / -METER_MIN_DB).clamp(0.0, 1.0) * rect.width();
    p.rect_filled(rect, CornerRadius::same(3), theme::GRID_NATURAL);
    let voiced_color = match room {
        Some(r) if level >= r.gate_dbfs() => theme::TEXT,
        _ => theme::MUTED,
    };
    let fill = Rect::from_x_y_ranges(rect.left()..=x(level), rect.y_range());
    p.rect_filled(fill, CornerRadius::same(3), if level > -3.0 { theme::OFF.0 } else { voiced_color });
    if let Some(r) = room {
        p.vline(x(r.gate_dbfs()), rect.expand(3.0).y_range(), Stroke::new(2.0, theme::GOOD.0));
    }
    p.rect_stroke(rect, CornerRadius::same(3), Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
}
