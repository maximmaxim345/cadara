//! Peers of one project with a real part, for the merge tests: each writes, receives and
//! reports what its branch shows.

#![allow(dead_code, reason = "each test file uses its own part of the peers")]

use modeling_module::expression::Parameter;
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint, ORIGIN,
};
use modeling_module::operation::sketch_fillet::{fillet_changes, CornerSize};
use modeling_module::operation::sketch_polygon::{
    polygon_part, PolygonFit, PolygonPart, SketchPolygon,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::topo::name::{
    Fingerprint, GeometryKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use modeling_module::ModelingModule;
use project::{
    BranchId, ChangeBuilder, DataId, DocumentId, LogKey, LostEdit, ModuleRegistry, Path, Project,
    ReviewItem, UserId, ViewReport,
};
use serde_json::Value;
use uuid::Uuid;

pub const SKETCH: Uuid = Uuid::from_u128(1);
pub const EXTRUDE: Uuid = Uuid::from_u128(2);
pub const FILLET: Uuid = Uuid::from_u128(3);
/// The projected vertex of the sketch.
pub const PROJECTED: Uuid = Uuid::from_u128(120);

pub fn point(i: u128) -> Uuid {
    Uuid::from_u128(100 + i)
}

pub fn line(i: u128) -> Uuid {
    Uuid::from_u128(110 + i)
}

pub fn user(n: u128) -> UserId {
    UserId::from_uuid(Uuid::from_u128(
        0x05e7_0000_0000_4000_8000_0000_0000_00a0 + n,
    ))
}

pub const POLYGON: Uuid = Uuid::from_u128(201);
/// The fillet of the sketch.
pub const CORNER: Uuid = Uuid::from_u128(202);

/// A vertex of a step before the sketch, which the sketch projects.
pub fn vertex() -> std::sync::Arc<TopoRef> {
    std::sync::Arc::new(TopoRef {
        name: TopoName {
            step: Uuid::from_u128(90),
            kind: SubshapeKind::Vertex,
            tag: NameTag::VertexOf { index: 0 },
            parents: vec![],
        },
        selector: RefSelector::Single,
        fingerprint: Fingerprint {
            centroid: [0.0; 3],
            size: 0.0,
            geometry: GeometryKey::Point,
        },
        adjacency: vec![],
    })
}

/// A 40 by 25 mm rectangle on XY with a projected vertex.
pub fn rectangle() -> ModelingOperation {
    let mut sketch = plain_rectangle();
    let ModelingOperation::Sketch(s) = &mut sketch else {
        unreachable!("a rectangle is a sketch");
    };
    s.entities.push((
        PROJECTED,
        SketchEntity::Projected {
            reference: vertex(),
        },
    ));
    sketch
}

/// A 40 by 25 mm rectangle on XY.
pub fn plain_rectangle() -> ModelingOperation {
    let corners = [(0.0, 0.0), (40.0, 0.0), (40.0, 25.0), (0.0, 25.0)];
    let entities: Vec<(Uuid, SketchEntity)> = (0..4u128)
        .map(|i| {
            (
                line(i),
                SketchEntity::Line {
                    start: point(i),
                    end: point((i + 1) % 4),
                },
            )
        })
        .collect();
    ModelingOperation::Sketch(Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..4u128)
            .map(|i| {
                let (x, y) = corners[i as usize];
                (
                    point(i),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities,
        ..Sketch::default()
    })
}

pub fn create(id: Uuid, name: &str, operation: ModelingOperation) -> ModelingTransaction {
    ModelingTransaction::Create(Create {
        id,
        before: None,
        name: name.to_string(),
        operation,
        part_number: None,
        folder: None,
        joins_touching: false,
    })
}

pub fn depth(value: f64) -> ModelingTransaction {
    ModelingTransaction::Edit {
        step_id: EXTRUDE,
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
            depth: value,
        })),
    }
}

pub fn sketch_edit(change: SketchChange) -> ModelingTransaction {
    ModelingTransaction::Edit {
        step_id: SKETCH,
        change: ModelingChange::Sketch(change),
    }
}

/// A peer of one project.
pub struct Peer {
    pub project: Project,
    pub part: DataId,
    /// Raises the clock with edits only this peer makes.
    bumps: u32,
}

/// Alex's project with the part `/Bracket`: the rectangle, an extrude of 10 mm, a fillet of
/// the whole body and the parameter `w`.
pub fn bracket(reg: &ModuleRegistry) -> Peer {
    bracket_of(reg, rectangle())
}

/// Alex's `/Bracket` drawn on `sketch`.
pub fn bracket_of(reg: &ModuleRegistry, sketch: ModelingOperation) -> Peer {
    let mut project = Project::new();
    project.set_user(user(1), Some("Alex".into()));
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let part = view
        .create_document::<ModelingModule>(&mut cb, "/Bracket".try_into().unwrap())
        .primary;
    project.apply_changes(cb, reg).unwrap();
    let mut alex = Peer {
        project,
        part,
        bumps: 0,
    };
    alex.commit(reg, create(SKETCH, "Sketch 1", sketch));
    alex.commit(
        reg,
        create(
            EXTRUDE,
            "Extrude 1",
            ModelingOperation::Extrude(Extrude {
                sketch_id: SKETCH,
                extent: ExtrudeExtent::Blind { depth: 10.0 },
                picked_mode: Some(ExtrudeMode::Add),
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                owns_faces: false,
                taper: 0.0,
            }),
        ),
    );
    alex.commit(
        reg,
        create(
            FILLET,
            "Fillet 2",
            ModelingOperation::Fillet(Fillet {
                radius: 1.0,
                target: FilletTarget::WholeBody,
                more_sets: vec![],
                end: None,
            }),
        ),
    );
    alex.commit(
        reg,
        ModelingTransaction::SetParameter(Parameter::new("w", "10")),
    );
    alex
}

impl Peer {
    /// Another peer of the same project, writing as user `n`.
    pub fn fork(&self, n: u128) -> Self {
        let mut project = self.project.fork_replica(user(n));
        project.start_session();
        Self {
            project,
            part: self.part,
            bumps: 0,
        }
    }

    /// Writes `args` to the part in its own undo scope, as the app does, returning the key of
    /// the entry.
    pub fn commit(&mut self, reg: &ModuleRegistry, args: ModelingTransaction) -> LogKey {
        let view = self.project.create_view(reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let data = view.open_data_by_id::<ModelingModule>(self.part).unwrap();
        for args in data.persistent.settled(vec![args]) {
            data.apply_persistent(args, &mut cb);
        }
        self.project.apply_changes_in(cb, self.part, reg).unwrap();
        self.last()
    }

    /// A peer showing the part `part` of `project`.
    pub const fn open(project: Project, part: DataId) -> Self {
        Self {
            project,
            part,
            bumps: 0,
        }
    }

    /// What this peer holds, to deliver to another while this one goes on.
    pub fn snapshot(&self) -> Self {
        Self {
            project: self.project.fork_replica(user(99)),
            part: self.part,
            bumps: 0,
        }
    }

    pub fn last(&self) -> LogKey {
        self.project.log().last().unwrap().key()
    }

    pub fn clock(&self) -> u64 {
        self.project
            .log()
            .iter()
            .map(|e| e.key().lamport)
            .max()
            .unwrap_or(0)
    }

    /// Raises this peer's clock with entries nobody else writes, until its next entry has a
    /// higher key than the next entry of `other`.
    pub fn get_ahead_of(&mut self, other: &Self, reg: &ModuleRegistry) {
        self.reach(other.clock() + 1, reg);
    }

    /// Raises this peer's clock to `clock` with entries nobody else writes.
    pub fn reach(&mut self, clock: u64, reg: &ModuleRegistry) {
        while self.clock() < clock {
            self.bumps += 1;
            let name = format!("pad_{}", self.bumps);
            self.commit(
                reg,
                ModelingTransaction::SetParameter(Parameter::new(name, "1")),
            );
        }
    }

    pub fn receive(&mut self, from: &Self, reg: &ModuleRegistry) {
        let delivery = self.project.receive(from.project.log(), reg);
        assert_eq!(delivery.refused, 0);
    }

    pub fn data(&self, reg: &ModuleRegistry) -> PersistentData {
        let view = self.project.create_view(reg).unwrap();
        view.open_data_by_id::<ModelingModule>(self.part)
            .unwrap()
            .persistent
            .clone()
    }

    pub fn sketch(&self, reg: &ModuleRegistry) -> Sketch {
        sketch_of(&self.data(reg)).unwrap().clone()
    }

    pub fn items(&self, reg: &ModuleRegistry) -> Vec<ReviewItem> {
        self.project.review_items(reg, BranchId::main()).unwrap()
    }

    /// The lost edits, which a search for all that is gone after every change finds alike.
    pub fn lost(&self, reg: &ModuleRegistry) -> Vec<LostEdit> {
        let lost = self.project.lost_edits(reg, BranchId::main()).unwrap();
        let in_full = self.project.lost_edits_in_full(reg, BranchId::main());
        assert_eq!(lost, in_full.unwrap());
        lost
    }

    pub fn reports(&self, reg: &ModuleRegistry) -> Vec<ViewReport> {
        self.project.create_view(reg).unwrap().reports().to_vec()
    }

    pub fn path_of(&self, reg: &ModuleRegistry, document: DocumentId) -> Option<Path> {
        let view = self.project.create_view(reg).unwrap();
        view.open_document(document)?.path().cloned()
    }
}

/// Every peer receives what every other holds.
pub fn sync(peers: &mut [&mut Peer], reg: &ModuleRegistry) {
    for _ in 0..2 {
        for i in 0..peers.len() {
            for j in 0..peers.len() {
                if i != j {
                    let from = peers[j].snapshot();
                    peers[i].receive(&from, reg);
                }
            }
        }
    }
}

/// Both peers show the same part, review items, repairs and reports.
pub fn assert_alike(a: &Peer, b: &Peer, reg: &ModuleRegistry) {
    assert_eq!(a.data(reg), b.data(reg));
    assert_eq!(a.items(reg), b.items(reg));
    assert_eq!(a.lost(reg), b.lost(reg));
    assert_eq!(a.reports(reg), b.reports(reg));
}

pub fn extent_of(peer: &Peer, reg: &ModuleRegistry) -> ExtrudeExtent {
    let data = peer.data(reg);
    let step = data.steps().iter().find(|s| s.id == EXTRUDE).unwrap();
    let ModelingOperation::Extrude(extrude) = &step.operation else {
        panic!("an extrude");
    };
    extrude.extent.clone()
}

/// The extrude depth the part shows.
pub fn depth_of(peer: &Peer, reg: &ModuleRegistry) -> f64 {
    let data = peer.data(reg);
    let step = data.steps().iter().find(|s| s.id == EXTRUDE).unwrap();
    let ModelingOperation::Extrude(extrude) = &step.operation else {
        panic!("the second step is the extrude");
    };
    let ExtrudeExtent::Blind { depth } = extrude.extent else {
        panic!("the extrude is blind");
    };
    depth
}

/// The sketch the extrude is made from.
pub fn sketch_of(data: &PersistentData) -> Option<&Sketch> {
    let step = data.steps().iter().find(|s| s.id == SKETCH)?;
    match &step.operation {
        ModelingOperation::Sketch(sketch) => Some(sketch),
        _ => None,
    }
}

/// The depth of the extrude the build of `data` reads, or why its expression does not evaluate.
pub fn resolved_depth(data: &PersistentData) -> Result<f64, String> {
    let step = data.steps().iter().find(|s| s.id == EXTRUDE);
    let step = step.ok_or("The extrude is gone")?;
    let step = data.resolve(step, &[]).map_err(|e| format!("{e:?}"))?;
    match step.operation {
        ModelingOperation::Extrude(extrude) => match extrude.extent {
            ExtrudeExtent::Blind { depth } => Ok(depth),
            extent => Err(format!("{extent:?}")),
        },
        operation => Err(format!("{operation:?}")),
    }
}

/// Draws the polygon [`POLYGON`] or gives it another number of sides.
pub const fn polygon(sides: u32) -> SketchChange {
    SketchChange::SetPolygon {
        id: POLYGON,
        polygon: SketchPolygon {
            center: ORIGIN,
            sides,
            fit: PolygonFit::Inscribed,
        },
    }
}

/// Draws a hexagon away from the rectangle.
pub fn hexagon() -> Vec<SketchChange> {
    vec![
        SketchChange::AddPoint {
            id: polygon_part(POLYGON, PolygonPart::Corner(0)),
            point: SketchPoint {
                pos: Point2D::new(90.0, 0.0),
                fixed: false,
            },
        },
        polygon(6),
    ]
}

/// Makes the fillet [`CORNER`] at the corner `at` of `sketch` or gives it another size.
pub fn corner_of(sketch: &Sketch, at: Uuid, size: CornerSize) -> Vec<SketchChange> {
    let corner = sketch.without_fillet(CORNER).corner_at(at);
    fillet_changes(sketch, CORNER, &[corner.unwrap()], size).unwrap()
}

/// Two peers of `base`, the second with the higher keys, in both roles.
pub fn both_orders(base: &Peer, reg: &ModuleRegistry, mut case: impl FnMut(Peer, Peer)) {
    for alex_higher in [false, true] {
        let mut alex = base.fork(1);
        let mut robin = base.fork(2);
        if alex_higher {
            alex.get_ahead_of(&robin, reg);
        } else {
            robin.get_ahead_of(&alex, reg);
        }
        case(alex, robin);
    }
}

/// Writes several transactions to the part as one entry.
pub fn commit_all(
    peer: &mut Peer,
    reg: &ModuleRegistry,
    all: impl IntoIterator<Item = ModelingTransaction>,
) -> LogKey {
    let view = peer.project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let data = view.open_data_by_id::<ModelingModule>(peer.part).unwrap();
    for args in data.persistent.settled(all.into_iter().collect()) {
        data.apply_persistent(args, &mut cb);
    }
    peer.project.apply_changes_in(cb, peer.part, reg).unwrap();
    peer.last()
}

/// The changes somebody makes to a sketch they see.
pub type Draws<'a> = &'a dyn Fn(&Sketch) -> Vec<SketchChange>;

/// Merges `edit` of the object that `make` adds to the sketch with what `alex` does to it apart,
/// both ways, returning what the sketch shows with the edits that are lost.
pub fn sketch_both_ways(
    make: impl Fn(&Sketch) -> Vec<SketchChange>,
    alex_does: impl Fn(&Sketch) -> Vec<SketchChange>,
    edit: impl Fn(&Sketch) -> Vec<SketchChange>,
) -> [(Sketch, Vec<Value>); 2] {
    let reg = modules::registry();
    let mut base = bracket_of(&reg, plain_rectangle());
    let made = make(&base.sketch(&reg));
    commit_all(&mut base, &reg, made.into_iter().map(sketch_edit));
    let mut shown = Vec::new();
    both_orders(&base, &reg, |mut alex, mut robin| {
        for (peer, does) in [(&mut alex, &alex_does as Draws), (&mut robin, &edit)] {
            let changes = does(&peer.sketch(&reg));
            commit_all(peer, &reg, changes.into_iter().map(sketch_edit));
        }
        sync(&mut [&mut alex, &mut robin], &reg);
        assert_alike(&alex, &robin, &reg);
        let mut sketch = alex.sketch(&reg);
        sketch.points.sort_by_key(|(id, _)| *id);
        sketch.entities.sort_by_key(|(id, _)| *id);
        sketch.constraints.sort_by_key(|(id, _)| *id);
        let lost = alex.lost(&reg).into_iter().map(|lost| lost.object);
        shown.push((sketch, lost.collect()));
    });
    shown.try_into().expect("both orders ran")
}

pub fn take_control(sketch: &Sketch) -> Vec<SketchChange> {
    let mut ids = (300..).map(Uuid::from_u128);
    sketch.take_control_changes(POLYGON, || ids.next().unwrap())
}

/// Creates a part at `path` on `peer`, returning the document and the key of the entry.
pub fn new_part(peer: &mut Peer, reg: &ModuleRegistry, path: &str) -> (DocumentId, LogKey) {
    let view = peer.project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let document = view
        .create_document::<ModelingModule>(&mut cb, path.try_into().unwrap())
        .id;
    peer.project.apply_changes(cb, reg).unwrap();
    (document, peer.last())
}
