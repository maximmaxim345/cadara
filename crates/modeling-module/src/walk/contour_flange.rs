use super::prism::prism;
use super::{kernel_point, scaled_vector, WalkState};
use crate::built_model::HandleAnchor;
use crate::number::Number;
use crate::operation::contour_flange::{ContourFlange, WidthSide};
use crate::operation::open_chain::{OpenChain, Span};
use crate::operation::sketch::{Point2D, ResolvedFrame, SketchEntity};
use crate::profile::spans_meet;
use crate::step_error::{ContourFlangeError, Length, ProfileError, ProfileFeature};
use crate::topo::name::{CapSide, NameTag, SheetFace, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use nalgebra::Point3;
use occara::geom::{Direction, Point};
use occara::shape::{Edge, Shape};
use uuid::Uuid;

/// Most radians two curves may turn where they join and still count as joined without a corner.
const SMOOTH: f64 = 1e-4;
/// Shortest straight stretch kept between two bends, and least inside radius of a drawn arc, in mm.
const LEAST: f64 = 1e-5;

/// What a stretch of the sheet's section follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stretch {
    Leg(Uuid),
    Bend([Uuid; 2]),
}

impl Stretch {
    const fn tag(self, face: SheetFace) -> NameTag {
        match self {
            Self::Leg(entity) => NameTag::ContourLeg { entity, face },
            Self::Bend(curves) => NameTag::ContourBend { curves, face },
        }
    }
}

impl WalkState<'_> {
    pub(super) fn apply_contour_flange(&mut self, step: Uuid, flange: &ContourFlange) {
        // A contour flange without a curve yet builds nothing.
        if flange.curve.is_empty() {
            return;
        }
        let Some(output) = self.sketch_outputs.get(&flange.curve.sketch) else {
            let missing = ProfileError::MissingFlangeCurve;
            self.fail_without(step, flange.curve.sketch, missing);
            return;
        };
        let curves = &flange.curve.curves;
        let entities: Vec<_> = curves.iter().map(|c| output.sketch.entity(*c)).collect();
        if entities.contains(&None) {
            self.fail(step, ProfileError::MissingFlangeCurve);
            return;
        }
        // The walk leaves an edge projected when it is gone or seen end-on.
        if entities
            .iter()
            .any(|e| matches!(e, Some(SketchEntity::Projected { .. })))
        {
            self.fail(step, ContourFlangeError::MissingEdge);
            return;
        }
        let frame = output.frame.clone();
        let chain = match OpenChain::of(&output.sketch, curves) {
            Ok(chain) => chain,
            Err(error) => {
                self.fail(step, ContourFlangeError::from(error));
                return;
            }
        };
        self.preview_sheet(step, flange, &frame, &chain);
        match section(&chain, flange).and_then(|walls| sheet(step, flange, &frame, &walls)) {
            Ok(part) => self.merge_feature_tool(
                step,
                vec![part],
                flange.mode,
                ProfileFeature::ContourFlange,
                None,
                None,
            ),
            Err(error) => self.fail(step, error),
        }
    }

    /// Records the width and thickness handles of the previewed contour flange, at the middle of its curve.
    fn preview_sheet(
        &mut self,
        step: Uuid,
        flange: &ContourFlange,
        frame: &ResolvedFrame,
        chain: &OpenChain,
    ) {
        if self.preview_step != Some(step) {
            return;
        }
        let (at, (x, y)) = chain.at(0.5);
        let middle = frame.lift(at);
        let origin = [middle.x(), middle.y(), middle.z()];
        let width = frame.normal
            * match flange.side {
                WidthSide::One => 1.0,
                WidthSide::Symmetric => 0.5,
                WidthSide::Other => -1.0,
            };
        self.preview.handle = Some(HandleAnchor::Arrow {
            origin,
            direction: width.into(),
        });
        let left = frame.y_axis * x - frame.x_axis * y;
        let across = if flange.lies_right() { -left } else { left };
        self.preview.number_handles = vec![(
            Number::Thickness,
            HandleAnchor::Arrow {
                origin,
                direction: across.into(),
            },
        )];
    }
}

/// The closed section of the sheet along `chain`, each side with the name of the face it sweeps.
fn section(
    chain: &OpenChain,
    flange: &ContourFlange,
) -> Result<Vec<(NameTag, Span)>, ContourFlangeError> {
    let drawn: Vec<Span> = chain.curves().iter().map(|(_, span)| *span).collect();
    if spans_meet(&drawn, false) {
        return Err(ContourFlangeError::MeetsItself);
    }
    let into = if flange.lies_right() { -1.0 } else { 1.0 } * flange.thickness;
    let bent = bent(chain.curves(), into, flange.bend_radius)?;
    let offset = bent
        .iter()
        .map(|(_, span)| shifted(*span, into))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| ContourFlangeError::ArcTooTight(rounded_up(flange.thickness)))?;

    let line = |from, to| Span::Line { from, to };
    let ends = |spans: &[Span]| Some((spans.first()?.at(0.0), spans.last()?.at(1.0)));
    let spans: Vec<Span> = bent.iter().map(|(_, span)| *span).collect();
    let (Some((start, end)), Some((far_start, far_end))) = (ends(&spans), ends(&offset)) else {
        return Err(ContourFlangeError::Kernel);
    };
    let (Some((first, _)), Some((last, _))) = (chain.curves().first(), chain.curves().last())
    else {
        return Err(ContourFlangeError::Kernel);
    };
    // Named after the end of the drawn curve, so the name holds for a walk from either side.
    let cap = |entity: Uuid, at_start: bool| {
        let side = if at_start {
            CapSide::Start
        } else {
            CapSide::End
        };
        NameTag::ContourEnd { entity, side }
    };
    let mut walls: Vec<(NameTag, Span)> = bent
        .iter()
        .map(|(stretch, span)| (stretch.tag(SheetFace::Drawn), *span))
        .collect();
    walls.push((cap(*last, !chain.runs_forward(*last)), line(end, far_end)));
    walls.extend(
        bent.iter()
            .zip(&offset)
            .rev()
            .map(|((stretch, _), span)| (stretch.tag(SheetFace::Offset), span.reversed())),
    );
    walls.push((
        cap(*first, chain.runs_forward(*first)),
        line(far_start, start),
    ));

    let outline: Vec<Span> = walls.iter().map(|(_, span)| *span).collect();
    if spans_meet(&outline, true) {
        return Err(ContourFlangeError::SheetMeetsItself);
    }
    Ok(walls)
}

/// `curves` with a bend at every corner, for a sheet that lies `into` to their left and bends
/// around an inside radius of `radius`.
fn bent(
    curves: &[(Uuid, Span)],
    into: f64,
    radius: f64,
) -> Result<Vec<(Stretch, Span)>, ContourFlangeError> {
    let corners = curves
        .iter()
        .zip(curves.iter().skip(1))
        .map(|(a, b)| Corner::between(a, b, into, radius))
        .collect::<Result<Vec<_>, _>>()?;
    let corner_at = |i: Option<usize>| corners.get(i?)?.as_ref();
    let cut = |i| corner_at(i).map_or(0.0, |corner| corner.cut);
    let least_cut = |i| corner_at(i).map_or(0.0, |corner| corner.least_cut);
    let mut stretches = Vec::new();
    for (i, (entity, span)) in curves.iter().enumerate() {
        let at_start = i.checked_sub(1);
        let (before, after) = (cut(at_start), cut(Some(i)));
        let left = span.length() - before - after;
        if left < -LEAST {
            let need = rounded_up(before + after);
            let least = least_cut(at_start) + least_cut(Some(i));
            return Err(if span.length() <= least + LEAST {
                ContourFlangeError::LineTooShortForThickness(need)
            } else {
                ContourFlangeError::LineTooShort(need)
            });
        }
        let leg = match *span {
            Span::Line { .. } => {
                let (from, to) = (before / span.length(), 1.0 - after / span.length());
                Span::Line {
                    from: span.at(from),
                    to: span.at(to),
                }
            }
            arc @ Span::Arc { .. } => arc,
        };
        if left > LEAST {
            stretches.push((Stretch::Leg(*entity), leg));
        }
        if let Some(corner) = corner_at(Some(i)) {
            stretches.push((corner.stretch, corner.bend));
        }
    }
    Ok(stretches)
}

/// The bend at a corner between two lines.
struct Corner {
    stretch: Stretch,
    bend: Span,
    /// How much of each line it takes.
    cut: f64,
    /// What is left of that as the inside radius nears 0.
    least_cut: f64,
}

impl Corner {
    /// `None` when the curves join without a corner.
    fn between(
        (a, before): &(Uuid, Span),
        (b, after): &(Uuid, Span),
        into: f64,
        radius: f64,
    ) -> Result<Option<Self>, ContourFlangeError> {
        let ((ax, ay), (bx, by)) = (before.direction(1.0), after.direction(0.0));
        let turn = ax.mul_add(by, -(ay * bx)).atan2(ax.mul_add(bx, ay * by));
        if turn.abs() <= SMOOTH {
            return Ok(None);
        }
        if !matches!((before, after), (Span::Line { .. }, Span::Line { .. })) {
            return Err(ContourFlangeError::ArcCorner);
        }
        // The curve is the outside of a bend that turns toward the sheet.
        let least = if turn * into > 0.0 { into.abs() } else { 0.0 };
        let radius = radius + least;
        let share = (turn.abs() / 2.0).tan();
        let cut = radius * share;
        let corner = before.at(1.0);
        let side = radius.copysign(turn);
        let center = Point2D::new(
            (-ay).mul_add(side, ax.mul_add(-cut, corner.x)),
            ax.mul_add(side, ay.mul_add(-cut, corner.y)),
        );
        // The arc starts across the first line, on the side away from its center.
        let from = (-ax * turn.signum()).atan2(ay * turn.signum());
        Ok(Some(Self {
            stretch: Stretch::Bend([*a.min(b), *a.max(b)]),
            bend: Span::Arc {
                center,
                radius,
                from,
                sweep: turn,
            },
            cut,
            least_cut: least * share,
        }))
    }
}

/// `span` moved `left` to its left, `None` for an arc that shrinks to its center.
fn shifted(span: Span, left: f64) -> Option<Span> {
    match span {
        Span::Line { from, to } => {
            let (x, y) = span.direction(0.0);
            let shift = |p: Point2D| Point2D::new((-y).mul_add(left, p.x), x.mul_add(left, p.y));
            Some(Span::Line {
                from: shift(from),
                to: shift(to),
            })
        }
        Span::Arc {
            center,
            radius,
            from,
            sweep,
        } => {
            let radius = sweep.signum().mul_add(-left, radius);
            (radius > LEAST).then_some(Span::Arc {
                center,
                radius,
                from,
                sweep,
            })
        }
    }
}

/// `length` rounded up to the two digits its message shows, so the number it names is enough.
pub(super) fn rounded_up(length: f64) -> Length {
    let digit = 10f64.powf(length.log10().floor() - 1.0);
    Length::mm((length / digit - 1e-9).ceil() * digit)
}

/// Extrudes the section between `walls` over the flange's width and names its faces.
fn sheet(
    step: Uuid,
    flange: &ContourFlange,
    frame: &ResolvedFrame,
    walls: &[(NameTag, Span)],
) -> Result<(Shape, NameRegistry), ContourFlangeError> {
    let (low, high) = flange.range();
    let lift = |p: Point2D| {
        let p = frame.lift(p);
        kernel_point(&(Point3::new(p.x(), p.y(), p.z()) + frame.normal * low))
    };
    // Neighbors end within the tolerance of their joint, the kernel wants one point.
    let joints: Vec<Point> = (0..walls.len())
        .map(|i| {
            let before = walls[(i + walls.len() - 1) % walls.len()].1.at(1.0);
            let start = walls[i].1.at(0.0);
            lift(Point2D::new(
                f64::midpoint(before.x, start.x),
                f64::midpoint(before.y, start.y),
            ))
        })
        .collect();
    let name = |tag: &NameTag| {
        Some(TopoName {
            step,
            kind: SubshapeKind::Face,
            tag: tag.clone(),
            parents: vec![],
        })
    };
    let outline = walls
        .iter()
        .enumerate()
        .map(|(i, (tag, span))| {
            let (from, to) = (&joints[i], &joints[(i + 1) % joints.len()]);
            let edge = match span {
                Span::Line { .. } => Edge::line(from, to).ok(),
                // Around the normal it is extruded along, or a small bend is no cylinder far from the origin. Where
                // the joint of a drawn arc lies off its circle, the one through its middle.
                Span::Arc { center, sweep, .. } => {
                    let normal = frame.normal * sweep.signum();
                    Direction::new(normal.x, normal.y, normal.z)
                        .ok()
                        .and_then(|normal| Edge::arc_around(&lift(*center), &normal, from, to))
                        .or_else(|| Edge::arc_of_circle(from, &lift(span.at(0.5)), to).ok())
                }
            };
            Some((name(tag), edge?))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(ContourFlangeError::Kernel)?;
    let flanks = [CapSide::Start, CapSide::End].map(|side| name(&NameTag::ContourFlank { side }));
    prism(
        &outline,
        &scaled_vector(&frame.normal_dir(), high - low),
        flanks,
    )
    .ok_or(ContourFlangeError::Kernel)
}
