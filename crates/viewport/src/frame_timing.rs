//! How long the viewport's CPU work took per frame, measured for the debug driver.
//!
//! Compiled only where the debug driver is. While no measurement runs, each
//! hook costs one relaxed atomic load, and a frame one more to count it. The times are CPU times on the drawing
//! thread: what the GPU does with the submitted work is not in them.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

static MEASURING: AtomicBool = AtomicBool::new(false);
static FRAMES: AtomicU64 = AtomicU64::new(0);
static RECORDING: Mutex<Option<Recording>> = Mutex::new(None);

/// A part of the viewport's work on the drawing thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Handling one input event in the scene graph's update nodes.
    Update,
    /// Running the scene graph to the primitive of a frame.
    Scene,
    /// The primitive's `prepare`: uploads and the renderer's per frame work.
    Prepare,
    /// The primitive's `render`: encoding the draw commands.
    Render,
}

/// One frame the viewport drew.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Frame {
    /// From the start of the frame before to the start of this one, `None` for the first.
    pub interval: Option<Duration>,
    pub scene: Duration,
    pub prepare: Duration,
    pub render: Duration,
    /// The renderer that drew the frame's surface, as the workspace names it.
    pub renderer: Option<&'static str>,
    /// Triangles of the mesh the frame showed.
    pub triangles: Option<usize>,
    /// Where the frame drew.
    pub target: Option<Target>,
    /// What the frame showed, as the app last named it with [`note_view`].
    pub view: Option<String>,
}

/// Where a frame drew.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    /// The window in physical pixels.
    pub window: [u32; 2],
    pub scale_factor: f32,
    /// The viewport in logical pixels.
    pub bounds: iced::Rectangle,
}

/// The frames and events of one measurement.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Measurement {
    pub frames: Vec<Frame>,
    /// The time of every input event the viewport handled.
    pub updates: Vec<Duration>,
    /// Times the workspace reports beside the frame stages, by series.
    pub notes: Vec<(&'static str, Vec<Duration>)>,
    /// From the start of the measurement to its end.
    pub duration: Duration,
}

#[derive(Debug)]
struct Recording {
    started: Instant,
    last_frame: Option<Instant>,
    view: Option<String>,
    measurement: Measurement,
}

/// Starts a measurement, dropping one still running.
pub fn start() {
    *RECORDING.lock().unwrap_or_else(PoisonError::into_inner) = Some(Recording {
        started: Instant::now(),
        last_frame: None,
        view: None,
        measurement: Measurement::default(),
    });
    MEASURING.store(true, Ordering::Relaxed);
}

/// Ends the measurement, `None` when none runs.
pub fn stop() -> Option<Measurement> {
    MEASURING.store(false, Ordering::Relaxed);
    let recording = RECORDING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()?;
    Some(Measurement {
        duration: recording.started.elapsed(),
        ..recording.measurement
    })
}

/// Whether a measurement runs.
#[must_use]
pub fn measuring() -> bool {
    MEASURING.load(Ordering::Relaxed)
}

fn with_recording(f: impl FnOnce(&mut Recording)) {
    if let Some(recording) = RECORDING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
    {
        f(recording);
    }
}

/// How many frames the viewports of the process drew, measured or not.
#[must_use]
pub fn frames_drawn() -> u64 {
    FRAMES.load(Ordering::Relaxed)
}

/// Starts the next frame, drawn into `target`.
pub(crate) fn begin_frame(target: impl FnOnce() -> Target) {
    FRAMES.fetch_add(1, Ordering::Relaxed);
    if !measuring() {
        return;
    }
    let now = Instant::now();
    with_recording(|recording| {
        let interval = recording.last_frame.map(|last| now - last);
        recording.last_frame = Some(now);
        recording.measurement.frames.push(Frame {
            interval,
            target: Some(target()),
            view: recording.view.clone(),
            ..Frame::default()
        });
    });
}

/// Names what the frames from now on show, such as the document on screen.
pub fn note_view(name: impl FnOnce() -> String) {
    if measuring() {
        with_recording(|recording| {
            let name = name();
            if recording.view.as_ref() != Some(&name) {
                recording.view = Some(name);
            }
        });
    }
}

/// Names the renderer that draws the current frame's surface.
pub fn note_renderer(name: &'static str) {
    if measuring() {
        with_recording(|recording| {
            if let Some(frame) = recording.measurement.frames.last_mut() {
                frame.renderer = Some(name);
            }
        });
    }
}

/// Gives the triangles of the mesh the current frame shows.
pub fn note_triangles(triangles: usize) {
    if measuring() {
        with_recording(|recording| {
            if let Some(frame) = recording.measurement.frames.last_mut() {
                frame.triangles = Some(triangles);
            }
        });
    }
}

/// Adds `took` to the series `name` reported beside the frame stages.
pub fn note_time(name: &'static str, took: Duration) {
    if measuring() {
        with_recording(|recording| {
            let notes = &mut recording.measurement.notes;
            match notes.iter_mut().find(|(n, _)| *n == name) {
                Some((_, times)) => times.push(took),
                None => notes.push((name, vec![took])),
            }
        });
    }
}

/// A stage being timed, recorded when dropped.
pub(crate) struct Span(Option<(Stage, Instant)>);

impl Span {
    pub(crate) fn start(stage: Stage) -> Self {
        Self(measuring().then(|| (stage, Instant::now())))
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        let Some((stage, at)) = self.0 else {
            return;
        };
        let took = at.elapsed();
        with_recording(|recording| {
            let measurement = &mut recording.measurement;
            if stage == Stage::Update {
                measurement.updates.push(took);
                return;
            }
            let Some(frame) = measurement.frames.last_mut() else {
                return;
            };
            match stage {
                Stage::Scene => frame.scene += took,
                Stage::Prepare => frame.prepare += took,
                Stage::Render => frame.render += took,
                Stage::Update => unreachable!("handled above"),
            }
        });
    }
}

/// Count, median, 90th percentile and maximum of a series, by nearest rank.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    pub count: usize,
    pub median: Duration,
    pub p90: Duration,
    pub max: Duration,
}

impl Summary {
    /// The summary of `times`, `None` when it is empty.
    #[must_use]
    pub fn of(times: &[Duration]) -> Option<Self> {
        if times.is_empty() {
            return None;
        }
        let mut sorted = times.to_vec();
        sorted.sort_unstable();
        let rank = |p: usize| sorted[(sorted.len() * p).div_ceil(100) - 1];
        Some(Self {
            count: sorted.len(),
            median: rank(50),
            p90: rank(90),
            max: sorted[sorted.len() - 1],
        })
    }
}

fn ms(d: Duration) -> String {
    format!("{:.3}", d.as_secs_f64() * 1000.0)
}

impl Measurement {
    /// The per frame series of the report, by name.
    #[must_use]
    pub fn series(&self) -> Vec<(&'static str, Vec<Duration>)> {
        let frames = &self.frames;
        let mut series = vec![
            ("update", self.updates.clone()),
            ("scene", frames.iter().map(|f| f.scene).collect()),
            ("prepare", frames.iter().map(|f| f.prepare).collect()),
            ("render", frames.iter().map(|f| f.render).collect()),
            (
                "cpu",
                frames
                    .iter()
                    .map(|f| f.scene + f.prepare + f.render)
                    .collect(),
            ),
            (
                "interval",
                frames.iter().filter_map(|f| f.interval).collect(),
            ),
        ];
        series.extend(self.notes.iter().cloned());
        series
    }

    /// The report the debug driver writes, headed by `context` lines such as the build.
    #[must_use]
    pub fn report(&self, context: &[(&str, String)]) -> String {
        let mut out = String::from("# CADara frame timing\n");
        for (key, value) in context {
            let _ = writeln!(out, "{key}: {value}");
        }
        let _ = writeln!(
            out,
            "document: {}",
            self.changing(|f| f.view.clone(), "unnamed")
        );
        let _ = writeln!(
            out,
            "measured: {} frames, {} events in {:.3} s",
            self.frames.len(),
            self.updates.len(),
            self.duration.as_secs_f64()
        );
        let window = self.changing(
            |f| {
                f.target.map(|t| {
                    format!(
                        "{}x{} physical, scale factor {}, viewport {}x{} logical",
                        t.window[0], t.window[1], t.scale_factor, t.bounds.width, t.bounds.height
                    )
                })
            },
            "unknown",
        );
        let _ = writeln!(out, "window: {window}");
        let _ = writeln!(out, "renderer: {}", self.renderers());
        let _ = writeln!(out, "triangles: {}", self.triangles());
        let _ = writeln!(
            out,
            "\n{:<11}{:>7}{:>11}{:>11}{:>11}",
            "ms", "count", "median", "p90", "max"
        );
        let series = self.series();
        for (name, times) in &series {
            let _ = match Summary::of(times) {
                Some(s) => writeln!(
                    out,
                    "{name:<11}{:>7}{:>11}{:>11}{:>11}",
                    s.count,
                    ms(s.median),
                    ms(s.p90),
                    ms(s.max)
                ),
                None => writeln!(out, "{name:<11}{:>7}{:>11}{:>11}{:>11}", 0, "-", "-", "-"),
            };
        }
        out.push('\n');
        for (name, times) in &series {
            let list: Vec<String> = times.iter().copied().map(ms).collect();
            let _ = writeln!(out, "raw {name}: {}", list.join(" "));
        }
        out
    }

    /// Each value `of` the frames gives and how many frames gave it, in order of first use.
    fn counts(&self, of: impl Fn(&Frame) -> Option<String>, unknown: &str) -> Vec<(String, usize)> {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for frame in &self.frames {
            let value = of(frame).unwrap_or_else(|| unknown.into());
            match counts.iter_mut().find(|(v, _)| *v == value) {
                Some((_, count)) => *count += 1,
                None => counts.push((value, 1)),
            }
        }
        counts
    }

    /// Values with their frame counts, such as `a (2 frames), b (1 frame)`.
    fn counted(counts: &[(String, usize)]) -> String {
        counts
            .iter()
            .map(|(value, count)| match count {
                1 => format!("{value} (1 frame)"),
                _ => format!("{value} ({count} frames)"),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The value `of` the frames, or the values with their frame counts when it changed.
    fn changing(&self, of: impl Fn(&Frame) -> Option<String>, unknown: &str) -> String {
        match self.counts(of, unknown).as_slice() {
            [] => "no frame drawn".into(),
            [(value, _)] => value.clone(),
            counts => format!("changed, {}", Self::counted(counts)),
        }
    }

    /// Each renderer that drew and how many frames it drew, in order of first use.
    fn renderers(&self) -> String {
        match self
            .counts(|f| f.renderer.map(str::to_owned), "unnamed")
            .as_slice()
        {
            [] => "none".into(),
            counts => Self::counted(counts),
        }
    }

    /// The triangles shown, as a range when they changed.
    fn triangles(&self) -> String {
        let shown = self.frames.iter().filter_map(|f| f.triangles);
        match (shown.clone().min(), shown.max()) {
            (Some(min), Some(max)) if min == max => min.to_string(),
            (Some(min), Some(max)) => format!("{min} to {max}"),
            _ => "unknown".into(),
        }
    }
}
