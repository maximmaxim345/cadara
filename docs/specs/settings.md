# Settings of the app

Scope: the one box with the settings that count for the user in every project
and document. What belongs to one document, like its units, stays with that
document, and the box never shows it.

## 1. Where it opens

- `Settings` in the header of the Projects page, after `Import`, on Compact as
  an icon, and on a Phone in the row with `Import`.
- `App settings…`, the last entry of the menu of a document's title, below a
  line that keeps it apart from what belongs to the document.
- `App settings` in the search of the tools and in the tool gallery. The search
  also finds it by "preferences", "mouse", "touchpad", "slicer" and the like.
- It is one box over the page like the boxes of a session (`sessions.md`), as
  wide as they are, and scrolls where the window is short. Esc and `Close`
  close it, and Esc closes the open list of `Printer` or `Slicer` first. Nothing
  behind it takes keys or clicks meanwhile, including Reopen closed tab.
- In the hosted editor, `Privacy` and `Impressum` beside `Close` open the
  privacy notice and contact details in a new tab. The project stays open.
  Desktop and standalone web builds omit both links.

## 2. What it holds

- New documents: `Length unit`, the unit a new document starts in
  (`design-panel.md`, Starting unit). A line below says that documents you
  already have keep theirs, and to change it under `Length` in the menu of the
  title, which lies at the top of the side panels at each window size.
- Display: `Size of the interface` (section 5).
- Mouse and touch: `Scroll input` (`ux-core.md` 1.3) and `Touch-sized controls`
  (6.2). On Compact and Phone, where controls are always large, that box is
  checked and greyed with "Always on at this window size." The choice made on a
  larger window stays.
- 3D printing: the rows `Printer` and on the desktop `Slicer`, the same ones as
  in `3D print` (`print.md`).
- Working with others: `Your display name`, and `Connection settings…`, which
  opens the box of that name (`joining.md` section 3) over this one.
  On desktop, [AI assistants (MCP)](mcp.md) opens the controls for local
  assistant connections. They start turned off. Each connection needs
  its own project and access choice.

## 3. How a choice is kept

- Except for assistant connections, each choice counts at once, in every tab, and is stored for the next start.
  There is no `Save` and no `Cancel`.
- The name counts on Enter or when the box closes, also by quitting the app, and
  a session that runs takes it over for whoever connects next. In a project
  joined from somebody else the user goes on under the name they joined with
  while its session lasts, since that is the one the host let in. An empty one, or one no
  session takes, leaves the name as it was, and the line under the field says so
  while it is typed: "Use 1 to 60 characters on one line. Your name stays Alex."
- A choice that could not be stored counts until the app quits, and the box
  says so. The printer and the slicer count only once they are stored.

## 4. Settings shown where they are needed

- `3D print` keeps the printer's size and the slicer, and the boxes
  `Invite…` and `Join with a code` keep the display name, since that is when
  somebody looks for them. It is the same value, and a change in one place shows
  in the other.
- `Show all constraints` stays in the sketch. It changes what the sketch on
  screen shows.
- The app remembers more on its own without calling it a setting: the kind of
  rectangle drawn last, the sides of a polygon, the lessons done.
- The library of materials belongs to a project (`materials.md`).

## 5. Size of the interface

For somebody who can't read the usual size, on top of the size the system or
the browser already gives every app.

- `100%`, `125%`, `150%` and `200%`. All of the app grows alike: texts,
  buttons, symbols, the lines and marks in the view, and the room a finger
  needs. The model itself stays as large as it is on the screen.
- The page lays out in the room that is left, so at 200% a window of 1440 x
  900 is laid out like one of 720 x 450, by the sizes of `ux-core.md` section
  5. Panels move into the drawer and dialogs into a sheet as in any small
  window.
- No page is laid out smaller than 320 x 360 for it. In a window without room
  for the chosen size the app draws as large as fits, never smaller than
  `100%`, and the box says so: "This window has room for 121%." The choice stays
  and counts again in a larger window. So every dialog fits, and `Settings` and
  `100%` are always within reach. The keyboard on the screen of a phone doesn't
  count, so nothing changes its size while somebody types.
- On the desktop Ctrl or Cmd with `+` and `-` choose the next size and with `0`
  `100%`, while no box covers the page. They count wherever a keyboard has the
  signs, with Shift or without: `=` is as good as `+`, and the key of the 0
  works where it types a letter, as on a French keyboard. With the caret in a
  field they change the size too and never write into the field. In a browser
  these keys zoom the page (`web.md`), which also makes everything larger and
  adds to this setting.
- Two fingers on a touchpad move a list and the view as far as the fingers go,
  and zoom the view, the timeline of History and the picture of an export as
  fast as at `100%`. Turning the view counts the larger pixels of the page, so
  at `200%` the same turn takes twice the way.
- The window an input method opens for its suggestions, as for Chinese, doesn't
  lie at the caret at sizes other than `100%`.
