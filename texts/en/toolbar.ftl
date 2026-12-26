### The tools shared by all documents. Keyboard shortcuts use the platform's modifier key.

# Button to undo the last change. One short word.
toolbar-undo = Undo

# Tip when the change to undo has no name.
# $primary: modifier key, for example Ctrl.
toolbar-undo-key = { toolbar-undo } ({ $primary }+Z)

# Tip naming the change to undo.
# $change: action that would be undone, for example renaming to Bracket.
# $primary: modifier key, for example Ctrl.
toolbar-undo-change = { toolbar-undo } { $change } ({ $primary }+Z)

# Tip on Undo when there is no earlier change.
toolbar-no-undo = Nothing to undo

# Button to redo a change. One short word.
toolbar-redo = Redo

# Tip when the change to redo has no name.
# $primary: modifier key, for example Ctrl.
toolbar-redo-key = { toolbar-redo } ({ $primary }+Y)

# Tip naming the change to redo.
# $change: action that would be repeated, for example moving a part.
# $primary: modifier key, for example Ctrl.
toolbar-redo-change = { toolbar-redo } { $change } ({ $primary }+Y)

# Tip on Redo when there is no later change.
toolbar-no-redo = Nothing to redo

# Button and document menu entry for making a file for another program.
toolbar-export = Export

# Search words for Export, separated by commas. Keep the file extensions.
toolbar-export-search = step, stl, 3mf, obj, save as, download

# Tip describing Export for a drawing, part or assembly.
toolbar-export-help = Saves a file to use outside of CADara, like a PDF of a drawing, or a model for a 3D printer or another CAD program.

# Button and document menu entry for arranging parts on a print bed.
toolbar-print = 3D print

# Search words for 3D print, separated by commas.
toolbar-print-search = printer, slicer, 3mf, plate

# Tip describing 3D print on the desktop, where the app can open the slicer.
toolbar-print-help = Lays parts flat for a 3D printer and hands them to your slicer, the program that gets them ready to print. { toolbar-export } saves files as modeled.

# Tip describing 3D print in the browser, which downloads a file instead.
toolbar-print-web = Lays parts flat for a 3D printer and downloads them for your slicer, the program that gets them ready to print. { toolbar-export } saves files as modeled.

# Tip on App settings in tool search and the list of all tools.
toolbar-settings-help = Holds the unit of new documents, how scrolling moves the view, your name and the slicer.
