# Thread

Status: built after 0.1.

Scope: the Thread step of a Part. It cuts a real metric screw thread
into the side of a rod or the wall of a hole, so a printed screw turns
into a printed nut, or raises the thread of a jar lid on a neck and in
its lid. A threaded Hole (`hole.md`) only marks its walls and stays the
normal case for a metal screw, since a mark costs nothing to build. Make
printable in its dialog turns the mark into a real thread, and a marked
wall that gets a Thread shows the real one instead of the mark.

Builds on: the size table of `hole.md`, the step dialogs (`steps.md`), the
selection seeding (`picking.md`), face names (`naming.md`) and the checked
boolean of `coil.md`.

## What the user does

1. Thread sits in the Create group after Hole, in the toolbar and the
   tool gallery. The tool search finds it by its name and by "screw",
   "bolt", "nut", "tap", "helix", "modeled thread", "jar", "lid" and
   "bottle". It is greyed with "Make a body first" while the part has
   none. It has no key. With a round face selected it is the first
   action of the suggestion bar.
2. The dialog shows, top to bottom:
   - Faces, picking round faces only: the side of a rod or the wall of a
     hole. A click on another face picks nothing.
   - Type, segment buttons Screw and Jar lid. A jar lid takes the size of
     its wall, so it shows no Size and no Diameter.
   - Size, the list of `hole.md` from M1.6 to M36 with Custom first. Each
     entry shows its pitch.
   - Diameter and Pitch (mm), typed with Custom. With a size they show its
     numbers greyed, in the same place.
   - Extent, segment buttons Whole face and Distance, with Flip beside
     them.
   - Length (mm), typed with Distance.
   - Play (mm), from 0 to 1, with the line "Give both halves the same play.
     With a bought screw or nut enter double." A jar lid shows only its
     first sentence.
   - Left hand.
   - What to make the other half of, like "The other half: an 8.5 mm hole
     with an inside thread, M10." (below).
3. Several faces share one step, like the four holes of a plate. Each is
   threaded from its own free end, outside or inside as it is.
4. The first face picked fits the numbers to it:
   - A hole marked as threaded hands over its thread.
   - Else a rod gets the screw nearest to its diameter and a hole the one
     whose tap drill is nearest, when it lies within a quarter of the pitch.
     A 10 mm rod and an 8.5 mm hole both give M10.
   - Else Size is Custom, with the pitch of the nearest screw.
   - Extent is Whole face up to twice the diameter, and Distance of twice
     the diameter on a longer one. Switching to Distance by hand starts at
     one diameter, or at the length it had before.
   - A wall wider than 36 mm that fits no screw and has no marked thread
     becomes a Jar lid, with a pitch of 3 mm for a neck up to 30 mm, 4 mm
     up to 60 mm and 5 mm above. A hole takes the pitch of the neck it goes
     on, so its limits are 31.8 and 62.4 mm.
   - The Distance of a jar lid is 2 turns on a neck. In a hole it ends half
     a pitch before the bottom, and is at least 2 turns. A shorter wall
     gets Whole face.
   A kind, size, diameter or pitch chosen by hand before that stays, and
   so does an extent or length. The rest still follows the face.
   Choosing the other Type fits the numbers anew for that kind, but for
   an extent, length or play chosen by hand, and an expression in a number
   it fits goes. Undo takes back a choice by hand with its number.
5. Play starts at 0.15 mm for a screw and 0.2 mm for a jar lid, and after
   that at the play of the last thread of that kind accepted, since it
   belongs to a printer rather than to a part.
6. A screw's Diameter is the nominal one, the outer diameter of the
   screw, for both halves. The step turns the wall to the size the
   thread needs, so a rod 0.2 mm too thick or a hole 0.2 mm too narrow
   comes out right. M10 with 0.15 mm of play makes a rod 9.7 mm thick.
7. The thread starts at the end of the face that is free, and at the upper
   one when both are. Flip starts it at the other. It counts from the end
   the step chooses, so a head an earlier step adds later can move a flipped
   thread to the other end.
8. While the dialog is open the view shows the thread itself, its cut faces
   tinted red, or the raised ridge of a jar lid tinted green. The part under
   a thread that removes little is easier to read
   this way than under the material taken away. It stays on while Faces
   picks, and clicks land on the walls as they were before the thread.

## From a hole

`Make printable` stands under Threaded in the dialog of a threaded hole. It
accepts the hole and opens a new Thread with the wall of every bore the
step drilled, their copies in later patterns included, and with the size of
the hole. It is greyed while the hole can't be accepted, and while the tree
is rolled back to before the hole, since the thread would go before it. The
line under it then says "The tree is rolled back to before this hole. Roll to
end first."

- A wall the edge of the part cuts open takes no real thread, so it is left
  out while the hole has others. So is the outside of the tube a Shell leaves
  around the hole.
- The hole and the thread stay two steps with an undo step each. Cancel in
  the Thread dialog keeps the hole.
- Once a Thread cuts one of the walls the button reads `Edit printable
  thread` and opens that step. A suppressed Thread doesn't count.
- The Thread never follows the hole on its own. A hole whose size differs from
  its Thread, or with a wall the Thread doesn't cut, like one more place or
  copy, says so under the button: "The printable thread is still M10 and
  leaves out a hole. Edit it to match." `Edit printable thread` then opens the
  step with the size and the walls of the hole filled in as one edit, which
  Undo and Cancel take back. A custom size and a jar lid stay as they are.
- While the hole still builds the Thread dialog is already open. The walls
  come once the hole is there, unless a face was picked by then or the build
  was stopped. A hole that
  left no wall says "The hole left no wall to thread. Pick a round face."

## A click on a thread

A thread has hundreds of faces, and nobody means one of them. So a click on
its crests, flanks, groove or tapered ends picks the whole thread, which
hovers and lights as one, and its edges don't pick on their own. The 45 degree
step to a shank belongs to it. The shank itself and the flat steps at its ends
stay faces of their own.

- The pick stands for the wall the thread was cut into, so it gives the axis
  of the rod or hole to an Axis field or a joint, and it survives a change
  of the thread.
- Two threads on one wall pick apart, each with the strips of the wall between
  its own turns. A thread that a later cut leaves on two pieces is one pick on
  each piece.
- The suggestion bar names it, like "Thread M10 x 1.5" or "Jar lid, 4 mm
  pitch", and offers `Edit thread` and Measure. A double click opens the
  Thread step too, also on the copy of a pattern.
- A click just beside a thread takes it like it takes a near edge, and the
  pick list (`picking.md`) offers the face behind it. In a field that takes
  faces alone that click takes the face behind it.
- A joint first takes the rim of the face under the cursor, like the lead-in at
  the end of a bolt (`joint-snaps.md`), else the axis of the thread.
- A box takes a thread as one pick.
- A Pattern opened with a thread selected repeats both the step that made
  its wall and the Thread step.
- A field that picks features still takes the step of the face clicked: the
  crest gives the rod or hole, the groove the thread. Fillet and Chamfer take
  the single edges and say why they can't round them. The faces a sketch
  projects are single ones as well.

## Lines in the dialog

| When | Line |
|---|---|
| More than the depth of the groove is turned off each side of a rod | This face is 16 mm wide, so 6.3 mm is turned off for M10. |
| The same for a hole | This hole is 4 mm wide, so it is widened by 4.68 mm for M10. |
| The diameter is below 6 mm | Too fine for most printers. Use M6 or larger, or a heat-set insert. |
| The play is above a fifth of the pitch | With this much play a screw and its nut barely hold. Enter less play. |
| The play of a jar lid is above a tenth of the pitch | With this much play a lid barely holds. Enter less play. |
| 30 turns or more | This thread has 40 turns, so every change takes some seconds. |

These are info lines: they don't mark the step. The widths in them follow the
document's length unit.

A hole as wide as a screw takes a larger one, so while the size is the one
it was fitted to, the line under Size reads "A 10 mm hole fits M12. M10
needs 8.5 mm." and for a hole of no size "An 8 mm hole fits no size in the
list. M8 needs 6.8 mm." Else that line tells where the pitch comes from.

Both widths are shown in the units of the document.

The last line of the dialog names the other half, so a neck and its lid or
a rod and its hole fit without looking anything up:

| The thread | Line |
|---|---|
| Screw on a rod | The other half: an 8.5 mm hole with an inside thread, M10. |
| Screw in a hole | The other half: a 10 mm rod with an outside thread, M10. |
| Jar lid on a neck of 45 mm | The other half: a 47.4 mm hole in the lid with the same pitch and play. |
| Jar lid in a hole of 47.4 mm | The other half: a 45 mm neck with the same pitch and play. |

A custom screw names its diameter and pitch instead of a size, and its hole is
narrower than the rod by the pitch. A left handed thread adds "left hand", as
in "M10, left hand." The width is in the units of the document and counts with
what the expressions of the step give now. The line is a rule, not a link: it doesn't
follow when the other part changes. It is left out while no face is picked and
while the picked faces need different other halves.

The errors:

| When | Error |
|---|---|
| A face is gone | A picked face is no longer in the model. Pick the faces again. |
| A face isn't a cylinder | A thread needs a round face, like the side of a rod or the wall of a hole. Pick the faces again. |
| Less than 55 % of a turn is there | A picked face goes only partly around. Pick the side of a whole rod or hole. |
| A rod is thinner than the thread by more than half its depth | The face is too thin for this thread. Pick a smaller size. |
| A hole is wider by as much | The hole is too wide for this thread. Pick a larger size. |
| The groove would reach the axis | The pitch is too coarse for this diameter. Enter a smaller pitch. |
| Under 2 turns, or both ends run into each other | The thread is too short for its pitch. Make it longer or enter a smaller pitch. |
| Over 100 turns | The thread has more than 100 turns. Make it shorter or enter a larger pitch. |
| A rib, a key or another solid part stands on the wall where the thread runs | Something stands on the face where the thread runs, like a rib or a key. Set a Distance that ends before it, or put this step before the one that adds it. |
| The groove opens into a bore, a socket or a side of the part behind the wall | The groove cuts through the material behind the face. Pick a smaller size, leave more material there, or chamfer the end after the thread. |
| A jar lid of under 1 turn | The thread is too short for its pitch. Make it longer or enter a smaller pitch. |
| The play leaves less than 0.05 P of the ridge of a jar lid | The play leaves nothing of the thread. Enter less play or a larger pitch. |
| A hole, a flat or a groove takes the wall from under a jar lid | The raised thread needs a whole wall under it, without holes, flats or grooves. Set a Distance that ends before them, or pick another face. |
| The kernel's result fails a check | The thread could not be built. Try another length or play. |

## What stays

Every saved thread is built anew from its numbers, so what shapes it stays
as it is once it ships:

- the profile and the ridge below
- the ends below: the lead in and how much deeper than the groove it goes,
  the run out over one pitch and the 0.05 P it keeps from a closed end, and
  the quarter of a pitch below which a Distance threads the whole face
- the angle the groove starts at, and the 0.5 rad from there where the
  turned faces close, since the strips of the wall are split there
- how far the ridge of a jar lid reaches below its wall and how far it is
  wound past its ends, since both set where it starts around the axis
- a wall within 0.002 mm of its size isn't turned, and one that covers less
  than 55 % of a turn takes no thread

A change is a new `ThreadKind`, or a new field that means today's shape
where a saved step lacks it. The start value of Play may change.

## The profile

With P the pitch, D the diameter, c the play and H = P cos 30 degrees, the
height of the sharp triangle of ISO 68-1:

| | Outside | Inside |
|---|---|---|
| Crest radius | D/2 - c | D/2 - 5/8 H + c |
| Depth of the groove | 17/24 H, 0.613 P | 5/8 H, 0.541 P |
| Width of the groove at the crest | 7/8 P | 3/4 P |
| Flanks | 30 degrees off the plane across the axis | The same |

Play moves each half across the axis as a whole. Two halves with the same
play c are 2c apart across the axis, and exactly c at right angles between
their flanks, the tightest place, while the nut sits in the middle.

The groove starts at the angle a coil about the same axis starts at
(`coil.md`), measured where the thread starts. The left handed thread is
its mirror image.

## The ridge of a jar lid

A neck is too thin to cut into, so a jar lid is a ridge raised on the wall,
which keeps its size. With P the pitch and c the play, seen in a plane
through the axis:

| | |
|---|---|
| Height above the wall | 0.3 P - c |
| Width at the wall | 0.8 P - 2 c |
| Flanks | 45 degrees, which should print without support |
| Tip | 0.2 P wide, its corners rounded with a radius of 0.1 P |
| Ends | Both rise out of the wall at 45 degrees, 0.1 P from the ends of the wall or the Distance |

The hole of the lid is wider than the neck by 0.6 P, so with play c on
both the tip of each ridge stays c away from the other wall, the
tightest place, and the flanks 1.4 c from each other. The play moves the
ridge into its wall, so it gets lower and narrower.

A closed lid holds where its ridge pulls against the ridge of the neck.
With 2 turns on the neck one whole turn holds when the thread in the lid
ends half a pitch before its bottom. Where it ends 2 pitches before it,
none holds and the lid turns freely.

A ridge that reaches another wall of the same part across a narrow gap,
like a collar around the neck, joins it. A lid has no room there anyway.

## The ends

| The end of the face | What the thread does |
|---|---|
| Free: the part ends in a flat face | A 45 degree lead in, 0.05 P deeper than the groove |
| A chamfer deeper than that lead in | The thread runs out through the chamfer, with no lead in of its own |
| A head, a shoulder, the bottom of a hole, or the wall goes on after a Distance | The groove rises out of the wall over one pitch, and the turned part ends in a 45 degree step |

A Distance that would leave less than a quarter of a pitch of the face
threads all of it.

These are the ends of a screw. A jar lid ends as above on every wall, and
its Distance is taken as it is.

## How it builds

For each wall the step makes one tool: a turned ring that takes the wall to
size with its lead ins, joined with the groove. The groove is the profile
swept by the sweep of Coil, longer than the thread at both ends, cut to
length by a second turned ring, so no flat end of the sweep is ever left in
the part. Each solid then goes through one checked boolean with the tools of
its own walls, so a screw and its nut can be picked in one step, and another
body that reaches into the thread keeps its shape.

A jar lid is one tool as well: the ridge swept the same way, reaching
0.05 P below the wall, cut to length by a turned ring and joined with
the solid of its wall. A side of the ridge below the wall that shows in
the result means there was no whole wall under it.

What is checked, each failing the step rather than showing a wrong shape:

- The groove has the volume its profile and length give, within 0.1 %.
- The boolean passes the checks of Coil: validity, the volume removed
  against points spread through the tool and against the shared volume.
- Every face of the result comes from the part or from the thread. What
  stands on the wall would keep a face of the tool instead.
- The groove is there, and it doesn't meet a face that looks away from the
  wall, like the bore of a tube. A face that crosses the wall may meet it,
  like a cross hole, a flat or a keyway.

A pattern repeats a thread together with its hole or rod, and a mirrored
copy is left handed. What isn't checked is how much material stays below
the groove, so in a thin tube only a skin may be left. Whether that holds is
the user's choice.

Threading both halves takes about 1 s for 5 turns and 2.5 s for 20 on one
core, in the background (`background-rebuild.md`).

## Names

Each face of the thread is named by the wall it was cut into, what it is
(flank, bottom, lead in, run out, step, and for a jar lid flank, corner, tip
and end) and its turn counted from the start
of the thread. The outer strip left of the wall keeps the wall's own name,
whether it was turned or not, so what was built on the wall still finds it.
A change of size, play or length keeps every name of the turns that stay. A
wall that had several names, like a rod two steps made, hands all of them on.

An axis or a joint on the wall runs through all of its strips and sits in the
middle between the outer two. A lead in makes the wall shorter there, so with
one at a single end a joint moves by half of it, like it does for a chamfer,
and Flip moves it to the other side. Where a later step cut the wall apart, a
thread on one piece leaves what sits on the other alone.

## Tests

- `crates/modeling-module/tests/thread_step.rs`: the shape, its ends, its
  errors, its names, and screw and nut of every size and lids with their necks
  turned into each other along the thread.
- `crates/replay-check/tests/thread_fit.rs`: the same fit in the browser
  build.
- `crates/model-mesh/tests/thread_lines.rs`: which faces and edges a click
  takes together.
- `crates/cadara/tests/make_printable.rs` and `hole_sizes.rs`: the way from a
  hole to its thread, also while the hole still builds.
