# Interference

Scope: the Interference tool of an Assembly, which finds placed parts that
overlap. It sits beside Section and Measure (`section-measure.md`) and like
them changes no document data and saves nothing: closing it, undo and a
reopened project know nothing of it.

## Opening

- Interference is the third tool of the Inspect group, after Section and
  Measure. Tool search also finds it as "collision", "clash" and
  "overlap". It has no shortcut key.
- It is greyed while the assembly has fewer than two instances, with the
  tip "Insert two parts to check them", and while an Insert, Move or Joint
  dialog is open, with the tip those dialogs give the other tools.
- On the web it is always greyed, with the tip "Interference runs only in
  the desktop app".
- It opens the Interference panel and checks at once. Opening it closes
  Measure and the Section panel, and opening one of them, Insert, Joint,
  Move or New part, or playing a joint's motion, closes it, like those
  tools close each other. A Move dialog that a drag of a part's handle
  opens leaves it open (see "When it checks again").
- While it is open the view works as without it: orbit, select, drag a
  part, hide and show parts in the Parts panel.

## What it checks

- A part here is an instance of the open assembly: a part, one body of a
  part, an inline part, or a sub-assembly.
- The parts selected when it opens choose what it checks:
  - none: every shown part against every other one,
  - one: that part against every other shown part, or, when that part is
    hidden, every shown part against every other one,
  - two or more: only the pairs among them.
- The panel's first line says which: "Checks the 6 shown parts.",
  "Checks Pin 1 against the 5 other shown parts." or "Checks the 3
  selected parts." What it checks stays fixed while it is open, so a click
  in the view selects as usual without changing the check. To check other
  parts, close it, select them and open it again.
- Hidden instances are left out, also when they were selected, and so are
  instances the kernel can't place. A part whose own build has errors is
  checked as far as it builds, as the view shows it.
- A sub-assembly counts as one part, all of its parts together but those
  hidden inside it (`assembly.md`, section 16), and is left out with all of
  them hidden. Overlaps among its own parts show when it is opened and
  checked itself.
- A part with several bodies counts as one part. Overlaps among its own
  bodies are not listed.
- Space that two parts of a sub-assembly, or two bodies of a part, share
  counts once in a volume.
- With fewer than two parts left to check, the panel says "Show two parts
  to check them." and lists nothing. While the model that may hold them
  still builds, as in an assembly just opened, it says "The model is
  building" and checks once the model is there.

## Contact and interference

- Two parts interfere when the solid they share is on average thicker
  than 0.001 mm, its average thickness being twice its volume over its
  surface area. A thinner one counts as contact: faces lying on each
  other, an edge on a face, a pin seated in a hole of its own diameter.
- An edge or a corner that dips a few thousandths of a millimeter into a
  face counts as touching.
- A pin 0.1 mm wider than its hole shares a ring 0.05 mm thick, so it
  interferes.
- The 0.001 mm is fixed, not a setting, and doesn't follow the document's
  length unit.
- A part that is not a closed solid (a surface or an open shell from an
  import) holds no volume, so it never interferes. Crossing a solid or
  lying on one counts as touching.

## The panel

- Under the first line, the result: "2 pairs overlap." or, when none do,
  "No parts overlap.". Touching pairs add "3 pairs touch without
  overlapping." Touching pairs get no rows.
- Each overlapping pair is a row: both parts' names as the Parts panel
  shows them ("Pin 1 and Plate 1") and the volume they share, in the cube
  of the length unit (mm³) with six significant digits like Measure's
  volumes. The largest volume comes first.
- A pair the kernel can't compare, or whose shared solid it can't
  measure, is a row after the overlaps that reads
  "Can't be checked" in place of the volume. It counts neither as
  overlapping nor as touching.
- A long list scrolls inside the panel.
- Hovering a row outlines both of its parts in the hover color, like a
  hovered Joints row.
- A press on a row selects it: its parts stay outlined after the pointer
  leaves, and when one of them lies under a panel or outside the view the
  view brings both into the free area. A press on the selected row, or
  Esc, unselects it. On touch, where nothing hovers, the tap that selects
  is what outlines the pair.
- With the keyboard's ring on a row (`steps.md`, Keyboard) Space and Enter do
  what a press does.
- The footer holds Close.

## In the view

- Each overlap draws as a translucent solid in a strong red of its own,
  seen through the parts in front of it. Every overlap of the list draws
  at once.
- The view moves parts the panel covers into the free area beside it, like
  the Section panel, once per opening: when the first result of that
  opening lands or the check is stopped, at the size the panel then has. A
  result that lands in the frame the panel opens in frames at once. Nothing
  frames while the panel says "Checking", and later results of the same
  opening never frame. Selecting a row frames as described under "The
  panel". The panel coming back after a handle drag's Move dialog counts
  as an opening (`framing.md`).
- Overlaps never pick: a click on one goes to the part under it.

## Running

- The check runs on a build thread, so the view keeps moving while it
  runs.
- Only pairs whose bounding boxes come within 0.001 mm of each other are
  compared in the kernel. Parts spread out over a large assembly cost a
  box test each, not a solid comparison.
- While it runs, the panel says "Checking pair 3 of 12." above the
  overlaps found so far, and the footer adds Stop. Stop ends the check
  after the pair being compared, keeps the rows found and says "Stopped
  after 3 of 12 pairs.", and the footer offers Check again in place of
  Stop.
- With no pair to compare, the result shows at once.

## When it checks again

- When the assembly changes while the panel is open, it checks again once
  the changed assembly has built: a part moved, a joint added or edited, a
  part hidden or shown, inserted or deleted, a part edited in its own tab,
  an undo or a redo.
- A pair whose two parts kept their shape and placement keeps its result
  without a new comparison, so after one part moved only the pairs with
  that part are compared again. Their rows show at once, and the rows of
  the pairs still being compared appear as each finishes.
- That also holds after a part was hidden and shown again, after a check
  of fewer parts and after the panel was closed and opened again. The tab
  keeps the results of the last 1000 pairs compared.
- While a part or a joint handle is being dragged, the overlaps and their
  rows hide and the panel says "Checks again when the part is let go.",
  and the check runs once the drag ends.
- Opened while the parts show apart, the panel says "Checks once the parts
  stand together again." until the view draws them together
  (`assembly.md` section 12).
- Dragging a selected part's handle opens its Move dialog, which shows in
  place of the panel while the panel stays open behind it. The overlaps
  hide and the check waits until Move is accepted or cancelled, then the
  panel comes back and checks again, which counts as an opening for
  framing.
- A selected row whose pair no longer overlaps unselects.
- Closing the panel, its tab or its document stops a running check after
  the pair being compared. Opening it again checks again, reusing the
  results of pairs that are unchanged since.

## Esc

- Esc unselects the selected row, then closes the panel.
- While a handle drag's Move dialog shows in its place, Esc acts on the
  Move dialog as without the panel (`steps.md` "Esc"), and the panel comes
  back when Move is accepted or cancelled.

## Screen sizes

- The panel shows like Measure's: a floating dialog on Wide and Medium, a
  sheet on Compact and Phone (`ux-core.md` section 5.2).
- Long part names in a row shorten with an ellipsis, the volume stays
  whole.

## Left out

- Checking live while a part drags.
- A clearance check that lists parts closer than a chosen gap.
- A tolerance setting.
- Checking among the parts of a sub-assembly from its host, among the
  bodies of one part, and among the parts of a Part document.
- Running on the web.
