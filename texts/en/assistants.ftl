# Heading in App settings and button opening the desktop assistant connections.
assistants-title = Assistants (MCP)
# Button on the tab strip while local connections are enabled. MCP is the protocol name.
# $count (number): the number of live connections, for example 2.
assistants-count = MCP · { $count }
# Hint in the desktop connection box before the user turns it on.
assistants-setup = Open a project here. Set your assistant’s local MCP command to the cadara-mcp executable, turn on connections and restart the assistant’s connection.
# Hint in the connection box about matching the short label shown by the assistant.
assistants-match = Ask your assistant to call status. Match its label here before sharing a project.
# Notice about sharing an assistant connection.
assistants-privacy = All chats using this connection share its access. The client may send your design, its images and comments to a remote model. Use separate connections for different access.
# Button that starts accepting local desktop connections for this run.
assistants-enable = Turn on connections
# Button that disconnects every assistant and stops accepting connections.
assistants-disable = Turn off and stop all
# Error when the app cannot start accepting local connections.
assistants-unavailable = Could not turn on connections. Check whether another window already has them on.
# Error after the approved connection or open project changed.
assistants-failed = Access could not be granted. Check the connection and choose an open local project again.
# State on a connection card before the client has given any name.
assistants-unknown = Unknown client
# Label on a connection card. Clients choose their own names. Models are not identified by MCP.
# $name: the name reported by the client, for example Studio.
assistants-reported = Client reports “{ $name }”. Model unknown.
# Hint on a pending connection when there are no eligible projects.
assistants-empty = Open a local project first. Guest projects cannot be shared.
# Heading above the list of projects the user can choose.
assistants-choose = Choose an open project
# Button on a connection card. The branch is the one the project has open now.
# $project: project name including the collection, for example Personal / Cabinet.
# $branch: name of the open branch, for example Main.
assistants-project = { $project } · { $branch }
# Button granting a connection read access on the selected branch.
assistants-view = View only
# Button making a separate branch for an assistant.
assistants-own = Own branch
# Button opening the confirmation of direct writes to the main branch.
assistants-main = Main
# Label for the access level of a connection that can make changes directly on the main branch.
assistants-direct = Direct edits
# Hint about the two ways an assistant can make changes.
# $branch: current name of the original main branch, for example Main or Production.
assistants-levels = Own branch lets the assistant start up to 8 branches from this design. You review them in History. Main edits “{ $branch }” directly.
# Hint under the choice of access, about "Own branch". The assistant works on branches of its own and
# cannot read the branch it started from. It is told a number of comments and nothing else.
# $branch: name of the open branch, which the own branch starts from, for example Main.
assistants-start-count = On its own branches, it also learns how many comments people add to “{ $branch }” later, not what they say.
# Hint under the choice of access and under the question before direct changes. Materials belong to
# no single document, so this goes further than editing documents.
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
# Button in History to undo one assistant batch across documents.
assistants-revert = Revert
# Error when a batch can no longer be reversed safely in History.
assistants-conflict = Could not revert this batch. Check for later edits, changed references or a rebuild failure. Nothing was changed.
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
