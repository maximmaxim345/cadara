### The box "App settings" with the settings that count for the user in every project
### (docs/specs/settings.md). It opens from the Projects page and from the menu of a document. It
### is at most 460 pixels wide, on a phone as wide as the screen.

# Button in the header of the Projects page and its tip where only an icon fits. It opens the box
# App settings. One word.
settings-open = Settings

# Heading of the box, and the name of the tool that opens it in the search of the tools and in the
# list of all tools. "App" tells it from the settings of the open document.
settings-app = App settings

# Link beside Close in the hosted web app's settings. Opens the privacy notice in a new tab.
settings-privacy = Privacy

# Link beside Close in the hosted web app's settings. Opens the German legal notice in a new tab.
settings-impressum = Impressum

# Menu entry in the menu of a document's title. It opens the box App settings. The three dots say
# that a box opens.
settings-app-open = { settings-app }…

# Search words that find App settings in the search of the tools, beside its name. Separated by
# commas. No translation has to follow them word by word: these are what somebody types who looks
# for one of the settings.
settings-search = settings, preferences, options, size of the interface, larger, bigger, zoom, text size, font size, display, default units, millimeters, inches, mouse, touchpad, scroll, touch, printer, slicer, display name, connection

# Heading of the first group: what a newly made document starts with.
settings-documents = New documents

# Label over the buttons Millimeters, Centimeters, Meters and Inches.
settings-length-unit = Length unit

# Hint below the units. The title menu of a document opens with a press on its name, which lies at
# the top of the panels on the left. "Length" is an entry there, such as "Length: Millimeters".
settings-length-unit-hint = Existing documents keep their unit. To change it, open the document's title menu at the top of the side panels and choose Length.

# Heading of the second group: how the app looks on the screen.
settings-display = Display

# Label over the four buttons that make the whole app larger: its texts, buttons and symbols, not
# only the texts. The user chooses it to read better.
settings-interface-size = Size of the interface

# Button for the normal size of the interface, as large as other apps on the screen.
# Write the percent sign the way the language does, with a space where it needs one.
settings-interface-100 = 100%

# Button beside 100% that draws the interface a quarter larger than normal.
settings-interface-125 = 125%

# Button beside 100% that draws the interface half as large again as normal.
settings-interface-150 = 150%

# Button beside 100% that draws the interface twice as large as normal.
settings-interface-200 = 200%

# Hint below the four sizes while the window is too small for the chosen one, so the app is drawn as
# large as fits.
# $percent: the size it is drawn at, a whole number, for example "122".
settings-interface-capped = This window has room for { $percent }%.

# Heading of the third group: the devices the user points with.
settings-input = Mouse and touch

# Label over the three buttons that say which device scrolling comes from.
settings-scroll-input = Scroll input

# Button: the app finds out by itself whether a mouse wheel or a touchpad scrolls. One word.
settings-scroll-automatic = Automatic

# Button: scrolling comes from the wheel of a mouse. Two short words.
settings-scroll-wheel = Mouse wheel

# Button: scrolling comes from two fingers on a touchpad. One word.
settings-scroll-touchpad = Touchpad

# Hint below the three buttons. "The view" is the 3D view of the model.
settings-scroll-hint = A mouse wheel zooms, and two fingers on a touchpad move the view.

# Label of a checkbox. It makes buttons and rows as large as on a phone, for screens the user
# touches.
settings-touch-sized = Touch-sized controls

# Hint below "Touch-sized controls" while the window is as small as a phone or a small tablet. The box
# is then checked and grey, since the controls are always large there.
settings-touch-sized-always = Always on at this window size.

# Heading of the fourth group: the rows for the 3D printer and the slicer.
settings-printing = 3D printing

# Heading of the last group: what counts in a session, in which several people edit one project at
# the same time.
settings-sessions = Working with others

# Label over the text field for the name other people see.
settings-name = Your display name

# Hint below the name. "It" is the name. A session is people editing one project together, and a
# change is an entry in the history of the project.
settings-name-hint = Others in a session see your name, and it stays with your changes.

# Notice below the empty name field: an empty name is not taken over.
# $name: the name that stays in use, for example "Robin".
settings-name-kept = Your name stays { $name }.

# Error below the name field, where the user had no name before. It follows the sentence that says
# what is wrong with the typed name.
# $why: that sentence, for example "Use 1 to 60 characters on one line."
settings-name-refused = { $why } This name will not be saved.

# Error below the name field, where the user has a name already. It follows the sentence that says
# what is wrong with the typed name.
# $why: that sentence, for example "Use 1 to 60 characters on one line."
# $name: the name that stays in use, for example "Robin".
settings-name-refused-kept = { $why } Your name stays { $name }.

# Error at the end of the box: the app could not write a setting to its file, but goes by it until
# it is closed.
# $why: one or more sentences with the reason, for example "The folder is read only."
settings-not-stored = The setting could not be saved. It applies only until Hinagata closes. { $why }

# Error at the end of the box or in the banner of the page: the app could not write a setting to its
# file, so nothing changed.
# $why: one or more sentences with the reason, for example "The folder is read only."
settings-not-stored-lost = The setting could not be saved. { $why }
