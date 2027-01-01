//! The commands that change what a sketch holds, each where it writes the most.
use super::{
    json, part, Bench, DocumentId, Inspection, Selection, Source, SubshapeKind, Uuid, Value,
};
use modeling_module::{
    operation::{
        sketch::{Sketch, SketchChange, SketchEntity},
        sketch_polygon::SketchPolygon,
        ModelingChange, ModelingOperation,
    },
    persistent_data::ModelingTransaction as Tx,
    ModelingModule,
};

struct Drawing<'a> {
    bench: &'a mut Bench,
    document: DocumentId,
    sketch: Uuid,
}

fn uuid(value: &Value) -> Uuid {
    value.as_str().expect("an ID").parse().expect("an ID")
}

fn uuids(value: &Value) -> Vec<Uuid> {
    value.as_array().expect("IDs").iter().map(uuid).collect()
}

/// A rectangle by its corners and sides, both from the anchor on.
struct Block {
    corners: Vec<Uuid>,
    lines: Vec<Uuid>,
}

impl<'a> Drawing<'a> {
    fn new(bench: &'a mut Bench, document: DocumentId, name: &str) -> Self {
        let sketch = bench.run(
            "sketch_edit",
            document,
            json!({"action":"create","name":name,"plane":"xy"}),
        );
        let mut drawing = Self {
            bench,
            document,
            sketch,
        };
        // Stands first in every list, and nothing names it.
        let points = drawing.points(&[[-500., 0.], [-490., 0.], [-500., 10.]]);
        let line = drawing.line(points[0], points[1]);
        let upright = drawing.line(points[0], points[2]);
        drawing.run(json!({"action":"constrain","relation":{"kind":"horizontal","line":line}}));
        drawing.run(json!({"action":"constrain","relation":{"kind":"vertical","line":upright}}));
        drawing.run(json!({"action":"constrain","relation":{
            "kind":"distance","a":points[0],"b":points[1],"axis":"aligned","distance_mm":10}}));
        drawing.run(json!({"action":"corner","corners":[points[0]],
            "shape":{"kind":"fillet","radius_mm":1}}));
        drawing
    }

    fn run(&mut self, mut edit: Value) -> Uuid {
        edit["sketch"] = json!(self.sketch);
        self.bench.run("sketch_edit", self.document, edit)
    }

    fn points(&mut self, at: &[[f64; 2]]) -> Vec<Uuid> {
        at.iter()
            .map(|at| self.run(json!({"action":"point","xy_mm":at})))
            .collect()
    }

    fn line(&mut self, start: Uuid, end: Uuid) -> Uuid {
        self.run(json!({"action":"line","start":start,"end":end}))
    }

    fn block(&mut self, at: [f64; 2], width: Value) -> Block {
        self.run(json!({"action":"rectangle","anchor":"corner","xy_mm":at,
            "width_mm":width,"height_mm":20}));
        Block {
            corners: uuids(&self.bench.report["corners"]),
            lines: uuids(&self.bench.report["lines"]),
        }
    }

    /// The center, the corners and the polygon itself.
    fn polygon(&mut self, x: f64, y: f64) -> (Uuid, Vec<Uuid>, Uuid) {
        let polygon = self.run(json!({"action":"regular_polygon","x_mm":x,"y_mm":y,
            "radius_mm":6,"sides":5,"fit":"inscribed"}));
        let report = &self.bench.report;
        (uuid(&report["center"]), uuids(&report["corners"]), polygon)
    }

    fn driven(&mut self, a: Uuid, b: Uuid) -> Uuid {
        let driven = self.run(json!({"action":"driven_dimension","measure":{
            "kind":"distance","a":a,"b":b,"axis":"aligned"}}));
        self.run(json!({"action":"place_dimension","constraint":driven,
            "along_mm":1,"across_mm":2}));
        driven
    }

    fn read(&self) -> Sketch {
        let view = self.bench.view();
        let data = view.open_document(self.document).unwrap().primary();
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        let mut steps = part.persistent.steps().iter();
        let step = steps.find(|step| step.id == self.sketch).unwrap();
        let ModelingOperation::Sketch(sketch) = &step.operation else {
            panic!("it stays a sketch");
        };
        sketch.clone()
    }

    /// Writes what only a window of the app does.
    fn write(&mut self, change: SketchChange) {
        let view = self.bench.view();
        let data = view.open_document(self.document).unwrap().primary();
        self.bench.write::<ModelingModule>(
            data,
            Tx::Edit {
                step_id: self.sketch,
                change: ModelingChange::Sketch(change),
            },
        );
    }

    /// A polygon around a copy that `pattern` makes of `source`.
    fn polygon_on_copy(&mut self, pattern: Uuid, source: Uuid, index: u32) -> Uuid {
        let (_, _, polygon) = self.polygon(600., 600.);
        let sketch = self.read();
        let copies = sketch.pattern(pattern).unwrap();
        let shape = SketchPolygon {
            center: copies.copy_id(pattern, source, index),
            ..*sketch.polygon(polygon).unwrap()
        };
        assert!(sketch.point_position(shape.center).is_some());
        self.write(SketchChange::SetPolygon {
            id: polygon,
            polygon: shape,
        });
        polygon
    }
}

/// A name and the commands that run on a drawing of that name.
type Commands = (&'static str, fn(&mut Drawing<'_>));

/// Each of them in a project of its own, as every command replays all that came before it.
pub fn run(bench: &mut Bench) {
    let drawings: [Commands; 8] = [
        ("Corners", corners),
        ("Moves", moves),
        ("Moved sources", moved_sources),
        ("Copies", copies),
        ("Patterns", patterns),
        ("Shorter row", shorter_row),
        ("Texts", texts),
        ("Deletes", deletes),
    ];
    for (name, draw) in drawings {
        let document = part::next(bench);
        draw(&mut Drawing::new(bench, document, name));
    }
    let document = part::next(bench);
    projections(bench, document);
}

/// The edges around a face and single edges of a block, as references of a sketch above it.
fn projections(bench: &mut Bench, document: DocumentId) {
    let create = |name: &str, offset: f64| json!({"action":"create","name":name,"plane":"xy","offset_mm":offset});
    let base = bench.run("sketch_edit", document, create("Base", 0.));
    bench.run(
        "sketch_edit",
        document,
        json!({"action":"rectangle","sketch":base,"anchor":"corner","xy_mm":[2000,0],
            "width_mm":30,"height_mm":20}),
    );
    bench.run(
        "part_edit",
        document,
        json!({"action":"extrude","name":"Block","sketch":base,"mode":"new_body","depth_mm":10}),
    );
    // Those standing on the plane have no projection there. The blocks of the other commands lie elsewhere.
    let flat = |bench: &mut Bench, kind, sides: usize| {
        let picks = bench.picks(document, &[], kind);
        let view = bench.view();
        let data = view.open_document(document).unwrap().primary();
        let source = Source::Definition(data);
        let shown = Inspection::open(&view, &bench.cache, document, source).unwrap();
        let level = |pick: &Selection| {
            let at = shown.geometry(&bench.keys[&pick.id]).unwrap();
            at.centroid[0] > 1900. && [0., 10.].contains(&((at.centroid[2] * 1e6).round() / 1e6))
        };
        let picks: Vec<_> = picks.into_iter().filter(level).collect();
        assert_eq!(picks.len(), sides);
        picks
    };
    for (kind, sides, curves) in [(SubshapeKind::Face, 2, 8), (SubshapeKind::Edge, 8, 8)] {
        let mut d = Drawing::new(bench, document, "Above");
        let picks = flat(d.bench, kind, sides);
        let first = d.run(json!({"action":"project","picks":picks}));
        assert_eq!(d.bench.report["curve_count"], curves);
        let all = uuids(&d.bench.report["curves"]);
        assert_eq!(all[0], first);
        d.run(json!({"action":"delete","geometry":all[..2]}));
    }
}

fn corners(d: &mut Drawing<'_>) {
    let block = d.block([0., 0.], json!(40));
    let c = &block.corners;
    let fillet = d.run(json!({"action":"corner","corners":[c[0],c[1]],
        "shape":{"kind":"fillet","radius_mm":3}}));
    d.run(json!({"action":"edit_corner","fillet":fillet,
        "shape":{"kind":"fillet","radius_mm":4}}));
    // Something stands on an end the first corner made, and a dimension measures from it.
    let stored = d.read().fillet(fillet).unwrap().clone();
    let end = stored.corners[0].sides[0].end;
    let free = d.points(&[[-20., -10.]]);
    d.run(json!({"action":"constrain","relation":{
        "kind":"horizontal_points","a":free[0],"b":end}}));
    d.run(json!({"action":"constrain","relation":{
        "kind":"distance","a":free[0],"b":end,"axis":"aligned","distance_mm":30}}));
    d.driven(end, c[2]);
    // The first corner holds the size of all, so the next one takes it over.
    d.run(json!({"action":"edit_corner","fillet":fillet,"corners":[c[1],c[2]]}));
    d.run(
        json!({"action":"edit_corner","fillet":fillet,"corners":[c[2],c[3],c[0]],
        "shape":{"kind":"fillet","radius_mm":2}}),
    );
    d.run(json!({"action":"release_corner","fillet":fillet}));

    let block = d.block([100., 0.], json!(40));
    let c = &block.corners;
    d.run(json!({"action":"construction","entity":block.lines[0],"construction":true}));
    d.run(json!({"action":"construction","entity":block.lines[1],"construction":true}));
    let chamfer = d.run(json!({"action":"corner","corners":c,
        "shape":{"kind":"chamfer","distance_mm":2}}));
    for shape in [
        json!({"kind":"chamfer_distances","first_mm":2,"second_mm":4}),
        json!({"kind":"chamfer_distances","first_mm":2,"second_mm":4,"flip":true}),
        json!({"kind":"chamfer_angle","distance_mm":3,"angle_deg":40}),
        json!({"kind":"chamfer","distance_mm":3}),
    ] {
        d.run(json!({"action":"edit_corner","fillet":chamfer,"shape":shape}));
    }
    d.run(
        json!({"action":"edit_corner","fillet":chamfer,"corners":[c[3]],
        "shape":{"kind":"chamfer_angle","distance_mm":3,"angle_deg":40}}),
    );

    // Joined by a Coincident instead of a shared point, and an arc as a side.
    let p = d.points(&[
        [200., 0.],
        [220., 0.],
        [220., 0.],
        [220., 20.],
        [230., 20.],
        [230., 30.],
    ]);
    d.line(p[0], p[1]);
    d.line(p[2], p[3]);
    d.run(json!({"action":"arc","center":p[4],"start":p[5],"end":p[3]}));
    d.run(json!({"action":"constrain","relation":{"kind":"coincident","a":p[1],"b":p[2]}}));
    let joined = d.run(json!({"action":"corner","corners":[p[2]],
        "shape":{"kind":"chamfer","distance_mm":2}}));
    let round = d.points(&[[300., 0.], [320., 0.], [300., 20.], [280., 0.]]);
    d.run(json!({"action":"arc","center":round[0],"start":round[1],"end":round[2]}));
    d.line(round[2], round[3]);
    d.run(json!({"action":"corner","corners":[round[2]],
        "shape":{"kind":"fillet","radius_mm":2}}));
    d.run(json!({"action":"delete","geometry":[joined]}));
}

fn moves(d: &mut Drawing<'_>) {
    let block = d.block([0., 0.], json!(40));
    let c = &block.corners;
    d.run(json!({"action":"corner","corners":[c[0],c[1]],
        "shape":{"kind":"fillet","radius_mm":3}}));
    d.driven(c[2], c[3]);
    let lines = &block.lines;
    d.run(json!({"action":"transform","geometry":lines,"move_mm":[5,6],"angle_deg":20}));
    d.run(json!({"action":"transform","geometry":lines,"scale":1.5,"about":c[2]}));
    // One side alone breaks what holds the others to it.
    let sharp = d.block([0., 200.], json!(40));
    d.run(
        json!({"action":"transform","geometry":[sharp.lines[2]],"move_mm":[0,3],
        "angle_deg":10}),
    );

    // A line that leaves the corner of a polygon behind, with what held it there.
    let (_, corners, polygon) = d.polygon(100., 0.);
    let p = d.points(&[[130., 0.], [130., 20.]]);
    let line = d.line(corners[0], p[0]);
    d.line(p[0], p[1]);
    d.run(json!({"action":"constrain","relation":{
        "kind":"distance","a":corners[0],"b":p[0],"axis":"aligned","distance_mm":24}}));
    d.run(json!({"action":"transform","geometry":[line],"move_mm":[3,4]}));
    d.run(json!({"action":"transform","geometry":[polygon],"move_mm":[3,4],"scale":2}));

    // Everything a scale changes beside the places.
    let p = d.points(&[[200., 0.], [210., 10.], [220., 0.], [240., 0.], [260., 0.]]);
    let spline = d.run(json!({"action":"spline","through":p[..3]}));
    let circle = d.run(json!({"action":"circle","center":p[3],"radius_mm":5}));
    let size = d.run(json!({"action":"constrain","relation":{
        "kind":"radius","entity":circle,"radius_mm":5}}));
    d.run(json!({"action":"place_dimension","constraint":size,"along_mm":1,"across_mm":2}));
    let carrier = d.line(p[3], p[4]);
    let text = d.run(json!({"action":"text","curve":carrier,"content":"Ab","height_mm":4}));
    d.run(json!({"action":"transform","geometry":[spline,circle,text],"scale":2}));
    let free = d.run(json!({"action":"circle","center":p[4],"radius_mm":5}));
    d.run(json!({"action":"resize","entity":free,"radius_mm":3}));
}

/// Moving the source of a pattern off a point that stays.
fn moved_sources(d: &mut Drawing<'_>) {
    let (_, corners, _) = d.polygon(0., 0.);
    let p = d.points(&[[40., 0.], [60., -50.], [60., 50.], [90., 60.]]);
    let source = d.line(corners[0], p[0]);
    let axis = d.line(p[1], p[2]);
    let mirror = d.run(json!({"action":"pattern","curves":[source],
        "layout":{"kind":"mirror","line":axis}}));
    let copy = |d: &Drawing<'_>, point| {
        let sketch = d.read();
        sketch.pattern(mirror).unwrap().copy_id(mirror, point, 1)
    };
    // A line stands on the copy of the point the source leaves, and goes over to the new one.
    let far = copy(d, corners[0]);
    let held = d.line(far, p[3]);
    d.run(json!({"action":"transform","geometry":[source],"move_mm":[2,3]}));
    let ends = d.read().entity(held).expect("it stays").points();
    assert!(!ends.contains(&far), "it went over");
}

fn copies(d: &mut Drawing<'_>) {
    let block = d.block([0., 0.], json!("20 mm + 20 mm"));
    let c = &block.corners;
    d.run(json!({"action":"corner","corners":[c[0],c[1]],
        "shape":{"kind":"fillet","radius_mm":3}}));
    d.driven(c[2], c[3]);
    d.run(json!({"action":"construction","entity":block.lines[3],"construction":true}));
    let (_, _, polygon) = d.polygon(100., 0.);
    let circle = {
        use modeling_module::operation::sketch_polygon::{polygon_part, PolygonPart};
        polygon_part(polygon, PolygonPart::Circle)
    };
    assert!(d.read().construction.contains(&circle), "drawn dashed");
    let p = d.points(&[[200., 0.], [210., 10.], [220., 0.], [240., 0.], [260., 0.]]);
    let spline = d.run(json!({"action":"spline","through":p[..3]}));
    let carrier = d.line(p[3], p[4]);
    let text = d.run(json!({"action":"text","curve":carrier,"content":"Ab","height_mm":4}));
    let mut geometry = block.lines;
    geometry.extend([polygon, spline, text, p[0]]);
    d.run(json!({"action":"transform","geometry":geometry,"move_mm":[0,100],"copy":true}));
    d.run(
        json!({"action":"transform","geometry":geometry,"move_mm":[0,300],
        "angle_deg":30,"scale":2,"copy":true}),
    );
}

fn patterns(d: &mut Drawing<'_>) {
    let block = d.block([0., 0.], json!(40));
    d.run(json!({"action":"pattern","curves":block.lines,
        "layout":{"kind":"offset","distance_mm":2}}));
    let p = d.points(&[
        [100., 0.],
        [110., 0.],
        [100., -50.],
        [100., 50.],
        [200., 0.],
        [200., 50.],
        [220., 0.],
    ]);
    let source = d.line(p[0], p[1]);
    let axis = d.line(p[2], p[3]);
    let other = d.line(p[4], p[5]);
    let mirror = d.run(json!({"action":"pattern","curves":[source],
        "layout":{"kind":"mirror","line":axis}}));
    d.run(json!({"action":"edit_pattern","pattern":mirror,
        "layout":{"kind":"mirror","line":other}}));
    let circle = d.run(json!({"action":"circle","center":p[6],"radius_mm":2}));
    let round = d.run(json!({"action":"pattern","curves":[circle],
        "layout":{"kind":"circular","center":p[4],"count":4,"angle_deg":360}}));
    let row = d.run(json!({"action":"pattern","curves":[other],
        "layout":{"kind":"linear","line":source,"count":3,"spacing_mm":30}}));
    // A copy less takes the polygon around it along.
    let lost = d.polygon_on_copy(row, p[4], 2);
    d.run(json!({"action":"edit_pattern","pattern":row,
        "layout":{"kind":"linear","line":source,"count":2,"spacing_mm":30}}));
    assert!(d.read().polygon(lost).is_none());
    d.run(json!({"action":"resize","entity":circle,"radius_mm":3}));
    let lost = d.polygon_on_copy(round, p[6], 1);
    d.run(json!({"action":"delete","geometry":[round]}));
    assert!(d.read().polygon(lost).is_none());
}

fn texts(d: &mut Drawing<'_>) {
    let p = d.points(&[[0., 0.], [100., 0.]]);
    let line = d.line(p[0], p[1]);
    d.run(json!({"action":"construction","entity":line,"construction":true}));
    let text = d.run(json!({"action":"text","curve":line,"content":"Part","height_mm":8}));
    d.run(json!({"action":"edit_text","text":text,"content":"Other"}));
    d.run(
        json!({"action":"edit_text","text":text,"content":"All","height_mm":6,
        "font":"serif","align":"center","stands":"under","turned":true}),
    );
    d.run(json!({"action":"delete","geometry":[text]}));
    assert!(d.read().entity(line).is_none(), "the bare line goes along");
}

fn deletes(d: &mut Drawing<'_>) {
    let block = d.block([0., 0.], json!(40));
    let c = &block.corners;
    let fillet = d.run(json!({"action":"corner","corners":[c[0],c[1]],
        "shape":{"kind":"fillet","radius_mm":3}}));
    let arc = d.read().fillet(fillet).unwrap().corners[0].curve;
    d.run(json!({"action":"delete","geometry":[arc]}));
    assert!(d.read().fillet(fillet).is_none());
    d.run(json!({"action":"corner","corners":[c[0]],
        "shape":{"kind":"chamfer","distance_mm":3}}));
    d.run(json!({"action":"delete","geometry":[block.lines[0]]}));
    d.run(json!({"action":"delete","geometry":[c[2]]}));

    let (center, _, polygon) = d.polygon(100., 0.);
    d.run(json!({"action":"delete","geometry":[polygon]}));
    assert!(d.read().polygon(polygon).is_none(), "with {center}");
    let p = d.points(&[[200., 0.], [210., 10.], [220., 0.], [230., 0.]]);
    let spline = d.run(json!({"action":"spline","through":p}));
    d.run(json!({"action":"delete","geometry":[p[1]]}));
    assert!(d.read().entity(spline).is_some(), "it goes on without it");
    d.run(json!({"action":"delete","geometry":[p[0],p[2]]}));
    assert!(d.read().entity(spline).is_none());
}

fn shorter_row(d: &mut Drawing<'_>) {
    let p = d.points(&[[0., 0.], [10., 0.], [110., 20.], [90., 5.]]);
    let line = d.line(p[0], p[1]);
    let direction = modeling_module::operation::sketch::X_AXIS;
    let layout = |count| json!({"kind":"linear","line":direction,"count":count,"spacing_mm":50});
    let row = d.run(json!({"action":"pattern","curves":[line],"layout":layout(3)}));
    let end = d.read().pattern(row).unwrap().copy_id(row, p[1], 2);
    let axis = Uuid::new_v4();
    d.write(SketchChange::AddEntity {
        id: axis,
        entity: SketchEntity::Line {
            start: end,
            end: p[2],
        },
    });
    let circle = d.run(json!({"action":"circle","center":p[3],"radius_mm":2}));
    let mirror = d.run(json!({"action":"pattern","curves":[circle],
        "layout":{"kind":"mirror","line":axis}}));
    d.run(json!({"action":"edit_pattern","pattern":row,"layout":layout(2)}));
    assert_eq!(
        d.bench.report["removed"]["patterns"]["ids"],
        json!([mirror])
    );
    assert!(d.read().pattern(mirror).is_none());
}
