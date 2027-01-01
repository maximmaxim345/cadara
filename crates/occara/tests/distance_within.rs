//! `Shape::distance_within` against `Shape::distance`, the kernel's own search.

use std::fmt::Write;

use occara::geom::{Axis, Direction, PlaneAxis, Point, Transformation, Vector};
use occara::shape::{AddableToWire, Distance, Edge, PlanarFace, Shape, ShapeType, Vertex, Wire};
use wasm_bindgen_test::*;

const REACH: f64 = 1e-6;

/// A 1 mm cube with its lowest corner at `x`, `y` and `z`.
fn cube(x: f64, y: f64, z: f64) -> Shape {
    let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
        .map(|[along_x, along_y]| Point::new(x + along_x, y + along_y, z));
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 1.0))
        .unwrap()
}

/// Numbers between 0 and 1 that are the same in every run.
struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        f64::from(u32::try_from(self.0 >> 32).unwrap()) / f64::from(u32::MAX)
    }

    fn between(&mut self, least: f64, most: f64) -> f64 {
        least + (most - least) * self.next()
    }

    fn direction(&mut self) -> Direction {
        let [x, y, z] = std::array::from_fn(|_| self.between(-1.0, 1.0));
        Direction::new(x, y, z + 1.5).unwrap()
    }
}

fn up() -> Direction {
    Direction::new(0.0, 0.0, 1.0).unwrap()
}

/// A prism on an outline of `count` waves, whose side is one spline.
fn waves(count: u32, radius: f64, wave: f64, height: f64) -> Shape {
    let step = std::f64::consts::TAU / f64::from(6 * count);
    let at = |i: u32| {
        let turn = step * f64::from(i);
        let out = radius + wave * (f64::from(count) * turn).cos();
        let bend = -wave * f64::from(count) * (f64::from(count) * turn).sin();
        let (sin, cos) = turn.sin_cos();
        let place = [out * cos, out * sin];
        (place, [bend * cos - out * sin, bend * sin + out * cos])
    };
    let pieces: Vec<_> = (0..6 * count)
        .map(|i| {
            let ((a, out), (b, back)) = (at(i), at((i + 1) % (6 * count)));
            let point = |[x, y]: [f64; 2], [u, v]: [f64; 2], share: f64| {
                Point::new(x + u * step * share, y + v * step * share, 0.0)
            };
            let third = 1.0 / 3.0;
            let control = [
                point(a, out, 0.0),
                point(a, out, third),
                point(b, back, -third),
                point(b, back, 0.0),
            ];
            (control, 1.0)
        })
        .collect();
    let edge = Edge::spline(&pieces).unwrap();
    Wire::new(&[&edge as &dyn AddableToWire])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, height))
        .unwrap()
}

/// A ring around the z axis.
fn ring(radius: f64, tube: f64) -> Shape {
    let across = Direction::new(0.0, 1.0, 0.0).unwrap();
    let circle = Edge::circle(&Point::new(radius, 0.0, 0.0), &across, tube).unwrap();
    Wire::new(&[&circle])
        .unwrap()
        .face()
        .unwrap()
        .revolve_op(&Point::origin().axis_with(&up()), std::f64::consts::TAU)
        .shape()
        .unwrap()
}

/// The faces of a prism on an outline with the corners `0..count`, the corners above them following.
fn prism_faces(corners: &[([f64; 3], f64)], count: u32) -> Vec<PlanarFace> {
    let sides = (0..count).map(|i| {
        let next = (i + 1) % count;
        vec![i, next, next + count, i + count]
    });
    let ends = [(0..count).rev().collect(), (count..2 * count).collect()];
    sides
        .chain(ends)
        .map(|around: Vec<u32>| {
            let at = |i: usize| corners[around[i] as usize].0;
            let [a, b]: [[f64; 3]; 2] =
                [(0, 1), (1, 2)].map(|(p, q)| std::array::from_fn(|i| at(q)[i] - at(p)[i]));
            PlanarFace {
                point: at(0),
                normal: [
                    a[1].mul_add(b[2], -(a[2] * b[1])),
                    a[2].mul_add(b[0], -(a[0] * b[2])),
                    a[0].mul_add(b[1], -(a[1] * b[0])),
                ],
                loops: vec![around],
            }
        })
        .collect()
}

const BLOCK: [([f64; 3], f64); 8] = [
    ([0.0, 0.0, 0.0], 1e-7),
    ([2.0, 0.0, 0.0], 1e-7),
    ([2.0, 1.0, 0.0], 1e-7),
    ([0.0, 1.0, 0.0], 1e-7),
    ([0.0, 0.0, 1.0], 1e-7),
    ([2.0, 0.0, 1.0], 1e-7),
    ([2.0, 1.0, 1.0], 1e-7),
    ([0.0, 1.0, 1.0], 1e-7),
];

/// A block whose faces all look into it.
fn inside_out() -> Shape {
    let mut faces = prism_faces(&BLOCK, 4);
    for face in &mut faces {
        face.normal = face.normal.map(|n| -n);
        face.loops[0].reverse();
    }
    Shape::planar_solid(&BLOCK, &[faces]).unwrap()
}

/// A block without one of its faces.
fn open_block(missing: usize) -> Shape {
    let mut faces = prism_faces(&BLOCK, 4);
    faces.remove(missing);
    Shape::planar_solid(&BLOCK, &[faces]).unwrap()
}

/// A prism on one closed spline of `degree` that is as smooth as it can be along its `spans`, with weights
/// from `lightest` to 1 over it. The app draws none, but a STEP file may hold one.
fn spline_prism(random: &mut Random, degree: usize, spans: usize, lightest: f64) -> Shape {
    let count = degree + spans;
    let mut poles: Vec<_> = (0..count)
        .map(|i| {
            let turn = std::f64::consts::TAU * f64::from(u32::try_from(i).unwrap())
                / f64::from(u32::try_from(count - 1).unwrap());
            let out = random.between(2.0, 4.0);
            [out * turn.cos(), out * turn.sin()]
        })
        .collect();
    poles[count - 1] = poles[0];
    let weights: Vec<_> = (0..count)
        .map(|_| format!("{:.9}", lightest.powf(random.next())))
        .collect();
    let mut step = String::from(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('','',(''),(''),'','','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));\nENDSEC;\nDATA;\n",
    );
    let commas = |all: Vec<String>| all.join(",");
    for (first, z) in [(100, 0.0), (400, 1.0)] {
        for (i, [x, y]) in poles.iter().enumerate() {
            writeln!(
                step,
                "#{}=CARTESIAN_POINT('',({x:.12},{y:.12},{z:.1}));",
                first + i
            )
            .unwrap();
        }
        let names = commas((0..count).map(|i| format!("#{}", first + i)).collect());
        let mults = commas(
            (0..=spans)
                .map(|i| if i % spans == 0 { degree + 1 } else { 1 }.to_string())
                .collect(),
        );
        let knots = commas((0..=spans).map(|i| format!("{i}.")).collect());
        writeln!(
            step,
            "#{}=(BOUNDED_CURVE()B_SPLINE_CURVE({degree},({names}),.UNSPECIFIED.,.F.,.F.)\
             B_SPLINE_CURVE_WITH_KNOTS(({mults}),({knots}),.UNSPECIFIED.)CURVE()\
             GEOMETRIC_REPRESENTATION_ITEM()RATIONAL_B_SPLINE_CURVE(({}))REPRESENTATION_ITEM(''));",
            if z > 0.0 { 12 } else { 6 },
            weights.join(",")
        )
        .unwrap();
    }
    step.push_str(
        "#13=DIRECTION('',(0.,0.,1.));\n#14=DIRECTION('',(1.,0.,0.));\n#15=VECTOR('',#13,1.);\n\
         #18=VERTEX_POINT('',#100);\n#19=VERTEX_POINT('',#400);\n#20=LINE('',#100,#15);\n\
         #21=EDGE_CURVE('',#18,#18,#6,.T.);\n#22=EDGE_CURVE('',#19,#19,#12,.T.);\n\
         #23=EDGE_CURVE('',#18,#19,#20,.T.);\n#24=SURFACE_OF_LINEAR_EXTRUSION('',#6,#15);\n\
         #25=ORIENTED_EDGE('',*,*,#21,.T.);\n#26=ORIENTED_EDGE('',*,*,#23,.T.);\n\
         #27=ORIENTED_EDGE('',*,*,#22,.F.);\n#28=ORIENTED_EDGE('',*,*,#23,.F.);\n\
         #29=EDGE_LOOP('',(#25,#26,#27,#28));\n#30=FACE_OUTER_BOUND('',#29,.T.);\n\
         #31=ADVANCED_FACE('',(#30),#24,.T.);\n#32=ORIENTED_EDGE('',*,*,#22,.T.);\n\
         #33=EDGE_LOOP('',(#32));\n#34=FACE_OUTER_BOUND('',#33,.T.);\n\
         #35=AXIS2_PLACEMENT_3D('',#400,#13,#14);\n#36=PLANE('',#35);\n\
         #37=ADVANCED_FACE('',(#34),#36,.T.);\n#38=ORIENTED_EDGE('',*,*,#21,.F.);\n\
         #39=EDGE_LOOP('',(#38));\n#40=FACE_OUTER_BOUND('',#39,.T.);\n\
         #41=AXIS2_PLACEMENT_3D('',#100,#13,#14);\n#42=PLANE('',#41);\n\
         #43=ADVANCED_FACE('',(#40),#42,.F.);\n#44=CLOSED_SHELL('',(#31,#37,#43));\n\
         #45=MANIFOLD_SOLID_BREP('',#44);\n\
         #46=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
         #47=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
         #48=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());\n\
         #49=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-07),#46,'','');\n\
         #50=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#49))\
         GLOBAL_UNIT_ASSIGNED_CONTEXT((#46,#47,#48))REPRESENTATION_CONTEXT('',''));\n\
         #51=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#45),#50);\n\
         #52=APPLICATION_CONTEXT('automotive design');\n#53=PRODUCT_CONTEXT('',#52,'mechanical');\n\
         #54=PRODUCT('','','',(#53));\n#55=PRODUCT_DEFINITION_FORMATION('','',#54);\n\
         #56=PRODUCT_DEFINITION_CONTEXT('part definition',#52,'design');\n\
         #57=PRODUCT_DEFINITION('design','',#55,#56);\n#58=PRODUCT_DEFINITION_SHAPE('','',#57);\n\
         #59=SHAPE_DEFINITION_REPRESENTATION(#58,#51);\nENDSEC;\nEND-ISO-10303-21;\n",
    );
    let mut model = occara::step::read(step.as_bytes()).unwrap();
    model.solids.remove(0).shape
}

/// A block, a rod, a ring or a prism with a wavy side, turned at random.
fn some_shape(random: &mut Random) -> Shape {
    let shape = match random.between(0.0, 6.0) {
        kind if kind < 1.0 => cube(0.0, 0.0, 0.0),
        kind if kind < 2.0 => {
            let axis = PlaneAxis::new(&Point::origin(), &up());
            Shape::cylinder(&axis, random.between(0.3, 2.0), random.between(0.5, 3.0)).unwrap()
        }
        kind if kind < 4.0 => waves(
            if kind < 3.0 { 3 } else { 5 },
            random.between(1.0, 3.0),
            random.between(0.05, 0.3),
            random.between(0.3, 2.0),
        ),
        kind if kind < 5.0 => {
            let radius = random.between(1.0, 3.0);
            ring(radius, radius * random.between(0.1, 0.8))
        }
        _ => {
            let [degree, spans] = [random.between(5.0, 9.99), random.between(2.0, 30.0)];
            let lightest = if random.next() < 0.5 { 1.0 } else { 1e-4 };
            spline_prism(random, degree as usize, spans as usize, lightest)
        }
    };
    let about = Axis::new(&Point::origin(), &random.direction());
    // Shapes that lie flat touch along edges and faces.
    let turn = if random.next() < 0.3 {
        0.0
    } else {
        random.between(0.0, 6.0)
    };
    moved(&shape, &Transformation::rotation(&about, turn))
}

fn moved(shape: &Shape, by: &Transformation) -> Shape {
    shape.transform_op(by).shape().unwrap()
}

fn shifted(shape: &Shape, by: [f64; 3]) -> Shape {
    let [x, y, z] = by;
    moved(shape, &Transformation::translation(&Vector::new(x, y, z)))
}

/// The solid itself, its faces and its edges, a few of each.
fn parts(solid: &Shape) -> Vec<Shape> {
    let faces = solid.faces().take(4).map(|face| Shape::from_face(&face));
    let edges = solid.edges().take(4).map(|edge| Shape::from_edge(&edge));
    std::iter::once(solid.clone())
        .chain(faces)
        .chain(edges)
        .collect()
}

/// How many pairs were as near as the reach, and how many farther.
#[derive(Debug, Default)]
struct Compared {
    near: usize,
    farther: usize,
    /// Edges and faces that meet in several places, of which each search gives another. The kernel's choice
    /// depends on the number of processors.
    elsewhere: usize,
    /// Solids the kernel takes for one inside the other by a corner that lies outside of the other's box.
    misplaced: usize,
}

impl Compared {
    /// Asks both searches for `a` and `b`, which must find the same shapes near each other at the same places.
    fn compare(&mut self, a: &Shape, b: &Shape, what: &str) {
        let whole = a.distance(b);
        let within = a.distance_within(b, REACH).unwrap();
        let near = whole.filter(|whole| whole.value <= REACH);
        let is_solid = |shape: &Shape| shape.shape_type() == ShapeType::Solid;
        let outside = |shape: &Shape, at: [f64; 3]| {
            let (least, most) = shape.bounding_box().unwrap();
            (0..3).any(|i| at[i] < least[i] - 1e-3 || at[i] > most[i] + 1e-3)
        };
        if let Some(whole) = near.filter(|_| within.value > REACH) {
            let of_solid = |shape: &Shape| is_solid(shape) && outside(shape, whole.on_self);
            if whole.on_self == whole.on_other && (of_solid(a) || of_solid(b)) {
                self.misplaced += 1;
                return;
            }
        }
        assert_eq!(
            near.is_some(),
            within.value <= REACH,
            "{what}: {whole:?} and {within:?}"
        );
        let Some(whole) = near else {
            assert_eq!(within.value, f64::INFINITY, "{what}");
            self.farther += 1;
            return;
        };
        self.near += 1;
        assert!((whole.value - within.value).abs() < 1.1e-7, "{what}");
        for (shape, [x, y, z]) in [(a, within.on_self), (b, within.on_other)] {
            let at = Shape::from_vertex(&Vertex::from_point(&Point::new(x, y, z)));
            let off = shape.distance(&at).unwrap().value;
            assert!(off < 1e-6, "{what}: {within:?} lies {off} off");
        }
        // The kernel looks for a corner of one solid inside the other first, `distance_within` last.
        if !is_solid(a) && !is_solid(b) {
            let same = |p: [f64; 3], q: [f64; 3]| (0..3).all(|i| (p[i] - q[i]).abs() < 1e-6);
            let both = same(whole.on_self, within.on_self) && same(whole.on_other, within.on_other);
            self.elsewhere += usize::from(!both);
        }
    }
}

/// Compares every part of `pairs` pairs of random shapes laid at chosen distances around the reach.
fn compare_at_the_reach(seed: u64, pairs: usize) -> Compared {
    const GAPS: [f64; 9] = [0.0, 5e-7, 9.9e-7, 1.01e-6, 1.2e-6, 3e-6, 1e-3, 0.1, -0.01];
    let mut random = Random(seed);
    let mut compared = Compared::default();
    for pair in 0..pairs {
        let first = some_shape(&mut random);
        let away = random.direction().get_components();
        let second = shifted(
            &some_shape(&mut random),
            [away.0 * 9.0, away.1 * 9.0, away.2 * 9.0],
        );
        let closest = first.distance(&second).unwrap();
        for gap in GAPS {
            let back = (gap - closest.value) / closest.value;
            let by = std::array::from_fn(|i| (closest.on_other[i] - closest.on_self[i]) * back);
            let second = shifted(&second, by);
            for (i, a) in parts(&first).iter().enumerate() {
                for (k, b) in parts(&second).iter().enumerate() {
                    let what = format!("seed {seed}, pair {pair}, parts {i} and {k}, {gap} apart");
                    compared.compare(a, b, &what);
                }
            }
        }
    }
    compared
}

#[test]
fn random_shapes_around_the_reach_are_found_like_the_kernel_finds_them() {
    wasm_libc::init();
    let compared = compare_at_the_reach(1, 3);
    assert!(compared.near > 20 && compared.farther > 20, "{compared:?}");
    assert!(compared.elsewhere * 10 < compared.near, "{compared:?}");
}

/// A cylinder with the edge around its top rounded, by more than half its radius for the first `share`s.
fn rounded_rod(random: &mut Random, share: f64) -> Shape {
    let radius = random.between(4.0, 20.0);
    let axis = PlaneAxis::new(&Point::origin(), &up());
    let rod = Shape::cylinder(&axis, radius, 40.0).unwrap();
    let mut round = rod.fillet().unwrap();
    let top = rod.edges().find(|edge| {
        let ends = edge.sample(3).unwrap();
        ends.iter().all(|at| at.z() > 39.0)
    });
    round.add(radius * share, &top.unwrap()).unwrap();
    // The kernel only looks inside of a solid, not of the compound the fillet hands over.
    round.build().unwrap().solids().remove(0)
}

/// The face inside `outline`.
fn inside(outline: &Edge) -> occara::shape::Face {
    let outline: &dyn AddableToWire = outline;
    Wire::new(&[outline]).unwrap().face().unwrap()
}

/// Half of a flat outline through the z axis, its curve a spline or an ellipse, turned around the axis.
fn revolved(random: &mut Random, is_spline: bool) -> Shape {
    let [out, high] = [random.between(3.0, 9.0), random.between(1.0, 6.0)];
    let [low, top] = [-high, high].map(|z| Point::new(0.0, 0.0, z));
    let curve = if is_spline {
        let [below, above] = [0.3, 1.4].map(|share| Point::new(out * share, 0.0, high * share));
        let below = Point::new(below.x() * 4.0, 0.0, -below.z());
        Edge::spline(&[([low.clone(), below, above, top.clone()], 1.0)]).unwrap()
    } else {
        let quarter = std::f64::consts::FRAC_PI_2;
        let side = Point::new(out, 0.0, 0.0);
        Edge::ellipse(&Point::origin(), &side, &top, [-quarter, quarter]).unwrap()
    };
    let back = Edge::line(&top, &low).unwrap();
    let turn = [2.0, std::f64::consts::TAU][usize::from(random.next() < 0.5)];
    Wire::new(&[&curve, &back])
        .unwrap()
        .face()
        .unwrap()
        .revolve_op(&Point::origin().axis_with(&up()), turn)
        .shape()
        .unwrap()
}

/// A thin slice of a cone along its axis, whose sides end in hyperbolas, or one parallel to the cone's side,
/// whose sides end in parabolas.
fn slice_of_cone(random: &mut Random, along_axis: bool) -> Shape {
    let [wide, high] = [random.between(4.0, 9.0), random.between(6.0, 12.0)];
    let axis = PlaneAxis::new(&Point::origin(), &up());
    let cone = Shape::cone(&axis, wide, 0.0, high).unwrap();
    let at = wide * random.between(0.1, 0.5);
    let corners = [[-30.0, -30.0], [30.0, -30.0], [30.0, 30.0], [-30.0, 30.0]]
        .map(|[x, z]| Point::new(x, at, z));
    let edges: [_; 4] = std::array::from_fn(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]));
    let edges = edges.map(Result::unwrap);
    let slab = Wire::new(&[&edges[0], &edges[1], &edges[2], &edges[3]])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.05, 0.0))
        .unwrap();
    let along = Direction::new(1.0, 0.0, 0.0).unwrap();
    let lean = if along_axis {
        0.0
    } else {
        (wide / high).atan()
    };
    let about = Axis::new(&Point::new(0.0, at, 0.0), &along);
    cone.intersect(&moved(&slab, &Transformation::rotation(&about, lean)))
        .unwrap()
}

/// A bowl of one thickness inside a prism with a side of one spline or an ellipse.
fn shelled(random: &mut Random, is_spline: bool) -> Shape {
    let solid = prism(random, is_spline);
    let top = solid.faces().max_by(|a, b| {
        let height = |face: &occara::shape::Face| face.centroid().unwrap().z();
        height(a).total_cmp(&height(b))
    });
    let mut shell = solid.shell();
    shell.faces_to_remove(&[&top.unwrap()]);
    shell.offset(0.4).tolerance(1e-3);
    shell.build().unwrap()
}

/// A prism on a wavy outline of one spline or on an ellipse.
fn prism(random: &mut Random, is_spline: bool) -> Shape {
    let high = random.between(0.5, 6.0);
    if is_spline {
        return waves(3, random.between(3.0, 9.0), random.between(0.1, 0.5), high);
    }
    let [a, b] = [random.between(3.0, 9.0), random.between(3.0, 9.0)];
    let ends = [Point::new(a, 0.0, 0.0), Point::new(0.0, b, 0.0)];
    let outline = Edge::ellipse(
        &Point::origin(),
        &ends[0],
        &ends[1],
        [0.0, std::f64::consts::TAU],
    );
    inside(&outline.unwrap())
        .extrude(&Vector::new(0.0, 0.0, high))
        .unwrap()
}

/// Bodies with each kind of surface and curve the kernel can box too small.
const ROUND_KINDS: [&str; 11] = [
    "ring",
    "rod rounded by more than half its radius",
    "rod rounded by less",
    "spline turned around an axis",
    "ellipse turned around an axis",
    "slice of a cone between hyperbolas",
    "slice of a cone between parabolas",
    "prism on a spline",
    "prism on an ellipse",
    "bowl from a spline",
    "bowl from an ellipse",
];

fn round_body(random: &mut Random, kind: usize) -> Shape {
    match kind {
        0 => {
            let radius = random.between(4.0, 12.0);
            ring(radius, radius * random.between(0.1, 0.6))
        }
        1 => {
            let share = random.between(0.51, 0.95);
            rounded_rod(random, share)
        }
        2 => {
            let share = random.between(0.1, 0.5);
            rounded_rod(random, share)
        }
        3 | 4 => revolved(random, kind == 3),
        5 | 6 => slice_of_cone(random, kind == 5),
        7 | 8 => prism(random, kind == 7),
        _ => shelled(random, kind == 9),
    }
}

/// Compares thin pins that stand on tilted bodies of one of [`ROUND_KINDS`] or reach a little into them. Also returns how
/// far the highest of them stuck out of the kernel's box around it.
fn compare_pins(seed: u64, kind: usize, bodies: usize) -> (Compared, f64) {
    let name = ROUND_KINDS[kind];
    let mut random = Random(seed);
    let mut compared = Compared::default();
    let mut out_of_box = 0.0_f64;
    for number in 0..bodies {
        let body = round_body(&mut random, kind);
        let about = Axis::new(&Point::origin(), &random.direction());
        let turn = Transformation::rotation(&about, random.between(0.0, 6.0));
        let body = moved(&body, &turn);
        let ceiling = PlaneAxis::new(&Point::new(0.0, 0.0, 70.0), &up());
        let ceiling = Shape::cylinder(&ceiling, 90.0, 1.0).unwrap();
        let [x, y, top] = body.distance(&ceiling).unwrap().on_self;
        out_of_box = out_of_box.max(top - body.enclosing_box().unwrap().1[2]);
        for deep in [0.0, 0.002, 0.01, 0.03, 0.1] {
            let axis = PlaneAxis::new(&Point::new(x, y, top - deep), &up());
            let pin = Shape::cylinder(&axis, 0.1, 4.0).unwrap();
            let what = format!("seed {seed}, {name} {number}, {deep} deep");
            compared.compare(&body, &pin, &what);
            compared.compare(&pin, &body, &what);
        }
    }
    (compared, out_of_box)
}

#[test]
fn a_pin_on_a_tilted_body_is_found_although_the_kernel_boxes_the_body_too_small() {
    wasm_libc::init();
    for (kind, name) in ROUND_KINDS.iter().enumerate() {
        let is_torus = kind < 3;
        let bodies = if is_torus { 6 } else { 2 };
        let (compared, out_of_box) = compare_pins(1, kind, bodies);
        assert!(compared.near > bodies * 5, "{name}: {compared:?}");
        assert!(out_of_box > 5e-3 || !is_torus, "{name}: {out_of_box}");
    }
}

/// Compares short lines laid across splines of a high degree and with weights far from each other.
fn compare_splines(seed: u64, splines: usize) -> Compared {
    let mut random = Random(seed);
    let mut compared = Compared::default();
    for number in 0..splines {
        let degree = random.between(5.0, 9.99) as usize;
        let spans = random.between(2.0, 90.0) as usize;
        let lightest = [1.0, 1e-2, 1e-4, 1e-8][random.between(0.0, 3.99) as usize];
        let prism = spline_prism(&mut random, degree, spans, lightest);
        let edge = prism.edges().find(|edge| !edge.is_line()).unwrap();
        let curve = Shape::from_edge(&edge);
        for at in edge.sample(120).unwrap() {
            let along = random.direction().get_components();
            let gap: f64 = [0.0, 0.0, 9e-7, 1.5e-6, 1e-3][random.between(0.0, 4.99) as usize];
            let side = random.between(0.0, 6.0);
            let middle = [
                gap.mul_add(side.cos(), at.x()),
                gap.mul_add(side.sin(), at.y()),
                at.z(),
            ];
            let end = |by: f64| {
                let [x, y, z] = middle;
                Point::new(
                    along.0.mul_add(by, x),
                    along.1.mul_add(by, y),
                    along.2.mul_add(by, z),
                )
            };
            let line = Shape::from_edge(&Edge::line(&end(-0.01), &end(0.02)).unwrap());
            let what = format!(
                "seed {seed}, spline {number} of degree {degree}, {spans} spans, weights from {lightest}, at {middle:?}"
            );
            compared.compare(&curve, &line, &what);
        }
    }
    compared
}

#[test]
fn a_line_across_a_spline_of_any_degree_and_weight_is_found() {
    wasm_libc::init();
    let compared = compare_splines(1, 8);
    assert!(
        compared.near > 200 && compared.farther > 100,
        "{compared:?}"
    );
}

/// Lines of 1 to 10 meters that cross at an angle rounding hardly tells must be found as far apart as they are laid. How
/// many `distance` finds depends on how the kernel was compiled: about half with fused multiply-adds, next to none without.
fn check_long_lines(seed: u64, pairs: usize) -> Compared {
    let mut random = Random(seed);
    let mut compared = Compared::default();
    for pair in 0..pairs {
        let long = random.between(1e3, 1e4);
        let angle = 10_f64.powf(random.between(-9.0, -4.0));
        let gap = [0.0, 5e-7, 2e-6][random.between(0.0, 2.99) as usize];
        let line = |turn: f64, z: f64, from: f64, to: f64| {
            let (sin, cos) = turn.sin_cos();
            let at = |along: f64| Point::new(along * cos, along * sin, z);
            Shape::from_edge(&Edge::line(&at(-from), &at(to)).unwrap())
        };
        let about = Axis::new(&Point::origin(), &random.direction());
        let turn = Transformation::rotation(&about, random.between(0.0, 6.0));
        let [a, b, c, d] = std::array::from_fn(|_| long * random.between(0.1, 1.0));
        let first = moved(&line(0.0, 0.0, a, b), &turn);
        let second = moved(&line(angle, gap, c, d), &turn);
        let what = format!("seed {seed}, pair {pair}, {long} long at {angle}, {gap} apart");
        let within = first.distance_within(&second, REACH).unwrap();
        if gap > REACH {
            assert_eq!(within.value, f64::INFINITY, "{what}");
            compared.farther += 1;
            continue;
        }
        // Places up to 1e-7 farther apart count as equally near.
        assert!(
            (-1e-10..1e-7).contains(&(within.value - gap)),
            "{what}: {within:?}"
        );
        let off = (between_places(&within) - within.value).abs();
        assert!(off < 1e-15, "{what}: {within:?} is {off} off");
        for (shape, [x, y, z]) in [(&first, within.on_self), (&second, within.on_other)] {
            let at = Shape::from_vertex(&Vertex::from_point(&Point::new(x, y, z)));
            let off = shape.distance(&at).unwrap().value;
            assert!(off < 1e-10, "{what}: {within:?} lies {off} off");
        }
        compared.near += 1;
    }
    compared
}

// On the web too, whose kernel has no fused multiply-adds.
#[wasm_bindgen_test(unsupported = test)]
fn long_lines_that_are_nearly_parallel_are_found_where_they_cross() {
    wasm_libc::init();
    for seed in 1..=5 {
        let compared = check_long_lines(seed, 400);
        assert!(
            compared.near > 200 && compared.farther > 100,
            "{compared:?}"
        );
    }
}

/// How far the two places a search gives lie from each other.
fn between_places(found: &Distance) -> f64 {
    let [x, y, z] = std::array::from_fn(|i| found.on_other[i] - found.on_self[i]);
    x.hypot(y).hypot(z)
}

/// Edges of 2 meters whose ends lie nearly as near each other as their middles, where they are nearest.
#[wasm_bindgen_test(unsupported = test)]
fn a_crossing_little_nearer_than_the_corners_is_found_at_its_own_place() {
    wasm_libc::init();
    for (aside, gap, reach) in [(5e-8, 0.0, 1e-8), (4e-7, 9.5e-7, 1e-6)] {
        let edge = |y: f64, z: f64| {
            let [from, to] = [-1.0, 1.0].map(|side| Point::new(side * 1e3, side * y, z));
            Shape::from_edge(&Edge::line(&from, &to).unwrap())
        };
        let (straight, tilted) = (edge(0.0, 0.0), edge(aside, gap));
        for (a, b) in [(&straight, &tilted), (&tilted, &straight)] {
            let found = a.distance_within(b, reach).unwrap();
            assert!((found.value - gap).abs() < 1e-12, "{gap}: {found:?}");
            let off = (between_places(&found) - found.value).abs();
            assert!(off < 1e-15, "{gap}: {found:?} is {off} off");
            assert!(found.on_self[0].abs() < 1.0, "{gap}: {found:?}");
        }
    }
}

#[test]
fn a_solid_inside_another_is_no_distance_away() {
    wasm_libc::init();
    let axis = PlaneAxis::new(&Point::origin(), &up());
    let around = Shape::cylinder(&axis, 9.0, 9.0).unwrap();
    // The second lies 0.05 mm above the base.
    for inside in [cube(1.0, 1.0, 4.0), cube(1.0, 1.0, 0.05)] {
        for (a, b) in [(&around, &inside), (&inside, &around)] {
            for reach in [REACH, 0.01, 0.1] {
                assert_eq!(a.distance_within(b, reach).unwrap().value, 0.0, "{reach}");
            }
        }
    }
}

#[test]
fn everything_lies_inside_a_solid_that_is_inside_out() {
    wasm_libc::init();
    let mut compared = Compared::default();
    let turned = inside_out();
    assert!(turned.volume() < 0.0);
    for x in [-30.0, 0.5, 5.0, 400.0] {
        let other = cube(x, 0.2, 0.2);
        compared.compare(&turned, &other, "inside out first");
        compared.compare(&other, &turned, "inside out second");
    }
    assert_eq!((compared.near, compared.misplaced), (8, 0));
}

#[test]
fn a_solid_with_a_gap_is_measured_by_the_kernel() {
    wasm_libc::init();
    let mut random = Random(1);
    let mut compared = Compared::default();
    for number in 0..60 {
        let open = open_block(number % 6);
        let by = std::array::from_fn(|_| random.between(-6.0, 6.0));
        let other = shifted(&some_shape(&mut random), by);
        compared.compare(&open, &other, "open first");
        compared.compare(&other, &open, "open second");
    }
    assert!(compared.near > 0 && compared.farther > 0, "{compared:?}");
}
