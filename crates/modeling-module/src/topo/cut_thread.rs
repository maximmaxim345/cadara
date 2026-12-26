//! Which faces of a model make up one thread.

use super::name::ThreadFace;
use super::registry::NameRegistry;
use occara::shape::{Face, Shape};
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

/// The faces one Thread step made on one piece of a wall, with what they left of that wall.
#[derive(Debug, Clone)]
pub struct CutThread {
    pub step: Uuid,
    /// The strips of the wall between the turns, without a shank beside them. None where two threads run
    /// into the same strip.
    pub strips: Vec<Face>,
    /// The curved faces the step made. The flat ones at its ends stay out.
    pub faces: Vec<Face>,
}

impl CutThread {
    /// Every thread in `shape`, whose faces `names` names. Faces belong together by the edges they share,
    /// since a later step may have given the pieces of a wall and its thread different names.
    #[must_use]
    pub fn all(names: &NameRegistry, shape: &Shape) -> Vec<Self> {
        let mut made: Vec<(Face, ThreadFace, Uuid)> = Vec::new();
        let mut rest: Vec<Face> = Vec::new();
        let mut groups = Groups::default();
        let mut beside: HashMap<u64, Vec<usize>> = HashMap::new();
        for face in shape.faces() {
            let name = names.name_of(&Shape::from_face(&face));
            let cut = name.and_then(|name| Some((name.thread_face()?, name.thread_step()?)));
            let Some((kind, step)) = cut else {
                if face.cylinder_radius().is_some() {
                    rest.push(face);
                }
                continue;
            };
            if face.surface().as_plane().is_some() {
                continue;
            }
            let index = groups.add();
            for edge in edges_of(&face) {
                let others = beside.entry(edge).or_default();
                for &other in others.iter().filter(|other| made[**other].2 == step) {
                    groups.join(index, other);
                }
                others.push(index);
            }
            made.push((face, kind, step));
        }
        let mut strips: Vec<(Face, usize)> = Vec::new();
        for face in rest.into_iter().filter(|_| !made.is_empty()) {
            let edges = edges_of(&face);
            let touched = edges.iter().filter_map(|edge| beside.get(edge)).flatten();
            let mut turns: BTreeMap<Uuid, Vec<usize>> = BTreeMap::new();
            for &index in touched {
                turns.entry(made[index].2).or_default().push(index);
            }
            // A shank lies beside a thread, but beside none of its flanks.
            let flank = |index: &usize| matches!(made[*index].1, ThreadFace::Flank { .. });
            turns.retain(|_, touched| touched.iter().any(flank));
            for touched in turns.values() {
                for &other in touched {
                    groups.join(touched[0], other);
                }
            }
            if let (Some((_, touched)), 1) = (turns.first_key_value(), turns.len()) {
                strips.push((face, touched[0]));
            }
        }
        let mut threads: BTreeMap<usize, Self> = BTreeMap::new();
        for (index, (face, _, step)) in made.into_iter().enumerate() {
            let thread = threads.entry(groups.of(index)).or_insert_with(|| Self {
                step,
                strips: Vec::new(),
                faces: Vec::new(),
            });
            thread.faces.push(face);
        }
        for (strip, index) in strips {
            if let Some(thread) = threads.get_mut(&groups.of(index)) {
                thread.strips.push(strip);
            }
        }
        threads.into_values().collect()
    }

    /// Whether `face` belongs to this thread.
    #[must_use]
    pub fn holds(&self, face: &Shape) -> bool {
        let mut all = self.strips.iter().chain(&self.faces);
        all.any(|own| Shape::from_face(own).is_same(face))
    }
}

/// Indices joined into groups, each named by its smallest one.
#[derive(Default)]
struct Groups(Vec<usize>);

impl Groups {
    fn add(&mut self) -> usize {
        self.0.push(self.0.len());
        self.0.len() - 1
    }

    fn of(&self, mut index: usize) -> usize {
        while self.0[index] != index {
            index = self.0[index];
        }
        index
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.of(a), self.of(b));
        self.0[a.max(b)] = a.min(b);
    }
}

fn edges_of(face: &Face) -> Vec<u64> {
    let edges = face.edges();
    edges
        .map(|edge| Shape::from_edge(&edge).identity_hash())
        .collect()
}
