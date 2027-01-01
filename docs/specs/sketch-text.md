# Sketch text: letters to engrave or raise

Scope: the Text drawing tool and its dialog, the letters a sketch stores as a
text, how they are picked and built, the four fonts the app brings and font
files of the user.

Builds on: splines as region sides (`sketch-splines.md`), sketch patterns and
their copies (`sketch-patterns.md`), stable names (`naming.md`), attachments
(`attachments-and-step-import.md`).

## What the user does

1. Presses `Text`, the last button of the Draw group (no key).
2. Clicks where the text starts, or an arc or spline for it to follow (see
   Along an arc or a spline). A level dashed line starts at the click and the
   Text dialog opens in place of the Sketch dialog with the cursor in its
   text field, on a phone with the system keyboard. The tool hands back to
   Select.
3. Types. The letters show in the sketch with every key, and the dashed line
   of a new text is as long as they are.
4. Sets the rest, then Accept:

```
┌ Text 1 ───────────────────────┐
│ Set the values, then Accept.  │
│ Text                          │
│ [ Screws M4                 ] │
│ Font                          │
│ [Sans|Serif|Stencil|Mono]     │
│ [Brand.ttf]                   │
│ [Open a font file]            │
│ Height  [ 10 mm             ] │
│ Align on the dashed line      │
│ [Left|Center|Right]           │
│ Stands                        │
│ [On it|Middle|Under]          │
├───────────────┬───────────────┤
│    Cancel     │    Accept     │
└───────────────┴───────────────┘
```

- Height is that of a capital letter, 10 mm at first, and takes a formula or
  parameter like every number. A digit typed outside the text field goes into
  it, as into a step dialog's first number.
- Align places the letters along the dashed line, which matters once it is
  longer or shorter than they are. Stands puts them on the line, puts the
  middle of a capital on it or hangs them under it.
- Accept keeps the text as one undo step with the click that placed it.
  Cancel, Undo and Esc on an unchanged dialog take a new text back, and leave
  an edited one as it was. Esc on a changed dialog says that the changes stay
  open. Accept waits with "Type the text." while the field is empty.
- A double-click on a letter with Select opens the dialog again, and so does
  `Edit text` on the suggestion bar for a selected text. The line of a text
  that was there before keeps its length.

Along an arc or a spline:

- A click on an arc, a spline, the offset copy of a spline or ellipse or a
  projected curve with the Text tool makes no dashed line. The text stands on
  that curve, centered along it, and reads from left to right where the click
  was: over an arch it stands outside, in a bowl inside. That side is saved with
  the text, which stays on it however the curve is dragged.
- `On the other side of the curve` in its dialog turns it round: it runs back
  along the curve on the other side. Align goes along the curve. For a closed
  spline that starts and ends at its first point.
- Each letter keeps its shape and stands upright over its middle, as far from
  the next along the curve as on a line. On the inside of a tight curve
  letters come close or overlap and then build as one.
- A text longer than its curve goes on round the circle of an arc, straight on
  past the ends of an open spline and on round a closed one.
- Dragging a letter drags the curve. Deleting the text leaves a curve that is
  no line, deleting the curve deletes the text. So does deleting the Mirror or
  Offset that made the curve, or the curve it copies. Each says "Deleted Text 1
  with the curve below. Undo brings both back." Delete on a copy changes
  nothing and says whose copy it is.
- The value of an Offset shows beside the letters on its copy, past the copy or
  past its source when they leave no room between the two.

Afterwards:

- The dashed line is a construction line with a Horizontal. Turning it,
  dimensioning it, putting its middle on the origin or making it Parallel to
  an edge takes the text with it. Dragging a letter drags the line.
- A click on or in a letter picks the whole text, a curve under the cursor
  first. Deleting a text deletes its line too while nothing else is built on
  the line. Deleting the line deletes the text and says "Deleted Text 1 with
  the line below. Undo brings both back."
- Mirror, Linear and Circular copy a text and its line. A mirrored text reads
  backwards, as a stamp needs. A copy opens the pattern's dialog.
- The letters of a text lie over the other curves and cut nothing below them.
  A plate with a text on it extrudes as one plate, All and `Finish and
  extrude` leave the text out while curves close an area, and fill the letters
  when there are none.
- In Extrude, Revolve and Sweep one click on a letter picks the whole text,
  whatever it says later. Opened after a sketch whose only content to build
  from is one text, they start with that text picked. A letter within an area picked with it is part of
  that area, and one across a slot or hole of the area bridges it. What else
  is picked in a sketch never turns into a letter that lies over it.
- A changed or added letter keeps the faces of all letters unlike it, so a
  Fillet on them holds without a warning. Equal letters are told apart by
  their order alone: an E added in front of another E takes its faces and the
  Fillet on them, and the last E of the text gets new ones.
- Another font gives every letter new faces, and a Fillet on the old ones asks
  for its edges again.
- A step that picked a text fails once the text is deleted, and builds nothing
  in its place. Undo brings both back.

What a user reads:

| The user tries | They read |
| --- | --- |
| a letter the font lacks | "Sans has no letter ☃ (U+2603). It is left out." below the text field |
| Trim, Extend or a constraint on a letter | "The letters of a text move with the line below them. Work on that line instead." |
| Offset on a letter | "Offset can't follow letters. Text 1 is left out." |
| to build a step whose text was deleted | "A picked text was deleted from its sketch. Undo that, or pick the regions again." |
| Height 0 | "Height: Type a height above 0." above the footer, Accept waits |
| a file that is no font | "Notes.txt can't be used. It is no TrueType or OpenType font." |
| a font of pictures | "Emoji.ttf can't be used. Its letters are pictures, not outlines." |
| a font that may not be passed on | "Brand.ttf can't be used. Its maker doesn't allow passing it on, and a project carries its fonts to everyone who opens it." |
| a font for viewing and printing only | "Brand.ttf can't be used. Its maker allows it only for viewing and printing, and a project carries its fonts to everyone who opens it." |
| a file above 50 MB | "Brand.ttf can't be used. It is larger than 50 MB." |
| a font that would keep the app busy | "Brand.ttf can't be used. Its letters are damaged or take too long to work out." |

## Fonts

`crates/sketch-text` holds four fonts as files, so a project looks the same on
every computer and in the browser: Fira Sans SemiBold as Sans, Source Serif 4
Semibold as Serif, Allerta Stencil as Stencil, whose letters keep their
insides when cut through, and Share Tech Mono as Mono. Each has its license
beside it. A release carries the licenses (`ci/release-notices.sh`), and so do
the deployed web app in its folder `licenses` and the one file build of
`cargo make bundle-web` in its page. A font file never changes, which
`crates/sketch-text/tests/letters.rs` holds by a hash of each.
Letters stand at the distances the font gives them (kerning and ligatures
included). A line break is no letter. A text is one line.

`Open a font file` below them takes a `.ttf`, `.otf` or `.ttc` file, of a
collection its first font and of a variable font its default style. The file is
an attachment of the project, stored once however many texts use it, and goes
with the project, its duplicates, an invitation and the `.hinagata` export. The
dialog says so while such a font is chosen: "The font is saved in this project
and goes to everyone you share it with." The dialog offers the font files of
the part's texts and those opened since its tab opened.

- The file joins the project when the sketch is accepted, and only when a text
  uses it then. A draft the app reopens after it quit or crashed still names a
  font opened in it but no longer has the file: its letters are gone and the
  sketch says so, until the file is opened again.
- A font notes who may pass it on (`fsType` of its `OS/2` table). One marked
  restricted, or whose outlines may not be passed on, is refused. So is one for
  viewing and printing without a note that files with it may be edited, since a
  project is always open to edits.
- A file above 50 MB (`LARGEST_FILE`) is refused before it is read.
- A small file can ask for hours of work: letters made of letters made of
  letters, or rules that set off each other. `crates/sketch-text/src/work.rs`
  counts it before it is done. A letter of more than 1,000 parts or 20,000
  points counts as one the font lacks, and so does every letter after a text
  holds 20,000 parts or 1,000,000 points. A font whose H is over it, or whose
  rules may take more than about six seconds for 500 letters, is refused. The
  limits belong to the saved format, as a lower one would take letters out of a
  saved part.
- Capital letters are measured on its H, without one its noted height counts,
  and without that seven tenths of its size.
- A font that isn't there, as while a shared project still loads, fails the
  sketch: "The font Brand.ttf is not here yet, so Text 1 can't be drawn. If it
  doesn't arrive, open the file again in the text's dialog." Its
  letters are not drawn, no other font stands in, and a step that picks them
  doesn't build ("Sketch 1 failed, so Extrude 1 can't build."). Both come back
  by themselves once the file arrives. A damaged file says "can't be read".

## What is saved

- `SketchEntity::Text` with a `SketchText`: the line, arc or spline it stands
  on, what it says, its font, height, `TextAlign`, `TextPlace` and whether it is
  `turned` to the other side of its curve. No outline is saved.
- `SketchFont::File` holds the id of the attached font file and its name.
- `SketchChange::SetText` changes one field, so two people changing the words
  and the height of one text keep both. Of two that change the words the later
  one stays. One who deletes the line deletes the text.
- `Input::TextHeight` is the formula of a height.
- A picked text is a `RegionRef` whose key has the text itself as its only
  boundary (`RegionKey::of_text`), so it means all of its letters whatever
  they are.

## How it is built

`sketch_text::set` lays the letters out in font units with `harfrust` and
reads their outlines with `skrifa`, both pinned to one version as an update
could move letters of saved projects. `crates/replay-check/tests/texts.rs`
holds the outlines of a text in each font bit for bit, on every platform and
on the web. Overlapping outlines of a letter are joined into areas with holes,
and smooth runs of font curves into one side, which keeps a letter to a few
faces.

An own font is read through `ProjectInputs::attachment`, and only a text with
one looks a file up. `HeldFiles` carries the files of a drawn sketch to the
parts of the view that run away from the project, equal while it holds the same
ones. `OwnFont` is checked once per file (`Attachment::memo`).

`TextPath` is what a text stands on: a line, an arc or the curve of a spline
with its length, measured with a five point Gauss rule on four parts of each
cubic piece. `SketchText::placed` puts the letters on it. A side is named by a hash of the
text and its font, the letter, which of its kind it is in the text and its
number in the outline (`side_id`). So a changed or added letter renames no
letter unlike it, and the copies a pattern makes share no name.
`profile.rs` keeps the letters in `Profile::texts` beside the regions of the
curves, with a box around each that a click tests first.

## Acceptance criteria

- `crates/sketch-text/tests/letters.rs`: heights, spacing, holes, missing
  letters and the count of sides.
- `crates/sketch-text/tests/own_fonts.rs`: letters from a file, damaged files
  and the note on passing a font on.
- `crates/sketch-text/tests/heavy_fonts.rs`: small files that ask for hours of
  work, each built in the test and with a time limit.
- `crates/modeling-module/tests/text_on_curves.rs`: letters along arcs and
  splines, turned, mirrored and longer than their curve.
- `crates/modeling-module/tests/own_fonts.rs`: a font from a file, a missing
  and a broken one, who looks files up and when the view reads them again.
- `crates/modeling-module/tests/sketch_text.rs`: where letters stand, the cut
  volume, names after a change, picks, copies, two writers and formulas.
- `crates/cadara/tests/sketch_texts.rs`: the tool, the dialog, picks, drags,
  deletes and refusals through the view.

## Out of scope

- Text along a circle or an ellipse, which an arc can stand in for, several
  lines in one text, the other styles of a variable font, and turning a text
  into curves.
