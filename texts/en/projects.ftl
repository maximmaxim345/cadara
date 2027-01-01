### The Projects page, which shows all projects of the user (docs/specs/projects.md). A project is a
### folder with documents, a document is a Part, an Assembly or a Drawing, and a collection is a
### group of projects.

# Sentence on the loading screen of the app in a browser, while an older tab still holds the saved
# projects open. Closing the other tabs lets this one finish starting without a reload.
projects-storage-blocked = Close other Hinagata tabs so browser storage can be upgraded.

# Sentence on the card "+ New project", the last one under Recent projects on the first page, where a
# click makes a project. It says what a project is for. A part is one thing to make, such as a
# bracket, and an assembly puts parts together. Four or five words.
projects-new-project-holds = Holds parts, assemblies and drawings.

# Heading of the small box over the page that asks before something is deleted. One word.
projects-delete-heading = Delete

# Button that deletes what the question above it names, beside the button Cancel. One word.
projects-delete = Delete

# Question in a small box over the page, before a project is deleted on a computer. Below it are the
# buttons Cancel and Delete. "The Trash" is the one of the system.
# $project: the name of the project, for example "Desk lamp".
# $count (number): how many documents are in the project, for example 3.
projects-delete-project = { $count ->
    [0] Delete the project { $project }? It will be moved to the Trash.
    [one] Delete the project { $project } and the document inside it? It will be moved to the Trash.
   *[other] Delete the project { $project } and the { $count } documents inside it? It will be moved to the Trash.
}

# Question in a small box over the page, before a project is deleted in the browser, which has no
# Trash. Below it are the buttons Cancel and Delete.
# $project: the name of the project, for example "Desk lamp".
# $count (number): how many documents are in the project, for example 3.
projects-delete-project-for-good = { $count ->
    [0] Delete the project { $project }? This can't be undone.
    [one] Delete the project { $project } and the document inside it? This can't be undone.
   *[other] Delete the project { $project } and the { $count } documents inside it? This can't be undone.
}

# Question in a small box over the page, before a collection is deleted on a computer. Below it are
# the buttons Cancel and Delete. "The Trash" is the one of the system.
# $collection: the name of the collection, for example "Workshop".
# $count (number): how many projects are in the collection, for example 3.
projects-delete-collection = { $count ->
    [0] Delete the collection { $collection }? It will be moved to the Trash.
    [one] Delete the collection { $collection } and the project inside it? Both will be moved to the Trash.
   *[other] Delete the collection { $collection } and the { $count } projects inside it? The collection and its projects will be moved to the Trash.
}

# Question in a small box over the page, before a collection is deleted in the browser, which has no
# Trash. Below it are the buttons Cancel and Delete.
# $collection: the name of the collection, for example "Workshop".
# $count (number): how many projects are in the collection, for example 3.
projects-delete-collection-for-good = { $count ->
    [0] Delete the collection { $collection }? This can't be undone.
    [one] Delete the collection { $collection } and the project inside it? This can't be undone.
   *[other] Delete the collection { $collection } and the { $count } projects inside it? This can't be undone.
}

## Finding and opening projects and documents

# Button with a left arrow above the projects. It returns to the previous page.
projects-back = Back

# Button with a right arrow above the projects. It goes to the page just left with Back.
projects-forward = Forward

# Label for the first link in the path above the projects. It opens the Projects page.
projects-all = All projects

# Button above the projects. It opens a .hinagata file as a new project. One word.
projects-import = Import

# Heading above the cards of the last projects opened.
projects-recent = Recent projects

# Heading above the cards that group projects by topic.
projects-collections = Collections

# Label at the bottom of the page, naming the app when it is no release but built from its source.
# "Hinagata" is the name of the app and stays as it is.
# $commit: the commit it was built from and its day, for example "(b587a80fc, 2026-12-12)".
projects-development-build = Hinagata development build { $commit }

# Placeholder in the search field above the projects. On a phone it names the search button.
projects-search = Search

# Heading for matching projects in the search results.
projects-search-projects = Projects

# Heading for matching folders in the search results.
projects-search-folders = Folders

# Heading for matching documents and parts in the search results.
projects-search-documents = Documents

# Notice under the search field when the search has no results.
projects-no-results = Nothing found

# Heading above the last documents opened. Also the tip of the button that shows the list.
projects-recent-documents = Recent documents

# Hint in the list of recent documents before the first document is opened. One short line.
projects-no-recent-documents = Open a document to see it here.

# Menu entry on the tab bar. It opens the last document closed.
projects-reopen = Reopen closed document

# Hint under Reopen closed document in the tab menu when the command is unavailable.
projects-nothing-closed = No closed document to reopen

# Label of a part made inside an assembly in the document list and search results.
# $part: the name of the part, for example "Leg".
# $assembly: the name of the assembly document, for example "Table".
projects-in-assembly = { $part } in { $assembly }

# Label beside a recent document giving its project.
# $project: the project name, for example "Desk lamp".
projects-in-project = in { $project }

# Label inside the search field while the search is limited to one project or collection.
# $place: a project or collection name, for example "Workshop".
projects-search-in = in { $place }

## Cards, panels and menus

# Button on the last card under Collections. A plus sign goes before it.
projects-new-collection = + New collection

# Hint under New collection on the last card. One short sentence.
projects-new-collection-hint = Group projects by topic.

# Hint under New project on the last card of a collection.
projects-new-in-collection = Create a project in this collection.

# Heading of the side panel on a collection page.
projects-collection = Collection

# Label of the editable heading on a collection page for keyboard navigation.
projects-collection-name = Collection name

# Placeholder for narrowing the list of projects in one collection.
projects-filter-projects = Filter projects

# Heading of the side panel with tags to filter the projects. One word.
projects-filter = Filter

# Hint above the tags in the Filter panel of a collection.
projects-filter-tags = Filter projects by tags

# Heading of the side panel on a project page.
projects-project = Project

# Label of the editable heading on a project page for keyboard navigation.
projects-project-name = Project name

# Placeholder for narrowing the list of documents in one project.
projects-filter-documents = Filter documents

# Hint above the buttons to create a Part, Assembly or Drawing in an empty project.
projects-empty = Create your first document.

# Tip on the greyed button for a new Drawing, and line under its greyed menu entry, in a project
# without a Part or an Assembly. A short sentence without a full stop.
projects-nothing-to-draw = Make a part or an assembly first

# Button above the document list. It creates a folder inside the project.
projects-new-folder = + New folder

# Button above the document list. It opens a menu of document kinds.
projects-new-document = + New document

# Menu entry on a collection, project or document. One word.
projects-open = Open

# Menu entry on a project. It opens a list of collections to move it to.
projects-move-collection = Move to collection

# Button in the project panel and menu entry on a project. It saves a .hinagata archive.
projects-export = Export project…

# Button in the project panel and menu entry on a project. It makes a second project.
projects-save-copy = Save a copy

# Menu entry on a project. It removes the card from Recent projects without deleting the project.
projects-remove-recent = Remove from recents

# Menu entry in a folder. It creates a subfolder.
projects-new-folder-here = New folder here

# Menu entry on a folder. It shows the folder on its own page.
projects-open-folder = Open folder

# Menu entry on a part made inside an assembly. It gives the part a separate document.
projects-own-document = Move to own document

# Menu entry on a document. It makes a second document in the same project.
projects-duplicate = Duplicate

# Menu entry on a document. It opens a list of folders to move it to.
projects-move-to = Move to

# Hint on the disabled Rename and Delete entries for Personal, the root folder of all projects.
projects-personal = This is the main projects folder.

# Menu entry in a folder. It opens a STEP or STL file as a document there.
projects-import-here = Import STEP or STL here…

# Button in the project panel. It opens a STEP or STL file as a new document.
projects-import-model = Import STEP or STL…

# Button on the last project card. A plus sign goes before it. The saved name is separate.
projects-new-project = + New project

# Label on a project card giving its collection.
# $collection: the collection name, for example "Workshop".
projects-in-collection = in { $collection }

# Label on a project card and in the project panel. One short line.
# $count (number): how many documents the project holds, for example 3.
projects-documents = { $count ->
    [0] No documents yet
    [one] 1 document
   *[other] { $count } documents
}

# Label following the collection name at the top of its page, separated by a middle dot.
# $count (number): how many projects the collection shows, for example 5.
projects-collection-count = { $count ->
    [one] ·  1 project
   *[other] ·  { $count } projects
}

## Naming, descriptions and tags

# Placeholder while writing the description of a project.
projects-project-description = Describe this project

# Placeholder while writing the description of a collection.
projects-collection-description = Describe this collection

# Button below the description of a project or collection.
projects-edit-description = Edit description

# Button in the side panel of a project or collection with no description yet.
projects-add-description = Add description

# Button below the tags in the project panel.
projects-add-tag = + Add tag

# Placeholder in the field for a project tag. A short example of a tag.
projects-tag-example = 3D printing

# Hint below the name field for a new project, collection or folder. One short line.
projects-create-hint = Enter to create. Esc to cancel.
    .touch = Tap outside the field to create it.

# Hint below a description field. With the on-screen keyboard, Done is a key and Cancel a button.
projects-description-hint = Enter to save. Esc to cancel.
    .done = Tap Done to save.

# Hint below a tag field. With the on-screen keyboard, Done is a key and Cancel a button.
projects-tag-hint = Enter to add. Esc to close.
    .done = Tap Done to add the tag.

## Project and collection errors

# Error on the Projects page if the list of recent projects could not be updated.
# $reason: what went wrong, for example "The file could not be read."
projects-recent-failed = Couldn't update Recent projects. { $reason }

# Error on the Projects page when a new collection could not be created.
# $reason: what went wrong, for example "The file could not be read."
projects-create-collection-failed = Couldn't create the collection. { $reason }

# Error after editing the description of a project or collection.
# $reason: what went wrong, for example "The file could not be read."
projects-description-failed = Couldn't save the description. { $reason }

# Error after adding or removing project tags.
# $reason: what went wrong, for example "The file could not be read."
projects-tags-failed = Couldn't update the tags. { $reason }

# Error on the Projects page when a new project could not be saved.
# $reason: what went wrong, for example "The file could not be read."
projects-create-failed = Couldn't create the project. { $reason }

# Error on the Projects page when changing a project folder name on disk failed.
# $reason: the system error, for example "Permission denied".
projects-rename-failed = Couldn't rename the project. { $reason }.

# Error on the Projects page after confirming deletion of a project.
# $reason: the system error, for example "Permission denied".
projects-delete-failed = Couldn't delete the project. { $reason }.

# Error when a collection could not be renamed.
# $reason: what went wrong, for example "The file could not be read."
projects-rename-collection-failed = Couldn't rename the collection. { $reason }

# Error after confirming deletion of a collection.
# $reason: what went wrong, for example "The file could not be read."
projects-delete-collection-failed = Couldn't delete the collection. { $reason }

# Error when moving a project to another collection.
# $reason: what went wrong, for example "The file could not be read."
projects-move-failed = Couldn't move the project. { $reason }

# Error when creating or renaming a project. Neither a slash nor a backslash is allowed.
projects-invalid-name = Enter a project name without slashes or backslashes. It can't start with a dot.

# Error when another project in the same collection already has that name.
# $project: the name typed, for example "Desk lamp".
projects-name-taken = A project named { $project } already exists here.

## Opening, importing and exporting projects

# State on a project card in place of its document count, for a moment after the app starts, until
# the project was read.
projects-card-reading = Reading…

# Error on a project card in place of its document count.
# $reason: what went wrong, for example "The file could not be read."
projects-card-error = Can't open this project. { $reason }

# Error in place of the documents on the page of a project that did not open.
projects-unavailable = This project could not be opened.

# Label for keyboard navigation on the close button of a file notice or error.
projects-dismiss = Dismiss the message

# Error after choosing a .hinagata archive to import as a project.
# $reason: what went wrong, for example "The file could not be read."
projects-import-failed = Couldn't import the project. { $reason }

# Error when opening a project could not restore a dialog for an unfinished modeling step.
# $reason: what went wrong, for example "The file could not be read."
projects-draft-failed = Couldn't reopen the dialog for an unfinished step. { $reason }

# Error when a project did not open.
# $reason: what went wrong, for example "The file could not be read."
projects-open-failed = Couldn't open the project. { $reason }

# Error after choosing Save a copy on a project.
# $reason: what went wrong, for example "The file could not be read."
projects-copy-failed = Couldn't save a copy of the project. { $reason }

# Error when saving a .hinagata archive.
# $reason: what went wrong, for example "The file could not be read."
projects-export-failed = Export failed. { $reason }

# Error on the Projects page when the folder in a Delete question could not be verified.
projects-delete-changed = Couldn't verify the folder. Check the list and choose { common-delete } again.

# Error on the Projects page when another project may have taken the place of the one to move.
projects-move-changed = Couldn't verify the project. Check the list and move it again.

# Error on the Projects page when a move or a new project lost its collection.
# $collection: the collection name, for example "Work".
projects-collection-gone = Can't use “{ $collection }” as a collection. Choose another collection.

# Error when another window saved the project during export. No archive was written.
projects-export-changed = The project changed elsewhere. Reopen it before exporting.

# Error after Import failed when the contents of a .hinagata archive could not be read.
projects-damaged = The file is damaged.

# Error when a command needs a project that is no longer open.
projects-not-open = The project is not open.

# Notice if the user moved on while a project was being imported. Projects is the tab name.
# $project: the imported project name, for example "Desk lamp".
projects-imported = Imported { $project }. Open it from the Projects tab.

# Notice after exporting a project with missing attachments. The archive was written.
# $count (number): how many files the archive lacks, for example 2.
projects-export-incomplete = { $count ->
    [one] Project exported without 1 missing attachment.
   *[other] Project exported without { $count } missing attachments.
}

# Notice after exporting a project. The archive was written without files, such as STEP files, that
# the project shows but may not give away: another person working on it added them, or another
# project on this device uses them. The user can add the same file themselves, then the next export
# holds it.
# $count (number): how many of these files the archive lacks, for example 2.
projects-export-foreign = { $count ->
    [one] Project exported without 1 file that somebody else added or another project uses. Add it again yourself to include it.
   *[other] Project exported without { $count } files that somebody else added or another project uses. Add them again yourself to include them.
}

# Notice after exporting a project when both the notice "Project exported without 2 missing
# attachments." and the notice above apply.
# $missing: the whole first notice, for example "Project exported without 2 missing attachments."
# $count (number): how many such files the archive lacks too, for example 2.
projects-export-incomplete-foreign = { $count ->
    [one] { $missing } It also lacks 1 file that somebody else added or another project uses. Add it again yourself to include it.
   *[other] { $missing } It also lacks { $count } files that somebody else added or another project uses. Add them again yourself to include them.
}

## Projects the browser may lose

# Notice above the projects in a browser that did not promise to keep the data of the website. A
# button that exports all projects and one that closes the notice follow it. Calm, since most
# users never lose anything.
projects-may-be-deleted = This browser may delete your projects when space runs low or when you don't visit for a while. Export them to keep a backup.

# Error in the browser when the app can't store anything any more, on every page. A button that
# exports all projects follows it. The order matters: reloading first would lose the latest changes.
projects-storage-lost = This tab lost its connection to the browser's storage, so your latest changes aren't saved. Export your projects first, then reload this tab.

# Button after both messages above. It saves one file with every project in it. Little room.
projects-export-all = Export all projects

# Name of the file the button "Export all projects" saves, before the date. No characters a file
# name can't have.
projects-export-all-file = Hinagata projects

# Notice after exporting all projects, when some use files, such as pictures, that this device lacks
# or that belong to somebody else.
# $count (number): how many such files the export lacks, for example 2.
projects-export-all-lacks-files = { $count ->
    [one] Projects exported without 1 attached file that is missing here or belongs to somebody else.
   *[other] Projects exported without { $count } attached files that are missing here or belong to somebody else.
}

# Error after exporting all projects, when some could not be read at all. The others were exported.
# $count (number): how many projects are not in the export, for example 2.
projects-export-all-lacks-projects = { $count ->
    [one] 1 project could not be read and is not in the export.
   *[other] { $count } projects could not be read and are not in the export.
}

# Error after exporting all projects, when some can't be opened, for example since a newer version
# of the app saved them. They are in the export as they are stored, but nobody knows which files,
# such as pictures, they use.
# $count (number): how many such projects there are, for example 2.
projects-export-all-unopened = { $count ->
    [one] 1 project can't be opened here and was exported without its attached files.
   *[other] { $count } projects can't be opened here and were exported without their attached files.
}

# Notice after exporting all projects, when a dialog of a step or a sketch is still open in one of
# them. The sentence after the first says how to get them into the export.
projects-export-all-unfinished = Steps and sketches you haven't finished are not in the export. Finish them and export again.

## Backups and unsaved changes

# Notice in the browser after the project was saved in a newer format. The original is kept too.
projects-upgraded-web = Hinagata upgraded this project and kept a backup in this browser.

# Notice on a computer after the project was saved in a newer format. The original is kept too.
# $backup: the path of the original project log, for example "backups/2026-12-01.log".
projects-upgraded = Hinagata upgraded this project. The original is saved as { $backup } in the project folder.

# Notice while saving takes longer than usual, for instance on a network drive.
projects-slow-save = Saving is taking longer than usual. Your latest changes aren't saved yet. Check that you can open the projects folder.

# Error when saving a project failed.
# $reason: what went wrong, for example "The file could not be written."
projects-autosave = Autosave failed. { $reason }

# Error when a project could not be saved and the app will try again.
# $reason: what went wrong, for example "The file could not be written."
projects-retrying = Autosave failed, retrying. { $reason }

# Error while the local user ID cannot be read or saved. View changes would be lost on close.
# $reason: the cause, for example "Permission denied".
projects-view-retrying = Hinagata can't save your view settings yet. Keep the app open while it retries, or you'll lose changes to the camera, sections and hidden parts. { $reason }

# Error when closing the window would try to save a separate copy.
# $failure: the full error, for example "Autosave failed. The file could not be written."
projects-saving-copy = { $failure } If you close Hinagata now, it will try to save a copy next to the original project.

# Error after closing the window could not save either the project or a copy.
# $failure: the full error, for example "Autosave failed. The file could not be written."
projects-unsaved = { $failure } Hinagata couldn't save a copy either. If you close again and saving still fails, you'll lose your changes.

# Error when the folder of an open project disappeared.
# $project: the project name, for example "Desk lamp".
projects-gone = “{ $project }” was deleted or moved in another window or app.

# Error when a project with unsaved changes no longer has a folder.
# $project: the project name, for example "Desk lamp".
projects-gone-changes = “{ $project }” was deleted or moved in another window or app. Your changes are still open here. When you close Hinagata, it will try to save them as a new project named “{ $project }” followed by the date and time.
