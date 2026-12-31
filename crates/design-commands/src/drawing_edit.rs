//! Typed drawing inputs. An edit never supplies a measurement or a saved topology reference.
use super::{Exposure, Selection, SelectionKind};
use serde::Deserialize;
use uuid::Uuid;

pub use super::sketch_edit::Target;

/// Most parts a command leaves out of a view, or a section does not cut.
pub const MAX_LEFT_OUT: usize = 256;
/// Most sheets in a drawing after adding a sheet, as for PDF export.
pub const MAX_SHEETS: usize = 32;
/// Most views across those sheets.
pub const MAX_VIEWS: usize = 128;

/// Replaying a sheet creation must allocate exactly the same base view.
#[must_use]
pub fn base_view_id(sheet: Uuid) -> Uuid {
    Uuid::new_v5(&sheet, b"base_view")
}

macro_rules! options {
    ($name:ident { $($item:ident),+ }) => {
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($item),+ }
    };
}

options!(Standard {
    A4,
    A3,
    A2,
    A1,
    A0,
    AnsiA,
    AnsiB,
    AnsiC,
    AnsiD,
    AnsiE
});
options!(Angle { First, Third });
options!(Length { Mm, Inch });
options!(Field {
    Title,
    Number,
    Author,
    Date,
    Material
});
options!(Kind {
    Aligned,
    Horizontal,
    Vertical,
    Radius,
    Diameter,
    Angle
});
options!(Direction {
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
    Iso
});
options!(Side {
    Right,
    Above,
    Left,
    Below
});
options!(Auto { Auto });
options!(Extent { Width, Height });
options!(Inherit { Inherit });
options!(Assembled { Assembled });
options!(Nothing { None });
options!(Measured { Measured });

/// An overall dimension requests a measurement of the current view. It
/// cannot supply any geometry, model references or previous selections.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Picks {
    Items(
        #[cfg_attr(
            feature = "schema",
            schemars(schema_with = "crate::schema::drawing_items")
        )]
        Vec<Selection>,
    ),
    Overall {
        overall: Extent,
    },
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum BasePlace {
    Point(
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::page_point))] [f64; 2],
    ),
    Auto(Auto),
}

/// Where the circle of a number of a parts list goes on the sheet.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BalloonPlace {
    pub number: u32,
    pub at_mm: BasePlace,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Paper {
    Standard(Standard),
    Custom {
        #[cfg_attr(feature = "schema", schemars(range(min = 50, max = 5000)))]
        width_mm: f64,
        #[cfg_attr(feature = "schema", schemars(range(min = 50, max = 5000)))]
        height_mm: f64,
    },
}

impl Paper {
    fn valid(self, landscape: Option<bool>) -> bool {
        let Self::Custom {
            width_mm,
            height_mm,
        } = self
        else {
            return true;
        };
        landscape.is_none()
            && [width_mm, height_mm]
                .into_iter()
                .all(|v| (50.0..=5000.0).contains(&v))
    }
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Precision {
    Digits(#[cfg_attr(feature = "schema", schemars(range(max = 4)))] u8),
    Auto(Auto),
}

/// How far a size may be off, in degrees for an angle. The lower limit is negative below the
/// number. A fit is an ISO 286 code such as H7 or H7/g6, for a length or a diameter.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Tolerance {
    Symmetric {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.0001, max = 1000)))]
        symmetric_mm: f64,
    },
    SymmetricAngle {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.0001, max = 1000)))]
        symmetric_deg: f64,
    },
    Limits {
        #[cfg_attr(feature = "schema", schemars(range(min = -1000, max = 1000)))]
        upper_mm: f64,
        #[cfg_attr(feature = "schema", schemars(range(min = -1000, max = 1000)))]
        lower_mm: f64,
    },
    LimitsAngle {
        #[cfg_attr(feature = "schema", schemars(range(min = -1000, max = 1000)))]
        upper_deg: f64,
        #[cfg_attr(feature = "schema", schemars(range(min = -1000, max = 1000)))]
        lower_deg: f64,
    },
    Fit {
        #[cfg_attr(feature = "schema", schemars(length(min = 2, max = 9)))]
        fit: String,
    },
    None(#[serde(deserialize_with = "crate::string_enum")] Nothing),
}

impl Tolerance {
    fn valid(&self) -> bool {
        let limits = |upper: f64, lower: f64| {
            [upper, lower].iter().all(|limit| limit.abs() <= 1000.0) && upper > lower
        };
        match self {
            Self::Symmetric { symmetric_mm: off } | Self::SymmetricAngle { symmetric_deg: off } => {
                (0.0001..=1000.0).contains(off)
            }
            Self::Limits { upper_mm, lower_mm } => limits(*upper_mm, *lower_mm),
            Self::LimitsAngle {
                upper_deg,
                lower_deg,
            } => limits(*upper_deg, *lower_deg),
            Self::Fit { fit } => (2..=9).contains(&fit.len()),
            Self::None(_) => true,
        }
    }
}

/// Own text right before and after the measured number, with the spaces it is to have there, or in
/// place of the number, which then no longer follows the model.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum DimensionText {
    Instead {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 100)))]
        instead: String,
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::not_empty))]
    Around {
        #[serde(default)]
        #[cfg_attr(feature = "schema", schemars(length(max = 100)))]
        before: String,
        #[serde(default)]
        #[cfg_attr(feature = "schema", schemars(length(max = 100)))]
        after: String,
    },
    Measured(#[serde(deserialize_with = "crate::string_enum")] Measured),
}

impl DimensionText {
    fn valid(&self) -> bool {
        let line = |text: &str| text.chars().count() <= 100 && !text.chars().any(super::hidden);
        match self {
            Self::Instead { instead } => !instead.trim().is_empty() && line(instead),
            Self::Around { before, after } => {
                !(before.is_empty() && after.is_empty()) && line(before) && line(after)
            }
            Self::Measured(_) => true,
        }
    }
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum ViewScale {
    Ratio(#[cfg_attr(feature = "schema", schemars(transform = crate::schema::ratio))] [u32; 2]),
    Inherit(Inherit),
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Explosion {
    Id(Uuid),
    Assembled(#[serde(deserialize_with = "crate::string_enum")] Assembled),
}

impl Explosion {
    /// The saved view to show, or none to return to the assembled pose.
    #[must_use]
    pub const fn id(self) -> Option<Uuid> {
        match self {
            Self::Id(id) => Some(id),
            Self::Assembled(_) => None,
        }
    }
}

/// Missing fields keep their values. A reset is explicit, never a JSON null.
fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

crate::named::commands! {
/// One Drawing command without its fields.
Action, "action",
pub enum Edit {
    SetSheet {
        sheet: Target,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Paper", default))]
        paper: Option<Paper>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "bool", default))]
        landscape: Option<bool>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "[u32; 2]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::ratio))]
        scale: Option<[u32; 2]>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Angle", default))]
        projection_angle: Option<Angle>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Length", default))]
        length_unit: Option<Length>,
    },
    SetTitle {
        sheet: Target,
        field: Field,
        #[cfg_attr(feature = "schema", schemars(length(max = 100)))]
        text: String,
    },
    AddNote {
        sheet: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 8192)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::note))]
        text: String,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "[f64; 2]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::page_point))]
        at_mm: Option<[f64; 2]>,
    },
    EditNote {
        sheet: Target,
        note: Target,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "String", default))]
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 8192)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::note))]
        text: Option<String>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "[f64; 2]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::page_point))]
        at_mm: Option<[f64; 2]>,
    },
    DeleteNote {
        sheet: Target,
        note: Target,
    },
    /// Lists the parts of the Assembly a view shows, with their numbers at them on the view.
    AddPartsList {
        sheet: Target,
        view: Target,
        /// The lower right corner of the list, without it on the title block or, where that would
        /// cover a view, at a place that covers none.
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "[f64; 2]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::page_point))]
        at_mm: Option<[f64; 2]>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "bool", default))]
        balloons: Option<bool>,
    },
    EditPartsList {
        sheet: Target,
        parts_list: Target,
        /// `auto` puts it back on the title block.
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "BasePlace", default))]
        at_mm: Option<BasePlace>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "bool", default))]
        balloons: Option<bool>,
        /// The middle of the circle of one number, `auto` for the place it finds itself.
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "BalloonPlace", default))]
        balloon: Option<BalloonPlace>,
    },
    DeletePartsList {
        sheet: Target,
        parts_list: Target,
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::dimension))]
    AddDimension {
        sheet: Target,
        view: Target,
        picks: Picks,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Precision", default))]
        decimals: Option<Precision>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "[f64; 2]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::page_point))]
        at_mm: Option<[f64; 2]>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Kind", default))]
        kind: Option<Kind>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Tolerance", default))]
        tolerance: Option<Tolerance>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "DimensionText", default))]
        text: Option<DimensionText>,
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::dimension))]
    RepickDimension {
        sheet: Target,
        dimension: Target,
        picks: Picks,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "[f64; 2]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::page_point))]
        at_mm: Option<[f64; 2]>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Kind", default))]
        kind: Option<Kind>,
    },
    EditDimension {
        sheet: Target,
        dimension: Target,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Precision", default))]
        decimals: Option<Precision>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "[f64; 2]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::page_point))]
        at_mm: Option<[f64; 2]>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Kind", default))]
        kind: Option<Kind>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Tolerance", default))]
        tolerance: Option<Tolerance>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "DimensionText", default))]
        text: Option<DimensionText>,
    },
    ConfirmDimension {
        sheet: Target,
        dimension: Target,
    },
    DeleteDimension {
        sheet: Target,
        dimension: Target,
    },
    StartSheet {
        source_document: Uuid,
        direction: Direction,
    },
    AddSheet {
        source_document: Uuid,
        #[serde(deserialize_with = "crate::string_enum")]
        direction: Direction,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "String", default))]
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 100)))]
        name: Option<String>,
    },
    RenameSheet {
        sheet: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 100)))]
        name: String,
    },
    /// The first sheet has the position 1.
    MoveSheet {
        sheet: Target,
        #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 32)))]
        position: usize,
    },
    AddBase {
        sheet: Target,
        source_document: Uuid,
        direction: Direction,
        at_mm: BasePlace,
    },
    AddSide {
        sheet: Target,
        parent: Target,
        side: Side,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default))]
        #[cfg_attr(feature = "schema", schemars(range(min = 0, max = 5000)))]
        gap_mm: Option<f64>,
    },
    /// Cuts a view open along a straight line drawn on it.
    AddSection {
        sheet: Target,
        parent: Target,
        /// Two places on the parent, in millimeters of the model along the right and up of its
        /// frame from the origin of the model, rounded to 0.01. The cut goes on past both.
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::cut_line))]
        line_mm: [[f64; 2]; 2],
        /// Looks to the right of the line, going from its first place to the second, and not to
        /// the left.
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "bool", default))]
        flip: Option<bool>,
        /// The direct instances of its Assembly that are not cut, such as screws and shafts.
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Vec<Uuid>", default))]
        #[cfg_attr(feature = "schema", schemars(length(max = 256)))]
        whole: Option<Vec<Uuid>>,
        /// The middle of the section, without it beside the parent or where there is room.
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "[f64; 2]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::page_point))]
        at_mm: Option<[f64; 2]>,
    },
    /// The source must already be the Assembly shown by this base view.
    SetExplosion {
        sheet: Target,
        view: Target,
        source_document: Uuid,
        explosion: Explosion,
    },
    EditView {
        sheet: Target,
        view: Target,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Uuid", default))]
        source_document: Option<Uuid>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Direction", default))]
        direction: Option<Direction>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Explosion", default))]
        explosion: Option<Explosion>,
        /// The direct instances of its Assembly this base view shows nothing of, in place of those
        /// left out before. An empty list shows all.
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Vec<Uuid>", default))]
        #[cfg_attr(feature = "schema", schemars(length(max = 256)))]
        left_out: Option<Vec<Uuid>>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "[f64; 2]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::page_point))]
        at_mm: Option<[f64; 2]>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Side", default))]
        side: Option<Side>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default))]
        #[cfg_attr(feature = "schema", schemars(range(min = 0, max = 5000)))]
        gap_mm: Option<f64>,
        /// Of a section, as for adding one.
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "[[f64; 2]; 2]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::cut_line))]
        line_mm: Option<[[f64; 2]; 2]>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "bool", default))]
        flip: Option<bool>,
        /// The instances a section does not cut, in place of those it did not before.
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Vec<Uuid>", default))]
        #[cfg_attr(feature = "schema", schemars(length(max = 256)))]
        whole: Option<Vec<Uuid>>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "ViewScale", default))]
        scale: Option<ViewScale>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "bool", default))]
        hidden: Option<bool>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "bool", default))]
        tangent: Option<bool>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "bool", default))]
        centers: Option<bool>,
        /// Chain lines along the axes of holes and round bodies seen from the side.
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "bool", default))]
        center_lines: Option<bool>,
    },
    DeleteView {
        sheet: Target,
        view: Target,
    },
}
}

impl Action {
    /// Every command states here whether an assistant may call it.
    #[must_use]
    pub const fn exposure(self) -> Exposure {
        match self {
            Self::SetSheet
            | Self::SetTitle
            | Self::AddNote
            | Self::EditNote
            | Self::DeleteNote
            | Self::AddPartsList
            | Self::EditPartsList
            | Self::DeletePartsList
            | Self::AddDimension
            | Self::RepickDimension
            | Self::EditDimension
            | Self::ConfirmDimension
            | Self::DeleteDimension
            | Self::StartSheet
            | Self::AddSheet
            | Self::AddBase
            | Self::AddSide
            | Self::AddSection
            | Self::SetExplosion
            | Self::EditView
            | Self::DeleteView
            | Self::RenameSheet
            | Self::MoveSheet => Exposure::Open,
        }
    }
}

impl BasePlace {
    fn valid(self) -> bool {
        match self {
            Self::Point(at) => paper_point(at),
            Self::Auto(_) => true,
        }
    }
}

fn paper_point(at: [f64; 2]) -> bool {
    at.into_iter().all(|v| (0.0..=5000.0).contains(&v))
}

/// Two places far enough apart to draw a line through, each no further out than any model.
fn cut_line([from, to]: [[f64; 2]; 2]) -> bool {
    let near = |at: &f64| (-100_000.0..=100_000.0).contains(at);
    from.iter().chain(&to).all(near) && (to[0] - from[0]).hypot(to[1] - from[1]) >= 0.01
}

fn instances(parts: &[Uuid]) -> bool {
    parts.len() <= MAX_LEFT_OUT && !parts.iter().any(Uuid::is_nil)
}

fn note_text(text: &str) -> bool {
    !text.trim().is_empty()
        && text.len() <= 8192
        && text.split('\n').count() <= 8
        && !text.chars().any(|c| super::hidden(c) && c != '\n')
}

fn sheet_name(name: &str) -> bool {
    super::sketch_edit::text(name) && name.chars().count() <= 100
}

/// A text in place of the number leaves no number a tolerance could belong to.
fn written(tolerance: Option<&Tolerance>, text: Option<&DimensionText>) -> bool {
    let off = tolerance.is_some_and(|tolerance| !matches!(tolerance, Tolerance::None(_)));
    tolerance.is_none_or(Tolerance::valid)
        && text.is_none_or(DimensionText::valid)
        && !(off && matches!(text, Some(DimensionText::Instead { .. })))
}

fn ratio(scale: [u32; 2]) -> bool {
    scale.into_iter().all(|v| (1..=1000).contains(&v))
}

impl Edit {
    #[must_use]
    pub fn selections(&self) -> &[Selection] {
        match self {
            Self::AddDimension {
                picks: Picks::Items(picks),
                ..
            }
            | Self::RepickDimension {
                picks: Picks::Items(picks),
                ..
            } => picks,
            _ => &[],
        }
    }

    #[must_use]
    pub const fn overall(&self) -> Option<Extent> {
        match self {
            Self::AddDimension {
                picks: Picks::Overall { overall },
                ..
            }
            | Self::RepickDimension {
                picks: Picks::Overall { overall },
                ..
            } => Some(*overall),
            _ => None,
        }
    }

    fn valid_picks(&self, kind: Option<Kind>) -> bool {
        if self.overall().is_some() {
            return kind.is_none();
        }
        let picks = self.selections();
        (1..=2).contains(&picks.len())
            && picks.iter().all(|pick| {
                pick.kind == SelectionKind::DrawingItem
                    && !pick.snapshot.is_nil()
                    && !pick.document.is_nil()
                    && !pick.id.is_nil()
                    && pick.path.len() <= 64
                    && !pick.path.iter().any(Uuid::is_nil)
                    && pick.snapshot == picks[0].snapshot
                    && pick.document == picks[0].document
            })
            && (picks.len() == 1 || picks[0].id != picks[1].id)
    }

    #[must_use]
    pub const fn sheet(&self) -> Option<&Target> {
        match self {
            Self::SetSheet { sheet, .. }
            | Self::SetTitle { sheet, .. }
            | Self::RenameSheet { sheet, .. }
            | Self::MoveSheet { sheet, .. }
            | Self::AddNote { sheet, .. }
            | Self::EditNote { sheet, .. }
            | Self::DeleteNote { sheet, .. }
            | Self::AddPartsList { sheet, .. }
            | Self::EditPartsList { sheet, .. }
            | Self::DeletePartsList { sheet, .. }
            | Self::EditDimension { sheet, .. }
            | Self::AddDimension { sheet, .. }
            | Self::RepickDimension { sheet, .. }
            | Self::ConfirmDimension { sheet, .. }
            | Self::DeleteDimension { sheet, .. }
            | Self::AddBase { sheet, .. }
            | Self::AddSide { sheet, .. }
            | Self::AddSection { sheet, .. }
            | Self::SetExplosion { sheet, .. }
            | Self::EditView { sheet, .. }
            | Self::DeleteView { sheet, .. } => Some(sheet),
            Self::StartSheet { .. } | Self::AddSheet { .. } => None,
        }
    }

    pub fn resolve(&mut self, mut resolve: impl FnMut(&str) -> Option<Uuid>) -> bool {
        match self {
            Self::StartSheet { .. } | Self::AddSheet { .. } => true,
            Self::SetSheet { sheet, .. }
            | Self::SetTitle { sheet, .. }
            | Self::RenameSheet { sheet, .. }
            | Self::MoveSheet { sheet, .. }
            | Self::AddNote { sheet, .. }
            | Self::AddBase { sheet, .. } => sheet.resolve(&mut resolve),
            Self::EditNote {
                sheet, note: item, ..
            }
            | Self::DeleteNote { sheet, note: item }
            | Self::AddPartsList {
                sheet, view: item, ..
            }
            | Self::EditPartsList {
                sheet,
                parts_list: item,
                ..
            }
            | Self::DeletePartsList {
                sheet,
                parts_list: item,
            }
            | Self::AddDimension {
                sheet, view: item, ..
            }
            | Self::RepickDimension {
                sheet,
                dimension: item,
                ..
            }
            | Self::EditDimension {
                sheet,
                dimension: item,
                ..
            }
            | Self::ConfirmDimension {
                sheet,
                dimension: item,
            }
            | Self::DeleteDimension {
                sheet,
                dimension: item,
            }
            | Self::AddSide {
                sheet,
                parent: item,
                ..
            }
            | Self::AddSection {
                sheet,
                parent: item,
                ..
            }
            | Self::SetExplosion {
                sheet, view: item, ..
            }
            | Self::EditView {
                sheet, view: item, ..
            }
            | Self::DeleteView { sheet, view: item } => {
                sheet.resolve(&mut resolve) && item.resolve(&mut resolve)
            }
        }
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        if self.sheet().is_some_and(|sheet| !sheet.valid()) {
            return false;
        }
        match self {
            Self::SetSheet {
                paper,
                landscape,
                scale,
                projection_angle,
                length_unit,
                ..
            } => {
                paper.is_none_or(|p| p.valid(*landscape))
                    && scale.is_none_or(ratio)
                    && (paper.is_some()
                        || landscape.is_some()
                        || scale.is_some()
                        || projection_angle.is_some()
                        || length_unit.is_some())
            }
            Self::SetTitle { text, .. } => {
                text.chars().count() <= 100 && !text.chars().any(super::hidden)
            }
            Self::AddNote { text, at_mm, .. } => note_text(text) && at_mm.is_none_or(paper_point),
            Self::EditNote {
                note, text, at_mm, ..
            } => {
                note.valid()
                    && (text.is_some() || at_mm.is_some())
                    && text.as_deref().is_none_or(note_text)
                    && at_mm.is_none_or(paper_point)
            }
            Self::DeleteNote { note, .. } => note.valid(),
            Self::AddPartsList { view, at_mm, .. } => view.valid() && at_mm.is_none_or(paper_point),
            Self::EditPartsList {
                parts_list,
                at_mm,
                balloons,
                balloon,
                ..
            } => {
                parts_list.valid()
                    && (at_mm.is_some() || balloons.is_some() || balloon.is_some())
                    && at_mm.is_none_or(BasePlace::valid)
                    && balloon.is_none_or(|balloon| balloon.number > 0 && balloon.at_mm.valid())
            }
            Self::DeletePartsList { parts_list, .. } => parts_list.valid(),
            Self::AddDimension { .. }
            | Self::RepickDimension { .. }
            | Self::EditDimension { .. } => self.valid_dimension(),
            Self::DeleteDimension { dimension, .. } | Self::ConfirmDimension { dimension, .. } => {
                dimension.valid()
            }
            Self::StartSheet {
                source_document, ..
            } => !source_document.is_nil(),
            Self::AddSheet {
                source_document,
                name,
                ..
            } => !source_document.is_nil() && name.as_deref().is_none_or(sheet_name),
            Self::RenameSheet { name, .. } => sheet_name(name),
            Self::MoveSheet { position, .. } => (1..=MAX_SHEETS).contains(position),
            Self::AddBase {
                source_document,
                at_mm,
                ..
            } => !source_document.is_nil() && at_mm.valid(),
            Self::AddSide { parent, gap_mm, .. } => {
                parent.valid() && gap_mm.is_none_or(|v| (0.0..=5000.0).contains(&v))
            }
            Self::AddSection {
                parent,
                line_mm,
                whole,
                at_mm,
                ..
            } => {
                parent.valid()
                    && cut_line(*line_mm)
                    && whole.as_deref().is_none_or(instances)
                    && at_mm.is_none_or(paper_point)
            }
            Self::SetExplosion { .. } | Self::EditView { .. } => self.valid_view(),
            Self::DeleteView { view, .. } => view.valid(),
        }
    }

    fn valid_dimension(&self) -> bool {
        match self {
            Self::AddDimension {
                view,
                decimals,
                at_mm,
                kind,
                tolerance,
                text,
                ..
            } => {
                view.valid()
                    && written(tolerance.as_ref(), text.as_ref())
                    && self.valid_picks(*kind)
                    && !matches!(decimals, Some(Precision::Digits(5..)))
                    && at_mm.is_none_or(paper_point)
            }
            Self::RepickDimension {
                dimension,
                kind,
                at_mm,
                ..
            } => dimension.valid() && self.valid_picks(*kind) && at_mm.is_none_or(paper_point),
            Self::EditDimension {
                dimension,
                decimals,
                kind,
                at_mm,
                tolerance,
                text,
                ..
            } => {
                dimension.valid()
                    && (decimals.is_some()
                        || kind.is_some()
                        || at_mm.is_some()
                        || tolerance.is_some()
                        || text.is_some())
                    && written(tolerance.as_ref(), text.as_ref())
                    && !matches!(decimals, Some(Precision::Digits(5..)))
                    && at_mm.is_none_or(paper_point)
            }
            _ => false,
        }
    }

    fn valid_view(&self) -> bool {
        if let Self::SetExplosion {
            view,
            source_document,
            explosion,
            ..
        } = self
        {
            return view.valid()
                && !source_document.is_nil()
                && !matches!(explosion, Explosion::Id(id) if id.is_nil());
        }
        let Self::EditView {
            view,
            source_document,
            direction,
            explosion,
            left_out,
            at_mm,
            side,
            gap_mm,
            line_mm,
            flip,
            whole,
            scale,
            hidden,
            tangent,
            centers,
            center_lines,
            ..
        } = self
        else {
            return false;
        };
        let model = source_document.is_some()
            || direction.is_some()
            || explosion.is_some()
            || left_out.is_some();
        let child = side.is_some() || gap_mm.is_some();
        let section = line_mm.is_some() || flip.is_some() || whole.is_some();
        let kinds = [model, child, section];
        view.valid()
            && kinds.iter().filter(|kind| **kind).count() <= 1
            && !(child && at_mm.is_some())
            && (kinds.contains(&true)
                || at_mm.is_some()
                || scale.is_some()
                || hidden.is_some()
                || tangent.is_some()
                || centers.is_some()
                || center_lines.is_some())
            && !source_document.is_some_and(|id| id.is_nil())
            && !matches!(explosion,Some(Explosion::Id(id)) if id.is_nil())
            && left_out.as_deref().is_none_or(instances)
            && whole.as_deref().is_none_or(instances)
            && line_mm.is_none_or(cut_line)
            && at_mm.is_none_or(paper_point)
            && gap_mm.is_none_or(|v| (0.0..=5000.0).contains(&v))
            && !matches!(scale,Some(ViewScale::Ratio(s)) if !ratio(*s))
    }
}
