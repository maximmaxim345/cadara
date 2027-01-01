# Link in App settings and heading of the box it opens, where the user connects an AI assistant. MCP
# is the name of the way they connect, for people who look for that word.
assistants-title = AI assistants (MCP)

## The menu Share, the button that opens it and the card on the Projects page

# Menu entry in the menu Share. It opens the box where the user connects an AI assistant.
assistants-connect = Connect an AI assistant
# Hint below "Connect an AI assistant".
assistants-connect-hint = An assistant app on this computer looks at your design or works on it.
# Heading of a card beside the lessons on the Projects page. A click opens the box where the user
# connects an AI assistant.
assistants-card = Work with an AI assistant
# Sentence on that card, below its heading.
assistants-card-hint = Let an assistant app on this computer look at a design, or try a change you can review.
# Hint at the bottom of that card, in little room. MCP is the name of the way they connect.
assistants-card-mcp = Works with any assistant app that knows MCP
# Label at the bottom right of that card, for what a click does. One word.
assistants-card-open = Connect
# Name of an assistant that has not said what it is called, in the place of its name.
assistants-unnamed = An assistant
# Name an assistant gave itself, in quotation marks, as other texts here say it.
# $name: what the assistant calls itself, for example Studio.
assistants-quoted = “{ $name }”
# State on the button Share while an assistant waits for access, in little room.
# $name: what the assistant calls itself, for example Studio.
assistants-asks = { $name } asks
# State a screen reader says for the button Share while an assistant works. The button shows the name alone.
# $name: what the assistant calls itself, for example Studio.
assistants-works = { $name } works
# State on the button Share while several assistants work, in little room.
# $count (number): how many, for example 2.
assistants-several = { $count ->
    [one] { $count } assistant
   *[other] { $count } assistants
}
# State on the button Share, heading of a card and line in the menu Share, once an assistant disconnected.
# $name: what the assistant calls itself, for example “Studio”.
assistants-is-done = { $name } is done
# Name of an assistant in the menu Share with the code that tells it from others of the same name.
# $name: what the assistant calls itself, for example Studio.
# $label: its code, for example 6376-DC25.
assistants-labeled = { $name } · { $label }
# State below the name of an assistant in the menu Share. It only looks.
# $project: the project it may use, for example Cabinet.
assistants-looks-in = looks at { $project }
# State below the name of an assistant in the menu Share. It works on a branch, a copy of the project beside the one of the user.
# $project: the project it may use, for example Cabinet.
assistants-works-in = works on its own branch in { $project }
# State below the name of an assistant in the menu Share. It works on several branches, each a copy of the project beside the one of the user.
# $count (number): how many, at least two, for example 3.
# $project: the project it may use, for example Cabinet.
assistants-works-on-several = { $count ->
    [one] works on { $count } branch of its own in { $project }
   *[other] works on { $count } branches of its own in { $project }
}
# State below the name of an assistant in the menu Share. It changes the project directly.
# $project: the project it may use, for example Cabinet.
assistants-edits-in = edits { $project } directly
# State below the name of an assistant in the menu Share. It waits for the user to allow a file.
# $project: the project it exports from, for example Cabinet.
assistants-asks-export = asks to export a file from { $project }
# State below the name of an assistant in the menu Share. It waits for the user to let it in.
assistants-asks-access = asks for access
# Button beside the lines of those who ask. It opens what they ask, where the user answers. One short word.
assistants-show = Show
# State below the name of an assistant in the menu Share, once it disconnected.
# $project: the project it worked in, for example Cabinet.
assistants-done-in = is done in { $project }

## The card of an assistant that asks for access

# Heading of the card with the request.
# $name: what the assistant calls itself, for example “Studio”.
# $project: the name of the project, for example Cabinet.
assistants-wants-project = { $name } wants to work in { $project }
# Heading of the card while the user has not chosen one of several open projects.
# $name: what the assistant calls itself, for example “Studio”.
assistants-wants = { $name } wants to work with you
# Sentence below the code of the assistant, which is letters and numbers like 6376-DC25.
assistants-check = Check that your assistant shows the same code. If not, press { assistants-decline }.
# Hint below that sentence. Any program on the computer can pretend to be another one.
assistants-name-hint = The name is only what the assistant calls itself. Any program can choose any name.
# Label over the list of open projects, of which the user has to choose one.
assistants-which = Which project may it use?
# Label over the three buttons for what the assistant may do.
# $project: name of the project with its collection and the branch the chosen answer is about, for example
# Personal / Cabinet · Main. With Edit that is the main branch, else the open one.
assistants-may = What may it do in { $project }?
# Button for one of three kinds of access: the assistant looks and changes nothing. One short word.
assistants-look = Look
# Button for one of three kinds of access: the assistant gets a branch of its own, a copy of the project beside the one of the user. Two short words.
assistants-own = Own branch
# Button for one of three kinds of access: the assistant changes the project directly. One short word.
assistants-edit = Edit
# Sentence below the three buttons while Look is chosen.
assistants-look-explained = It sees the design and the comments, and changes nothing.
# Sentence below the three buttons while Own branch is chosen. History is a tool of the app.
assistants-own-explained = It works on copies beside yours, on up to 8 branches. You look at them in History and merge what you like.
# Sentence below the three buttons while Edit is chosen and the main branch is open. The next step is a question
# the user has to confirm.
# $branch: the name of the main branch, for example Main or Production.
assistants-edit-explained = It changes “{ $branch }” directly, without your review. The next step asks you once more.
# Sentence in the place of the one above while another branch is open, which the assistant does not change.
# $branch: the name of the main branch, for example Main or Production.
# $open: the name of the open branch, for example Variant 1.
assistants-edit-explained-other = It changes “{ $branch }” directly, not the open “{ $open }”, without your review. The next step asks you once more.
# Notice at the end of the card.
assistants-privacy = Every chat in that assistant app gets the same access to the whole project. The app may send your design, its images and comments to the company that runs it.
# Button that refuses the assistant and disconnects it. One short word.
assistants-decline = Decline
# Button that gives the chosen access. Three short words.
assistants-let-in = Let it in
# Button in the place of "Let it in" while Edit is chosen. It opens the question about direct changes. One short word.
assistants-continue = Continue
# Label for which of several requests the card shows.
# $at (number): the place of this one, for example 1.
# $count (number): how many wait, for example 2.
assistants-request-place = { $at } of { $count }
# Link that shows the request of the next assistant. Two short words.
assistants-next-request = Next request

## The card after an assistant disconnected

# Sentence on the card, after the assistant worked on its own branch.
# $project: the name of the project, for example Cabinet.
# $branch: the name of its branch, for example Assistant 6376-DC25.
assistants-done-own = Its changes to { $project } wait on the branch “{ $branch }” until you merge them.
# Sentence on the card, after the assistant worked on several branches of its own. Their names follow, one on
# each line.
# $project: the name of the project, for example Cabinet.
# $count (number): how many branches it changed, at least two, for example 3.
assistants-done-several = { $count ->
    [one] Its changes to { $project } wait on { $count } branch until you merge them.
   *[other] Its changes to { $project } wait on { $count } branches until you merge them.
}
# Sentence on the card, after the assistant changed the project directly.
# $project: the name of the project, for example Cabinet.
# $branch: the name of the main branch, for example Main or Production.
assistants-done-direct = It changed “{ $branch }” in { $project } directly. History shows each step it took.
# Button that hides the card. One short word.
assistants-later = Later
# Button that opens History at the changes. Two short words.
assistants-see-changes = See changes

## The box where the user connects assistants

# State in the box for a connected assistant that has not asked for anything yet.
assistants-quiet = Connected, but it has not asked for anything yet.
# Button in the box for an assistant that waits for access. It shows the card with its request.
assistants-answer = Answer its request
# State in the box for an assistant that has not given a name.
assistants-unknown = It gave no name.
# State in the box for a connected assistant.
# $name: what it calls itself, for example Studio.
assistants-reported = It calls itself “{ $name }”.
# State for the access of an assistant that only looks. Two short words.
assistants-view = View only
# Heading of the first of three steps in the box while nobody is connected. An assistant app is a
# program like a chat that runs an AI assistant.
assistants-step-add = 1. Add Hinagata to your assistant app
# Hint below that heading, above the command. MCP is a name and stays as it is.
assistants-step-add-hint = Look for “MCP” in its settings and add a local server with this command.
# Label over the command the user enters in their assistant app. One word.
assistants-command = Command
# Label over what goes after the command, which some apps have a field of its own for. One word.
assistants-arguments = Arguments
# Button beside the command that copies it. One short word.
assistants-copy = Copy
# Link that copies the command in the form of a settings file. JSON is a name and stays as it is.
assistants-copy-settings = Copy as JSON for a settings file
# Label of a button that copies, once it was pressed. One short word.
assistants-copied = Copied
# Heading of the second step. The button for it is below.
assistants-step-on = 2. Turn on connections here
# State below that heading in the place of the button.
assistants-is-on = They are on until you close Hinagata.
# Heading of the third step.
assistants-step-ask = 3. Ask the assistant to look at your project
# Hint below the heading of the third step.
assistants-step-ask-hint = Restart the assistant app first if it was open. A card here then asks you what it may do.
# Hint below the connected assistants, above the command.
assistants-another = Another assistant app connects with the same command.
# Button that starts accepting local desktop connections for this run.
assistants-enable = Turn on connections
# Button that disconnects every assistant and stops accepting connections.
assistants-disable = Turn off and stop all
# Error when the app cannot start accepting local connections.
assistants-unavailable = Could not turn on connections. Check whether another window already has them on.
# Error after the approved connection or open project changed.
assistants-failed = Access could not be granted. Check the connection and choose an open local project again.
# Hint on a pending connection when there are no eligible projects.
assistants-empty = Open a local project first. Guest projects cannot be shared.
# Button on the card of a request that chooses a project, with the branch it has open now. Also the project in the
# question what the assistant may do, with the branch the chosen answer is about.
# $project: project name including the collection, for example Personal / Cabinet.
# $branch: name of that branch, for example Main.
assistants-project = { $project } · { $branch }
# Label for the access level of a connection that can make changes directly on the main branch.
assistants-direct = Direct edits
# Hint below the sentence about Own branch on the card of a request. The assistant works on branches
# of its own and cannot read the branch it started from. It is told a number of comments and nothing else.
# $branch: name of the open branch, which the own branch starts from, for example Main.
assistants-start-count = On its own branches, it also learns how many comments people add to “{ $branch }” later, not what they say.
# Hint on the card of a request while Own branch or Edit is chosen, and under the question before direct
# changes. Materials belong to no single document, so this goes further than editing documents.
assistants-materials = An assistant that can edit may also add, change and delete materials. All documents of the branch share them.
# Question before allowing direct changes on Main.
# $label: connection label, for example A107-80C1.
# $branch: current name of the original main branch, for example Main or Production.
# $project: the name of the selected project, for example Personal / Cabinet.
assistants-confirm = Let { $label } edit “{ $branch }” in “{ $project }” directly? Changes are saved without another review.
# Button that confirms a grant for Main.
assistants-allow = Allow direct edits
# Button to go back to choosing a project.
assistants-back = Choose again
# Button ending just this connection.
assistants-stop = Stop
# State on an approved connection showing which project it can use.
# $role: the access level, for example View only.
# $project: project name, for example Cabinet.
# $branch: branch name, for example Main.
assistants-access = { $role } · { $project } · { $branch }
# State on an approved connection that made several branches. A line for each branch follows.
# $role: the access level, for example Own branch.
# $project: project name, for example Personal / Cabinet.
assistants-shared = { $role } · { $project }
# Label of the branch the assistant works on now, among the names of its other branches.
# $branch: branch name, for example Assistant A107-80C1: round base.
assistants-works-on = { $branch } · working here
# Hint below the branches one assistant made to try different ideas.
assistants-review-several = Open a document’s History to look at each branch. Merge the one you want and delete the others.
# Hint on an assistant's private branch.
assistants-review = Open a document’s History to inspect this branch and merge it when ready.
# Hint when starting an assistant branch from an empty project. Only a document has History.
assistants-first-document = To review an assistant branch, create a document on your branch and open its History.
# Button in History to take back one change an assistant made, across documents.
assistants-revert = Revert
# Error when a change of an assistant can no longer be taken back safely in History.
assistants-conflict = Could not revert this change. Check for later edits, changed references or a rebuild failure. Nothing was changed.
# Question under the assistant’s project and branch.
# $name: the name of the Part or Assembly, for example Enclosure.
assistants-step = Export “{ $name }” as STEP? This includes the complete model.
# Question under the assistant’s project and branch. STL has no unit field.
# $name: the name of the Part or Assembly, for example Enclosure.
assistants-stl = Export “{ $name }” as binary STL? This includes the complete model in millimeters.
# Question under the assistant’s project and branch. 3MF is a 3D printing format.
# $name: the name of the Part or Assembly, for example Enclosure.
assistants-three-mf = Export “{ $name }” as 3MF? This includes the complete model in millimeters.
# Question under the assistant’s project and branch. OBJ is a 3D mesh format.
# $name: the name of the Part or Assembly, for example Enclosure.
assistants-obj = Export “{ $name }” as OBJ? This includes the complete model in millimeters.
# Question under the assistant’s project and branch.
# $name: the name of the Drawing, for example Lid details.
assistants-pdf = Export “{ $name }” as PDF? This includes all sheets.
# Hint about one-time approval before choosing a file.
assistants-export-once = Choosing a new file allows this export once within five minutes of the request. Existing files are never replaced. The assistant gets no path or file contents.
# Button that opens the native Save dialog to approve one export.
assistants-destination = Choose file and allow once
# Button for refusing a pending export or revoking an approved one.
assistants-cancel-export = Cancel export
# State after a file was chosen.
# $path: the destination shown only in this window, for example /Designs/Lid.pdf.
assistants-approved-file = Allowed once to “{ $path }”
# Error after the file picker closes without a valid new destination.
assistants-export-failed = Check that this request is still current and choose a new file with the requested extension.
