//! Boxes around the triangles and edge segments of a mesh, so a pick looks only at those near it.
//!
//! The boxes are in the model's own frame, so they hold whatever the camera, the view's size or
//! the cut is, and wherever an assembly places the model.

use glam::{Mat3, Quat, Vec3};
use nalgebra::Isometry3;
use std::cell::Cell;
use std::collections::HashSet;
use std::ops::ControlFlow;
use std::sync::{Arc, OnceLock};

use crate::rich_mesh::{point, RichMesh};

/// How many items a box holds before it is split.
const LEAF: usize = 4;

/// What picks on a mesh ask for, each made on first use.
///
/// It stays out of comparisons, and a cloned mesh makes its own, since a clone may be changed.
/// A mesh must not change once it was asked for any of it.
#[derive(Debug, Default)]
pub struct PickIndexSlot(Arc<Made>);

#[derive(Debug, Default)]
struct Made {
    index: OnceLock<PickIndex>,
    bounds: OnceLock<Option<(Vec3, Vec3)>>,
    step_faces: OnceLock<Vec<usize>>,
}

impl Clone for PickIndexSlot {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for PickIndexSlot {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl PickIndexSlot {
    /// The slot of a mesh with the same triangles and edges, so only one of the two makes them.
    pub(crate) fn shared(&self) -> Self {
        Self(Arc::clone(&self.0))
    }

    pub(crate) fn of(&self, mesh: &RichMesh) -> &PickIndex {
        self.0.index.get_or_init(|| PickIndex::new(mesh))
    }

    pub(crate) fn bounds(&self, mesh: &RichMesh) -> Option<(Vec3, Vec3)> {
        *self
            .0
            .bounds
            .get_or_init(|| around(mesh.mesh.vertices.iter().map(|p| (*p, *p))))
    }

    pub(crate) fn step_faces(&self, mesh: &RichMesh) -> &[usize] {
        self.0.step_faces.get_or_init(|| {
            let mut steps = HashSet::new();
            (0..mesh.faces.len())
                .filter(|face| steps.insert(mesh.faces[*face].name.step))
                .collect()
        })
    }
}

/// The triangles and edge segments of a mesh by where they lie.
///
/// Each part a piece of the mesh places has boxes in its own frame. They are made once per
/// [`SourceMesh`](crate::rich_mesh::SourceMesh), so moving an instance makes only the boxes around the parts anew.
#[derive(Debug)]
pub struct PickIndex {
    pieces: Vec<Piece>,
    /// The pieces with triangles, in boxes.
    faced: Boxes,
    /// The pieces with edge segments, in boxes.
    edged: Boxes,
}

/// The boxes of a [`MeshPart`](crate::rich_mesh::MeshPart) and what brings them into the mesh.
#[derive(Debug)]
struct Piece {
    boxes: Arc<PieceBoxes>,
    rotation: Mat3,
    /// The size of each entry of `rotation`.
    spread: Mat3,
    translation: Vec3,
    /// The piece's first face, index and edge in the mesh.
    faces: usize,
    indices: usize,
    edges: usize,
}

impl Piece {
    /// The box in the mesh around what a box of the piece holds.
    fn placed(&self, min: Vec3, max: Vec3) -> (Vec3, Vec3) {
        let (middle, half) = ((min + max) / 2.0, (max - min) / 2.0);
        let half = self.spread * half;
        // The mesh rounds its vertices after moving them.
        let rounding = (self.spread * middle.abs() + self.translation.abs() + half) * 1e-6;
        let (middle, half) = (self.rotation * middle + self.translation, half + rounding);
        (middle - half, middle + half)
    }
}

/// The triangles and edge segments of one model, in its own frame.
#[derive(Debug)]
pub(crate) struct PieceBoxes {
    /// Each triangle of a face, as the face and the triangle's first index.
    triangles: Boxes,
    /// Each segment of a named edge, as the edge and the segment's first point in its polyline.
    segments: Boxes,
}

impl PieceBoxes {
    /// `faces` gives the first index and the count of each face, `vertex` the vertex at an
    /// index and `edges` the polyline of each edge.
    pub(crate) fn new(
        faces: impl Iterator<Item = (usize, usize)>,
        vertex: impl Fn(usize) -> Vec3,
        edges: impl Iterator<Item = Vec<Vec3>>,
    ) -> Self {
        let mut triangles = Vec::new();
        for (face, (start, count)) in faces.enumerate() {
            for first in (start..start + count).step_by(3) {
                let [a, b, c] = [first, first + 1, first + 2].map(&vertex);
                triangles.push(Item {
                    of: id(face),
                    first: id(first),
                    min: a.min(b).min(c),
                    max: a.max(b).max(c),
                });
            }
        }
        let mut segments = Vec::new();
        for (edge, polyline) in edges.enumerate() {
            for (first, ends) in polyline.windows(2).enumerate() {
                segments.push(Item {
                    of: id(edge),
                    first: id(first),
                    min: ends[0].min(ends[1]),
                    max: ends[0].max(ends[1]),
                });
            }
        }
        BOXED.set(BOXED.get() + triangles.len() + segments.len());
        Self {
            triangles: Boxes::new(triangles),
            segments: Boxes::new(segments),
        }
    }
}

impl PickIndex {
    fn new(mesh: &RichMesh) -> Self {
        let vertices = &mesh.mesh.vertices;
        let pieces: Vec<Piece> = mesh
            .pieces
            .iter()
            .flat_map(|piece| &piece.parts)
            .map(|piece| {
                let (indices, edges) = (piece.indices.start, piece.edges.start);
                let (boxes, placement) = piece.mesh.as_ref().map_or_else(
                    || {
                        let faces = mesh.faces[piece.faces.clone()].iter();
                        let boxes = PieceBoxes::new(
                            faces.map(|face| (face.start - indices, face.count)),
                            |index| vertices[mesh.mesh.indices[indices + index] as usize],
                            mesh.edges[piece.edges.clone()]
                                .iter()
                                .map(|edge| edge.polyline.clone()),
                        );
                        // The mesh holds the piece where it already stands.
                        (Arc::new(boxes), Isometry3::identity())
                    },
                    |source| (source.boxes(), piece.placement),
                );
                let rotation = Mat3::from_quat(Quat::from_array(
                    placement.rotation.coords.cast::<f32>().into(),
                ));
                Piece {
                    boxes,
                    rotation,
                    spread: rotation.abs(),
                    translation: point(&placement.translation.vector.into()),
                    faces: piece.faces.start,
                    indices,
                    edges,
                }
            })
            .collect();
        let around_pieces = |of: fn(&PieceBoxes) -> &Boxes| {
            let boxes = pieces.iter().enumerate().filter_map(|(at, piece)| {
                let whole = of(&piece.boxes).nodes.first()?;
                let (min, max) = piece.placed(whole.min, whole.max);
                Some(Item {
                    of: id(at),
                    first: 0,
                    min,
                    max,
                })
            });
            Boxes::new(boxes.collect())
        };
        let (faced, edged) = (
            around_pieces(|boxes| &boxes.triangles),
            around_pieces(|boxes| &boxes.segments),
        );
        Self {
            pieces,
            faced,
            edged,
        }
    }

    /// How many triangles the named faces have.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        let count = |piece: &Piece| piece.boxes.triangles.items.len();
        self.pieces.iter().map(count).sum()
    }

    /// How many segments the named edges have.
    #[must_use]
    pub fn segment_count(&self) -> usize {
        let count = |piece: &Piece| piece.boxes.segments.items.len();
        self.pieces.iter().map(count).sum()
    }

    /// Hands `each` the triangles of every box `enter` gives a value for, each as its face and
    /// its first entry in the mesh's indices, until `each` breaks.
    ///
    /// Of two boxes side by side the one with the smaller value comes first. `enter` is asked
    /// again before a box that waited opens, so it can turn boxes down by what `each` found
    /// meanwhile.
    pub fn visit_triangles(
        &self,
        enter: impl Fn(Vec3, Vec3) -> Option<f32>,
        mut each: impl FnMut(usize, usize) -> ControlFlow<()>,
    ) {
        self.visit(
            &self.faced,
            |boxes| &boxes.triangles,
            enter,
            |piece, item| {
                each(
                    piece.faces + item.of as usize,
                    piece.indices + item.first as usize,
                )
            },
        );
    }

    /// Like [`Self::visit_triangles`] for the edge segments, each as its edge and its first
    /// point in the edge's polyline.
    pub fn visit_segments(
        &self,
        enter: impl Fn(Vec3, Vec3) -> Option<f32>,
        mut each: impl FnMut(usize, usize) -> ControlFlow<()>,
    ) {
        self.visit(
            &self.edged,
            |boxes| &boxes.segments,
            enter,
            |piece, item| each(piece.edges + item.of as usize, item.first as usize),
        );
    }

    fn visit(
        &self,
        pieces: &Boxes,
        boxes: fn(&PieceBoxes) -> &Boxes,
        enter: impl Fn(Vec3, Vec3) -> Option<f32>,
        mut each: impl FnMut(&Piece, &Item) -> ControlFlow<()>,
    ) {
        let _ = pieces.visit(&enter, |item| {
            let piece = &self.pieces[item.of as usize];
            boxes(&piece.boxes).visit(
                |min, max| {
                    let (min, max) = piece.placed(min, max);
                    enter(min, max)
                },
                |item| each(piece, item),
            )
        });
    }
}

thread_local! {
    static BOXED: Cell<usize> = const { Cell::new(0) };
}

/// How many triangles and segments this thread put in boxes since it started, for tests that
/// bound it.
#[doc(hidden)]
#[must_use]
pub fn boxed() -> usize {
    BOXED.get()
}

fn id(n: usize) -> u32 {
    u32::try_from(n).expect("a mesh holds fewer than 2^32 of everything")
}

/// The box around `boxes`, `None` around none.
fn around(boxes: impl Iterator<Item = (Vec3, Vec3)>) -> Option<(Vec3, Vec3)> {
    boxes.reduce(|(min, max), (a, b)| (min.min(a), max.max(b)))
}

/// One triangle, segment or piece: the face, edge or piece it is of, where it starts there, and
/// its box.
#[derive(Debug, Clone, Copy)]
struct Item {
    of: u32,
    first: u32,
    min: Vec3,
    max: Vec3,
}

/// Items in nested boxes, each split at its middle item.
#[derive(Debug, Default)]
struct Boxes {
    nodes: Vec<Node>,
    items: Vec<Item>,
}

/// A box around `items[start..start + count]`. One of more than [`LEAF`] items holds two more
/// boxes: the next node, and the node at `second`.
#[derive(Debug, Clone, Copy)]
struct Node {
    min: Vec3,
    max: Vec3,
    start: u32,
    count: u32,
    second: u32,
}

impl Boxes {
    fn new(mut items: Vec<Item>) -> Self {
        let mut nodes = Vec::new();
        if !items.is_empty() {
            split(&mut nodes, &mut items, 0);
        }
        Self { nodes, items }
    }

    /// Hands `each` the items of every box `enter` gives a value for, as
    /// [`PickIndex::visit_triangles`] does, and breaks once `each` does.
    fn visit(
        &self,
        enter: impl Fn(Vec3, Vec3) -> Option<f32>,
        mut each: impl FnMut(&Item) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        // Halving 2^32 items ends after 32 boxes, each leaving at most one waiting.
        let mut waiting = [0_u32; 34];
        let mut open = usize::from(!self.nodes.is_empty());
        while open > 0 {
            open -= 1;
            let at = waiting[open];
            let node = self.nodes[at as usize];
            if enter(node.min, node.max).is_none() {
                continue;
            }
            if node.count as usize <= LEAF {
                let items = &self.items[node.start as usize..(node.start + node.count) as usize];
                items.iter().try_for_each(&mut each)?;
                continue;
            }
            let sides = [at + 1, node.second];
            let [near, far] = sides.map(|side| {
                let side = &self.nodes[side as usize];
                enter(side.min, side.max)
            });
            let mut wait = |side: u32, entered: Option<f32>| {
                if entered.is_some() {
                    waiting[open] = side;
                    open += 1;
                }
            };
            // The box opened next goes on top.
            if near.zip(far).is_some_and(|(near, far)| far < near) {
                wait(sides[0], near);
                wait(sides[1], far);
            } else {
                wait(sides[1], far);
                wait(sides[0], near);
            }
        }
        ControlFlow::Continue(())
    }
}

/// Adds the box around `items`, which start at `start`, and the boxes in it.
fn split(nodes: &mut Vec<Node>, items: &mut [Item], start: u32) {
    let count = id(items.len());
    let (min, max) = around(items.iter().map(|item| (item.min, item.max)))
        .expect("a box is made around one item at least");
    let at = nodes.len();
    nodes.push(Node {
        min,
        max,
        start,
        count,
        second: 0,
    });
    if items.len() <= LEAF {
        return;
    }
    let middle = |item: &Item| item.min + item.max;
    let (low, high) = around(items.iter().map(|item| (middle(item), middle(item))))
        .expect("a box is made around one item at least");
    let size = high - low;
    let axis = if size.x >= size.y && size.x >= size.z {
        0
    } else if size.y >= size.z {
        1
    } else {
        2
    };
    let half = items.len() / 2;
    items.select_nth_unstable_by(half, |a, b| middle(a)[axis].total_cmp(&middle(b)[axis]));
    let (first, second) = items.split_at_mut(half);
    split(nodes, first, start);
    nodes[at].second = id(nodes.len());
    split(nodes, second, start + id(half));
}
