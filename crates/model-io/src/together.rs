//! Which bodies of one part a file keeps together.

/// How far two boxes reach into each other at least to overlap, in millimetres, so bodies that
/// only touch do not.
const OVERLAPS: f64 = 0.01;

/// The least and the greatest corner of a box.
pub type Bounds = [[f64; 3]; 2];

/// The box around `points`, `None` without any.
#[must_use]
pub fn bounds(points: impl IntoIterator<Item = [f64; 3]>) -> Option<Bounds> {
    points.into_iter().fold(None, |around, point| {
        let [min, max] = around.unwrap_or([point; 2]);
        Some([
            std::array::from_fn(|axis| min[axis].min(point[axis])),
            std::array::from_fn(|axis| max[axis].max(point[axis])),
        ])
    })
}

/// The boxes, by index, in groups of the ones that overlap, also through others. The groups and
/// the boxes of each keep their order.
#[must_use]
pub fn overlapping(boxes: &[Option<Bounds>]) -> Vec<Vec<usize>> {
    let overlap = |a: &Bounds, b: &Bounds| {
        (0..3).all(|axis| a[1][axis].min(b[1][axis]) - a[0][axis].max(b[0][axis]) > OVERLAPS)
    };
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (at, one) in boxes.iter().enumerate() {
        let meets = |group: &mut Vec<usize>| {
            group
                .iter()
                .any(|&other| one.iter().zip(&boxes[other]).any(|(a, b)| overlap(a, b)))
        };
        let mut group: Vec<usize> = groups.extract_if(.., meets).flatten().collect();
        group.push(at);
        group.sort_unstable();
        groups.push(group);
    }
    groups.sort_unstable();
    groups
}
