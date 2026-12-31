//! A regular polygon keeps its native corners, sides and construction circle.
use super::{
    input, length,
    profile::{diameter, Center},
    wire, Change, Constraint, Edit, Error, Expression, Input, PersistentData, Point2D, Profile,
    SketchPoint,
};
use modeling_module::operation::sketch_polygon::{
    polygon_part, PolygonFit, PolygonPart, SketchPolygon,
};
use serde_json::{json, Value};
use sketch_solver::transform::rotated;
use texts::untranslated;

// Only corner 0 is an AddPoint. Check every corner the polygon will generate.
fn first_corner(polygon: SketchPolygon, center: Point2D, radius: f64) -> Result<Point2D, Error> {
    // The second click lies on +X. It is a corner or the middle of side 0.
    let at = Point2D::new(center.x + radius, center.y);
    let first = polygon.first_corner(center, at);
    let base = (first.x, first.y);
    let generated = (1..polygon.sides)
        .map(|k| rotated(base, (center.x, center.y), f64::from(k) * polygon.step()));
    if std::iter::once(base)
        .chain(generated)
        .any(|(x, y)| !wire::coordinate(x) || !wire::coordinate(y))
    {
        return Err(input(untranslated("The profile would reach beyond 1000000 mm from the origin of the sketch, or is smaller than 0.001 mm.")));
    }
    Ok(first)
}

impl Profile {
    pub(super) fn regular_polygon(
        self,
        part: &PersistentData,
        edit: &Edit,
        expressions: &mut Vec<(Input, Option<Expression>)>,
    ) -> Result<(Vec<Change>, Value), Error> {
        let Edit::RegularPolygon {
            x_mm,
            y_mm,
            radius_mm,
            sides,
            fit,
            ..
        } = edit
        else {
            return Err(Error::Invalid);
        };
        let center = Center::new(part, x_mm, y_mm)?;
        let (radius, formula) = length(part, radius_mm)?;
        if !wire::length(2. * radius) {
            return Err(input(untranslated("The profile would reach beyond 1000000 mm from the origin of the sketch, or is smaller than 0.001 mm.")));
        }
        let id = self.seed;
        let polygon = SketchPolygon {
            center: polygon_part(id, PolygonPart::Center),
            sides: *sides,
            fit: match fit {
                wire::PolygonFit::Inscribed => PolygonFit::Inscribed,
                wire::PolygonFit::Circumscribed => PolygonFit::Circumscribed,
            },
        };
        let circle = polygon_part(id, PolygonPart::Circle);
        let corners: Vec<_> = (0..*sides)
            .map(|k| polygon_part(id, PolygonPart::Corner(k)))
            .collect();
        let lines: Vec<_> = (0..*sides)
            .map(|k| polygon_part(id, PolygonPart::Side(k)))
            .collect();

        let first = first_corner(polygon, center.pos, radius)?;
        let point = |id, pos| Change::AddPoint {
            id,
            point: SketchPoint { pos, fixed: false },
        };
        let mut changes = vec![
            point(polygon.center, center.pos),
            point(corners[0], first),
            Change::SetPolygon { id, polygon },
        ];

        let mut next = self.sub_ids();
        let (x_id, y_id, radius_id, turn_id) = (next(), next(), next(), next());
        center.constrain(polygon.center, [x_id, y_id], &mut changes, expressions);
        changes.push(Change::AddConstraint {
            id: radius_id,
            constraint: Constraint::Radius {
                entity: circle,
                value: radius,
            },
        });
        if let Some(expression) = diameter(formula) {
            expressions.push((Input::Dimension(radius_id), Some(expression)));
        }
        changes.push(Change::AddConstraint {
            id: turn_id,
            constraint: match polygon.fit {
                PolygonFit::Inscribed => Constraint::HorizontalPoints {
                    a: polygon.center,
                    b: corners[0],
                },
                PolygonFit::Circumscribed => Constraint::Vertical { line: lines[0] },
            },
        });
        Ok((
            changes,
            json!({
                "center":polygon.center, "circle":circle, "corners":corners, "lines":lines,
                "x_constraint":x_id, "y_constraint":y_id, "radius_constraint":radius_id,
                "orientation_constraint":turn_id,
            }),
        ))
    }
}
