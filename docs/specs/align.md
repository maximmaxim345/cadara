# Align: move a body by a face or round edge

Scope: the Type `Align` of the Move step of a Part. It turns and shifts a
body so that a face or round edge of it lies on another face, a round edge
or a plane, like Fusion's Align. The case it exists for is an imported
circuit board that lies at some angle and has to be set level.

Builds on: the Move step (`steps.md`), the snaps of joints
(`joint-alignment.md` section 1 and `joint-snaps.md`), picking
(`picking.md`), stable names (`naming.md`).

## What the user does

1. The Move dialog starts with a Type row, `Free move` and `Align`. Free
   move is the Move there was before, with its numbers and arrows, and stays
   the start value. The tool search also lists `Align`, which opens Move as
   an Align.
2. Align shows, top to bottom: Body, From, To, the origin planes XY, XZ and
   YZ, and Offset with Flip beside it. The arrows of Free move are gone.
3. From takes a point on the body that moves. The face under the cursor
   offers the snaps the Joint dialog offers there, as hollow markers with the
   name of the one a click takes: the middle of a face, the center of a hole
   or round edge, the end of a cylinder, the middle of the axis of a
   cylinder or cone, the middle of an edge, a corner.
   While Body is empty, From fills it with the body it was picked on.
4. Picking then goes on to To. It takes the same snaps on another body, and
   beside the model a shown datum plane or an origin plane. The three
   buttons take an origin plane too, also one the model hides, and the
   Design tree row of a datum takes that datum.
5. With both picked the preview shows the body in its new place at once.
   While Body, From or To picks, the body shows where it was before the step.
   The body is light orange then with the picked face or edge of From in
   strong orange, To is blue, and a dot marks the point of each
   (`picking.md`, "How picks look").
6. Offset leaves a gap in mm between the two, away from To. A negative one
   goes into it. Flip turns the body over, so both sides look the same way.
   While a pin seats in a hole, "Seated in the hole" stands beside Flip,
   also in the tip of the step's row when it has no error or warning. With
   Flip the pin points out of its hole. Then, or when nothing seats, nothing
   is said of a hole, like for a joint (`joint-snaps.md`). There is no warning
   when that changes.
7. Accept waits with the prompt of the first empty field ("Pick a face or
   round edge of the body to move.", "Pick where it goes: a face, a round
   edge or a plane.").
8. A flat face, round edge or round face selected before `Align` opens fills
   From. With two selected the one clicked first is From, and the one
   clicked last is To when it lies on another body. A selected datum plane
   fills To too. A round face stands for its end nearest to the click when
   it ends there on a whole circle, so a peg and a hole selected by their
   walls seat, otherwise for the middle of its axis. Dropping a selected
   face again leaves the order of the others.

## Where the body lands

Each pick is a point with a direction, the frame a joint uses for the same
snap (`joint-alignment.md` section 1). A face, and a hole or edge picked on
it, looks out of the material. A plane looks along its normal, XY up, and
its point is its origin, the middle of its square in the view.

The axis of a round face has no outside to look to, so the pick stores the
end it points to: the face that meets the wall there. Every later build
points the axis at that face, or at where its plane cuts the axis when the
two no longer touch. The body then keeps standing on the same end when it
tilts past level, and when the same hole is cut with another extent or
drilled from the other side. Only the pick chooses the end, a build never
does:

1. A face of a step older than the wall goes first, such as the top of the
   plate a hole goes through. The faces and edges of the wall's own step can
   change places or go when that step is edited, like the floor of a blind
   hole that is made to go through.
2. An open end goes before a closed one, else the end the kernel's own axis
   runs to.
3. Where one face meets the wall at both ends, like a hole across a round
   bar, the pick stores the edge there instead.

When neither end has such a face or edge, the kernel's own direction counts.
It also counts when the stored one is gone, and the step then warns "The end
a picked axis points to is gone, check which way it looks." with Pick again.

The pick that lays an axis on something sets Flip once so that the body
makes the smaller turn, and the step saves that Flip. Another pick in its
place takes it off again, and clicking the axis the field holds leaves both. A
joint turns the axis to the part's +Z side instead.

1. The body turns until the direction of From is opposite to that of To,
   like two faces that touch. With Flip both look the same way.
2. It turns by the smallest angle that does this, about the point of From.
   It never spins about the direction of To on top of that.
3. It shifts until the point of From lies on the point of To, Offset away
   from it.

![An imported board at an odd angle, the middle of its bottom picked as From, the preview after XY as To, and the board level on XY](../screenshots/align.png)

Two flat faces that touch could still slide and spin on each other. Rules 2
and 3 settle both: no spin, and point on point. A board that lies 20 degrees
off keeps the heading it has. It does not turn square to an axis, because no
pick says which one.

| Picked | Result |
|---|---|
| The bottom of a tilted board, then XY | The board lies level on XY, the middle of its bottom at the origin |
| The same with Offset 3 | Level, 3 mm above XY |
| A corner of its bottom, then XY | Level, that corner at the origin |
| A screw hole on its bottom, then the top of a post | Level on the post, hole over the middle of the post |
| The bottom of a peg by its wall, then a hole by its wall near the bottom | The peg in the hole, ends flush |

- When the body has to turn right over (within a thousandth of a radian of
  180 degrees, 0.06 degrees) every axis across is about as short a way, and
  a tiny tilt would pick one at random. It then turns about the X direction
  of To: the X axis of an XY or XZ plane, the Y axis of YZ, and for a face
  the X axis of the part laid onto it, Y where the face looks along X.
- A pin's end seats in a hole's end that is at least as wide, exactly when a
  joint seats it (`joint-snaps.md`), so both look the same way there. Flip
  turns that round too.
- The closed end of a blind hole seats nothing. A pin whose end is laid on a
  flat floor stands on it inside the hole, and the dialog says nothing of a
  hole, like a joint does.

## How it differs from a joint

- A joint holds two placed parts of an Assembly together as long as it
  exists, and the parts move along it. An Align happens once, at its place
  in the history of a Part. Steps before it see the body where it was, steps
  after it where it went.
- It still follows its picks. When a step before it changes the size or
  place of a picked face, the next build aligns the body to where the face
  is then. Moving the body or the target in a later step doesn't bring Align
  back.
- It has no angle of its own. A Free move after it turns the body further.
- It never moves the body of To.

## Errors

The status block names the field, with Pick again.

| Cause | Text |
|---|---|
| From lies on another body | "From: This is on another body. Pick a face or round edge of the body that moves." |
| To lies on the moved body | "To: This is on the body that moves. Pick a face or round edge of another body, or a plane." |
| The face or edge is gone, or changed so that it has no such point | "From: The picked face or edge is no longer there. Pick it again." and the same for To |
| The datum of To is gone or failed | "To: The picked plane is no longer there. Pick it again." |

The body stays where it was when Align fails. A pick found again by its
neighbors or its position warns like every pick (`steps.md`).

## What is saved

```rust
// modeling-module/src/operation/move_body.rs
pub struct MoveBody {
    pub body: Option<BodyId>,
    pub pivot: [f64; 3],
    pub placement: Placement,
    /// The Type Align with its inputs, `None` for a Free move.
    pub align: Option<Box<Align>>,
}

pub struct Align {
    pub from: Option<AlignPick>,
    pub to: Option<AlignTo>,
    pub flip: bool,
    pub offset: f64,
}

pub enum AlignTo { Snap(Box<AlignPick>), Plane(SketchPlane) }

/// A joint snap on the Part itself.
pub struct AlignPick {
    pub at: SnapGeometry,
    pub on: Option<Box<TopoRef>>,
    /// The face or edge at the end the axis of a round face points to.
    pub toward: Option<Box<TopoRef>>,
}

pub enum MoveBodyChange { ..., SetAlign(Option<Box<Align>>) }
```

- `align` is left out when it is `None`, so a Free move saves as before and
  one saved before reads as a Free move. Older builds refuse the file by the
  modeling version (`saved-format.md` section 2).
- `placement` stays stored under Align and moves nothing, so a switch back to
  Free move brings its numbers back, with the expressions behind them. A
  switch to Free move drops the picks, Flip and Offset with its expression.
- The place the body went to is not stored. Every build finds it from the
  picks, so the rules above belong to the saved format.

## Decisions

- Type instead of a tool of its own: both answer "put this body there", and
  the toolbar is full. The search finds it by its name.
- All snaps of a joint, not only middles: the point decides where the body
  lands, and a corner or a screw hole is what a user knows about a board. A
  snap also means the same in both workspaces.
- The origin of a plane instead of the clicked spot: a click on empty space
  has no exact place, and the origin is the one point of a plane a user can
  name.
- Not turned square to an axis: no pick asks for it, and a rule that guesses
  which edge should be straight would jump when the board changes.

## Left out

- An angle about To, a second pair of picks that sets the heading, and
  several bodies in one Align.
- Aligning by sketch points and lines.

## Debug driver

`msg mtype:<free|align>` switches the Type, `msg field:from` and
`msg field:to` pick into the fields, `msg clear:from` and `msg clear:to` empty
them, `msg plane:<xy|xz|yz>` puts an origin plane into To, `msg flip` toggles
Flip and `msg value:offset=<mm>` sets Offset. `msg add:align` opens Move as an
Align.

## Acceptance

1. An imported board at an odd angle, its bottom picked, then XY: level on
   XY, the middle of its bottom at the origin.
2. A peg and a plate with a hole that fits, both picked by their walls,
   before or after the tool opens: the peg seats in the hole. A peg too wide
   stands on it. The dialog and the row's tip say which.
3. A size change of the steps before moves the picked faces, and the body
   follows.
4. A lying peg and a lying cone picked by their axis, 0.1 degrees either
   side of level: they stand on the same end, and a body laid on that axis
   lands on the same side.
5. A plate with a hole cut at Distance -8, a block laid on the hole's axis,
   then the cut set to All, To next or To face, or the hole drilled from the
   other face: the block stays on its side, without a warning.
6. Each error of the table shows on its field, and the body stays.
7. Wide window and 390 x 844: picked by finger and by mouse, screenshots.
