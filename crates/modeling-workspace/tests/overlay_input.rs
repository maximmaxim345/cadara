//! The overlay layer draws from an `OverlayInput`: the view, planes and materials of the frame's scene,
//! and its own content made from the view state and the mesh picking tests. These tests build
//! it without a scene, a GPU or a window, and check what the layer makes of it.

mod common;

use std::sync::Arc;

use model_mesh::rich_mesh::{EdgeData, PickableEdge, PickableFace, RichMesh};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::topo::name::{NameTag, SubshapeKind, TopoName};
use modeling_workspace::viewport::camera::Camera;
use modeling_workspace::viewport::overlays::{
    BodyWash, EdgeLook, Highlights, OverlayContent, OverlayInput,
};
use modeling_workspace::viewport::section::cut_outline;
use modeling_workspace::viewport::state::{
    ModelingViewportState, PickMode, PickRole, SelectedPick,
};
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

/// Two opposite corners of a rectangle.
type Corners = ((f64, f64), (f64, f64));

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
    cut(&[((0.0, 0.0), (60.0, 40.0))], ((25.0, -5.0), (35.0, 45.0)))
}

/// A plate of `DEPTH` on each of `plates`, every one a body, with one step cutting `hole` out of all.
fn cut(plates: &[Corners], hole: Corners) -> BuiltModel {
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
    let mut steps = Vec::new();
    for (i, (from, to)) in (0..).zip(plates) {
        let sketch = rectangle(1000 * (i + 1), *from, *to);
        steps.push((100 + i, ModelingOperation::Sketch(sketch)));
        let mode = if i == 0 {
            ExtrudeMode::Add
        } else {
            ExtrudeMode::NewBody
        };
        steps.push((200 + i, extrude(100 + i, DEPTH, mode)));
    }
    let sketch = rectangle(31, hole.0, hole.1);
    steps.push((300, ModelingOperation::Sketch(sketch)));
    steps.push((400, extrude(300, 2.0 * DEPTH, ExtrudeMode::Subtract)));
    let mut pd = PersistentData::default();
    for (id, operation) in steps {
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

fn washed(
    faces: Vec<std::ops::Range<u32>>,
    wash: BodyWash,
) -> Vec<(std::ops::Range<u32>, BodyWash)> {
    faces.into_iter().map(|faces| (faces, wash)).collect()
}

fn colored(code: &str) -> scene::Material {
    scene::Material {
        id: Uuid::from_u128(1),
        name: "Colored".into(),
        look: scene::Look {
            base_color: materials::linear_from_srgb_hex(code).expect("a hex code"),
            base_metalness: 0.0,
            specular_roughness: 0.5,
        },
    }
}

/// The faces of `mesh` that lie in its body `body`, by the body of their first corner.
fn body_spans(mesh: &RichMesh, body: u32) -> Vec<std::ops::Range<u32>> {
    (mesh.faces.iter())
        .filter(|f| mesh.bodies[mesh.mesh.indices[f.start] as usize] == body)
        .map(span)
        .collect()
}

#[test]
fn a_selected_part_washes_its_faces_and_a_hovered_one_tints_them() {
    let mesh = common::drawn(plate());
    let model = &mesh.model.as_ref().expect("drawn attaches its model").0;
    let body = model.shape_bodies()[0].id.clone();
    let all: Vec<_> = mesh.faces.iter().map(span).collect();
    let mut state = ModelingViewportState::default();
    state.inbox.selected_body = Some(body.clone());
    let highlights = crate::highlights(&content(&mesh, state.clone()), &[]);
    assert_eq!(
        highlights.body_faces,
        washed(all.clone(), BodyWash::Picked),
        "the wash leaves the shading, so the body keeps its shape"
    );
    assert!(highlights.selected_faces.is_empty());
    assert!(highlights.hovered_faces.is_empty());
    let outlined: Vec<_> = (0..mesh.edges.len())
        .map(|index| (index, EdgeLook::Selected))
        .collect();
    assert_eq!(highlights.edges, outlined);

    state.inbox.selected_body = None;
    state.inbox.hovered_body = Some(body);
    let highlights = crate::highlights(&content(&mesh, state), &[]);
    assert_eq!(highlights.hovered_faces, all);
    assert!(highlights.body_faces.is_empty());
}

#[test]
fn a_face_picked_on_a_selected_part_stands_out_from_the_part() {
    let mesh = common::drawn(plate());
    let model = &mesh.model.as_ref().expect("drawn attaches its model").0;
    let face = top_face(&mesh);
    let mut state = ModelingViewportState::default();
    state.inbox.selected_body = Some(model.shape_bodies()[0].id.clone());
    state.view.selected = std::iter::once(selected(face)).collect();
    let highlights = highlights(&content(&mesh, state), &[]);
    assert_eq!(highlights.selected_faces, [span(face)]);
    let others = (mesh.faces.iter())
        .map(span)
        .filter(|faces| *faces != span(face));
    assert_eq!(
        highlights.body_faces,
        washed(others.collect(), BodyWash::Picked)
    );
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
        assert_eq!(highlights.body_faces, washed(own.clone(), BodyWash::Picked));
        state.inbox.selected_body = None;
        state.inbox.hovered_body = Some(body.id.clone());
        let highlights = crate::highlights(&content(&mesh, state), &[]);
        assert_eq!(highlights.hovered_faces, own);
    }
}

/// The walls a step cuts into two bodies can share a name, and the rims still light with their own body.
#[test]
fn of_two_bodies_cut_by_one_step_each_lights_its_own_edges_only() {
    let plates = [((0.0, 0.0), (20.0, 40.0)), ((30.0, 0.0), (60.0, 40.0))];
    let mut mesh = (*common::drawn(cut(&plates, ((10.0, -5.0), (50.0, 10.0))))).clone();
    // The second piece of the wall has a name of its own, so the test gives it the name it is
    // a piece of, which some pieces of a cut keep.
    let whole = |name: &mut TopoName| {
        if matches!(name.tag, NameTag::SplitPiece { .. }) {
            *name = name.parents[0].clone();
        }
    };
    for face in &mut mesh.faces {
        whole(&mut Arc::make_mut(&mut face.names).name);
    }
    for edge in &mut mesh.edges {
        let mut data = EdgeData::clone(edge);
        let mut adjacency = data.adjacency.to_vec();
        adjacency.iter_mut().for_each(whole);
        data.adjacency = adjacency.into();
        let json = serde_json::to_value(data).expect("an edge is plain data");
        *edge = serde_json::from_value(json).expect("an edge is plain data");
    }
    let mesh = Arc::new(mesh);
    let model = &mesh.model.as_ref().expect("drawn attaches its model").0;
    let ids: Vec<_> = model.shape_bodies().iter().map(|b| b.id.clone()).collect();
    assert_eq!(ids.len(), 2);
    let edges = |body: usize| -> Vec<usize> {
        let of_first = |edge: &PickableEdge| edge.polyline.iter().all(|p| p.x < 25.0);
        (mesh.edges.iter().enumerate())
            .filter(|(_, edge)| of_first(edge) == (body == 0))
            .map(|(index, _)| index)
            .collect()
    };
    let faces = |body| -> std::collections::HashSet<_> {
        (edges(body).into_iter())
            .flat_map(|edge| mesh.edges[edge].adjacency.to_vec())
            .collect()
    };
    assert!(
        !faces(0).is_disjoint(&faces(1)),
        "the cut wall has one name"
    );
    let lit = |state: ModelingViewportState, look: EdgeLook| -> Vec<usize> {
        let edges = highlights(&content(&mesh, state), &[]).edges;
        (edges.into_iter().filter(|(_, l)| *l == look))
            .map(|(index, _)| index)
            .collect()
    };
    for (body, id) in ids.iter().enumerate() {
        let mut state = ModelingViewportState::default();
        state.inbox.selected_body = Some(id.clone());
        assert_eq!(lit(state, EdgeLook::Selected), edges(body));
        let mut state = ModelingViewportState::default();
        state.inbox.outlined_bodies = vec![id.clone()];
        assert_eq!(lit(state, EdgeLook::Outline), edges(body));
        let mut state = ModelingViewportState::default();
        let other = ids[1 - body].clone();
        state.inbox.step_bodies = vec![(other, PickRole::Picked), (id.clone(), PickRole::Kept)];
        assert_eq!(lit(state.clone(), EdgeLook::Outline), edges(body));
        assert_eq!(lit(state, EdgeLook::Selected), edges(1 - body));
    }
}

#[test]
fn the_body_a_combine_keeps_lights_unlike_the_others() {
    let mesh = common::drawn(halved_plate());
    let model = &mesh.model.as_ref().expect("drawn attaches its model").0;
    let [kept, other] = [0, 1].map(|index| model.shape_bodies()[index].id.clone());
    let mut state = ModelingViewportState::default();
    state.inbox.step_bodies = vec![(kept, PickRole::Kept), (other, PickRole::Picked)];
    // The field that picks selects every face of its bodies too.
    state.view.selected = mesh.faces.iter().map(selected).collect();
    let highlights = highlights(&content(&mesh, state), &[]);
    let mut expected = washed(body_spans(&mesh, 0), BodyWash::Kept);
    expected.extend(washed(body_spans(&mesh, 1), BodyWash::Picked));
    let by_place = |faces: &(std::ops::Range<u32>, BodyWash)| faces.0.start;
    let mut drawn = highlights.body_faces;
    drawn.sort_by_key(by_place);
    expected.sort_by_key(by_place);
    assert_eq!(drawn, expected);
    assert!(highlights.selected_faces.is_empty());
    let looks: Vec<_> = highlights.edges.iter().map(|(_, look)| *look).collect();
    assert!(looks.contains(&EdgeLook::Outline) && looks.contains(&EdgeLook::Selected));
}

/// A cutter or To on the very body the step works on still tells itself apart.
#[test]
fn a_kept_face_on_a_picked_body_lights_and_outlines_unlike_the_body() {
    let mesh = common::drawn(plate());
    let model = &mesh.model.as_ref().expect("drawn attaches its model").0;
    let face = top_face(&mesh);
    let mut state = ModelingViewportState::default();
    state.inbox.step_bodies = vec![(model.shape_bodies()[0].id.clone(), PickRole::Picked)];
    state.inbox.step_picks.on_model = vec![(selected(face), PickRole::Kept)];
    state.view.selected = std::iter::once(selected(face)).collect();
    let drawn = highlights(&content(&mesh, state.clone()), &[]);
    assert!(
        drawn.selected_faces.is_empty(),
        "the kept face is no orange"
    );
    for (faces, wash) in &drawn.body_faces {
        let kept = *faces == span(face);
        assert_eq!(*wash == BodyWash::KeptFace, kept, "{faces:?}");
    }
    assert_eq!(drawn.body_faces.len(), mesh.faces.len());
    for (index, look) in &drawn.edges {
        // The upright edges only touch the top, so they stay orange.
        let around = mesh.edges[*index].polyline.iter().all(|&p| on_top(p));
        assert_eq!(*look == EdgeLook::Outline, around, "{index}");
    }

    state.inbox.step_picks.on_model[0].1 = PickRole::Picked;
    let drawn = highlights(&content(&mesh, state), &[]);
    assert_eq!(drawn.selected_faces, [span(face)], "a strong orange");
}

/// A field for one face or snap picks on a body that is lit as a whole.
#[test]
fn a_hovered_face_shows_on_a_lit_body_only_while_faces_pick_on_their_own() {
    let mesh = common::drawn(plate());
    let model = &mesh.model.as_ref().expect("drawn attaches its model").0;
    let face = top_face(&mesh);
    for (mode, shows) in [
        (PickMode::Faces, false),
        (PickMode::PlanesOrFaces, true),
        (PickMode::PartSnaps { planes: false }, true),
    ] {
        let mut state = ModelingViewportState::default();
        state.inbox.pick_mode = mode;
        state.inbox.step_bodies = vec![(model.shape_bodies()[0].id.clone(), PickRole::Picked)];
        state.view.hovered = Some(face.name.clone());
        let drawn = highlights(&content(&mesh, state), &[]);
        assert_eq!(drawn.hovered_faces == [span(face)], shows, "{mode:?}");
        let washed = mesh.faces.len() - usize::from(shows);
        assert_eq!(drawn.body_faces.len(), washed, "{mode:?}");
    }
}

/// The wash over a body nearly its color turns paler, like the tint of a face.
#[test]
fn a_wash_nearly_the_color_of_the_body_turns_paler() {
    let mesh = common::drawn(plate());
    let model = &mesh.model.as_ref().expect("drawn attaches its model").0;
    let body = model.shape_bodies()[0].id.clone();
    for (code, role, wash) in [
        ("#F59A23", PickRole::Picked, BodyWash::PalePicked),
        ("#F59A23", PickRole::Kept, BodyWash::Kept),
        ("#3584E4", PickRole::Kept, BodyWash::PaleKept),
        ("#3584E4", PickRole::Picked, BodyWash::Picked),
    ] {
        let mut state = ModelingViewportState::default();
        state.inbox.step_bodies = vec![(body.clone(), role)];
        let drawn = highlights(&content(&mesh, state), &[Some(colored(code))]);
        let all = mesh.faces.iter().map(span).collect();
        assert_eq!(drawn.body_faces, washed(all, wash), "{code} {role:?}");
    }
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
        let materials = [code.map(colored)];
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
