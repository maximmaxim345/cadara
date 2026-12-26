//! Sizes of holes for things to buy, which fill the numbers of a hole: metric screws, heat-set
//! inserts, wood screws, nuts and shafts.
//!
//! A table is read only when a size is picked. The hole stores the numbers it got, so a
//! change here never moves a saved hole.

use super::extrude::ExtrudeExtent;
use super::hole::{Hole, HoleKind};
use super::thread::Thread;
use serde::{Deserialize, Serialize};

/// What a hole was sized for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HoleSize {
    pub standard: HoleStandard,
    /// The designation of the size in its standard, like `M5`, `M3 x 5.7`, `4 mm` or `5 x 4.5 mm`.
    pub designation: String,
    /// The fit of a metric screw, `Normal` for the rest.
    pub fit: HoleFit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HoleStandard {
    /// ISO metric screws with the coarse pitch.
    IsoMetric,
    /// Brass inserts melted into a printed part, by their thread and length.
    HeatSetInsert,
    /// Wood screws with a flat head, by their thread diameter.
    WoodScrew,
    /// Hexagon nuts, by their thread.
    HexNut,
    /// Shafts with one flat, by their diameter and what the flat leaves of it.
    DShaft,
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

/// The numbers a size fills, in mm, `None` for those it leaves to the hole.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SizeNumbers {
    /// The diameter, or the width across the flats for a nut.
    pub diameter: f64,
    /// How far a D reaches from its flat to the round side.
    pub flat: Option<f64>,
    pub depth: Option<f64>,
    pub counterbore: Option<Counterbore>,
    pub countersink: Option<f64>,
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

/// A heat-set insert, in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InsertSize {
    /// The thread and the length, with the outer diameter between them where a length is sold in two widths.
    pub designation: &'static str,
    /// The finished hole, the middle between CNC Kitchen and ruthex.
    diameter: f64,
    /// How deep both ask for, the insert and 1 mm for the plastic it pushes down.
    depth: f64,
}

const fn insert(designation: &'static str, diameter: f64, length: f64) -> InsertSize {
    InsertSize {
        designation,
        diameter,
        depth: length + 1.0,
    }
}

/// The heat-set inserts from M2 to M5 in the lengths sold as short and as standard.
#[rustfmt::skip]
pub const HEAT_SET_INSERTS: &[InsertSize] = &[
    insert("M2 x 3", 3.2, 3.0),
    insert("M2 x 4", 3.2, 4.0),
    insert("M2.5 x 4", 4.0, 4.0),
    insert("M2.5 x 5.7", 3.95, 5.7),
    insert("M3 x 3", 4.0, 3.0),
    insert("M3 x 4", 4.0, 4.0),
    insert("M3 x 5 x 4", 4.4, 4.0),
    insert("M3 x 5.7", 4.0, 5.7),
    insert("M4 x 4", 5.65, 4.0),
    insert("M4 x 8.1", 5.65, 8.1),
    insert("M5 x 5.8", 6.45, 5.8),
    insert("M5 x 9.5", 6.45, 9.5),
];

/// A wood screw with a flat head, in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WoodScrewSize {
    pub designation: &'static str,
    /// The clearance hole, the middle between two drill charts.
    diameter: f64,
    /// The widest head of DIN 7505 form A, 90 degrees.
    head: f64,
}

const fn wood_screw(designation: &'static str, diameter: f64, head: f64) -> WoodScrewSize {
    WoodScrewSize {
        designation,
        diameter,
        head,
    }
}

/// The wood screws from 3 to 6 mm.
#[rustfmt::skip]
pub const WOOD_SCREWS: &[WoodScrewSize] = &[
    wood_screw("3 mm", 3.4, 6.0),
    wood_screw("3.5 mm", 3.9, 7.0),
    wood_screw("4 mm", 4.4, 8.0),
    wood_screw("4.5 mm", 4.9, 9.0),
    wood_screw("5 mm", 5.5, 10.0),
    wood_screw("6 mm", 6.5, 12.0),
];

/// A hexagon nut, in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NutSize {
    pub designation: &'static str,
    /// The pocket's width across the flats, 0.3 mm wider than the nut.
    width: f64,
    /// The pocket's depth, 0.25 mm deeper than the nut.
    depth: f64,
}

const fn nut(designation: &'static str, width: f64, height: f64) -> NutSize {
    NutSize {
        designation,
        width: width + 0.3,
        depth: height + 0.25,
    }
}

/// The nuts from M2 to M8, by the greatest width and height ISO 4032 allows.
#[rustfmt::skip]
pub const HEX_NUTS: &[NutSize] = &[
    nut("M2", 4.0, 1.6),
    nut("M2.5", 5.0, 2.0),
    nut("M3", 5.5, 2.4),
    nut("M4", 7.0, 3.2),
    nut("M5", 8.0, 4.7),
    nut("M6", 10.0, 5.2),
    nut("M8", 13.0, 6.8),
];

/// A shaft with one flat, in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShaftSize {
    pub designation: &'static str,
    /// The hole's diameter, 0.25 mm wider than the shaft.
    diameter: f64,
    /// From the hole's flat to its round side, 0.25 mm more than the shaft's.
    flat: f64,
}

const fn shaft(designation: &'static str, diameter: f64, flat: f64) -> ShaftSize {
    ShaftSize {
        designation,
        diameter: diameter + 0.25,
        flat: flat + 0.25,
    }
}

/// The shafts of common motors, and the 6 x 4.5 mm one of potentiometers.
#[rustfmt::skip]
pub const D_SHAFTS: &[ShaftSize] = &[
    shaft("3 x 2.5 mm", 3.0, 2.5),
    shaft("4 x 3.5 mm", 4.0, 3.5),
    shaft("5 x 4.5 mm", 5.0, 4.5),
    shaft("6 x 5.5 mm", 6.0, 5.5),
    shaft("6 x 4.5 mm", 6.0, 4.5),
    shaft("8 x 7.5 mm", 8.0, 7.5),
];

/// The outline of a hole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoleShape {
    Round,
    Hexagon,
    DShaft,
}

impl HoleShape {
    #[must_use]
    pub const fn of(kind: &HoleKind) -> Self {
        match kind {
            HoleKind::Hexagon { .. } => Self::Hexagon,
            HoleKind::DShaft { .. } => Self::DShaft,
            _ => Self::Round,
        }
    }
}

impl HoleStandard {
    pub const ALL: [Self; 5] = [
        Self::IsoMetric,
        Self::HeatSetInsert,
        Self::WoodScrew,
        Self::HexNut,
        Self::DShaft,
    ];

    /// The table row of the metric screw `designation`, `None` for the other standards and for one
    /// this version doesn't list.
    pub(super) fn metric_row(self, designation: &str) -> Option<&'static MetricSize> {
        ISO_METRIC
            .iter()
            .filter(|_| self == Self::IsoMetric)
            .find(|row| row.designation == designation)
    }

    /// The designations of the sizes, smallest first.
    #[must_use]
    pub fn designations(self) -> Vec<&'static str> {
        match self {
            Self::IsoMetric => ISO_METRIC.iter().map(|row| row.designation).collect(),
            Self::HeatSetInsert => HEAT_SET_INSERTS.iter().map(|row| row.designation).collect(),
            Self::WoodScrew => WOOD_SCREWS.iter().map(|row| row.designation).collect(),
            Self::HexNut => HEX_NUTS.iter().map(|row| row.designation).collect(),
            Self::DShaft => D_SHAFTS.iter().map(|row| row.designation).collect(),
        }
    }

    /// The size whose thread or diameter lies nearest `nominal`, the first of two as near.
    fn nearest(self, nominal: f64) -> Option<HoleSize> {
        self.designations()
            .into_iter()
            .map(|name| HoleSize::new(self, name, HoleFit::Normal))
            .min_by(|a, b| {
                let off = |size: &HoleSize| (size.nominal().unwrap_or(f64::MAX) - nominal).abs();
                off(a).total_cmp(&off(b))
            })
    }
}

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

/// The size in words, like `M5, normal fit`, `M3 x 5.7 insert`, `4 mm wood screw` or `M3 nut`.
impl std::fmt::Display for HoleSize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let fit = match self.standard {
            HoleStandard::HeatSetInsert => return write!(f, "{} insert", self.designation),
            HoleStandard::WoodScrew => return write!(f, "{} wood screw", self.designation),
            HoleStandard::HexNut => return write!(f, "{} nut", self.designation),
            HoleStandard::DShaft => return write!(f, "{} D shaft", self.designation),
            HoleStandard::IsoMetric => self.fit,
        };
        let fit = match fit {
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

    /// The size `designation` of `standard`, with `fit` for a metric screw.
    #[must_use]
    pub fn new(standard: HoleStandard, designation: &str, fit: HoleFit) -> Self {
        Self {
            standard,
            designation: designation.to_string(),
            fit: match standard {
                HoleStandard::IsoMetric => fit,
                _ => HoleFit::Normal,
            },
        }
    }

    /// The table row of a metric screw, `None` for anything else and for one this version doesn't list.
    #[must_use]
    pub fn row(&self) -> Option<&'static MetricSize> {
        self.standard.metric_row(&self.designation)
    }

    /// The numbers of the size, `None` for one this version doesn't list.
    #[must_use]
    pub fn numbers(&self) -> Option<SizeNumbers> {
        let name = &self.designation;
        match self.standard {
            HoleStandard::IsoMetric => self.row().map(|row| SizeNumbers {
                diameter: row.diameter(self.fit),
                flat: None,
                depth: None,
                counterbore: row.counterbore,
                countersink: row.countersink,
            }),
            HoleStandard::HeatSetInsert => HEAT_SET_INSERTS
                .iter()
                .find(|row| row.designation == name)
                .map(|row| SizeNumbers {
                    diameter: row.diameter,
                    flat: None,
                    depth: Some(row.depth),
                    counterbore: None,
                    countersink: None,
                }),
            HoleStandard::WoodScrew => {
                WOOD_SCREWS
                    .iter()
                    .find(|row| row.designation == name)
                    .map(|row| SizeNumbers {
                        diameter: row.diameter,
                        flat: None,
                        depth: None,
                        counterbore: None,
                        countersink: Some(row.head),
                    })
            }
            HoleStandard::HexNut => {
                HEX_NUTS
                    .iter()
                    .find(|row| row.designation == name)
                    .map(|row| SizeNumbers {
                        diameter: row.width,
                        flat: None,
                        depth: Some(row.depth),
                        counterbore: None,
                        countersink: None,
                    })
            }
            HoleStandard::DShaft => {
                D_SHAFTS
                    .iter()
                    .find(|row| row.designation == name)
                    .map(|row| SizeNumbers {
                        diameter: row.diameter,
                        flat: Some(row.flat),
                        depth: None,
                        counterbore: None,
                        countersink: None,
                    })
            }
        }
    }

    /// The thread or diameter the designation starts with, 3 for `M3 x 5.7`.
    fn nominal(&self) -> Option<f64> {
        let name = self.designation.trim_start_matches('M');
        name.split(' ').next()?.parse().ok()
    }

    /// Whether both name the same screw or insert, whatever the fit.
    #[must_use]
    pub fn same_screw(&self, other: &Self) -> bool {
        self.standard == other.standard && self.designation == other.designation
    }
}

impl Hole {
    /// Sizes the hole for `size`: its diameter, the recess for the screw's head and the depth of
    /// an insert or nut. A threaded hole takes the thread of a metric screw, or none with a
    /// clearance fit. A nut makes the hole a hexagon and a shaft a D, both turned as before. The
    /// first wood screw countersinks the hole and the first insert makes it a simple one, as any
    /// screw makes a pocket. `None` keeps every number and the thread and only drops the size.
    pub fn pick_size(&mut self, size: Option<HoleSize>) {
        let Some(size) = size else {
            self.size = None;
            return;
        };
        let Some(numbers) = size.numbers() else {
            return;
        };
        let before = self.size.as_ref().map(|size| size.standard);
        self.set_diameter(numbers.diameter);
        match size.row() {
            Some(row) => self.follow_thread(size.fit, row),
            None => self.thread = None,
        }
        let standard = size.standard;
        let turn = self.turn().unwrap_or(0.0);
        self.size = Some(size);
        self.kind = match (standard, self.kind) {
            (HoleStandard::HeatSetInsert, _) if before != Some(standard) => HoleKind::Simple {
                diameter: numbers.diameter,
            },
            (HoleStandard::WoodScrew, _) if before != Some(standard) => self.countersink(),
            (HoleStandard::HexNut, _) => HoleKind::Hexagon {
                width: numbers.diameter,
                turn,
            },
            (HoleStandard::DShaft, _) => HoleKind::DShaft {
                diameter: numbers.diameter,
                flat: numbers.flat.unwrap_or(numbers.diameter),
                turn,
            },
            (_, HoleKind::Hexagon { .. } | HoleKind::DShaft { .. }) => HoleKind::Simple {
                diameter: numbers.diameter,
            },
            (_, HoleKind::Simple { .. }) => self.kind,
            (_, HoleKind::Counterbore { .. }) => self.counterbore(),
            (_, HoleKind::Countersink { .. }) => self.countersink(),
        };
        if let (ExtrudeExtent::Blind { depth }, Some(filled)) = (&mut self.extent, numbers.depth) {
            *depth = filled;
        }
    }

    /// The size a hole of `shape` starts with in place of this one: the nut or shaft nearest its
    /// screw or its diameter, and the screw of a nut for a round one.
    #[must_use]
    pub fn size_in(&self, shape: HoleShape) -> Option<HoleSize> {
        let nominal = self.size.as_ref().and_then(HoleSize::nominal);
        let nearest =
            |standard: HoleStandard| standard.nearest(nominal.unwrap_or_else(|| self.diameter()));
        match shape {
            HoleShape::Hexagon => nearest(HoleStandard::HexNut),
            HoleShape::DShaft => nearest(HoleStandard::DShaft),
            HoleShape::Round => self
                .size
                .as_ref()
                .filter(|size| size.standard == HoleStandard::HexNut)
                .and_then(|_| nearest(HoleStandard::IsoMetric)),
        }
    }

    /// The depth the size of the hole asks for.
    #[must_use]
    pub fn size_depth(&self) -> Option<f64> {
        self.size.as_ref()?.numbers()?.depth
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
            self.thread = thread.map(Box::new);
        }
    }

    /// A threaded hole takes the thread of `row`, which only a tap drill leaves room for.
    fn follow_thread(&mut self, fit: HoleFit, row: &MetricSize) {
        if self.thread.is_some() {
            self.thread = (fit == HoleFit::TapDrill).then(|| Box::new(row.thread()));
        }
    }

    /// The standard recess for the head of the screw the hole is sized for.
    #[must_use]
    pub fn standard_counterbore(&self) -> Option<Counterbore> {
        self.size.as_ref()?.numbers()?.counterbore
    }

    /// The standard countersink diameter for the screw the hole is sized for.
    #[must_use]
    pub fn standard_countersink(&self) -> Option<f64> {
        self.size.as_ref()?.numbers()?.countersink
    }
}
