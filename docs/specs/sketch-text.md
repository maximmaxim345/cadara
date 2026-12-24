# Sketch text: letters to engrave or raise

Scope: the Text drawing tool and its dialog, the letters a sketch stores as a
text, how they are picked and built, and the four fonts the app brings.

Builds on: splines as region sides (`sketch-splines.md`), sketch patterns and
their copies (`sketch-patterns.md`), stable names (`naming.md`).

## What the user does

1. Presses `Text`, the last button of the Draw group (no key).
2. Clicks where the text starts. A level dashed line starts there and the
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
| Offset on a letter | "Offset takes lines, arcs and circles. Text 1 is left out." |
| to build a step whose text was deleted | "A picked text was deleted from its sketch. Undo that, or pick the regions again." |
| Height 0 | "Height: Type a height above 0." above the footer, Accept waits |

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

## What is saved

- `SketchEntity::Text` with a `SketchText`: the line it stands on, what it
  says, its font, height, `TextAlign` and `TextPlace`. No outline is saved.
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

`SketchText::placed` puts them on the line. A side is named by a hash of the
text and its font, the letter, which of its kind it is in the text and its
number in the outline (`side_id`). So a changed or added letter renames no
letter unlike it, and the copies a pattern makes share no name.
`profile.rs` keeps the letters in `Profile::texts` beside the regions of the
curves, with a box around each that a click tests first.

## Acceptance criteria

- `crates/sketch-text/tests/letters.rs`: heights, spacing, holes, missing
  letters and the count of sides.
- `crates/modeling-module/tests/sketch_text.rs`: where letters stand, the cut
  volume, names after a change, picks, copies, two writers and formulas.
- `crates/cadara/tests/sketch_texts.rs`: the tool, the dialog, picks, drags,
  deletes and refusals through the view.

## Out of scope

- Own font files, text along an arc or a spline, several lines in one text,
  and turning a text into curves.
