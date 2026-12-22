//! Standard sizes of holes for metric screws, which fill the numbers of a hole.
//!
//! A table is read only when a size is picked. The hole stores the numbers it got, so a
//! change here never moves a saved hole.

use super::hole::{Hole, HoleKind};
use super::thread::Thread;
use serde::{Deserialize, Serialize};

/// The screw size a hole was sized for, `None` on a hole with numbers of its own.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HoleSize {
    pub standard: HoleStandard,
    /// The designation of the size in its standard, like `M5`.
    pub designation: String,
    pub fit: HoleFit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HoleStandard {
    /// ISO metric screws with the coarse pitch.
    IsoMetric,
}

/// What the diameter of a sized hole leaves for the screw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HoleFit {
    Close,
    Normal,
    Loose,
    /// The hole drilled before the thread is cut.
    TapDrill,
}

/// The recess taking the head of a screw flush, in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Counterbore {
    pub diameter: f64,
    pub depth: f64,
}

/// One row of the ISO metric tables, in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MetricSize {
    /// `M` and the nominal thread diameter.
    pub designation: &'static str,
    /// The thread's outer diameter and its coarse pitch, ISO 2306:1972 table 1.
    nominal: f64,
    pitch: f64,
    /// Clearance holes, ISO 273:1979 series fine, medium and coarse.
    close: f64,
    normal: f64,
    loose: f64,
    /// Drill before tapping the coarse pitch, ISO 2306:1972 table 1.
    tap_drill: f64,
    /// Socket head cap screws of ISO 4762, DIN 974-1:2008-02 row 1 without a washer.
    pub counterbore: Option<Counterbore>,
    /// Diameter for socket countersunk screws of ISO 10642, DIN 74:2003-04 form F, 90 degrees.
    pub countersink: Option<f64>,
}

const fn metric(
    designation: &'static str,
    [nominal, pitch]: [f64; 2],
    [close, normal, loose]: [f64; 3],
    tap_drill: f64,
    counterbore: Option<(f64, f64)>,
    countersink: Option<f64>,
) -> MetricSize {
    MetricSize {
        designation,
        nominal,
        pitch,
        close,
        normal,
        loose,
        tap_drill,
        counterbore: match counterbore {
            Some((diameter, depth)) => Some(Counterbore { diameter, depth }),
            None => None,
        },
        countersink,
    }
}

/// The ISO metric sizes from M1.6 to M36.
///
/// A size without a counterbore or countersink has none in the standard, or none that two
/// independent copies of it agree on.
#[rustfmt::skip]
pub const ISO_METRIC: &[MetricSize] = &[
    metric("M1.6", [1.6, 0.35], [1.7, 1.8, 2.0], 1.25, None, None),
    metric("M2", [2.0, 0.4], [2.2, 2.4, 2.6], 1.6, None, None),
    metric("M2.5", [2.5, 0.45], [2.7, 2.9, 3.1], 2.05, None, None),
    metric("M3", [3.0, 0.5], [3.2, 3.4, 3.6], 2.5, Some((6.5, 3.4)), Some(6.94)),
    metric("M3.5", [3.5, 0.6], [3.7, 3.9, 4.2], 2.9, None, None),
    metric("M4", [4.0, 0.7], [4.3, 4.5, 4.8], 3.3, Some((8.0, 4.4)), Some(9.18)),
    metric("M5", [5.0, 0.8], [5.3, 5.5, 5.8], 4.2, Some((10.0, 5.4)), Some(11.47)),
    metric("M6", [6.0, 1.0], [6.4, 6.6, 7.0], 5.0, Some((11.0, 6.4)), Some(13.71)),
    metric("M7", [7.0, 1.0], [7.4, 7.6, 8.0], 6.0, None, None),
    metric("M8", [8.0, 1.25], [8.4, 9.0, 10.0], 6.8, Some((15.0, 8.6)), Some(18.25)),
    metric("M10", [10.0, 1.5], [10.5, 11.0, 12.0], 8.5, Some((18.0, 10.6)), Some(22.73)),
    metric("M12", [12.0, 1.75], [13.0, 13.5, 14.5], 10.2, Some((20.0, 12.6)), Some(27.21)),
    metric("M14", [14.0, 2.0], [15.0, 15.5, 16.5], 12.0, Some((24.0, 14.6)), Some(31.19)),
    metric("M16", [16.0, 2.0], [17.0, 17.5, 18.5], 14.0, Some((26.0, 16.6)), Some(33.99)),
    metric("M18", [18.0, 2.5], [19.0, 20.0, 21.0], 15.5, None, None),
    metric("M20", [20.0, 2.5], [21.0, 22.0, 24.0], 17.5, Some((33.0, 20.6)), Some(40.71)),
    metric("M22", [22.0, 2.5], [23.0, 24.0, 26.0], 19.5, None, None),
    metric("M24", [24.0, 3.0], [25.0, 26.0, 28.0], 21.0, Some((40.0, 24.8)), None),
    metric("M27", [27.0, 3.0], [28.0, 30.0, 32.0], 24.0, None, None),
    metric("M30", [30.0, 3.5], [31.0, 33.0, 35.0], 26.5, None, None),
    metric("M33", [33.0, 3.5], [34.0, 36.0, 38.0], 29.5, None, None),
    metric("M36", [36.0, 4.0], [37.0, 39.0, 42.0], 32.0, None, None),
];

impl MetricSize {
    /// The coarse thread of the screw.
    #[must_use]
    pub fn thread(&self) -> Thread {
        Thread {
            standard: HoleStandard::IsoMetric,
            designation: self.designation.to_string(),
            diameter: self.nominal,
            pitch: self.pitch,
        }
    }

    #[must_use]
    pub const fn diameter(&self, fit: HoleFit) -> f64 {
        match fit {
            HoleFit::Close => self.close,
            HoleFit::Normal => self.normal,
            HoleFit::Loose => self.loose,
            HoleFit::TapDrill => self.tap_drill,
        }
    }
}

/// The screw and its fit, like `M5, normal fit`.
impl std::fmt::Display for HoleSize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let fit = match self.fit {
            HoleFit::Close => "close fit",
            HoleFit::Normal => "normal fit",
            HoleFit::Loose => "loose fit",
            HoleFit::TapDrill => "tap drill",
        };
        write!(f, "{}, {fit}", self.designation)
    }
}

impl HoleSize {
    #[must_use]
    pub fn metric(designation: &str, fit: HoleFit) -> Self {
        Self {
            standard: HoleStandard::IsoMetric,
            designation: designation.to_string(),
            fit,
        }
    }

    /// The table row of the size, `None` for one this version doesn't list.
    #[must_use]
    pub fn row(&self) -> Option<&'static MetricSize> {
        let table = match self.standard {
            HoleStandard::IsoMetric => ISO_METRIC,
        };
        table.iter().find(|row| row.designation == self.designation)
    }

    /// Whether both name the same screw, whatever the fit.
    #[must_use]
    pub fn same_screw(&self, other: &Self) -> bool {
        self.standard == other.standard && self.designation == other.designation
    }
}

impl Hole {
    /// Sizes the hole for `size`: its diameter and the recess for the screw's head. A threaded
    /// hole takes the thread of the screw, or none with a clearance fit. `None` keeps every
    /// number and the thread and only drops the size.
    pub fn pick_size(&mut self, size: Option<HoleSize>) {
        let Some(size) = size else {
            self.size = None;
            return;
        };
        let Some(row) = size.row() else {
            return;
        };
        self.set_diameter(row.diameter(size.fit));
        self.follow_thread(size.fit, row);
        self.size = Some(size);
        self.kind = match self.kind {
            HoleKind::Simple { .. } => self.kind,
            HoleKind::Counterbore { .. } => self.counterbore(),
            HoleKind::Countersink { .. } => self.countersink(),
        };
    }

    /// Gives the hole another fit for its screw, which changes its diameter and drops the thread
    /// with a clearance fit.
    pub fn pick_fit(&mut self, fit: HoleFit) {
        let Some(size) = self.size.take() else {
            return;
        };
        if let Some(row) = size.row() {
            self.set_diameter(row.diameter(fit));
            self.follow_thread(fit, row);
            self.size = Some(HoleSize { fit, ..size });
        } else {
            self.size = Some(size);
        }
    }

    /// Gives the hole the thread of the screw it is sized for, at the diameter of its tap drill,
    /// or takes its thread away and keeps every number. A custom hole gets none.
    pub fn set_threaded(&mut self, threaded: bool) {
        if !threaded {
            self.thread = None;
            return;
        }
        let thread = self
            .size
            .as_ref()
            .and_then(HoleSize::row)
            .map(MetricSize::thread);
        if thread.is_some() {
            self.pick_fit(HoleFit::TapDrill);
            self.thread = thread;
        }
    }

    /// A threaded hole takes the thread of `row`, which only a tap drill leaves room for.
    fn follow_thread(&mut self, fit: HoleFit, row: &MetricSize) {
        if self.thread.is_some() {
            self.thread = (fit == HoleFit::TapDrill).then(|| row.thread());
        }
    }

    /// The standard recess for the head of the screw the hole is sized for.
    #[must_use]
    pub fn standard_counterbore(&self) -> Option<Counterbore> {
        self.size.as_ref()?.row()?.counterbore
    }

    /// The standard countersink diameter for the screw the hole is sized for.
    #[must_use]
    pub fn standard_countersink(&self) -> Option<f64> {
        self.size.as_ref()?.row()?.countersink
    }
}
