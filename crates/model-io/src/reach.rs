//! Points sorted into boxes within boxes, to find the ones furthest along a direction without
//! looking at all of them.
//!
//! What it finds is what a look at every point finds, to the last bit: products and sums round the
//! same way up, so no point in a box is further along than what the box itself comes to.

#[derive(Debug, Clone)]
struct Node<const D: usize> {
    min: [f64; D],
    max: [f64; D],
    /// Its points, a range of [`Tree::points`].
    points: std::ops::Range<usize>,
    /// Where its second half is. The first one follows it. `None` when it is not split.
    second: Option<usize>,
    weight: f64,
}

/// Where a box or a point is to what is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lies {
    Inside,
    Outside,
    /// Only a closer look tells.
    Across,
}

#[derive(Debug, Clone)]
pub struct Tree<const D: usize> {
    /// Each with its place among the ones given.
    points: Vec<([f64; D], usize)>,
    weights: Vec<f64>,
    nodes: Vec<Node<D>>,
}

impl<const D: usize> Tree<D> {
    /// Of `points` with their `weights`, none for ones never weighed, in boxes of at most `leaf`
    /// points. `sizes` says how far apart two of them are along each axis to count as equally far.
    pub fn new(
        points: impl IntoIterator<Item = [f64; D]>,
        sizes: [f64; D],
        leaf: usize,
        weights: Vec<f64>,
    ) -> Self {
        let points = points.into_iter().enumerate();
        let mut tree = Self {
            points: points.map(|(at, point)| (point, at)).collect(),
            weights,
            nodes: Vec::new(),
        };
        if !tree.points.is_empty() {
            tree.split(0..tree.points.len(), &sizes, leaf);
        }
        tree
    }

    fn split(&mut self, range: std::ops::Range<usize>, sizes: &[f64; D], leaf: usize) {
        let points = &mut self.points[range.clone()];
        let mut min = [f64::INFINITY; D];
        let mut max = [f64::NEG_INFINITY; D];
        for (point, _) in &*points {
            for axis in 0..D {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        }
        let node = self.nodes.len();
        self.nodes.push(Node {
            min,
            max,
            points: range.clone(),
            second: None,
            weight: (points.iter())
                .map(|(_, at)| self.weights.get(*at).copied().unwrap_or(0.0))
                .sum(),
        });
        if points.len() <= leaf {
            return;
        }
        let far = |axis: &usize| (max[*axis] - min[*axis]) / sizes[*axis];
        let widest = (0..D).max_by(|a, b| far(a).total_cmp(&far(b)));
        let half = points.len() / 2;
        if let Some(axis) = widest {
            points.select_nth_unstable_by(half, |(a, _), (b, _)| a[axis].total_cmp(&b[axis]));
        }
        let middle = range.start + half;
        self.split(range.start..middle, sizes, leaf);
        self.nodes[node].second = Some(self.nodes.len());
        self.split(middle..range.end, sizes, leaf);
    }

    /// How far the furthest point lies along `along`, less than any number without points.
    pub fn furthest(&self, along: &[f64; D]) -> f64 {
        let mut best = f64::NEG_INFINITY;
        let mut open = Vec::new();
        let first = self.nodes.first().map(|node| (node.furthest(along), 0));
        open.extend(first);
        while let Some((most, at)) = open.pop() {
            if most <= best {
                continue;
            }
            let node = &self.nodes[at];
            if let Some(second) = node.second {
                let halves = [at + 1, second].map(|at| (self.nodes[at].furthest(along), at));
                let [near, far] = if halves[0].0 > halves[1].0 {
                    [halves[1], halves[0]]
                } else {
                    halves
                };
                open.extend([near, far]);
            } else {
                let points = self.points[node.points.clone()].iter();
                best = points.fold(best, |best, (point, _)| best.max(dot(along, point)));
            }
        }
        best
    }

    /// The points further than `limit` along `along`, in no order, by their places.
    pub fn beyond(&self, along: &[f64; D], limit: f64) -> Vec<usize> {
        let mut found = Vec::new();
        self.visit(
            |node| {
                if node.furthest(along) > limit {
                    Lies::Across
                } else {
                    Lies::Outside
                }
            },
            |_| {},
            |point, at| {
                if dot(along, point) > limit {
                    found.push(at);
                }
            },
        );
        found
    }

    /// The weight of the points that `inside` keeps, where `lies` tells it of a whole box between
    /// two corners.
    pub fn weigh(
        &self,
        lies: impl Fn(&[f64; D], &[f64; D]) -> Lies,
        inside: impl Fn(usize) -> bool,
    ) -> f64 {
        let (mut whole, mut single) = (0.0, 0.0);
        self.visit(
            |node| lies(&node.min, &node.max),
            |node| whole += node.weight,
            |_, at| {
                if inside(at) {
                    single += self.weights[at];
                }
            },
        );
        whole + single
    }

    fn visit(
        &self,
        lies: impl Fn(&Node<D>) -> Lies,
        mut whole: impl FnMut(&Node<D>),
        mut single: impl FnMut(&[f64; D], usize),
    ) {
        let mut open = Vec::new();
        if !self.nodes.is_empty() {
            open.push(0);
        }
        while let Some(at) = open.pop() {
            let node = &self.nodes[at];
            match (lies(node), node.second) {
                (Lies::Outside, _) => {}
                (Lies::Inside, _) => whole(node),
                (Lies::Across, Some(second)) => open.extend([second, at + 1]),
                (Lies::Across, None) => {
                    for (point, at) in &self.points[node.points.clone()] {
                        single(point, *at);
                    }
                }
            }
        }
    }
}

impl<const D: usize> Node<D> {
    fn furthest(&self, along: &[f64; D]) -> f64 {
        furthest(along, &self.min, &self.max)
    }
}

/// How far the box between two corners reaches along `along`.
pub fn furthest<const D: usize>(along: &[f64; D], min: &[f64; D], max: &[f64; D]) -> f64 {
    let most = |axis: usize| (along[axis] * min[axis]).max(along[axis] * max[axis]);
    (0..D).map(most).sum()
}

fn dot<const D: usize>(a: &[f64; D], b: &[f64; D]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}
