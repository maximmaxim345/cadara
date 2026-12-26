//! The overlay layer draws from an `OverlayInput`: the view, planes and materials of the frame's scene,
//! and its own content made from the view state and the mesh picking tests. These tests build
//! it without a scene, a GPU or a window, and check what the layer makes of it.

mod common;

use std::sync::Arc;

use model_mesh::rich_mesh::{PickableEdge, PickableFace, RichMesh};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::topo::name::SubshapeKind;
use modeling_workspace::viewport::camera::Camera;
use modeling_workspace::viewport::overlays::{EdgeLook, Highlights, OverlayContent, OverlayInput};
use modeling_workspace::viewport::section::cut_outline;
use modeling_workspace::viewport::state::{ModelingViewportState, SelectedPick};
use module::DataSection;
use scene::{Clip, ClipPlane};
use uuid::Uuid;

const DEPTH: f64 = 10.0;

/// A 60 by 40 plate on XY, extruded by `DEPTH`.
fn plate() -> BuiltModel {
    let corners = [(0.0, 0.0), (60.0, 0.0), (60.0, 40.0), (0.0, 40.0)];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (corners.iter().enumerate())
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(1 + i as u128),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(11 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(1 + i),
                        end: Uuid::from_u128(1 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
        real_size: false,
        from_circles: vec![],
    };
    let mut pd = PersistentData::default();
    for (id, operation) in [
        (100, ModelingOperation::Sketch(sketch)),
        (
            200,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(100),
                extent: ExtrudeExtent::Blind { depth: DEPTH },
                picked_mode: Some(ExtrudeMode::Add),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        ),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: "step".into(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
}

fn on_top(point: glam::Vec3) -> bool {
    (f64::from(point.z) - DEPTH).abs() < 1e-4
}

fn top_face(mesh: &RichMesh) -> &PickableFace {
    mesh.faces
        .iter()
        .find(|face| {
            mesh.mesh.indices[face.start..face.start + face.count]
                .iter()
                .all(|&i| on_top(mesh.mesh.vertices[i as usize]))
        })
        .expect("the plate has a top face")
}

fn top_edge(mesh: &RichMesh) -> (usize, &PickableEdge) {
    mesh.edges
        .iter()
        .enumerate()
        .find(|(_, edge)| edge.polyline.iter().all(|&p| on_top(p)))
        .expect("the plate has edges around its top")
}

fn span(face: &PickableFace) -> std::ops::Range<u32> {
    face.start as u32..(face.start + face.count) as u32
}

fn selected(face: &PickableFace) -> SelectedPick {
    SelectedPick {
        thread: None,
        name: face.name.clone(),
        kind: SubshapeKind::Face,
        fingerprint: face.fingerprint,
        planar: true,
        adjacency: Vec::new(),
    }
}

fn content(mesh: &Arc<RichMesh>, state: ModelingViewportState) -> OverlayContent {
    OverlayContent {
        state,
        mesh: Arc::clone(mesh),
        before_draft: None,
        sketch: Default::default(),
        images: Default::default(),
        others: Default::default(),
    }
}

fn highlights(content: &OverlayContent, materials: &[Option<scene::Material>]) -> Highlights {
    Highlights::of(&OverlayInput {
        view: &Camera::default().view(),
        clip: &Clip::of([]),
        materials,
        content,
    })
}

/// The input is built here from a view, planes, materials and content alone, and taken apart field by
/// field, so a field added to it, such as a part of a surface renderer, fails to compile here.
#[test]
fn the_overlay_input_is_the_view_the_planes_the_materials_and_the_content() {
    let mesh = common::drawn(plate());
    let view = Camera::default().view();
    let clip = Clip::of([ClipPlane {
        normal: glam::Vec3::X,
        distance: 30.0,
    }]);
    let content = content(&mesh, ModelingViewportState::default());
    let OverlayInput {
        view: _,
        clip: cut,
        materials: _,
        content: drawn,
    } = OverlayInput {
        view: &view,
        clip: &clip,
        materials: &[],
        content: &content,
    };
    // The cut outline draws from the planes of the input and the mesh of the content.
    let outline = cut_outline(&drawn.mesh, cut);
    assert!(!outline.is_empty());
    assert!(outline.iter().flatten().all(|p| (p.x - 30.0).abs() < 1e-3));
}

#[test]
fn a_selected_face_tints_and_a_hovered_edge_outlines() {
    let mesh = common::drawn(plate());
    let face = top_face(&mesh);
    let (edge_index, edge) = top_edge(&mesh);
    let mut state = ModelingViewportState::default();
    state.view.selected = std::iter::once(selected(face)).collect();
    state.view.hovered = Some(edge.name.clone());
    let highlights = highlights(&content(&mesh, state), &[]);
    assert_eq!(highlights.selected_faces, vec![span(face)]);
    assert!(highlights.hovered_faces.is_empty());
    assert!(highlights.dimmed_faces.is_empty());
    assert_eq!(highlights.edges, vec![(edge_index, EdgeLook::Hovered)]);
}

#[test]
fn a_hovered_face_that_is_selected_keeps_the_selected_tint() {
    let mesh = common::drawn(plate());
    let face = top_face(&mesh);
    let mut state = ModelingViewportState::default();
    state.view.selected = std::iter::once(selected(face)).collect();
    state.view.hovered = Some(face.name.clone());
    let highlights = highlights(&content(&mesh, state), &[]);
    assert_eq!(highlights.selected_faces, vec![span(face)]);
    assert!(highlights.hovered_faces.is_empty());
}

#[test]
fn the_highlighted_step_tints_the_faces_it_made_except_selected_ones() {
    let mesh = common::drawn(plate());
    let face = top_face(&mesh);
    let mut state = ModelingViewportState::default();
    state.inbox.step_highlight = [Uuid::from_u128(200)].into();
    state.view.selected = std::iter::once(selected(face)).collect();
    let highlights = crate::highlights(&content(&mesh, state.clone()), &[]);
    let others: Vec<_> = (mesh.faces.iter())
        .filter(|f| f.name != face.name)
        .map(span)
        .collect();
    assert!(!others.is_empty());
    assert_eq!(highlights.hovered_faces, others);
    assert_eq!(highlights.selected_faces, vec![span(face)]);
    assert!(highlights.edges.is_empty(), "edges draw as usual");

    state.inbox.step_highlight = [Uuid::from_u128(100)].into();
    let highlights = crate::highlights(&content(&mesh, state), &[]);
    assert!(
        highlights.hovered_faces.is_empty(),
        "the sketch made no faces"
    );
}

/// A sketch of the rectangle from `from` to `to` on XY, its point and line ids counted from
/// `first`.
fn rectangle(first: u128, from: (f64, f64), to: (f64, f64)) -> Sketch {
    let corners = [from, (to.0, from.1), to, (from.0, to.1)];
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (corners.iter().enumerate())
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(first + i as u128),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(first + 10 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(first + i),
                        end: Uuid::from_u128(first + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    }
}

/// The plate of [`plate`] cut in two by a slot across it.
fn halved_plate() -> BuiltModel {
    let extrude = |sketch: u128, depth: f64, mode: ExtrudeMode| {
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(sketch),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(mode),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        })
    };
    let mut pd = PersistentData::default();
    for (id, operation) in [
        (
            100,
            ModelingOperation::Sketch(rectangle(1, (0.0, 0.0), (60.0, 40.0))),
        ),
        (200, extrude(100, DEPTH, ExtrudeMode::Add)),
        (
            300,
            ModelingOperation::Sketch(rectangle(31, (25.0, -5.0), (35.0, 45.0))),
        ),
        (400, extrude(300, 2.0 * DEPTH, ExtrudeMode::Subtract)),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: "step".into(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
}

/// The faces of `mesh` that lie in its body `body`, by the body of their first corner.
fn body_spans(mesh: &RichMesh, body: u32) -> Vec<std::ops::Range<u32>> {
    (mesh.faces.iter())
        .filter(|f| mesh.bodies[mesh.mesh.indices[f.start] as usize] == body)
        .map(span)
        .collect()
}

#[test]
fn a_selected_part_tints_its_faces_selected_and_a_hovered_one_hovered() {
    let mesh = common::drawn(plate());
    let model = &mesh.model.as_ref().expect("drawn attaches its model").0;
    let body = model.shape_bodies()[0].id.clone();
    let all: Vec<_> = mesh.faces.iter().map(span).collect();
    let mut state = ModelingViewportState::default();
    state.inbox.selected_body = Some(body.clone());
    let highlights = crate::highlights(&content(&mesh, state.clone()), &[]);
    assert_eq!(highlights.selected_faces, all);
    assert!(highlights.hovered_faces.is_empty());
    assert!(
        highlights.edges.is_empty(),
        "edges draw as usual, so the body keeps its shape"
    );

    state.inbox.selected_body = None;
    state.inbox.hovered_body = Some(body);
    let highlights = crate::highlights(&content(&mesh, state), &[]);
    assert_eq!(highlights.hovered_faces, all);
    assert!(highlights.selected_faces.is_empty());
}

#[test]
fn of_two_bodies_sharing_face_names_a_part_tints_its_own_faces_only() {
    let mut mesh = (*common::drawn(halved_plate())).clone();
    let model = mesh.model.clone().expect("drawn attaches its model").0;
    let bodies = model.shape_bodies();
    assert_eq!(bodies.len(), 2, "the slot cuts the plate in two");
    // The halves of a cut get names of their own, so the test gives every face one name, as
    // faces of two bodies that only their fingerprints tell apart.
    let name = mesh.faces[0].name.clone();
    for face in &mut mesh.faces {
        Arc::make_mut(&mut face.names).name.clone_from(&name);
    }
    let mesh = Arc::new(mesh);
    for (index, body) in bodies.iter().enumerate() {
        let index = u32::try_from(index).expect("two bodies");
        let own = body_spans(&mesh, index);
        assert!(!own.is_empty() && own.len() < mesh.faces.len());
        let mut state = ModelingViewportState::default();
        state.inbox.selected_body = Some(body.id.clone());
        let highlights = crate::highlights(&content(&mesh, state.clone()), &[]);
        assert_eq!(highlights.selected_faces, own);
        state.inbox.selected_body = None;
        state.inbox.hovered_body = Some(body.id.clone());
        let highlights = crate::highlights(&content(&mesh, state), &[]);
        assert_eq!(highlights.hovered_faces, own);
    }
}

#[test]
fn a_body_a_combine_field_holds_tints_whole_and_leaves_the_other_body() {
    let mesh = common::drawn(halved_plate());
    let model = &mesh.model.as_ref().expect("drawn attaches its model").0;
    let mut state = ModelingViewportState::default();
    state.inbox.held_bodies = vec![model.shape_bodies()[1].id.clone()];
    let highlights = highlights(&content(&mesh, state), &[]);
    assert_eq!(highlights.selected_faces, body_spans(&mesh, 1));
}

/// A selected and a hovered face of a body nearly that color take a paler tint, on any other body
/// the usual one.
#[test]
fn a_tint_nearly_the_color_of_the_body_turns_paler() {
    let mesh = common::drawn(plate());
    let face = top_face(&mesh);
    let mut selected_state = ModelingViewportState::default();
    selected_state.view.selected = std::iter::once(selected(face)).collect();
    let mut hovered_state = ModelingViewportState::default();
    hovered_state.view.hovered = Some(face.name.clone());
    let (selected_top, hovered_top) = (
        content(&mesh, selected_state),
        content(&mesh, hovered_state),
    );
    for (code, pale_selected, pale_hovered) in [
        (None, false, false),
        (Some("#F59A23"), true, false),
        // Bright enough to look like the tint on a side in the shade.
        (Some("#FFC04D"), true, false),
        (Some("#3584E4"), false, true),
        (Some("#B4B4B4"), false, false),
        (Some("#A87A45"), false, false),
        (Some("#000000"), false, false),
    ] {
        let material = code.map(|code| scene::Material {
            id: Uuid::from_u128(1),
            name: "Colored".into(),
            look: scene::Look {
                base_color: materials::linear_from_srgb_hex(code).expect("a hex code"),
                base_metalness: 0.0,
                specular_roughness: 0.5,
            },
        });
        let materials = [material];
        let drawn = highlights(&selected_top, &materials);
        let (pale, usual) = (drawn.pale_selected_faces, drawn.selected_faces);
        assert_eq!(pale == [span(face)], pale_selected, "{code:?} selected");
        assert_eq!(usual == [span(face)], !pale_selected, "{code:?} selected");
        let drawn = highlights(&hovered_top, &materials);
        let (pale, usual) = (drawn.pale_hovered_faces, drawn.hovered_faces);
        assert_eq!(pale == [span(face)], pale_hovered, "{code:?} hovered");
        assert_eq!(usual == [span(face)], !pale_hovered, "{code:?} hovered");
    }
}
