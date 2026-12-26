//! What a name is without its numbers. Saved comment pins hold the faces and edges whose names
//! are equal that way (`docs/specs/saved-format.md` section 14.18), so an answer that changes
//! here compares old pins with other faces.

use modeling_module::topo::name::{
    BendSide, CapSide, CurveFragmentKey, FragmentStart, GearFace, GearSide, LidPart, NameTag,
    RegionKey, ReliefWall, SheetFace, SplitSide, SubshapeKind, ThreadFace, TopoName,
};
use std::collections::BTreeSet;
use uuid::Uuid;

fn name(step: u128, tag: NameTag, parents: Vec<TopoName>) -> TopoName {
    TopoName {
        step: Uuid::from_u128(step),
        kind: SubshapeKind::Face,
        tag,
        parents,
    }
}

/// The `nth` piece of a curve that another one cut.
fn fragment(nth: u32) -> CurveFragmentKey {
    CurveFragmentKey {
        entity: Uuid::from_u128(1),
        start: FragmentStart::Cut {
            by: Uuid::from_u128(2),
            nth,
        },
    }
}

fn whole() -> CurveFragmentKey {
    CurveFragmentKey {
        entity: Uuid::from_u128(1),
        start: FragmentStart::Own,
    }
}

/// A place for each kind of tag, so a new one does not compile until it is listed below.
const fn place(tag: &NameTag) -> usize {
    match tag {
        NameTag::ExtrudeCap { .. } => 0,
        NameTag::ExtrudeSide { .. } => 1,
        NameTag::ExtrudeCapEdge { .. } => 2,
        NameTag::ExtrudeSpineEdge { .. } => 3,
        NameTag::FaceExtrudeCap { .. } => 4,
        NameTag::FaceExtrudeSide { .. } => 5,
        NameTag::FaceExtrudeCapEdge { .. } => 6,
        NameTag::FaceExtrudeSpineEdge { .. } => 7,
        NameTag::FilletFace => 8,
        NameTag::ChamferFace => 9,
        NameTag::HoleWall { .. } => 10,
        NameTag::ShellInnerFace => 11,
        NameTag::SweepSide { .. } => 12,
        NameTag::LoftSide { .. } => 13,
        NameTag::PatternInstance { .. } => 14,
        NameTag::Imported { .. } => 15,
        NameTag::Inserted => 16,
        NameTag::SplitPiece { .. } => 17,
        NameTag::FaceAmong { .. } => 18,
        NameTag::EdgeBetween { .. } => 19,
        NameTag::VertexOf { .. } => 20,
        NameTag::Twin { .. } => 21,
        NameTag::HoleFloor { .. } => 22,
        NameTag::CombineTool => 23,
        NameTag::CoilSide { .. } => 24,
        NameTag::CoilCap { .. } => 25,
        NameTag::CoilProfileSide { .. } => 26,
        NameTag::RibEdge { .. } => 27,
        NameTag::RibEnd { .. } => 28,
        NameTag::RibFlank { .. } => 29,
        NameTag::ThickenOffset => 30,
        NameTag::ThickenBase => 31,
        NameTag::ThickenSide => 32,
        NameTag::Lid { .. } => 33,
        NameTag::GearTooth { .. } => 34,
        NameTag::GearEnd { .. } => 35,
        NameTag::SplitCut { .. } => 36,
        NameTag::SplitOff { .. } => 37,
        NameTag::ContourLeg { .. } => 38,
        NameTag::ContourBend { .. } => 39,
        NameTag::ContourEnd { .. } => 40,
        NameTag::ContourFlank { .. } => 41,
        NameTag::FlangeLeg { .. } => 42,
        NameTag::FlangeBend { .. } => 43,
        NameTag::FlangeTip => 44,
        NameTag::FlangeFlank { .. } => 45,
        NameTag::FlangeBendFlank { .. } => 46,
        NameTag::FlangeRelief { .. } => 47,
        NameTag::SheetRip => 48,
        NameTag::LoftTip { .. } => 49,
        NameTag::GearBack { .. } => 50,
        NameTag::Thread { .. } => 51,
    }
}

const KINDS: usize = 52;

#[test]
fn a_name_loses_its_place_in_a_list_or_order_and_every_cut() {
    let side = CapSide::Start;
    // Each with the numbers 3 and 4 and what is left of it.
    let numbered = [
        (
            NameTag::ExtrudeSide {
                boundary: fragment(3),
            },
            NameTag::ExtrudeSide { boundary: whole() },
        ),
        (
            NameTag::ExtrudeCapEdge {
                boundary: fragment(3),
                side,
            },
            NameTag::ExtrudeCapEdge {
                boundary: whole(),
                side,
            },
        ),
        (
            NameTag::FaceExtrudeSide { index: 3 },
            NameTag::FaceExtrudeSide { index: 0 },
        ),
        (
            NameTag::FaceExtrudeCapEdge { side, index: 3 },
            NameTag::FaceExtrudeCapEdge { side, index: 0 },
        ),
        (
            NameTag::FaceExtrudeSpineEdge { index: 3 },
            NameTag::FaceExtrudeSpineEdge { index: 0 },
        ),
        (
            NameTag::HoleWall {
                center: 3,
                section: 4,
            },
            NameTag::HoleWall {
                center: 0,
                section: 4,
            },
        ),
        (
            NameTag::HoleFloor {
                center: 3,
                section: 4,
            },
            NameTag::HoleFloor {
                center: 0,
                section: 4,
            },
        ),
        (
            NameTag::FaceAmong { index: 3 },
            NameTag::FaceAmong { index: 0 },
        ),
        (
            NameTag::EdgeBetween { index: 3 },
            NameTag::EdgeBetween { index: 0 },
        ),
        (
            NameTag::VertexOf { index: 3 },
            NameTag::VertexOf { index: 0 },
        ),
        (
            NameTag::SplitCut {
                side: SplitSide::Front,
                index: Some(3),
            },
            NameTag::SplitCut {
                side: SplitSide::Front,
                index: Some(0),
            },
        ),
    ];
    let kept = [
        NameTag::ExtrudeCap {
            region: RegionKey {
                sketch: Uuid::from_u128(3),
                boundary: vec![fragment(3)],
                ordinal: 4,
            },
            side,
        },
        NameTag::ExtrudeSpineEdge {
            incident: [fragment(3), fragment(4)],
        },
        NameTag::FaceExtrudeCap { side },
        NameTag::FilletFace,
        NameTag::ChamferFace,
        NameTag::ShellInnerFace,
        NameTag::SweepSide {
            profile: fragment(3),
            path: fragment(4),
        },
        NameTag::LoftSide {
            section: 3,
            boundary: fragment(4),
        },
        NameTag::PatternInstance { index: 3 },
        NameTag::Imported { body: 3, index: 4 },
        NameTag::Inserted,
        NameTag::CombineTool,
        NameTag::CoilSide { side: 3, turn: 4 },
        NameTag::CoilCap { side },
        NameTag::CoilProfileSide {
            boundary: fragment(3),
            turn: 4,
        },
        NameTag::RibEdge {
            entity: Uuid::from_u128(3),
        },
        NameTag::RibEnd { side },
        NameTag::RibFlank { side },
        NameTag::ThickenOffset,
        NameTag::ThickenBase,
        NameTag::ThickenSide,
        NameTag::Lid { part: LidPart::Top },
        NameTag::GearTooth {
            tooth: 3,
            face: GearFace::Gap,
        },
        NameTag::GearEnd { side },
        NameTag::ContourLeg {
            entity: Uuid::from_u128(3),
            face: SheetFace::Drawn,
        },
        NameTag::ContourBend {
            curves: [3, 4].map(Uuid::from_u128),
            face: SheetFace::Offset,
        },
        NameTag::ContourEnd {
            entity: Uuid::from_u128(3),
            side,
        },
        NameTag::ContourFlank { side },
        NameTag::FlangeLeg {
            face: BendSide::Inside,
        },
        NameTag::FlangeBend {
            face: BendSide::Outside,
        },
        NameTag::FlangeTip,
        NameTag::FlangeFlank { side },
        NameTag::FlangeBendFlank { side },
        NameTag::FlangeRelief {
            side,
            wall: ReliefWall::Back,
        },
        NameTag::SheetRip,
        NameTag::LoftTip { side },
        NameTag::GearBack {
            side: GearSide::First,
        },
        NameTag::Thread {
            face: ThreadFace::Root,
            turn: 3,
        },
    ];
    let whole = [
        NameTag::SplitPiece { index: 3 },
        NameTag::Twin { index: 3 },
        NameTag::SplitOff {
            side: SplitSide::Front,
            index: Some(3),
        },
    ];

    let mut seen = BTreeSet::new();
    let kept = kept.map(|tag| (tag.clone(), tag));
    for (tag, left) in numbered.into_iter().chain(kept) {
        seen.insert(place(&tag));
        assert_eq!(
            name(5, tag, Vec::new()).unnumbered(),
            name(5, left, Vec::new())
        );
    }
    let first = || name(5, NameTag::FilletFace, Vec::new());
    for tag in whole {
        seen.insert(place(&tag));
        let piece = name(6, tag, vec![first()]);
        assert_eq!(piece.unnumbered(), first());
    }
    assert_eq!(seen.len(), KINDS, "a kind of name is missing");
}

fn wall(center: u32) -> TopoName {
    let section = 0;
    name(5, NameTag::HoleWall { center, section }, Vec::new())
}

#[test]
fn parents_lose_their_numbers_too_and_sort_anew() {
    let floor = || name(4, NameTag::FaceAmong { index: 0 }, Vec::new());
    let rim = |center, index| {
        let piece = name(9, NameTag::SplitPiece { index: 1 }, vec![wall(center)]);
        name(7, NameTag::EdgeBetween { index }, vec![piece, floor()])
    };
    let left = name(7, NameTag::EdgeBetween { index: 0 }, vec![floor(), wall(0)]);
    assert_eq!(rim(2, 1).unnumbered(), left);
    assert_eq!(rim(5, 0).unnumbered(), left);
    let split = name(9, NameTag::SplitPiece { index: 1 }, vec![wall(2)]);
    assert_eq!(rim(2, 1).hole(), Some(&wall(2)));
    assert_eq!(split.hole(), Some(&wall(2)));
    assert_eq!(wall(2).hole(), None);
}

#[test]
fn a_name_lists_the_copies_it_is_part_of_the_outermost_first() {
    let copy = |step, index, of| name(step, NameTag::PatternInstance { index }, vec![of]);
    let grid = |row, column| copy(8, row, copy(7, column, wall(2)));
    let between = name(
        9,
        NameTag::EdgeBetween { index: 1 },
        vec![copy(6, 5, wall(1)), grid(3, 4)],
    );
    let of = |copies: [(u128, u32); 3]| copies.map(|(step, n)| (Uuid::from_u128(step), n));
    assert_eq!(between.copies(), of([(6, 5), (8, 3), (7, 4)]));
    assert_eq!(wall(2).copies(), []);
    assert_eq!(grid(3, 4).first_copy(), grid(1, 1));
}
