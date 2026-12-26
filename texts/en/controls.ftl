### Texts of the controls that every part of the app is built from: toolbars, dialogs, panels, tabs
### and fields. The same control shows in many places, so a text here never says what it is about.
###
### A tool is a button in the toolbar at the top, such as Extrude. A dialog is a small panel beside
### the 3D view in which the user sets what a tool does. On a phone it is a sheet that comes up from
### the bottom of the screen.

## The toolbar at the top

# Button at the end of a group of tools in the toolbar, at the end of the narrow row of drawing
# tools and at the end of the bar of suggestions at the bottom. It opens the tools that found no
# room. One short word.
controls-more = More

# Button at the end of a group of tools in the toolbar. It opens a menu with the tools that found no
# room beside it. As short as can be, the less room it takes the more tools show.
# $count (number): how many tools are in the menu, for example 6. It is 2 or more.
controls-more-count = { $count } more

# Button in the toolbar in place of a whole group of tools that found no room. It opens a menu with
# them. As short as can be, the less room it takes the more tools show.
# $count (number): how many tools are in the menu, for example 9. It is 2 or more.
controls-tools-count = { $count } tools

# Tip of the button More at the end of a group of tools in the toolbar.
# $group: the label above the group, for example "Modify" or "Inspect".
controls-more-in-group = { controls-more } in { $group }

# Tip of the button that says how many more tools a group in the toolbar has.
# $count (number): how many tools are in the menu it opens, for example 6. It is 2 or more.
# $group: the label above the group, for example "Modify" or "Inspect".
controls-more-count-in-group = { $count } more in { $group }

# Tip of the button in the toolbar that stands for a whole group of tools.
# $count (number): how many tools are in the menu it opens, for example 9. It is 2 or more.
# $group: the label above the group, for example "Modify" or "Inspect".
controls-tools-count-in-group = { $count } tools in { $group }

# Menu entry in the menu of a group of tools, on a touch screen. It opens a list of the ways the
# tool can work, such as a circle from its center or through three points.
# $tool: the name of the tool, for example "Rect" or "Circle".
controls-kinds = Kinds of { $tool }

# Button at the right end of the toolbar. It opens a list of every tool with a picture of each. Two
# short words.
controls-all-tools = All tools

# Button at the right end of the toolbar. It opens a field to find a tool by typing its name. One
# short word.
controls-search = Search

## The bar of suggestions at the bottom, which offers what fits the selection

# Button at the left end of the bar of suggestions. It ends what is going on, such as picking
# several things. One short word, the button is about as wide as ten letters.
controls-done = Done

## The panels at the side of the window: the list of steps, of parts and of parameters

# Name of the button that shows and hides the panels, which a screen reader reads aloud. The button
# itself is only an icon. One word.
controls-panels = Panels

# Tip of the button for the panels while they show.
controls-panels-hide = Hide the panels

# Tip of the button for the panels while they are hidden.
controls-panels-show = Show the panels

## The title row of a dialog on a phone, which is a sheet at the bottom of the screen, or at the left side of a phone held sideways. Its button is small and stands at the right, beside the title.

# Button of a sheet that shows all of its fields. It makes the sheet low again, so more of the 3D
# view shows. It means fewer fields. One short word.
controls-sheet-fewer = Fewer

# Button of a low sheet that shows only its first fields. It opens the sheet to its full height.
# Inputs are the fields, buttons and lists in it. One or two short words.
controls-sheet-all-inputs = All inputs

# Button of a sheet that is folded down to its title. It shows the fields again. Inputs are the
# fields, buttons and lists in it. One short word.
controls-sheet-inputs = Inputs

# Button of a low or folded sheet that holds a list, such as the changes of a review. It opens the
# sheet and shows the whole list. One or two short words.
controls-sheet-all-items = All items

# Button of a dialog at the left side of a phone held sideways. It folds the dialog down to its
# title and its buttons. One short word.
controls-sheet-hide = Hide

# Name of the button in the title row of a sheet, which a screen reader reads aloud with whether the
# sheet is open. Inputs are the fields, buttons and lists in it.
controls-sheet-show-inputs = Show inputs

## Tabs, tags and fields

# Name of the cross on a tab, which a screen reader reads aloud. It closes the open document.
# $tab: the name of the document, for example "Desk lamp". A second one with the same name is "Desk
# lamp, 2".
controls-close-tab = Close { $tab }

# Name of the cross on a tag, which a screen reader reads aloud. A tag is a word the user gave a
# project to find it by. The cross takes the tag off the project.
# $tag: the tag, for example "Gift".
controls-remove-tag = Remove { $tag }

# Tip of the small button "fx" at the end of a number field, while somebody types into the field.
# It lists the parameters of the document, which are numbers with a name such as "width", and a
# click on one puts its name into the field. A few words.
controls-use-parameter = Use a parameter

# Name of the cross in a field that holds what was picked in the 3D view, which a screen reader
# reads aloud. It empties the field.
# $field: the label of the field, for example "Bodies" or "Axis".
controls-clear-field = Clear { $field }

# Name of the text field in which a document, a part or a step gets a new name, which a screen
# reader reads aloud. No label shows beside it. One word.
controls-name = Name

## Words a screen reader reads aloud for an icon, after the name of the row or button it is on

# State of a panel whose content is hidden. The app shows it as an arrow down. One word.
controls-folded = folded

# State of a part or a step that doesn't show in the 3D view. The app shows it as a crossed out eye.
# One word.
controls-hidden = hidden

# State of a step that could not be made. The app shows it as a small error sign. One word.
controls-failed = failed

# State of a step that was made but has a problem. The app shows it as a small warning sign. One
# word.
controls-warning = warning
