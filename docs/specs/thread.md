# Thread

Status: built after 0.1. `Kind` with the raised `Jar lid`, the line naming
the other half and the button in Hole that opens this step are planned.

Scope: the Thread step of a Part. It cuts a real metric screw thread into
the side of a rod or the wall of a hole, so a printed screw turns into a
printed nut. A threaded Hole (`hole.md`) only marks its walls and stays the
normal case for a metal screw, since a mark costs nothing to build. A
marked wall that gets a Thread shows the real one instead of the mark.

Builds on: the size table of `hole.md`, the step dialogs (`steps.md`), the
selection seeding (`picking.md`), face names (`naming.md`) and the checked
boolean of `coil.md`.

## What the user does

1. Thread sits in the Create group after Hole, in the toolbar and the tool
   gallery. The tool search finds it by its name and by "screw", "bolt",
   "nut", "tap", "helix" and "modeled thread". It is greyed with "Make a
   body first" while the part has none. It has no key. With a round face
   selected it is the first action of the suggestion bar.
2. The dialog shows, top to bottom:
   - Faces, picking round faces only: the side of a rod or the wall of a
     hole. A click on another face picks nothing.
   - Size, the list of `hole.md` from M1.6 to M36 with Custom first. Each
     entry shows its pitch.
   - Diameter and Pitch (mm), typed with Custom. With a size they show its
     numbers greyed, in the same place.
   - Extent, segment buttons Whole face and Distance, with Flip beside
     them.
   - Length (mm), typed with Distance.
   - Play (mm), from 0 to 1, with the line "Give both halves the same play.
     With a bought screw or nut enter double."
   - Left hand.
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
   A size, diameter or pitch chosen by hand before that stays, and so does an
   extent or length. The rest still follows the face.
5. Play starts at 0.15 mm, and after that at the play of the last thread
   accepted, since it belongs to a printer rather than to a part.
6. Diameter is the nominal one, the outer diameter of the screw, for both
   halves. The step turns the wall to the size the thread needs, so a rod
   0.2 mm too thick or a hole 0.2 mm too narrow comes out right. M10 with
   0.15 mm of play makes a rod 9.7 mm thick.
7. The thread starts at the end of the face that is free, and at the upper
   one when both are. Flip starts it at the other. It counts from the end
   the step chooses, so a head an earlier step adds later can move a flipped
   thread to the other end.
8. While the dialog is open the view shows the thread itself, its cut faces
   tinted red. The part under a thread that removes little is easier to read
   this way than under the material taken away. It stays on while Faces
   picks, and clicks land on the walls as they were before the thread.

## Lines in the dialog

| When | Line |
|---|---|
| More than the depth of the groove is turned off each side of a rod | This face is 16 mm wide, so 6.3 mm is turned off for M10. |
| The same for a hole | This hole is 4 mm wide, so it is widened by 4.68 mm for M10. |
| The diameter is below 6 mm | Too fine for most printers. Use M6 or larger, or a heat-set insert. |
| The play is above a fifth of the pitch | With this much play a screw and its nut barely hold. Enter less play. |
| 30 turns or more | This thread has 40 turns, so every change takes some seconds. |

These are info lines: they don't mark the step.

A hole as wide as a screw takes a larger one, so while the size is the one
it was fitted to, the line under Size reads "A 10 mm hole fits M12. M10
needs 8.5 mm." and for a hole of no size "An 8 mm hole fits no size in the
list. M8 needs 6.8 mm." Else that line tells where the pitch comes from.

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
| The kernel's result fails a check | The thread could not be built. Try another length or play. |

## What stays

Every saved thread is built anew from its numbers, so what shapes it stays
as it is once it ships:

- the profile below
- the ends below: the lead in and how much deeper than the groove it goes,
  the run out over one pitch and the 0.05 P it keeps from a closed end, and
  the quarter of a pitch below which a Distance threads the whole face
- the angle the groove starts at, and the 0.5 rad from there where the
  turned faces close, since the strips of the wall are split there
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

## The ends

| The end of the face | What the thread does |
|---|---|
| Free: the part ends in a flat face | A 45 degree lead in, 0.05 P deeper than the groove |
| A chamfer deeper than that lead in | The thread runs out through the chamfer, with no lead in of its own |
| A head, a shoulder, the bottom of a hole, or the wall goes on after a Distance | The groove rises out of the wall over one pitch, and the turned part ends in a 45 degree step |

A Distance that would leave less than a quarter of a pitch of the face
threads all of it.

## How it builds

For each wall the step makes one tool: a turned ring that takes the wall to
size with its lead ins, joined with the groove. The groove is the profile
swept by the sweep of Coil, longer than the thread at both ends, cut to
length by a second turned ring, so no flat end of the sweep is ever left in
the part. Each solid then goes through one checked boolean with the tools of
its own walls, so a screw and its nut can be picked in one step, and another
body that reaches into the thread keeps its shape.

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
(flank, bottom, lead in, run out, step) and its turn counted from the start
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
  errors, its names, and screw and nut of every size turned into each other
  along the thread.
- `crates/replay-check/tests/thread_fit.rs`: the same fit in the browser
  build.
