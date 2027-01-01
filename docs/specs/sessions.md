# Live sessions: inviting, joining with a code, roles and going offline

Status: built (steps 31 and on of the foundations plan), but for a draft
rebased as a change arrives under it (section 4) and the server between
sessions (section 8).

Scope: a host inviting people into a project with a session code, guests
joining with it, the three roles, what every guest receives and shares,
other people's draft previews, the session's sync status, editing while
the connection is lost and what happens to work the host refuses. A
server that passes work between people who are never online together
comes later (section 8).

Builds on: the project log and its merge rule (`saved-format.md`),
branches and the merge review (`branches.md`),
what each change records about what its writer had seen and frozen
history (`history-semantics.md`), drafts and the recovery
file (`saved-format.md` section 7, `steps.md`), what peers send each other
(`sync.md`), how people find each other, the code, the connection settings
and coming back (`joining.md`),
the per user camera, sections and visibility (`saved-format.md`
section 6), attachments (`attachments-and-step-import.md`), screen sizes
and touch (`ux-core.md` section 5), the web app (`web.md`).

Decided by the owner on 2026-12-18: 5.1A to 5.4A and 6A, and confirmed
in the owner's review of this spec: the host approves each guest, and
refused work is kept as a local copy. Decided in the
approved plan: three roles given by one trusted host that admits every
write, without signed changes, every guest receives the whole history,
every branch and every attachment, peers agree on versions before the
first change, one random user id per install with a display name, a
signaling service the owner hosts, the relay as a setting that is empty
by default, and the server after live sessions.

A sentence ending in "(open point N)" states the proposal of that open
point. Those from 12 on are built as proposed and wait for the owner's
word.

## Without a session

- A project lives on one device: a folder on disk, or the browser's
  storage on the web. Nothing leaves it.
- Every change in the log names the user and the session that wrote it.
  Each install has one random user id and a display name, kept outside
  every project, and its sessions record both (`saved-format.md` section
  14.10). Builds before it wrote every change as `local`, which every
  user inherits as a baseline of their own user state.

## 1. Inviting

- The project's menu (on its card, its page title and its breadcrumb
  segment, `projects.md`) and the title menu of its documents have
  `Invite…`, which opens the Invite box (open point 3). `Invite people` in the
  menu of the button Share does the same (`ux-core.md` section 5.5).
- Before showing a code, the Invite box says "Everyone you admit gets a
  full copy of the project and can keep it, even viewers. Anyone who asks to
  join sees your name." Below the name it says who sees the host's IP
  address (`joining.md` section 3). `What others can see` below that shows
  the rest in place: "Everyone you admit gets every branch, full history, and
  all available attachments, and sees your open drafts. Even viewers can keep their copy
  after you remove them or end the session.", and what the server learns.
- It has a `Your display name` field, which guests see in every message
  about the host (open point 5). The settings of the app show the same name
  (`settings.md`).
- `Start session` starts it. The box then shows the session code, large, with
  `Copy code`, and "You approve each person before sharing starts." It says
  when the signaling service can't be reached or none is set, and when the
  session can't be stored. In a browser both boxes say to keep the page open
  (`joining.md` section 6).
- A session has one code (5.1A). The same code serves every guest, so a
  group can join from one invitation, and the host still admits each
  person on their own (section 2).
- `End session`, left in the box's footer beside `Close`, ends the session
  for everyone, and `Replace code` beside `Copy code` makes a new code (open
  point 10). A late reply to Copy never marks the new code as copied.
  The host stops listening on the old code immediately and
  never listens for the guests of an ended session. A later attempt
  normally finds no open session (`joining.md` section 6).
- If saving `End session` fails, the host keeps trying. Until it succeeds,
  starting a session again in the same window shows the save error. Once
  saved, the host can start again with a new code. Past guests ask again.
- `Cancel` or Esc while the box still says `Starting…` starts no session.
- Closing the box of a running session keeps it running. The project's menu
  then reads `Session…` and opens the same box, with the people in the
  session listed under the code (section 3).
- Hosting changes nothing about how the host's tabs, Undo and autosave
  work.
- One window of Hinagata hosts a project. In another window `End session`,
  `Replace code`, letting people in, roles and `Remove` do nothing and say
  "Another window of Hinagata hosts the session of this project, or of a copy
  of it. Change it there, or close that window to go on here." Once the
  first window is closed, the other one reads what that one stored and
  hosts by itself, and `Invite…` there does the same. A window that had the
  project open before the session began learns of it with the next change
  it saves there. While what the first one stored can't be read, nobody
  hosts and the window tries again.
- In a browser the tab opened last hosts, and the one before leaves its
  guests to it. That one doesn't take them back by itself: once the newer
  tab is closed, guests have no host until `Invite…` is pressed in the
  older one or the page is opened again. The window that lost the session
  says so in a notice, and its `Session…` box offers `Move session here`.
  A tab that was offline when another took over checks again before
  reconnecting, opening rooms or letting a guest back in. Even on a
  connection that stayed open, it neither sends nor accepts edits until
  it knows it still hosts. It cannot bring back a session the other tab
  ended. Ending the session in the old tab leaves the new host running.
  Guests still connected to the old tab can reconnect to the new host.
  This also holds if the new host renamed the project and the old tab
  deletes it under its old name.
  If another tab only moved the project, the host can still end the session
  before it learns the new name.
  When two tabs start separate sessions at once, only the first one
  stored wins. Pressing `End session` in the other tab during startup
  leaves the winner running.
- A session goes on by itself only for the install that started it. In a
  project folder that was copied or synced to somebody else, `Invite…`
  starts a new session. Of a project and copies of its folder on one device
  only one is hosted, the one at the place the session was at last. A
  session that ended keeps no copy from hosting one.
- When the whole projects folder is synced between two computers of one person,
  both count as the same install and neither learns that the other one
  hosts. Then only one of them may have Hinagata open.
- A backup of a project folder holds the session as it was then. Whoever
  goes back to one from before a `Remove` or a lowered role gives that
  person their old access back, and has to take it away again.

## 2. Joining with a code

- The Projects header gets a `Join with a code` pill before `Import`
  (both under `Recent projects` on Phone,
  `ux-core.md` section 5.6) (open point 3). It opens the Join box with
  two fields: `Session code` and `Your display name` (open point 5).
- The Join box says: "You'll get a full copy of the project. The host sees
  your name and chooses what you can edit." Below the name it says who sees
  the guest's IP address (`joining.md` section 3), so name and address are in
  sight before asking.
- The link `What others can see` below that opens the rest in place and closes
  it again, by mouse, touch and keyboard. Nobody has to open it to join, and it
  is closed each time the box opens. It says "Asking to join shares your
  display name and user ID with the host and shows you their name. Once you
  join, you'll get every branch, full history, and all available attachments, while the
  host chooses what you can edit. Everyone sees your name and open drafts, and
  history keeps your name on your changes.", then what the server learns
  (`joining.md` section 3) and "Once admitted, you and the host may see each
  other's IP addresses." On a phone neither box scrolls while the link is
  closed.
- `Request to join` sends the request and is grey until the code has all
  its 8 signs and there is a name. The code only finds the session, it
  grants nothing.
- `Session code` has a box for each of the 8 signs, in two groups of four
  with a small dash between them, which nobody has to type. It is one field
  for the keyboard, the clipboard and Tab (`icara::code_field`):
  - Small letters become capitals, spaces and dashes are left out, and
    nothing goes past the eighth sign. Any other sign stays out without a word.
  - The box the next sign goes into is marked while the field has the focus.
    A press on a box goes to its sign, or behind the last one. A new sign
    pushes the ones behind it on, and in a full code it replaces the marked
    one.
  - A whole code that is pasted replaces what was typed before, also with
    the address of a signaling service after it (`joining.md` section 3).
- While waiting, the guest sees "Once admitted, you and the host may see each
  other's IP addresses." The request tells the host "If you admit this guest,
  you may see each other's IP addresses." With desktop discovery on, the
  Invite and Join boxes and the request add "On your local network, IP
  addresses may be visible before that."
- The guest waits with "Waiting for Robin to let you in", the request
  code of their request ("Request code 7KP-W2M", below) with "Robin sees
  this code beside your request.", and `Cancel`. `Wait in the background` or
  Esc closes the box and keeps the request, `Join with a code` shows it again,
  and the answer then arrives as a notice. Nothing of the project
  reaches the guest's device before the host admits them and both sides
  agree on versions.
- The host sees "Alex wants to join Workshop", whichever page or tab is
  on screen (open point 4), with the request's code ("Request code 7KP
  W2M"), "Confirm who is asking before sharing Workshop. Alex is just a
  display name, so ask Alex which request code is on their screen.", an
  `Access for Alex` choice and `Decline` and `Admit Alex`. Several waiting guests each
  get their own request, shown one after the other ("1 of 2", `Next
  request`). The box lies at the bottom right, on Compact and Phone at the
  bottom, over any open box. Esc doesn't close it, and the page beside it
  goes on working. On Compact and Phone a press on its title line folds it to
  that line, which lies beside the view cube, on the Projects page above the
  floating buttons, and another press opens it again. A new request opens it
  too.
- `Decline` and `Admit Alex` answer only the request the box showed when they
  were pressed. They are grey for half a second once the box shows another
  person or the warning below, so the second press of a double click answers
  nothing.
- When somebody with the same user id was in the project before, `Admit Alex`
  first warns: "Someone named Alex was in this project with the same user ID.
  Everyone who had this project knows that ID, so admit Alex only if you're sure
  it is the same person. Their previous access will end." `Yes,
  admit Alex` lets them in.
- `Access for Alex` starts on `View only` (5.2A), so editing is always
  granted on purpose. Beside the choice the box says what the chosen role
  permits (section 3) and repeats "Even viewers get every branch, the full
  history and all available attachments. Ending access can't take those back."
- `Decline` sends "Robin declined your request." and the guest's device
  receives no project data. The session stays open for others.
- What a guest writes carries the name the host let them in under, and the
  host takes nothing under another one, so nobody can sign as somebody else
  later. A name shows only when a session would take it: 1 to 60 characters
  on one line, none of which turns the text around it.
- The host approves each guest (5.1A). A display name is what the guest
  typed and grants nothing. Two guests may use the same name, and the
  host tells them apart by their request codes. Neither does the user id
  every change carries grant anything, since every guest receives
  everyone's user id with the history. A guest who comes back proves
  to be the same person with a secret of their own (`joining.md` section
  5).
- Versions are checked before any change is sent: the project format, the
  version of every module either side can write and the version of the
  unsaved channel that carries drafts. A guest whose app is older is
  refused with "Update Hinagata to join this session." The host reads once,
  after admitting them, whose version doesn't fit and who has to update
  (open point 8): "Alex can't open Workshop yet, since their Hinagata is
  older than yours. They need to update it first."

### Request codes

- Every request has a request code: 6 letters and digits, without O, 0, I
  and 1, in two groups of 3 with a dash between ("7KP-W2M"). The guest's
  waiting box and the host's request box show the same request code for the
  same request. The host can ask Alex to read it out in the room or on
  a call and compare it before admitting Alex. The app does not check
  who read it or whether the people compared it. The dash is for display.
- The request code is derived from the authenticated key exchange over
  the signaling service and a random value from each side. The same
  exchange protects the WebRTC descriptions after admission. The host
  commits to its value before it sees the guest's and reveals it when it
  submits the request for the host to review. When
  the revealed value differs from the one committed to, the guest's
  screen shows no request code and the request ends.
- A second requester can't get the request code of Alex's request:
  sending a copy of Alex's request on another connection gives other keys
  and other random values, so it arrives as a request of its own with
  another code. Each request gets a fresh code: `Cancel` and a new
  request, also from the same guest, give a new one.
- Like the display name, the request code grants nothing. It only lets
  the host and the guest check that they look at the same request. After
  admission the session list shows each person's request code under
  their name (section 3), so two admitted people with one name stay apart
  there too.

### What the network sees

- Two desktop apps on one network find each other directly. Otherwise
  finding the host goes through a signaling service, which sees the first
  half of the code and both sides' network addresses. After removal it
  may carry encrypted entry ids and receipts (section 6). No entries,
  files or drafts pass through it (`joining.md` section 4).
- A new guest and host can learn each other's IP addresses through WebRTC
  only after the host admits that request. Local discovery uses local
  addresses earlier (`joining.md` section 4).
- The host stores the admission before connecting. If the connection
  fails before the guest receives a pass, the guest must ask again.
  The host then sees the warning about the same user id.
- Hinagata's own service is free since it only brings devices together. The
  project goes from device to device, and Hinagata runs no relay to carry it.
  Devices on different networks usually can't connect that way. With that
  service and no relay of their own, users read in the Invite and Join boxes
  that both usually have to be on one network, in Connection settings why, and
  in the error what helps (`joining.md` section 3). Devices on one network are not
  affected.
- If the devices can't connect and no relay is set, the guest sees over
  Hinagata's own service "Couldn't connect to Robin. Your devices are probably
  on different networks. Use the same network, or set up a relay in Connection
  settings.", else "Couldn't connect to Robin. Try another network, or set up a
  relay in Connection settings.",
  with `Connection settings…` in the box (open point 9). It has the
  `Session server`, `Relay address`, `Relay username`, `Relay password` and,
  but in a browser, `Find people on the local network`. The relay is empty by
  default. In a browser only the current tab keeps the password. After a
  reload the app says where to enter it again and waits before hosting,
  joining or reconnecting. Switching to a relay without a password takes
  an explicit choice and one Save, so a returning guest never reconnects
  between removing one relay and setting up the next (`joining.md` section 3).
  Sessions on one local network need no relay. Saved settings count
  at once, also in a session that runs: people who are connected stay on the
  way they came, and who connects from then on uses the new ones. When the
  saved settings can't be read, the box says so. The signaling service
  and relay stay empty and local discovery stays off (`joining.md` section 3).
- A relay, when set, passes the session's traffic, encrypted, where devices
  can't connect directly. It then sees network addresses, times and sizes
  (`joining.md` section 4).

### Receiving the project

- After admission the guest sees the project arrive: "Receiving Workshop
  · Changes 320/840 · Files 4/12". A change counts as received only
  once the files it needs are stored and checked. If the host also lacks a
  file, the change arrives with that file marked missing. The project opens
  when everything has arrived, in the guest's Personal collection (open
  point 6).
- An interrupted transfer resumes where it stopped the next time the guest
  connects, also after a restart. A change that arrives twice is stored
  once.
- A guest who was in the project before and joins again with a code goes on in
  the copy they have when it came from this host, also in a later session and
  after the host's restart. From any other host, the project arrives in a
  folder of its own ("Workshop (2)"), nothing is asked, and the first copy
  stays as it is, with its edits. This is so when two people host the same
  project in turn, each with a copy of the guest, when the host goes on from
  an export on another device, and once for a copy that ended before the app
  kept whose it is (`joining.md` section 5).
- On arrival a notice says what the guest can do: "You can view Workshop.
  Robin decides who can edit.", "You can edit the branch Alex. Only
  someone who can edit another branch can merge your work into it." or "You
  can edit every shared branch of Workshop, including the main branch."

## 3. Roles

The host gives each guest one of three roles and can change it or remove
the guest at any time from the session list. A guest hears of a changed role,
their removal and the end of the session in a notice. In a guest's copy
`Session…` shows the host, what the guest may do and whether they are
connected, with `Disconnect` and `Connect`.

| Role | What the guest can do |
|---|---|
| `View only` | See every branch, orbit, use Measure, Section and Export, keep a local copy. Nothing they do writes to the shared project. |
| `Edit own branch` | Also edit a branch of their own (open point 12), which everyone in the session receives. Only someone who may edit a branch can merge into it. |
| `Edit shared branches` | Also edit and merge into the shared branches, Main included. Admitting guests and giving roles stays with the host. |

- The session list shows each person with their display name, the
  request code they were admitted with, their role and whether they are
  connected, with `Change access` and `Remove`.
- A viewer's writing tools are greyed with "Robin gave you view only
  access.", in a document as on the page of the project (`+ New document`,
  `+ New folder`, `Import STEP…` and the entries of its menus). A dialog that
  was open when the role was lowered keeps its changes, which `Accept` can't
  store, and `Cancel` closes it, also that of a text or a drawing in a sketch,
  that of a comment being edited or deleted and every dialog of a Drawing.
  `Accept` then says "Robin gave you view only access." and leaves the dialog
  open, so it stores the changes once the person may edit again.
- A viewer can open the flat pattern of a part and export it
  (`flat-pattern.md` section 3), slide and play an exploded view
  (`assembly.md` section 12), and open the comments of a document from the
  page of the project (`comments.md` section 5.7).
- A viewer can still orbit, cut and hide parts for themselves: their
  camera, sections and hidden parts (`saved-format.md` section 6) stay on
  their device. They are no entries of the project's log, not in the
  viewer's copy either, so nothing the viewer writes later can name one the
  host never got. They come back after a restart (`saved-format.md` section
  14.16).
- A viewer raised to an editor writes in a new session from then on. Only
  what they write in it can be shared, and it names only entries of the
  shared project. Their view doesn't change: what they turned, cut and hid
  while viewing still shows, and their first edit on a branch writes it
  anew, as one user state entry of the new session right before the edit.
  Raising alone writes nothing.
- An editor lowered to a viewer keeps their view too. The session they
  wrote in ends, what the host accepted stays in the project, what it did
  not is refused work (section 6), and what they turn, cut and hide from
  then on is private again. Raised once more, they start another session.
- Every write is checked by the host against the writer's role and
  branch at the moment it arrives: a step, a merge and its destination,
  and the writer's own user state (`sync.md` section 8). A write the role
  doesn't allow is refused, and the writer keeps the work (section 6).
- `Edit own branch` changes nothing all branches share: no names of
  branches, also not their own, and no new branches. On other branches such
  a guest turns, cuts and hides for themselves, like a viewer.
- `Remove` stops sending the guest anything new and refuses their writes
  from then on. What the guest already received stays on their device.
  Changes the host already accepted from them stay in the project.
- A changed role takes effect for the next write, also for edits made
  offline before it changed (section 6).
- When the host changes an editor to `Edit own branch`, the guest can
  only view the project until the host stores the new branch. If the
  host changes the role again in the meantime, the latest choice holds.
- When a desktop host closes the project after failing to save the
  session, it tries once more unless another window took over. If that
  fails too, or the app crashes before saving, the session can come
  back with its last saved guest list and roles. Ending records a separate
  local marker so a stale project file cannot restart it. Restoring the
  whole projects root also restores the marker, and if neither write could
  be stored the last saved state may return. Check before sharing.

## 4. Other people's drafts

- While someone has a step dialog, a sketch or an Assembly draft open,
  everyone who has the same branch and the same part or assembly open
  (open point 15) sees it as a translucent outline drawn over the model,
  labeled with the person's name and what they do: "Robin's draft,
  Adding a shelf" (5.3A).
- They show by default. Each draft's label has `Hide draft`, which turns
  into `Show draft` (open point 16). Hiding only changes what this person
  sees, the draft still reaches their device. It holds through History,
  another branch and a closed tab and ends with the draft: the
  next one of the same person shows, also when it replaces an accepted one
  at once, before or after the accepted change arrives.
- The labels are at the top of the view beside the view cube, one below the
  other. Compact and Phone show two and how many more there are ("2 more"). What a draft adds and cuts is violet, a sketch its curves, also
  while this person edits a sketch of their own. In History none shows.
- The name on a label is what the writer calls themselves, like in the
  request box, and nobody checks it.
- In an assembly a draft shows the parts it adds, changes or moves, violet at
  the places it gives them, over the assembly as it is stored: a part being
  inserted or moved, those a joint brings along, the copies of a pattern
  and a part dragged in the view without a dialog ("Alex's draft, Moving
  Bracket"). A draft that moves nothing shows its label alone. An open
  exploded view isn't sent, and while this person takes the assembly apart
  the draft still shows its parts put together.
- A part edited in place inside an assembly is a draft of that part. It
  shows in the tabs of the part and to whoever edits it in place as well,
  not in the assembly (open point 15).
- A draft on another branch never draws over this one.
- Another person's draft is only a picture: it takes no picks and never
  enters the history, Undo, export, constraints, Measure, Section, mass or
  the thumbnail.
- It follows the other person's edits while they type and drag, and goes
  away when they press Cancel, when they Accept (their change then
  arrives as an ordinary change, once), when they leave, lose access,
  disconnect, or nothing has been heard from them for 30 s (open point
  19). A late update never brings back a draft that was closed.
- An accepted draft stays until its change is in the project of whoever
  sees it, 10 s at most, so it doesn't vanish and come back. The model with
  that change then shows once it is built.
- A draft goes out at most ten times a second, a large one less often, and
  never before changes that wait. One of more than 256 KiB shows no
  picture, and a data shows the drafts of at most eight people. While its
  preview is off for its writer, such as after a crash, others see none.
- Drafts of others never hold up this person's own work. Natively they
  build beside it. In the browser, where one worker builds after the
  other, a draft is built when nothing else waits, and one that takes
  longer than a second gives way to an own change. Such a draft, one that
  crashed the worker and one that Stop ended show no picture until they
  change.
- A draft that rests on a step which has not arrived shows once that step
  is there.
- An app that doesn't know drafts keeps and passes them on without reading
  them. One whose parts have another version can't join (section 3 of
  `sync.md`).
- Your recovery file stays on your install and is never sent
  (`saved-format.md` section 7). Others see your open draft only as the
  preview of this section, while it is open.
- When an accepted change of someone else arrives under your open draft,
  the draft is rebased onto it by the recovery file's rules: edits that
  no longer apply show their step errors in its dialog, never dropped
  silently. Not built as it arrives: Accept writes the draft onto the step
  as it stands then, and until then the dialog shows the draft as it was.
- When another person deletes what a tab shows, the tab closes and the banner
  says so: "Block was deleted by another person." With a dialog open in it
  that also says "Your open dialog comes back if they undo that before you
  close Hinagata."
- When another person deletes a thing while this person types something for
  it, its field goes with it and a notice keeps the text: "“Extrude 1” was
  deleted by Robin.", then "What you typed for it:" with the text, and
  `Copy` and `Close`.
  - It covers the new name of a step, a folder of the Design tree, a body, a
    placed part, a joint, a pattern, a motion link, an exploded view, a saved
    view, a document, an inline part, a folder of the project or a branch, a
    comment or an answer that is not posted, a changed comment, the texts of a
    note, a title block or a dimension, the name of a sheet, and a parameter row
    in a document that is deleted.
  - A dialog of a drawing in which something other than a text was changed
    says "Its dialog closed, and what you changed there was not saved.", without
    `Copy`. A new side view or section and a new parts list go with the view they
    belong to. A new view of a model stays, also one that comes with its sheet.
  - What an assistant deletes counts too: "“Extrude 1” was deleted by Assistant
    Codex."
  - Where it names the document itself, it takes the place of the banner above,
    and of the one about another window.
  - The notice stays at the bottom of every page until `Close`, and a tap on it
    never reaches what lies under it. A long text scrolls and is copied whole.
    Several show one after the other, with "1 more" beside the buttons. A
    reply to Copy applies only to the last press in the same notice. In a
    window under 300 px high, as on a phone on its side with the keyboard open,
    it shows the sentence and the buttons in one row, without the text. Closing
    Hinagata drops them.
  - It names a person only when nobody else can have deleted the thing. When
    several people changed the document at that moment, or the person has no name
    or one that could not join a session, it says "by another person". When the
    same person did it in another window, it says "in another window". When the
    deletion came with a merge, it says "“Extrude 1” was deleted." alone.
  - What this window deleted itself needs no notice, and neither does a field
    nothing was changed in or one closed with Esc.
  - A name of a thing longer than 40 letters is cut.
  - A text typed while editing a part in place is also kept when another person
    removes the placed part or deletes its Assembly, and the notice names that.
    The same goes for each of the Assemblies around it (`edit-in-place.md`). When
    something else took the place of one of them, it says "“Pedestal” was
    replaced.".
  - A folder of the project another person renames or moves keeps the name being
    typed for it, also when they undo that. What they do to it on another branch
    changes nothing here.
  - A step dialog, a sketch and the dialogs of an Assembly need none, since
    they stay open and Accept adds the thing again.

## 5. Sync status

- While a project is open and in a session, its card and the title box of
  each of its documents (open point 17) show where its changes stand:
  - `Up to date`: this device holds every change the host accepted and the
    host accepted every change of this device. Syncing again adds nothing
    to the project. The host always reads this.
  - `Syncing`: something is on its way, for 3 seconds at most while changes
    of this device wait, so that an edit does not flash a count. A file the
    host doesn't have either is not waited for.
  - `Saved on this device, 2 changes waiting`: written locally, not yet
    accepted by the host, with or without a connection. What only the user
    sees (camera, sections, hidden parts) is not counted. What the host
    refused counts until it moved into its copy (section 6).
  - `Offline`: no connection to the host, and nothing waits.
- Its tip names the host, "Connected to Robin", "Not connected to Robin" or
  "Another window of Hinagata is connected to Robin", and then the first five
  waiting changes in the words of the History timeline ("Leg · Length 650 to
  680 mm"). The host's tip says how many people are connected.
- A project that is closed shows no status, also when changes wait in it,
  since its log is not read for its card. Nothing shows once the session is
  over.
- Two people changing the same thing at once follow the merge rules of
  the log. A conflict is listed for review and never stops anyone from
  working on (the plan's "History, branches and merge").

## 6. Going offline

- A guest who loses the connection keeps the full local copy and can
  orbit, measure, section and export it.
- A viewer stays read only on the shared project.
- An editor keeps working on the branches their role allows (5.4A). Each
  change is saved on the device at once, survives a restart and shows as
  waiting, with the first of the waiting changes in the status's tip
  (section 5).
- A change counts as accepted once the host has stored it with the files
  it needs (section 2, "Receiving the project"). The host's
  acknowledgement only tells the writer. A connection that drops partway
  through leaves every change the host stored accepted, also when its
  acknowledgement never arrived, and every other change waiting, also one
  whose files were cut off. A guest who never reaches the host again before
  the session ends can't know of an acknowledgement that got lost: such a
  change can go into an offline copy although the host has it too.
  After the session or access ends, the notice names the copy and asks
  the guest to check with the host before repeating changes.
  If a change by somebody else or one the host confirmed builds on it,
  that shared history stays in the project, even across a lost receipt.
- Opening the project from its card reconnects when the host is
  reachable (open point 7). Reconnecting goes in this order:
  1. The host establishes that it is the same person (open point 1) and
     both sides check versions.
  2. Both sides compare what they hold (`sync.md` section 3). A
     waiting change the host already holds was accepted before the
     connection dropped: it is not sent or checked again, it counts as
     accepted whatever the guest's role is now, since a changed role
     takes effect for the next write (section 3).
  3. Only the changes the host doesn't hold are then submitted and
     checked against the guest's current role, like any write (section
     3), in the order they were written.
- Accepted changes sync once, and the status turns `Up to date`.
- Each change records what its writer had seen, on every branch, and
  that record never changes afterwards (`history-semantics.md` sections 2
  and 3). So a refused change takes every later change of the same writer
  with it, also one the role allows on its own: those name the refused
  change in what their writer had seen, and the shared project never
  holds it. Example: offline, Alex, who may edit shared branches, sets
  Leg to 760 mm on Main, then adds a shelf on the branch Alex. Robin
  meanwhile lowers Alex to `Edit own branch`. On reconnect the leg is
  refused, and the shelf is refused with it because it builds on the
  leg. Changes Alex wrote before the leg are checked on their own and can
  be accepted. User state written after the refused change (camera,
  sections, hidden parts) goes the same way, and the offline copy keeps
  it.
- The app never rewrites a waiting change to leave out a refused one,
  since only the user's own action writes a change. Alex can make the
  shelf again in the shared project, with the offline copy open beside
  it.
- Refused work is kept (5.4A): the refused changes, together with every
  change refused with them, go into a new, independent project on the
  guest's device, "Workshop (offline copy)", that holds the guest's whole
  local copy with them (open point 13), in the collection of the
  session's project (open point 6). It opens like any project and can be
  edited freely. The app adds it to the recent projects and says why:
  "Your offline work was saved in the separate project Workshop (offline
  copy), because Robin withdrew your editing access. It did not change the
  shared design.", naming the reason (access withdrawn, removed from the
  session, another branch than their own, a merge into a branch the role
  doesn't allow). The host passes on none of the refused edits. If the
  session or access has ended, the notice instead says, for example,
  "Robin ended the session. Your work is in Workshop (offline copy).
  Some of it may have reached the host, so ask before you do it again."
  Two reasons read "because Robin's project could not take it": all guests together added as many files as one session takes
  (`sync.md` section 6), and the guest writes under another name than the one
  they were let in under. The second happens only to an app from before the
  name was kept, after its user changed their display name. They go back to the
  name from then or ask to join with a code again.
- The first time work is refused for its files the host reads "Guests can't
  add more files to Workshop in this session. To take more, end it and start a
  new one. Files they add until then stay in copies on their devices."
- Refused work that only the user sees (camera, sections, hidden parts)
  makes no copy.
- Waiting changes are dropped only after that copy is stored, also where
  storing takes a while, as in a browser, and only then the notice says that
  it was saved. Until then the tabs of the project stay as they are. The app
  reads the stored copy back first. When another window removed it, a further
  one is written. When more was drawn meanwhile, a further one holds that too,
  and the first one stays as it is, since somebody may have drawn in it. The
  app never deletes a copy. A camera, a section or a hidden part saved while
  the copy is written is in none.
- A connection that breaks before the changes were dropped starts this anew
  once the host answered again.
- When writing the copy or then saving the shared project fails, the changes
  stay in the project, a notice says so and the app tries again after 5
  seconds, then after twice as long each time, up to a minute. A further copy
  of the same project is "Workshop (offline copy 2)".
- Undo in the shared project no longer reaches the user's accepted changes
  from before refused ones were dropped, since that starts a new session of
  the project's log.
- Refused changes that were not dropped yet are checked again after the next
  reconnect, and accepted if the role allows them by then.
- When the host goes offline, everyone keeps their local copy and works
  as above. Hosting never moves to another person on its own.
- Before `End session` and `Remove` the host takes and stores what guests
  had already sent, for a second at most, and tells them. A change the host
  only told it holds, not yet stored in its log, counts as arrived too once
  the session is over: it lies in the host's project folder and joins the
  log later. So it goes into no offline copy.
- On a return after removal, the guest becomes a viewer and checks all
  its own entry ids again, including ones whose receipts may have been
  lost. The host answers only for entries of that writer. It says which
  are stored and which it holds aside, and refuses the rest. The guest
  sends no edits and receives no project updates. It keeps its local
  work while awaiting the answers and tries again after an interruption.
  After a restart the guest stays a viewer and checks again. Each answer
  updates only the entries it covers. If the room disappears after the
  guest learns of the removal, the guest stays a viewer and finishes with
  the receipts it already has. Unconfirmed edits go through the same
  offline copy check as at session end. A guest who missed the notice
  keeps their work offline and cannot rejoin with the old pass.
- When the host admits somebody else with the same user id, the old pass
  can only learn that access ended, for up to 30 days while the session
  runs. The old guest gets no receipts about that user's work and
  finishes the offline copy check with the answers it already has.
- `End session` and `Remove` never delete anything on a guest's device.
  On receiving the notice, an editor's own changes that never arrived become
  an offline copy at once, like refused work (open point 11). Without that
  notice they stay in the local project as waiting work. Changes of others
  never make an offline copy. What this
  device wrote as a user it lost since, as when `user.json` couldn't be read,
  counts as the editor's own.

## 7. Screen sizes, touch and the web

- The Invite and Join boxes are opaque boxes in the middle of the window
  on every size, like the Delete confirmation (`ux-core.md` section 5.2),
  with touch sized controls after a touch (`ux-core.md` section 6.2). The
  request box follows open point 4.
- On Compact and Phone the sync status shows in the document switcher's
  list beside each document of the session's project, and the drawer's
  title box carries it for the open one.
- A draft's label with `Hide draft` is a touch target like any button.
  A tap on the outline does nothing, since a draft takes no picks.
- On the web the same session runs between browsers and the desktop app.
  The code field opens the on-screen keyboard (`web.md`). The local copy
  and the offline copy live in the browser's storage like any project.
  Leaving the page writes waiting changes at once, like autosave
  (`web.md`, "Leaving the page").
- A browser that hosts a session hosts it only while its page is open:
  closing the page takes the host offline for everyone (section 6).
  Whether the code works again once the host is back is open point 2.

## 8. Later: a server between sessions

The first version has live sessions only. Later a server stores and passes
on work for people who are never online at the same time (6A):

- The host signs a receipt for every change it admits, naming the
  project, the person, the session, the branch and, for a merge, its
  destination.
- The server keeps each change with its receipt and passes both on. It
  builds no geometry.
- A person downloading the change checks the receipt, so they accept
  Alex's 760 mm leg on Tuesday although Alex and Robin are both offline.
  A change no host has admitted yet doesn't count as accepted for anyone
  else.
- A receipt proves the host admitted the change. Who wrote it is the
  host's word. How a person knows which host to trust, the receipts'
  form and the keys behind them are designed with the server, before it
  is built.
- Refused offline work stays with its author as in section 6.

## 9. Acceptance

Each check runs with three peers in one session, natively and on the web
where the driver runs there, and passes when the stated result holds.

1. Alex and a second guest both named Alex request to join: the host
   sees two requests with different request codes, each the code that
   guest's screen shows, admits the one with the invited Alex's code as
   `View only` and declines the other, who receives no project data.
2. A guest trying a replaced or ended code finds no matching session when
   nobody else hosts that first group. The host sees no request.
3. A guest on an older app: refused with "Update Hinagata to join this
   session.", nothing sent.
4. A transfer cut halfway through a file, the guest's app restarted: the
   transfer resumes and the guest's project equals the host's.
5. A viewer's write and an `Edit own branch` guest's merge into Main:
   both refused, the work kept with its writer.
6. Robin's draft shows on Alex's same document, not on another branch,
   hides with `Hide draft`, goes on Cancel, and a late update after
   Cancel brings nothing back.
7. Alex disconnects with a draft open: it goes away for the others, and
   comes back for Alex after a restart from the recovery file.
8. Alex edits offline, reconnects with the role unchanged: the change is
   accepted once, every device shows `Up to date`, and a second sync adds
   nothing.
9. Alex edits offline, Robin withdraws editing access, Alex reconnects:
   "Workshop (offline copy)" holds the edit, the shared project doesn't.
10. Robin ends the session: every guest keeps their local copy.

### Checks with peers in memory

The sync crate and host admission (plan steps 28 and 29) prove these
with a host and two guests in memory, the connections between them
simulated, natively and on the web. Each holds in every order the
requests or changes can arrive in, and with the connection dropped after
each message.

11. Indistinguishable requests. Two guests on different installs, both
    named Alex, request to join with the same code at once, and a third
    peer sends a copy of the first Alex's request on a connection of its
    own. The host holds three requests with three different request
    codes, each equal to the code on the screen of the peer that sent it.
    Admitting the request with the first Alex's code sends project data
    to the first Alex alone. Asking again after `Cancel` gives a new
    code. A host whose revealed value differs from the one it
    committed to shows no request code on the guest. A requester that
    leaves before the host revealed its value has shown a request on the
    host.
12. A connection dropping partway through acceptance. Alex holds three
    waiting changes, the second needing a file. The connection drops,
    in separate runs, after the host stored the first change and before
    its acknowledgement, while the second's file is half sent, and after
    the host stored all three and before any acknowledgement. Between
    the drop and the reconnect Robin lowers Alex from `Edit shared
    branches` to `View only`. On reconnect every change the host stored
    counts as accepted and is not sent or checked again, every other one
    is checked against `View only` and refused into the offline copy, the host and both guests
    hold the same entries, no entry is held twice and a second sync adds
    nothing.
13. A refused change with an allowed one built on it. Offline, Alex sets
    Leg to 760 mm on Main and then adds a shelf on the branch Alex, and
    Robin lowers Alex to `Edit own branch`. On reconnect the leg and the
    shelf are both refused, the shelf with "It builds on an edit that was
    refused.", changes Alex wrote before the leg are accepted, neither
    refused change reaches the other guest, and the offline copy holds
    both and builds the shelf on the 760 mm leg.

## 10. Debug driver

`msg invite` opens the Invite box of the shown project, `msg join` the Join
box and `msg connection` the connection settings. `msg
endsession` and `msg replacecode` act on the session. `msg join:<code>:<name>` sends
a join request (`_` types a space). On the host `msg admit:<n>:<role>`
(role `view`, `own` or `shared`), `msg decline:<n>`, `msg
access:<n>:<role>` and `msg removeguest:<n>` act on the n-th request or
person of the session list, from 0. `msg disconnect` and `msg reconnect`
cut and restore the connection, `msg hidedraft:<n>` toggles the n-th
draft's label. `dump` logs the waiting requests and the session list
with their request codes, roles and connection, the sync status, the
first waiting changes and the drafts shown.

## Left out

Accounts, signed changes by each author, one code per guest, a server,
voice or chat, following another person's camera, roles per branch or per
document, sharing part of a project, and moving the host role.

## Changes to other specs

- `projects.md`: `Invite…` (`Session…` while a session runs) in the
  project menu, `Join with a code` in the Projects header, the sync status
  on cards and in the title box. Its "Out of scope" loses sharing.
- `saved-format.md` section 6: user state written by a guest counts as
  that guest's, from their user id, with `local` entries a baseline every
  viewer inherits (plan decision 19). Done with format version 2.
- `ux-core.md` section 5.6: `Join with a code` with `Import` on Phone.
- `docs/debug-driver.md`: the messages of section 10.

## Open points

Points 1 to 11 are settled as picked or proposed here, and `joining.md` says
more about 1, 2, 7 and 9. The secret of point 1 lies beside the project
instead of in the app settings. The rest is built as proposed, 18 and 20
are settled.

Ordered by how much an implementer is blocked without the answer. "Blocks
step 32" marks those the first implementation step (join with a code,
plan step 32) needs.

1. How a returning guest proves to be the same person. Blocks step 32.
   Every guest holds every other guest's user id, so it can't be that.
   Options: A, the host gives the install a secret on admission, kept
   per install in the app settings and never in the project, and a guest
   without it asks again. B, the host approves every reconnect by hand.
   C, wait for the host receipts and keys of 6A. Pick: A, with B as what
   happens when the secret is lost. The host's side of B is built: a guest
   gets their place back only when the host confirms it (`sync.md`
   section 8).
2. The code. Blocks step 32. Proposal: 8 letters and digits that are hard
   to confuse (no O, 0, I, 1), shown as two groups of 4 ("4K7P-WQ2M"),
   valid until replaced or ended, and valid again when the host's app
   restarts with the session. Alternative: three short words, or a code
   that also expires after 24 hours, or a new code after every restart.
3. Where Invite and Join live. Blocks step 32. Proposal: `Invite…` in the
   project's menu and `Join with a code` beside `Import` in the Projects
   header. Alternative: one `Share` button on the project page for both.
4. How a request reaches the host. Blocks step 32. Proposal: a box that
   stays over whichever page shows until answered, without blocking the
   work behind it. Alternative: a notice with `Review` that opens the
   request.
5. The display name. Blocks step 32. Proposal: typed in the Join and
   Invite boxes, prefilled with the last one used and kept in the app
   settings beside the install's user id (`saved-format.md` section
   14.10), and recorded by each session it starts from then on.
   Alternative: set once in a profile before the first session.
6. Where a joined project lands. Blocks step 32. Proposal: in the guest's
   Personal collection under Recent projects, its card marked with the
   host's name, and the offline copy beside it. Alternative: a collection
   `Shared with me`.
7. Reconnecting. Blocks step 32. Proposal: opening the project from its
   card reconnects to the host when it is reachable. Alternative: typing
   the code again.
8. A host on an older version. Blocks step 32. Proposal: the guest sees
   "Ask Robin to update the app so you can join." and the host's request
   box says "Alex can't open Workshop yet,
   since their Hinagata is newer than yours. Update Hinagata to let them in.".
   Alternative: only the guest is told.
9. The relay setting. Blocks step 32. Proposal: `Connection settings…` in
   the Join and Invite boxes, and in the settings of the app (`settings.md`).
   Alternative: only there.
10. `Replace code` beside `End session`. Blocks step 32. Proposal: both.
    Alternative: only `End session`, with a new session for a new code.
11. An editor's waiting changes after `End session`. Proposal: they become
    an offline copy at once, as refused work. Alternative: they keep
    waiting for the next session with that host.
12. The branch of an `Edit own branch` guest. Proposal: named after their
    display name, numbered like documents when taken ("Alex (2)"), made
    on admission from the branch the host has open. Alternative: the host
    names it in the request box.
13. What the offline copy holds. Proposal: the guest's whole local copy
    with the refused changes on top. Alternative: only the refused changes
    and what they need.
14. New branches. Proposal: an `Edit shared branches` guest may create
    branches. Alternative: only the host creates branches.
15. Drafts in assemblies. Proposal: a draft shows only in tabs of the
    document it edits. Alternative: also in assemblies that place that
    part, previewed at each placement.
16. Hiding drafts. Proposal: `Hide draft` on each draft's label, near the
    top of the view. Alternative: one `Show others' drafts` switch in the
    `View ▾` menu.
17. Where the sync status sits on Wide and Medium. Proposal: in the
    title box under the document's kind ("Assembly, Up to date").
    Alternative: a status pill at the right end of the tab strip.
18. A viewer's own view after being raised to an editor. Settled in
    section 3: it stays, and their next edit writes it as their saved user
    state. Left: starting from the project's saved view.
19. A silent author's draft. Proposal: it goes away 30 s after the last
    word from its author. Alternative: it stays until the host reports
    the author gone.
20. A viewer's editable copy. Settled: `Save a copy` in the project's menu
    (`projects.md`) makes an independent project from the local copy, with
    the viewer's own view. Left: only `Export project…`.
21. The name on a label. It is what the writer calls themselves. Left:
    showing the name the host admitted them under, which the host would
    have to pass on with each draft.
