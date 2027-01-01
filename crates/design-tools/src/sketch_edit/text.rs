//! Texts on a curve of a sketch, decided by the tool the dialog of the desktop uses.
use super::{id, problem, unique, wire, Change, Editor, Entity, Error, Input, Sketch, Target};
use crate::input;
use modeling_module::{
    inputs::ProjectInputs,
    operation::sketch_text::{
        BuiltInFont, FontProblem, SketchFont, SketchText, TextAlign, TextPlace,
    },
    tool::sketch_text as tool,
};
use serde_json::{json, Value};
use texts::untranslated;
use uuid::Uuid;

pub const fn font(font: wire::Font) -> SketchFont {
    SketchFont::BuiltIn(match font {
        wire::Font::Sans => BuiltInFont::Sans,
        wire::Font::Serif => BuiltInFont::Serif,
        wire::Font::Stencil => BuiltInFont::Stencil,
        wire::Font::Mono => BuiltInFont::Mono,
    })
}

pub const fn align(align: wire::Align) -> TextAlign {
    match align {
        wire::Align::Left => TextAlign::Left,
        wire::Align::Center => TextAlign::Center,
        wire::Align::Right => TextAlign::Right,
    }
}

pub const fn stands(stands: wire::Stands) -> TextPlace {
    match stands {
        wire::Stands::OnLine => TextPlace::OnLine,
        wire::Stands::Middle => TextPlace::Middle,
        wire::Stands::Under => TextPlace::Under,
    }
}

/// The fields of a text an edit gives. The others keep their values.
#[derive(Default)]
pub(super) struct Fields<'a> {
    pub content: Option<&'a String>,
    pub height: Option<f64>,
    pub font: Option<wire::Font>,
    pub align: Option<wire::Align>,
    pub stands: Option<wire::Stands>,
    pub turned: Option<bool>,
}

impl Fields<'_> {
    fn apply(&self, text: &mut SketchText) -> Result<(), Error> {
        if let Some(content) = self.content {
            text.content.clone_from(content);
        }
        if let Some(height) = self.height {
            text.height = height;
        }
        if let Some(name) = self.font {
            text.font = font(name);
        }
        if let Some(side) = self.align {
            text.align = align(side);
        }
        if let Some(place) = self.stands {
            text.stands = stands(place);
        }
        if let Some(turned) = self.turned {
            text.turned = turned;
        }
        tool::missing(text).map_or(Ok(()), |missing| Err(Error::Design(missing.into())))
    }
}

impl Editor<'_> {
    pub(super) fn add_text(
        &self,
        curve: &Target,
        fields: &Fields<'_>,
    ) -> Result<(Uuid, Vec<Change>), Error> {
        let on = self.entity(curve)?;
        if tool::path(self.shown, on).is_none() {
            return Err(problem(untranslated(
                "A text stands on a line, an arc or a spline of the sketch.",
            )));
        }
        let mut text = tool::new_text(on);
        fields.apply(&mut text)?;
        let entity = Entity::Text(Box::new(text));
        Ok((
            self.seed,
            vec![Change::AddEntity {
                id: self.seed,
                entity,
            }],
        ))
    }

    pub(super) fn edit_text(
        &self,
        target: &Target,
        fields: &Fields<'_>,
    ) -> Result<(Uuid, Vec<Change>), Error> {
        let id = id(target)?;
        let Entity::Text(stored) = unique(&self.stored.entities, id)? else {
            return Err(input(untranslated(
                "text takes the ID of a text of this sketch, and the item given is none.",
            )));
        };
        if fields.height.is_some() && self.step.formula(&Input::TextHeight(id)).is_some() {
            return Err(problem(untranslated(
                "The height of this text has a formula. Change it in the window of the app.",
            )));
        }
        let mut wanted = (**stored).clone();
        fields.apply(&mut wanted)?;
        let changes = tool::field_changes(id, stored, &wanted);
        if changes.is_empty() {
            return Err(Error::Unchanged(untranslated(
                "Nothing changed, the text already is as asked.",
            )));
        }
        Ok((id, changes))
    }
}

/// Which letters the font of text `id` lacks, if any, or that its font file is missing or can't be
/// read.
pub(super) fn report(after: &Sketch, id: Uuid, inputs: &dyn ProjectInputs) -> Result<Value, Error> {
    let text = after.text(id).ok_or(Error::Stale)?;
    let notice = text.font_problem(inputs).map_or_else(
        || tool::missing_letters(text, inputs),
        |problem| {
            let unread = match problem {
                FontProblem::Missing => untranslated(
                    "The font file of this text is missing from this project. Its letters were not checked.",
                ),
                FontProblem::Unreadable => untranslated(
                    "The font file of this text cannot be read. Its letters were not checked.",
                ),
            };
            Some(unread.to_owned())
        },
    );
    Ok(json!({ "notice": notice }))
}
