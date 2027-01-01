# Interference

Scope: the Interference tool of a Part and of an Assembly, which finds
parts that overlap, parts that lie closer together than a typed size and
parts that touch. It sits beside Section and Measure (`section-measure.md`)
and like them changes no document data and saves nothing: closing it, undo
and a reopened project know nothing of it.

Both documents show the same panel. What the parts are differs: in an
Assembly its instances, in a Part the rows of its Parts panel.

## Opening

- Interference is the third tool of the Inspect group, after Section and
  Measure. Tool search also finds it as "collision", "clash", "overlap",
  "gap", "clearance" and "fit". It has no shortcut key.
- It is greyed while there are fewer than two parts, with the tip "Insert
  two parts to check them" in an Assembly and "Make two parts to check
  them" in a Part. A dialog that greys the other tools of the group greys
  it with the same tip.
- It opens the Interference panel and checks at once. Opening it closes
  Measure and the Section panel, and opening one of them, Insert, Joint,
  Move or New part, or playing a joint's motion, closes it, like those
  tools close each other. A Move dialog that a drag of a part's handle
  opens leaves it open (see "When it checks again"), and so does a step's
  dialog or a sketch of a Part.
- While it is open the view works as without it: orbit, select, drag a
  part, hide and show parts in the Parts panel.

## What it checks

- A part of an Assembly here is an instance: a part, one body of a part, an
  inline part, or a sub-assembly. A part of a Part is a row of its Parts
  panel.
- The parts selected when it opens choose what it checks. In a Part those
  are the ones the Parts panel shows selected, also because one of their
  faces or edges is selected in the view:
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
- In an Assembly a part with several bodies counts as one part. Overlaps
  and gaps among its own bodies show when the part is opened and checked
  itself.
- A part edited in place inside its Assembly is checked like in its own
  tab: its own bodies, not the other placements (`edit-in-place.md`).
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

## Gaps

- `Gaps below` is the size under which a gap between two parts is listed.
  It starts at 0.2 mm and takes a length or an expression without
  parameters in the document's length unit. The tab keeps what was typed until it closes.
- A pair is listed when it neither overlaps nor touches and its smallest
  distance is below that size. A gap of exactly that size is not listed.
- The distance is the smallest between the two parts, anywhere, measured
  on the exact shapes and not on the triangles the view draws.
- Between freeform faces (a sweep, a loft, an import) the search follows
  every place that can still be closer than the best one found, so it also
  finds one tight spot in a gap that is even everywhere else. It gives up
  after 100,000 places. The row then says "At most 0.15 mm", and the pair is
  listed as long as it can lie closer than the size.
- 0 lists no gaps.
- 10 mm is the largest size. Gaps that wide say nothing about a fit, and in a
  large Assembly a larger size compares nearly every pair.
- A size that can't be read, is below 0 or above 10 mm is marked in the
  field with what it takes ("Enter a length, like 0.2 or 0.2 mm.", "Enter 0
  or more.", "Enter 10 mm or less.", the last in the document's length
  unit), and the list keeps the last size that was taken.
- A larger size compares only the pairs that came into its reach, a smaller
  one compares nothing.

## The panel

- Under the first line, the field `Gaps below`.
- Then three lists in one, each under a line that says how many it holds:
  - "2 pairs overlap." or, when none do, "No parts overlap.". Each row
    names both parts as the Parts panel shows them ("Pin 1 and Plate 1")
    and the volume they share, in the cube of the length unit (mm³) with
    six significant digits like Measure's volumes, the largest first.
  - "1 gap below 0.2 mm." or "No gaps below 0.2 mm.". Each row names both
    parts and their smallest distance with three significant digits, the
    smallest first. While the size is 0 this list and its line are left
    out.
  - "2 pairs touch. Printed together they fuse." or "1 pair touches.
    Printed together it fuses." in a Part, in an Assembly, whose parts are
    mostly printed one by one, only "2 pairs touch.". Each row names both
    parts and says "Touching". Without such a pair the line is left out.
- The touching pairs fold behind their line, which ends in an arrow and
  folds or unfolds them on a press. In a Part they start open. In an Assembly,
  whose parts touch nearly everywhere, they start folded, so all it says is
  "1,500 pairs touch.". The panel keeps the choice while it is open.
- Each list shows its first 100 rows and then says how many more there are
  ("and 1,400 more"). Selecting parts before the panel opens is the way to
  the others.
- A pair the kernel can't compare, or whose shared solid it can't
  measure or find although points of one part lie clearly inside the
  other (two screw threads can do that), is a row after the overlaps that reads
  "Can't be checked" in place of the volume. It counts neither as
  overlapping nor as touching.
- The lists scroll together inside the panel, the lines with them. A sheet
  first shows their first lines and scrolls or grows to the rest.
- Hovering a row outlines both of its parts in the hover color, like a
  hovered Joints row.
- A press on a row selects it: its parts stay outlined after the pointer
  leaves, the view names the place (see "In the view"), and when one of the
  parts lies under a panel or outside the view the view brings both into
  the free area, zooming out when they don't fit it. A press on the
  selected row, or Esc, unselects it. On touch, where nothing hovers, the
  tap that selects is what outlines the pair.
- With the keyboard's ring on a row (`steps.md`, Keyboard) Space and Enter do
  what a press does.
- The footer holds Close.

## In the view

- Each overlap draws as a translucent solid in a strong red of its own,
  seen through the parts in front of it. Every overlap of the list draws
  at once.
- Every gap whose row shows is marked with a ring where the two parts are
  closest. The hovered or selected row's gap also names its distance beside
  the ring. Once it is large enough on the screen it draws as a line between
  its two ends in place of the ring.
- A touching pair is marked only while its row is hovered or selected, with
  a ring named "Touching" at one point where they touch.
- Rings show in front of the parts, so a gap inside a closed box is seen.
- The view moves parts the panel covers into the free area beside it, like
  the Section panel, once per opening: when the first result of that
  opening lands or the check is stopped, at the size the panel then has. A
  result that lands in the frame the panel opens in frames at once. Nothing
  frames while the panel says "Checking", and later results of the same
  opening never frame. Selecting a row frames as described under "The
  panel". The panel coming back after a dialog that showed in its place
  counts as an opening (`framing.md`).
- Overlaps and rings never pick: a click on one goes to the part under it.

## Running

- The check runs away from the drawing thread, so the view keeps moving
  while it runs: natively on a build thread, on the web in a worker of its
  own beside the one that builds.
- Only pairs whose bounding boxes come within the size of `Gaps below` (at
  least 0.001 mm) of each other are compared in the kernel. Parts spread
  out over a large assembly cost a box test each, not a solid comparison.
- While it runs, the panel says "Checking pair 3 of 12." above the
  rows found so far, and the footer adds Stop. Stop ends the check after
  the pair being compared, on the web at once, keeps the rows found and
  says "Stopped after 3 of 12 pairs.", and the footer offers Check again in
  place of Stop.
- With no pair to compare, the result shows at once.
- On the web a pair the kernel breaks down on, or runs out of memory on, is
  a row that reads "Can't be checked", and a new worker goes on with the
  pairs after it. The next check compares that pair again, and the footer
  offers Check again for it. When the browser starts no worker, the page compares one
  pair at a time and draws between them.

## When it checks again

- When the assembly changes while the panel is open, it checks again once
  the changed assembly has built: a part moved, a joint added or edited, a
  part hidden or shown, inserted or deleted, a part edited in its own tab,
  an undo or a redo. So it does when the Part changes.
- A pair whose two parts kept their shape and placement keeps its result
  without a new comparison, so after one part moved only the pairs with
  that part are compared again. Their rows show at once, and the rows of
  the pairs still being compared appear as each finishes.
- A step of a Part makes the bodies it leaves alone anew as well, so after
  one every pair is compared again.
- Results also stay after a part was hidden and shown again, after a check
  of fewer parts and after the panel was closed and opened again. The tab
  keeps the results of all pairs of the last check, and of older ones up to
  1000 pairs in all. With the panel closed it lets go of the shapes, so a
  Part that changed meanwhile, also by hiding a part, compares every pair
  again.
- While a part or a joint handle is being dragged, the overlaps, the rings
  and the rows hide and the panel says "Checks again when the part is let go.",
  and the check runs once the drag ends.
- Opened while the parts show apart, the panel says "Checks once the parts
  stand together again." until the view draws them together
  (`assembly.md` section 12).
- Dragging a selected part's handle opens its Move dialog, which shows in
  place of the panel while the panel stays open behind it. The overlaps
  hide and the check waits until Move is accepted or cancelled, then the
  panel comes back and checks again, which counts as an opening for
  framing.
- In a Part every step's dialog and the sketch do the same, so a gap found
  is changed and seen again without opening the tool anew.
- A selected row stays selected while its pair is listed, also when the
  changed model lists its two parts the other way around. Otherwise it
  unselects.
- Closing the panel, its tab or its document stops a running check after
  the pair being compared. Opening it again checks again, reusing the
  results of pairs that are unchanged since.

## Esc

- Esc unselects the selected row, then closes the panel.
- While another dialog shows in its place, Esc acts on that dialog as
  without the panel (`steps.md` "Esc"), and the panel comes back when it is
  accepted or cancelled.

## Decisions

- One panel with three lists rather than a tool of its own for gaps: who
  looks for clashes also wants to know what will fuse, and one check finds
  all three.
- 0.2 mm to start with: gaps that can fuse in a print are found, and play
  of 0.2 mm or more given on purpose is not listed.
- Touching is a list and not a warning: parts in an Assembly touch wherever
  they are joined, and parts of a Part that touch may be meant to.
- Touching pairs fold rather than hide in an Assembly, so the panel still
  says that there are some and how many.
- The first 100 rows rather than all: every row costs time on every redraw,
  and nobody reads through a thousand of them.
- The panel of a Part stays open behind a step's dialog, unlike the
  Assembly's behind Insert and Joint, since the step changed there is
  mostly the one that sets the gap.

## Screen sizes

- The panel shows like Measure's: a floating dialog on Wide and Medium, a
  sheet on Compact and Phone (`ux-core.md` section 5.2).
- Long part names in a row shorten with an ellipsis, the volume or distance
  stays whole.

## Left out

- Checking live while a part drags.
- A setting for what counts as touching.
- Checking among the parts of a sub-assembly from its host, and among the
  bodies of one part from an Assembly.
- Every place where two parts come close. A row names the closest one.
- Gaps inside one part, such as between two of its own walls.
- Sizes of play to choose from by name, like a tight or a loose fit.
