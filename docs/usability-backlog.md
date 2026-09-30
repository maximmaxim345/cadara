# Usability backlog

Running list of usability gaps and polish items found while testing the app
like a user (both experienced CAD users and novices). Ordered roughly by
impact. Check items off (and delete them) as they land; add new findings at
the fitting priority.

## Medium: discoverability and safety

- [ ] **Custom window chrome**: the mockups draw the tab strip in the
  title-bar region with an in-app window close. Requires an undecorated
  window plus drag/resize handling; the strip currently sits flush below
  native decorations.
- [ ] **Project/collection descriptions, tags, members** (`collection.png`,
  `project.png` side panels): need project-level metadata storage; project
  cards currently show only name and collection.
- [ ] **Rollback rebuild cost**: dragging the bar rebuilds the walk on
  every row change with no per-step caching; fine for small trees, will
  need walk caching for big ones.

## Low: polish

- [ ] Trim/Extend do not drag-draw; a drag with them pans. Consider a
  swipe-to-trim gesture like the shape tools' drag-to-draw.
- [ ] A sub-8px wiggle with a shape tool still counts as a click; very
  small intended drags fall back to click-click.
- [ ] Panel drag handles (mockups show movable floating panels).
- [ ] Region picking on touchpads: region toggle requires a sub-4px
  press-release travel; consider a small tolerance bump if users report
  missed picks while zoomed out.
- [ ] Cursor moves over floating panels still update viewport hover
  highlights behind them (visual noise only, clicks are shielded).
