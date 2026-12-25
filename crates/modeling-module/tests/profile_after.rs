//! The profile of a changed sketch found from the one before is the profile found from scratch.

use modeling_module::inputs::NoProject;
use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity, SketchPoint};
use modeling_module::profile::{build_profile, shown_profile_after, Profile, ProfileRegion};
use sketch_solver::math::mul_add;
use uuid::Uuid;

const SKETCH: Uuid = Uuid::from_u128(1000);

struct Random(u64);

impl Random {
    const fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    #[allow(clippy::cast_possible_truncation)]
    const fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// Uniform in `[low, high)`.
    #[allow(clippy::cast_precision_loss)]
    fn range(&mut self, low: f64, high: f64) -> f64 {
        let unit = (self.next() >> 11) as f64 / (1_u64 << 53) as f64;
        mul_add(unit, high - low, low)
    }
}

/// A sketch that gives its points and curves new ids.
#[derive(Clone, Default)]
struct Draw {
    sketch: Sketch,
    next: u128,
}

impl Draw {
    fn id(&mut self) -> Uuid {
        self.next += 1;
        Uuid::from_u128(self.next)
    }

    fn point(&mut self, x: f64, y: f64) -> Uuid {
        let id = self.id();
        let pos = Point2D::new(x, y);
        let point = SketchPoint { pos, fixed: false };
        self.sketch.points.push((id, point));
        id
    }

    fn entity(&mut self, entity: SketchEntity) -> Uuid {
        let id = self.id();
        self.sketch.entities.push((id, entity));
        id
    }

    fn line(&mut self, start: Uuid, end: Uuid) -> Uuid {
        self.entity(SketchEntity::Line { start, end })
    }

    fn circle(&mut self, x: f64, y: f64, radius: f64) -> Uuid {
        let center = self.point(x, y);
        self.entity(SketchEntity::Circle { center, radius })
    }

    /// `count` boxes side by side that share the walls between them, which it returns.
    fn boxes(&mut self, x: f64, y: f64, size: f64, count: u32) -> Vec<Uuid> {
        let mut walls = Vec::new();
        let mut last: Option<[Uuid; 2]> = None;
        for i in 0..=count {
            let x = mul_add(f64::from(i), size, x);
            let ends = [self.point(x, y), self.point(x, y + size)];
            walls.push(self.line(ends[0], ends[1]));
            if let Some(last) = last {
                self.line(last[0], ends[0]);
                self.line(last[1], ends[1]);
            }
            last = Some(ends);
        }
        walls
    }

    fn delete(&mut self, entity: Uuid) {
        self.sketch.entities.retain(|(id, _)| *id != entity);
    }

    fn move_point(&mut self, point: Uuid, x: f64, y: f64) {
        let mut points = self.sketch.points.iter_mut();
        let (_, moved) = points.find(|(id, _)| *id == point).expect("a point of it");
        moved.pos = Point2D::new(x, y);
    }

    fn scratch(&self) -> Profile {
        build_profile(SKETCH, &self.sketch)
    }

    /// The profile found from `last`, after checking it against the one found from scratch.
    fn after(&self, last: &Profile) -> Profile {
        let found =
            shown_profile_after(last, SKETCH, &self.sketch, &NoProject).expect("few curves cross");
        let scratch = self.scratch();
        assert_eq!(found, scratch);
        assert_eq!(probes(&found), probes(&scratch));
        found
    }
}

fn bits(p: Point2D) -> [u64; 2] {
    [p.x.to_bits(), p.y.to_bits()]
}

fn probes(profile: &Profile) -> Vec<[u64; 2]> {
    profile.regions.iter().map(|r| bits(r.probe)).collect()
}

/// `profile` with every probe moved to where no search puts one.
fn marked(profile: &Profile) -> Profile {
    let mut profile = profile.clone();
    for region in &mut profile.regions {
        region.probe = MARK;
    }
    profile
}

const MARK: Point2D = Point2D::new(1e6, 1e6);

/// The regions `draw` finds a point for again after it had the profile `last`.
fn searched(draw: &Draw, last: &Profile) -> Vec<ProfileRegion> {
    shown_profile_after(&marked(last), SKETCH, &draw.sketch, &NoProject)
        .expect("few curves cross")
        .regions
        .into_iter()
        .filter(|region| region.probe != MARK)
        .collect()
}

#[test]
fn a_change_searches_only_the_regions_it_touches() {
    let mut draw = Draw::default();
    let walls = draw.boxes(0.0, 0.0, 10.0, 3);
    let hole = draw.circle(25.0, 5.0, 2.0);
    draw.circle(50.0, 5.0, 3.0);
    let last = draw.scratch();
    assert_eq!(last.regions.len(), 5);
    assert!(searched(&draw, &last).is_empty(), "nothing changed");

    // A hole that appears in the first box, with its own disk.
    let mut holed = draw.clone();
    holed.circle(5.0, 5.0, 1.0);
    let found = searched(&holed, &last);
    assert_eq!(found.len(), 2);
    assert_eq!(found.iter().filter(|r| r.holes.len() == 1).count(), 1);

    // A hole that goes leaves its box without one.
    let mut filled = draw.clone();
    filled.delete(hole);
    let found = searched(&filled, &last);
    assert_eq!(found.len(), 1);
    assert!(found[0].holes.is_empty());

    // Two boxes that join over their wall.
    let mut joined = draw.clone();
    joined.delete(walls[1]);
    assert_eq!(joined.scratch().regions.len(), 4);
    assert_eq!(searched(&joined, &last).len(), 1);

    // The left wall moves, all keys stay.
    let mut moved = draw.clone();
    let corner = moved.sketch.points[0].0;
    moved.move_point(corner, -1.0, 0.0);
    let found = searched(&moved, &last);
    assert_eq!(found.len(), 1);
    assert!(last.regions.iter().any(|r| r.key == found[0].key));

    // A hole that moves by the smallest step keeps every key too.
    let mut nudged = draw.clone();
    let SketchEntity::Circle { center, .. } = nudged.sketch.entities[10].1 else {
        panic!("the hole follows the ten lines of the boxes");
    };
    nudged.move_point(center, 25.0_f64.next_up(), 5.0);
    assert_eq!(searched(&nudged, &last).len(), 2);

    for draw in [draw, holed, filled, joined, moved, nudged] {
        draw.after(&last);
    }
}

/// Changes `draw` like a user might, `true` when it takes a curve away.
fn edit(random: &mut Random, draw: &mut Draw, last: &Profile) -> bool {
    let entities = draw.sketch.entities.len();
    let (x, y) = (random.range(-40.0, 40.0), random.range(-40.0, 40.0));
    match random.below(12) {
        0..=2 => {
            let point = draw.sketch.points[random.below(draw.sketch.points.len())];
            let near = |random: &mut Random, v: f64| v + random.range(-6.0, 6.0);
            let to = (
                near(random, point.1.pos.x),
                near(random, point.1.pos.y).round(),
            );
            draw.move_point(point.0, to.0, to.1);
        }
        3 | 4 if entities > 8 => {
            draw.sketch.entities.remove(random.below(entities));
            return true;
        }
        5 => {
            let entity = &mut draw.sketch.entities[random.below(entities)].1;
            if let SketchEntity::Circle { radius, .. } = entity {
                *radius = random.range(0.2, 9.0);
            }
        }
        6 => {
            let count = 1 + random.next() % 3;
            draw.boxes(
                x.round(),
                y.round(),
                6.0,
                u32::try_from(count).expect("at most 3"),
            );
        }
        7 => {
            let ends = [draw.point(x, y), draw.point(y, -x)];
            draw.line(ends[0], ends[1]);
        }
        8 => {
            let center = draw.point(x, y);
            let radius = random.range(1.0, 8.0);
            let start = draw.point(x + radius, y);
            let end = draw.point(x, y - radius);
            draw.entity(SketchEntity::Arc { center, start, end });
            draw.line(start, end);
        }
        9 => {
            draw.circle(x, y, random.range(0.2, 9.0));
        }
        // A small circle in the middle of a region.
        _ => {
            if let Some(region) = last.regions.get(random.below(last.regions.len().max(1))) {
                draw.circle(region.probe.x, region.probe.y, random.range(0.05, 0.5));
            }
        }
    }
    false
}

#[test]
fn many_random_edits_find_what_a_search_from_scratch_finds() {
    let (mut kept, mut searches, mut holes_came, mut joined) = (0, 0, 0, 0);
    for seed in 1..=12 {
        let mut random = Random(0x9E37_79B9_7F4A_7C15 ^ seed);
        let mut draw = Draw::default();
        draw.boxes(-20.0, -20.0, 12.0, 3);
        draw.circle(-14.0, -14.0, 3.0);
        draw.circle(20.0, 20.0, 5.0);
        let mut last = draw.after(&Profile::default());
        let mut states = vec![draw.clone()];
        for _ in 0..40 {
            // Now and then back to an earlier state, like Undo.
            let deleted = if random.below(12) == 0 {
                draw = states[random.below(states.len())].clone();
                false
            } else {
                edit(&mut random, &mut draw, &last)
            };
            let again = searched(&draw, &last).len();
            let found = draw.after(&last);
            let holes = |p: &Profile| p.regions.iter().map(|r| r.holes.len()).sum::<usize>();
            searches += again;
            kept += found.regions.len() - again;
            holes_came += usize::from(holes(&found) > holes(&last));
            joined += usize::from(deleted && found.regions.len() + 1 == last.regions.len());
            last = found;
            states.push(draw.clone());
        }
    }
    println!("{kept} kept, {searches} searched, {holes_came} holes came, {joined} joined");
    assert!(kept > 3 * searches);
    assert!(searches > 300 && holes_came > 40 && joined > 20);
}
