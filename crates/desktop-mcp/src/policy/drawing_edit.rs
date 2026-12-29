//! Typed drawing inputs. An edit never supplies a measurement or a saved topology reference.
use super::{Selection, SelectionKind};
use serde::Deserialize;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Target {
    Id(Uuid),
    Named {
        #[serde(rename = "ref")]
        alias: String,
    },
}

impl Target {
    #[must_use]
    pub const fn id(&self) -> Option<Uuid> {
        match self {
            Self::Id(id) => Some(*id),
            Self::Named { .. } => None,
        }
    }

    fn valid(&self) -> bool {
        match self {
            Self::Id(id) => !id.is_nil(),
            Self::Named { alias } => {
                (1..=64).contains(&alias.len())
                    && alias
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_')
            }
        }
    }
}

macro_rules! options {
    ($name:ident { $($item:ident),+ }) => {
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
options!(Inherit { Inherit });
options!(Assembled { Assembled });

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Paper {
    Standard(Standard),
    Custom { width_mm: f64, height_mm: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Precision {
    Digits(u8),
    Auto(Auto),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum ViewScale {
    Ratio([u32; 2]),
    Inherit(Inherit),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Explosion {
    Id(Uuid),
    Assembled(Assembled),
}

/// Missing fields keep their values. A reset is explicit, never a JSON null.
fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    SetSheet {
        sheet: Target,
        #[serde(default, deserialize_with = "present")]
        paper: Option<Paper>,
        #[serde(default, deserialize_with = "present")]
        landscape: Option<bool>,
        #[serde(default, deserialize_with = "present")]
        scale: Option<[u32; 2]>,
        #[serde(default, deserialize_with = "present")]
        projection_angle: Option<Angle>,
        #[serde(default, deserialize_with = "present")]
        length_unit: Option<Length>,
    },
    SetTitle {
        sheet: Target,
        field: Field,
        text: String,
    },
    AddNote {
        sheet: Target,
        text: String,
        #[serde(default, deserialize_with = "present")]
        at_mm: Option<[f64; 2]>,
    },
    EditNote {
        sheet: Target,
        note: Target,
        #[serde(default, deserialize_with = "present")]
        text: Option<String>,
        #[serde(default, deserialize_with = "present")]
        at_mm: Option<[f64; 2]>,
    },
    DeleteNote {
        sheet: Target,
        note: Target,
    },
    AddDimension {
        sheet: Target,
        view: Target,
        picks: Vec<Selection>,
        #[serde(default, deserialize_with = "present")]
        decimals: Option<Precision>,
        #[serde(default, deserialize_with = "present")]
        at_mm: Option<[f64; 2]>,
        #[serde(default, deserialize_with = "present")]
        kind: Option<Kind>,
    },
    RepickDimension {
        sheet: Target,
        dimension: Target,
        picks: Vec<Selection>,
        #[serde(default, deserialize_with = "present")]
        kind: Option<Kind>,
    },
    EditDimension {
        sheet: Target,
        dimension: Target,
        #[serde(default, deserialize_with = "present")]
        decimals: Option<Precision>,
        #[serde(default, deserialize_with = "present")]
        at_mm: Option<[f64; 2]>,
        #[serde(default, deserialize_with = "present")]
        kind: Option<Kind>,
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
    AddBase {
        sheet: Target,
        source_document: Uuid,
        direction: Direction,
        at_mm: [f64; 2],
    },
    AddSide {
        sheet: Target,
        parent: Target,
        side: Side,
        #[serde(default, deserialize_with = "present")]
        gap_mm: Option<f64>,
    },
    EditView {
        sheet: Target,
        view: Target,
        #[serde(default, deserialize_with = "present")]
        source_document: Option<Uuid>,
        #[serde(default, deserialize_with = "present")]
        direction: Option<Direction>,
        #[serde(default, deserialize_with = "present")]
        explosion: Option<Explosion>,
        #[serde(default, deserialize_with = "present")]
        at_mm: Option<[f64; 2]>,
        #[serde(default, deserialize_with = "present")]
        side: Option<Side>,
        #[serde(default, deserialize_with = "present")]
        gap_mm: Option<f64>,
        #[serde(default, deserialize_with = "present")]
        scale: Option<ViewScale>,
        #[serde(default, deserialize_with = "present")]
        hidden: Option<bool>,
        #[serde(default, deserialize_with = "present")]
        tangent: Option<bool>,
        #[serde(default, deserialize_with = "present")]
        centers: Option<bool>,
    },
    DeleteView {
        sheet: Target,
        view: Target,
    },
}

fn paper_point(at: [f64; 2]) -> bool {
    at.into_iter().all(|v| (0.0..=5000.0).contains(&v))
}

fn note_text(text: &str) -> bool {
    !text.trim().is_empty()
        && text.len() <= 8192
        && text.split('\n').count() <= 8
        && !text.chars().any(|c| super::hidden(c) && c != '\n')
}

fn ratio(scale: [u32; 2]) -> bool {
    scale.into_iter().all(|v| (1..=1000).contains(&v))
}

impl Edit {
    #[must_use]
    pub fn selections(&self) -> &[Selection] {
        match self {
            Self::AddDimension { picks, .. } | Self::RepickDimension { picks, .. } => picks,
            _ => &[],
        }
    }

    fn valid_picks(&self) -> bool {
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
            | Self::AddNote { sheet, .. }
            | Self::EditNote { sheet, .. }
            | Self::DeleteNote { sheet, .. }
            | Self::EditDimension { sheet, .. }
            | Self::AddDimension { sheet, .. }
            | Self::RepickDimension { sheet, .. }
            | Self::ConfirmDimension { sheet, .. }
            | Self::DeleteDimension { sheet, .. }
            | Self::AddBase { sheet, .. }
            | Self::AddSide { sheet, .. }
            | Self::EditView { sheet, .. }
            | Self::DeleteView { sheet, .. } => Some(sheet),
            Self::StartSheet { .. } => None,
        }
    }

    pub fn resolve(&mut self, mut resolve: impl FnMut(&str) -> Option<Uuid>) -> bool {
        let mut bind = |target: &mut Target| {
            if let Target::Named { alias } = target {
                let Some(id) = resolve(alias) else {
                    return false;
                };
                *target = Target::Id(id);
            }
            target.valid()
        };
        match self {
            Self::StartSheet { .. } => true,
            Self::SetSheet { sheet, .. }
            | Self::SetTitle { sheet, .. }
            | Self::AddNote { sheet, .. }
            | Self::AddBase { sheet, .. } => bind(sheet),
            Self::EditNote {
                sheet, note: item, ..
            }
            | Self::DeleteNote { sheet, note: item }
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
            | Self::EditView {
                sheet, view: item, ..
            }
            | Self::DeleteView { sheet, view: item } => bind(sheet) && bind(item),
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
                let valid = match paper {
                    Some(Paper::Custom {
                        width_mm,
                        height_mm,
                    }) => {
                        landscape.is_none()
                            && [*width_mm, *height_mm]
                                .into_iter()
                                .all(|v| (50.0..=5000.0).contains(&v))
                    }
                    _ => true,
                };
                valid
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
            Self::AddDimension {
                view,
                decimals,
                at_mm,
                ..
            } => {
                view.valid()
                    && self.valid_picks()
                    && !matches!(decimals, Some(Precision::Digits(5..)))
                    && at_mm.is_none_or(paper_point)
            }
            Self::RepickDimension { dimension, .. } => dimension.valid() && self.valid_picks(),
            Self::EditDimension {
                dimension,
                decimals,
                kind,
                at_mm,
                ..
            } => {
                dimension.valid()
                    && (decimals.is_some() || kind.is_some() || at_mm.is_some())
                    && !matches!(decimals, Some(Precision::Digits(5..)))
                    && at_mm.is_none_or(paper_point)
            }
            Self::DeleteDimension { dimension, .. } | Self::ConfirmDimension { dimension, .. } => {
                dimension.valid()
            }
            Self::StartSheet {
                source_document, ..
            } => !source_document.is_nil(),
            Self::AddBase {
                source_document,
                at_mm,
                ..
            } => !source_document.is_nil() && paper_point(*at_mm),
            Self::AddSide { parent, gap_mm, .. } => {
                parent.valid() && gap_mm.is_none_or(|v| (0.0..=5000.0).contains(&v))
            }
            Self::EditView { .. } => self.valid_view(),
            Self::DeleteView { view, .. } => view.valid(),
        }
    }

    fn valid_view(&self) -> bool {
        let Self::EditView {
            view,
            source_document,
            direction,
            explosion,
            at_mm,
            side,
            gap_mm,
            scale,
            hidden,
            tangent,
            centers,
            ..
        } = self
        else {
            return false;
        };
        let model = source_document.is_some()
            || direction.is_some()
            || explosion.is_some()
            || at_mm.is_some();
        let child = side.is_some() || gap_mm.is_some();
        view.valid()
            && !(model && child)
            && (model
                || child
                || scale.is_some()
                || hidden.is_some()
                || tangent.is_some()
                || centers.is_some())
            && !source_document.is_some_and(|id| id.is_nil())
            && !matches!(explosion,Some(Explosion::Id(id)) if id.is_nil())
            && at_mm.is_none_or(paper_point)
            && gap_mm.is_none_or(|v| (0.0..=5000.0).contains(&v))
            && !matches!(scale,Some(ViewScale::Ratio(s)) if !ratio(*s))
    }
}
