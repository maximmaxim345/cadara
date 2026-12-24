//! A [`Question`] as bytes, for another instance of this same build to answer, such as a Web Worker.
//!
//! The bytes hold the kind of each target as JSON, then the picked shapes as one kernel compound,
//! in which a face and its edge stay parts of the same body. The shapes go without their
//! triangles, so what is quick only with them, the reach of a picked plane, goes along.

use super::{Answer, Question, Target};
use modeling_module::operation::sketch::ResolvedFrame;
use occara::shape::{Compound, OperationError, Shape, Stop};
use serde::{Deserialize, Serialize};

/// A [`Question`] with its shapes left to the compound.
#[derive(Serialize, Deserialize)]
enum Outline {
    Targets {
        kinds: Vec<Kind>,
        reach: Option<f64>,
    },
    Body,
}

#[derive(Serialize, Deserialize)]
enum Kind {
    Face,
    /// The wall strips of a thread, so many faces.
    Thread(usize),
    Edge,
    Part,
    Point([f64; 3]),
    Plane(ResolvedFrame),
}

/// Error of [`answer`].
#[derive(Debug, thiserror::Error)]
pub enum AnswerError {
    #[error("The question was not written by this build.")]
    Foreign,
    #[error(transparent)]
    Shapes(#[from] OperationError),
}

/// `question` as [`answer`] of the same build takes it.
///
/// # Errors
/// Returns [`OperationError`] when the kernel can't write the shapes.
///
/// # Panics
/// Never, since numbers and names have a JSON form.
pub fn write(question: &Question) -> Result<Vec<u8>, OperationError> {
    let mut shapes = Compound::builder();
    let outline = match question {
        Question::Targets(targets) => Outline::Targets {
            reach: question.reach(),
            kinds: targets
                .iter()
                .map(|target| match target {
                    Target::Face(face) => {
                        shapes.add(&Shape::from_face(face));
                        Kind::Face
                    }
                    Target::Thread(strips) => {
                        for strip in strips {
                            shapes.add(&Shape::from_face(strip));
                        }
                        Kind::Thread(strips.len())
                    }
                    Target::Edge(edge) => {
                        shapes.add(&Shape::from_edge(edge));
                        Kind::Edge
                    }
                    Target::Part(shape) => {
                        shapes.add(shape);
                        Kind::Part
                    }
                    Target::Point(at) => Kind::Point(*at),
                    Target::Plane(frame) => Kind::Plane(frame.clone()),
                })
                .collect(),
        },
        Question::Body(shape) => {
            shapes.add(shape);
            Outline::Body
        }
    };
    let outline = serde_json::to_vec(&outline).expect("numbers and names have a JSON form");
    let mut bytes = (outline.len() as u64).to_le_bytes().to_vec();
    bytes.extend(outline);
    bytes.extend(shapes.build().write_binary_untriangulated()?);
    Ok(bytes)
}

/// Answers the question [`write()`] made `bytes` of.
///
/// # Errors
/// Returns [`AnswerError`] when [`write()`] of this build did not write `bytes`.
pub fn answer(bytes: &[u8]) -> Result<Answer, AnswerError> {
    let (question, reach) = read(bytes)?;
    Ok(question.answer_reaching(reach, &Stop::default()))
}

/// The question in `bytes` with its [`Question::reach`].
fn read(bytes: &[u8]) -> Result<(Question, Option<f64>), AnswerError> {
    let (outline, shapes) = bytes
        .split_first_chunk()
        .and_then(|(length, rest)| {
            rest.split_at_checked(usize::try_from(u64::from_le_bytes(*length)).ok()?)
        })
        .ok_or(AnswerError::Foreign)?;
    let outline = serde_json::from_slice(outline).map_err(|_| AnswerError::Foreign)?;
    let mut shapes = Shape::read_binary(shapes)?.children().into_iter();
    match outline {
        Outline::Body => shapes.next().map(|shape| (Question::Body(shape), None)),
        Outline::Targets { kinds, reach } => kinds
            .into_iter()
            .map(|kind| {
                Some(match kind {
                    Kind::Face => Target::Face(shapes.next()?.as_face()?),
                    Kind::Thread(strips) => Target::Thread(
                        (0..strips)
                            .map(|_| shapes.next()?.as_face())
                            .collect::<Option<_>>()?,
                    ),
                    Kind::Edge => Target::Edge(shapes.next()?.as_edge()?),
                    Kind::Part => Target::Part(shapes.next()?),
                    Kind::Point(at) => Target::Point(at),
                    Kind::Plane(frame) => Target::Plane(frame),
                })
            })
            .collect::<Option<_>>()
            .map(|targets| (Question::Targets(targets), reach)),
    }
    .ok_or(AnswerError::Foreign)
}
