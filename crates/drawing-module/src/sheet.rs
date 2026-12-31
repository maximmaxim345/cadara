//! A sheet of paper and what is printed on it beside its views.

use crate::{Dimension, Finite, Note, PartsTable, View};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;
use uuid::Uuid;

/// A sheet of paper. Places on it are millimeters from its lower left corner, X to the right and
/// Y up.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Sheet {
    pub id: Uuid,
    pub name: String,
    pub paper: Paper,
    /// Whether the long side lies level. A [`Paper::Custom`] lies as its sizes say.
    pub landscape: bool,
    /// The scale of the views without one of their own.
    pub scale: Scale,
    pub title: TitleBlock,
    /// In the order they were added.
    pub(crate) views: Vec<View>,
    /// In the order they were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) dimensions: Vec<Dimension>,
    /// In the order they were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) notes: Vec<Note>,
    /// In the order they were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) parts_tables: Vec<PartsTable>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Paper {
    A4,
    A3,
    A2,
    A1,
    A0,
    AnsiA,
    AnsiB,
    AnsiC,
    AnsiD,
    AnsiE,
    /// Sizes in millimeters, both above zero.
    Custom {
        width: Finite,
        height: Finite,
    },
}

/// Millimeters on paper per millimeters of the model: 1:2 draws at half size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Scale {
    pub paper: NonZeroU32,
    pub model: NonZeroU32,
}

/// The texts of a title block. An empty one is left blank, except that an empty title is the name
/// of the document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TitleBlock {
    pub title: String,
    pub number: String,
    pub author: String,
    pub date: String,
    pub material: String,
}

/// A text of a [`TitleBlock`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TitleField {
    Title,
    Number,
    Author,
    Date,
    Material,
}

impl TitleField {
    pub const ALL: [Self; 5] = [
        Self::Title,
        Self::Number,
        Self::Author,
        Self::Date,
        Self::Material,
    ];
}

impl Sheet {
    /// An empty sheet lying upright, under a new id.
    #[must_use]
    pub fn new(name: impl Into<String>, paper: Paper, scale: Scale) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            paper,
            landscape: false,
            scale,
            title: TitleBlock::default(),
            views: Vec::new(),
            dimensions: Vec::new(),
            notes: Vec::new(),
            parts_tables: Vec::new(),
        }
    }

    #[must_use]
    pub fn views(&self) -> &[View] {
        &self.views
    }

    /// The dimensions of its views.
    #[must_use]
    pub fn dimensions(&self) -> &[Dimension] {
        &self.dimensions
    }

    #[must_use]
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// The parts lists of its views.
    #[must_use]
    pub fn parts_tables(&self) -> &[PartsTable] {
        &self.parts_tables
    }

    /// Width and height as the sheet lies, in millimeters.
    #[must_use]
    pub const fn size(&self) -> [f64; 2] {
        let [width, height] = self.paper.size();
        if self.landscape && !matches!(self.paper, Paper::Custom { .. }) {
            [height, width]
        } else {
            [width, height]
        }
    }
}

impl Paper {
    /// Its name as standards write it, `None` for a size of its own.
    #[must_use]
    pub const fn name(self) -> Option<&'static str> {
        Some(match self {
            Self::A4 => "A4",
            Self::A3 => "A3",
            Self::A2 => "A2",
            Self::A1 => "A1",
            Self::A0 => "A0",
            Self::AnsiA => "ANSI A",
            Self::AnsiB => "ANSI B",
            Self::AnsiC => "ANSI C",
            Self::AnsiD => "ANSI D",
            Self::AnsiE => "ANSI E",
            Self::Custom { .. } => return None,
        })
    }

    /// Width and height of the upright paper, in millimeters.
    #[must_use]
    pub const fn size(self) -> [f64; 2] {
        match self {
            Self::A4 => [210.0, 297.0],
            Self::A3 => [297.0, 420.0],
            Self::A2 => [420.0, 594.0],
            Self::A1 => [594.0, 841.0],
            Self::A0 => [841.0, 1189.0],
            Self::AnsiA => [215.9, 279.4],
            Self::AnsiB => [279.4, 431.8],
            Self::AnsiC => [431.8, 558.8],
            Self::AnsiD => [558.8, 863.6],
            Self::AnsiE => [863.6, 1117.6],
            Self::Custom { width, height } => [width.get(), height.get()],
        }
    }

    /// Whether it has a size at all.
    pub(crate) fn is_valid(self) -> bool {
        self.size().iter().all(|side| *side > 0.0)
    }
}

impl Scale {
    /// 1:1.
    pub const FULL: Self = Self {
        paper: NonZeroU32::MIN,
        model: NonZeroU32::MIN,
    };

    /// `None` when either number is zero.
    #[must_use]
    pub fn new(paper: u32, model: u32) -> Option<Self> {
        Some(Self {
            paper: NonZeroU32::new(paper)?,
            model: NonZeroU32::new(model)?,
        })
    }

    /// Millimeters on paper for one millimeter of the model.
    #[must_use]
    pub fn factor(self) -> f64 {
        f64::from(self.paper.get()) / f64::from(self.model.get())
    }
}

impl std::ops::Index<TitleField> for TitleBlock {
    type Output = String;

    fn index(&self, field: TitleField) -> &String {
        match field {
            TitleField::Title => &self.title,
            TitleField::Number => &self.number,
            TitleField::Author => &self.author,
            TitleField::Date => &self.date,
            TitleField::Material => &self.material,
        }
    }
}

impl std::ops::IndexMut<TitleField> for TitleBlock {
    fn index_mut(&mut self, field: TitleField) -> &mut String {
        match field {
            TitleField::Title => &mut self.title,
            TitleField::Number => &mut self.number,
            TitleField::Author => &mut self.author,
            TitleField::Date => &mut self.date,
            TitleField::Material => &mut self.material,
        }
    }
}
