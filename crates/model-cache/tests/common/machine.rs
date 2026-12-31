//! An assembly with something of each kind that moves or can be shown apart.
use super::{instance, Fixture};
use assembly_module::assembly::{AssemblyTransaction as Tx, InlinePart, InstanceChange};
use assembly_module::explosion::{Along, ExplodeStep, Explosion};
use assembly_module::joint::{Joint, JointKind, Snap};
use assembly_module::motion_link::{LinkedMotion, LinkedValue, MotionLink};
use assembly_module::number::Number;
use modeling_module::operation::gear::Gear;
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::operation::ModelingOperation;
use modeling_module::snap::SnapGeometry;
use modeling_module::ModelingModule;
use occara::shape::{Face, Shape};
use project::{DataId, DocumentId};
use uuid::Uuid;

/// A grounded plate.
pub const PLATE: Uuid = Uuid::from_u128(10);
/// Gears with 20 and 40 teeth, each turning on the plate, a tooth on a tooth.
pub const GEARS: [Uuid; 2] = [Uuid::from_u128(11), Uuid::from_u128(12)];
/// The joints of [`GEARS`], linked one to one by [`LINK`].
pub const TURNS: [Uuid; 2] = [Uuid::from_u128(31), Uuid::from_u128(32)];
pub const LINK: Uuid = Uuid::from_u128(60);
/// A free placement of a door, an assembly whose joint [`HINGE`] stands at 30 degrees.
pub const DOOR: Uuid = Uuid::from_u128(13);
pub const HINGE: Uuid = Uuid::from_u128(3);
/// A cube the joint [`SEAT`] holds by an edge of its own.
pub const BLOCK: Uuid = Uuid::from_u128(14);
pub const SEAT: Uuid = Uuid::from_u128(33);
/// A placement of the part modeled in the assembly, called `Leg`.
pub const LEG: Uuid = Uuid::from_u128(15);
/// An exploded view moving [`BLOCK`] and then [`LEG`].
pub const APART: Uuid = Uuid::from_u128(50);
pub const STEPS: [Uuid; 2] = [Uuid::from_u128(51), Uuid::from_u128(52)];

pub struct Machine {
    pub document: DocumentId,
    pub data: DataId,
    /// The assembly [`DOOR`] places.
    pub door: DataId,
    /// The part [`LEG`] places.
    pub leg: DataId,
}

fn origin(part: Uuid) -> Option<Box<Snap>> {
    let origin = SnapGeometry::Origin { axis: WorldAxis::Z };
    Some(Box::new(Snap::new(part, origin, None)))
}

/// Turns the origin of `part` about an axis through `at` on `onto`.
pub fn turning(id: Uuid, part: Uuid, onto: Uuid, at: [f64; 3], angle_deg: f64) -> Tx {
    Tx::AddJoint(Joint {
        id,
        name: format!("Revolute {}", id.as_u128()),
        kind: JointKind::Revolute,
        first: origin(part),
        second: origin(onto),
        offset: at,
        angle_deg,
        flip: true,
        together: true,
        ..Joint::default()
    })
}

impl Fixture {
    pub fn gear(&mut self, teeth: u32) -> DataId {
        let (_, part) = self.document::<ModelingModule>();
        let gear = Gear {
            teeth,
            ..Gear::default()
        };
        self.step(part, 1, ModelingOperation::Gear(gear));
        part
    }

    /// Places `source` in `assembly` at `x`, held where it stands only where `grounded`.
    pub fn stand(&mut self, assembly: DataId, id: Uuid, source: DataId, x: f64, grounded: bool) {
        let mut placed = instance(id.as_u128(), source, x);
        placed.grounded = grounded;
        self.change(assembly, Tx::AddInstance(placed));
    }

    /// A door in a document of its own: a grounded cube and a second one on it, open by 30 degrees
    /// around the joint [`HINGE`].
    pub fn door(&mut self, part: DataId) -> DataId {
        let door = self.assembly();
        let [frame, leaf] = [1, 2].map(Uuid::from_u128);
        self.stand(door, frame, part, 0., true);
        self.stand(door, leaf, part, 5., false);
        self.change(door, turning(HINGE, leaf, frame, [0., 0., 1.], 30.));
        door
    }

    /// Holds the edge of `source`, the part `part` places, that runs through `middle` on `onto`.
    pub fn seated(
        &self,
        id: Uuid,
        (part, source): (Uuid, DataId),
        onto: Uuid,
        middle: [f64; 3],
    ) -> Tx {
        let view = self.view();
        let built = view.open_data_by_id::<ModelingModule>(source).unwrap();
        let built = built.persistent.build();
        let mut edges = built.shape.edges().map(|e| Shape::from_edge(&e));
        let edge = edges.find(|edge| {
            let at = edge.as_edge().unwrap().centroid().unwrap();
            let [x, y, z] = middle;
            (at.x() - x).hypot(at.y() - y).hypot(at.z() - z) < 1e-6
        });
        let edge = edge.unwrap();
        let named = |shape: &Shape| built.names.reference(shape, &built.shape).unwrap();
        let mut faces = built.shape.faces();
        let along = |face: &Face| face.edges().any(|e| Shape::from_edge(&e).is_same(&edge));
        let face = Shape::from_face(&faces.find(along).unwrap());
        let at = SnapGeometry::EdgeMidpoint(named(&edge));
        let first = Snap::new(part, at, Some(named(&face)));
        Tx::AddJoint(Joint {
            id,
            name: "Seat".into(),
            kind: JointKind::Rigid,
            first: Some(Box::new(first)),
            second: origin(onto),
            offset: [0., 0., 200.],
            together: true,
            ..Joint::default()
        })
    }

    pub fn machine(&mut self) -> Machine {
        let (_, cube) = self.part(0.);
        let gears = [20, 40].map(|teeth| self.gear(teeth));
        let door = self.door(cube);
        let (document, data) = self.document::<assembly_module::AssemblyModule>();
        self.stand(data, PLATE, cube, 0., true);
        // Their pitch circles have a radius of 20 and 40 mm.
        for (((id, joint), source), x) in GEARS.into_iter().zip(TURNS).zip(gears).zip([-20., 40.]) {
            self.stand(data, id, source, x, false);
            self.change(data, turning(joint, id, PLATE, [x, 0., 5.], 0.));
        }
        let side = |joint| {
            Some(LinkedValue {
                joint,
                number: Number::Angle,
                per: 1.,
                at: 0.,
            })
        };
        let link = MotionLink {
            id: LINK,
            name: "Drive".into(),
            motion: LinkedMotion {
                sides: TURNS.map(side),
                ..LinkedMotion::default()
            },
        };
        self.change(data, Tx::AddMotionLink(link));
        self.stand(data, DOOR, door, 200., false);
        self.stand(data, BLOCK, cube, 300., false);
        let seat = self.seated(SEAT, (BLOCK, cube), PLATE, [0.5, 0., 1.]);
        self.change(data, seat);
        let leg = self.inline_part(document);
        let name = "Leg".into();
        self.change(data, Tx::AddInlinePart(InlinePart { data: leg, name }));
        self.stand(data, LEG, leg, 400., false);
        let step = |(id, part): (Uuid, Uuid)| ExplodeStep {
            id,
            instances: [part].into(),
            along: Along::of_assembly([0., 0., 1.]),
            distance: 9.,
            evenly: false,
        };
        let steps = STEPS.into_iter().zip([BLOCK, LEG]).map(step);
        self.change(
            data,
            Tx::AddExplosion(Explosion {
                id: APART,
                name: "Apart".into(),
                steps: steps.collect(),
                trails: true,
            }),
        );
        Machine {
            document,
            data,
            door,
            leg,
        }
    }

    pub fn make_flexible(&mut self, assembly: DataId, id: Uuid) {
        let change = InstanceChange::SetFlexible(true);
        self.change(assembly, Tx::EditInstance { id, change });
    }
}
