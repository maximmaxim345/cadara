# Sync: what peers of one project send each other

Status: built as the `sync` crate (steps 28 and 29 of the foundations plan).
The `connection` crate has its transports and the `session` crate drives it
for the app (`sessions.md`, `joining.md`).

Scope: the messages between two peers that share a project, from the check
of versions to a state in which both hold the same entries and files, what
is passed on without being saved, how a lost connection carries on,
the bounds on what a peer accepts, and what a host lets a guest write.

Builds on: the entries of format 2 and the rules a project receives them by
(`history-semantics.md` sections 2 and 3), attachments named by the hash
of their bytes (`attachments-and-step-import.md`), the versions of the
project file (`saved-format.md` section 2).

## 1. What each side promises

- Peers send entries as the project file holds them, unchanged and under
  the keys they have. Syncing never writes an entry, so a second sync of
  two peers with nothing new sends none.
- Every peer gets the whole history, every branch, every checkpoint and
  every attachment. User state entries are part of it, what a viewer keeps
  private is not (`sessions.md` section 3).
- A peer only passes on, and only calls stored, what its device has
  stored. A crash right after sending therefore never leaves another peer
  with more of a project than the one it came from, and "accepted"
  (`sessions.md` section 6) means that the host stored it.
- What a received entry does is decided by the project alone
  (`Project::receive`): it joins the log, is a duplicate, waits aside for
  its history, or is refused. The order entries arrive in changes nothing.
- An entry joins the log only once the files it adds are here and stored.
  A connection lost in the middle of a file leaves its entry out, also of
  what waits aside.

## 2. Transport

A transport moves whole messages of at most 64 KiB between two peers over
two channels. It is a trait, and the crate has none of its own:

- **Reliable**: every message arrives once and in order, or the connection
  counts as lost. What one side sent before it closed can still be read.
- **Unsaved**: a message may come late, twice or never.

A longer message is split into frames whose first byte tells whether more
follow, and joined on the other side. A transport whose buffer is full
says so, and the peer goes on later, with what matters most first: what it
stored, then unsaved values, requests for files, which files it got since,
entries, and pieces of files. So a large file never holds up an edit.

One call of a peer reads at most 1,024 frames, and stops once the messages it
read inflated to 32 MiB. A small frame can inflate to a thousand times its
size, so counting frames alone would let one peer hold the app up. What is
left stays in the transport, and the caller calls again until it is read.

The transport encrypts and protects what it carries. The sync crate checks
the bytes of files against their hash and the structure of everything
else, but a changed number in an entry it can't tell from the real one.

## 3. The exchange

Both sides do the same steps, whoever started the connection:

1. **Versions.** The first message tells the versions of the messages, of
   the project format, of every module the build can write and of the
   unsaved channel. All must be equal, a module only one side has counts as
   newer there. Otherwise the connection ends before anything of the project
   is named. The older build says "Update Hinagata to join this session.", the
   newer one that the other needs an update first, and two builds that are
   each newer in something that both need one.
2. **Welcome.** Once the caller lets the project pass (`Peer::share`, for a
   host after it admitted the guest), a peer names the project, the root of
   its fixed ids and itself, by a name that is new whenever its app starts.
   A guest without a copy makes an empty project from them. Peers of two
   projects end the connection. A host then tells its guest what they may
   write (section 8).
3. **Summary.** Each side lists the entries it stored, those it holds but
   does not count yet (not stored, or waiting aside) and those it refused,
   and how many files its log names. Entries are listed per session as runs
   of consecutive clocks, so the list is exact and short: a history of
   10,000 entries of one session takes a few hundred bytes.
4. **Entries.** Each side sends what the other doesn't list, in key order,
   and from then on every entry it stores, whoever wrote it. A host thereby
   passes on what each guest writes, and an entry reaches a peer once even
   when several others have it.
5. **Status.** The receiver answers with the entries it stored, holds or
   refused. An entry it had to let go, since too many wait for their
   history, is told as gone and sent again once it stored more. A refused
   entry is told once and never sent again.

Who finds the versions unfit says so before it ends the connection. A later
version may judge them otherwise, and its user then learns why. The first
message and this refusal never change, so builds of any two versions read
them of each other:

| Message | Bytes |
|---|---|
| Versions | `0`, `0`, then `{"protocol":2,"format":2,"modules":{"<module id>":2},"unsaved":1}` |
| Refusal | `0`, `1`, then `{"reason":"older"}` |

The first byte is that of a last frame, the second names the message, and
the rest is plain JSON. A later version may add fields and other reasons.
This version reads at most 16 KiB of either, and of the first message only
one that has all four fields with the types above, so later versions keep
both. The reasons say what the one reading them is: `older`, `newer` or
`different`. One it doesn't know reads as "The other peer refused the
connection." So does `elsewhere`, by which a host ends a connection its guest
replaced (section 8).

A message that comes before its turn ends the connection and is not read.
Until both agreed only the versions are taken, then only the welcome, and
the summary only once this side let the project pass. So a peer nobody let
in can send a few KiB at most.

A guest that reconnects starts at step 1 with what it holds then. Nothing
of the last connection has to be remembered.

An entry that names a refused one in what its writer had seen still
travels, and waits aside (`history-semantics.md` section 3). Once two peers
have nothing left to send, each can list what waits aside and why: it
builds on a refused entry, on one no peer sent, the replay crashed on it or
on one it builds on, or it holds data of a module this build does not have.
Entries that only wait for their replay are not listed.

## 4. Files

- The receiver asks for a file by its hash when the first entry that adds
  it arrives, from the length it already has on. That entry and the ones
  behind it on the same connection wait.
- A whole file is checked against its hash and stored on its own, before
  the entry joins the log. Once that is stored too, a restart asks for it no
  more.
- The device keeps the files of all projects in one place, and what lies there
  of other projects is nobody's business. So a project remembers which files
  it was given, and gives out, tells of and exports only those. For any other
  file an entry names, the peer that sent the entry is asked, also when the
  device has one of the same hash, and it takes the time any file takes.
  Whoever sends an entry without having its file is answered as if nobody had
  it: the entry joins, and the file is not looked for on this device. The user
  still sees it when it is here for another project.
- **What gives a project a file.** Four things do: the user adds it on this
  device, a peer sends its bytes, the archive or project it was made from
  held it, or a document that uses it is copied from a project that was given
  it. An entry that comes over a connection never does, whoever it says
  wrote it, since a host can write one in the name of its guest.
- **Files the list lacks.** An app that kept no list, on this device or on
  another one of the user, may have added files, and a list can be lost. So
  as a project opens, each file its log names that is on the device and not
  on the list is looked at. It joins the list unless something else in the
  projects folder names it too: another project, its open drafts, its backups
  or its waiting entries. Whoever the entry says added it makes no difference.
  - A copy of the project names its files by the same entries, so those don't
    count. A file added to the copy alone does.
  - A log or folder that can't be read may name any file, so then none joins.
  - One case more counts, so that two projects of an older app that share a
    STEP file both keep it: a file the entries say the user added, in a folder
    that shows neither that there was a list (`given.state`,
    `given.unread.state`, `given.lock`) nor a session (`host.state`,
    `join.state`, `viewer.state`, `waiting.entries`).
  - A file that is left out counts again once a peer sends it or the user
    adds it.
- What the other projects name is read once and kept while the app runs, and
  again only of a file that changed. A thread does that at the start of the
  desktop app. A project whose list lacks nothing waits for none of it.
- **What is left of the risk.** Somebody who may write to a project, and knows
  the hash of a file on the device that is not of this project, still gets it
  in two cases. Nothing in the projects folder names the file any more, as
  after the project that did was deleted or moved out of the projects folder,
  or more than five folders deep into it, and the month until the file is
  removed is not over. Or an older app made a copy of the shared project, or
  imported it from an archive they prepared, and the entry naming the file
  claims to be the user's: that folder shows nothing of a session. Whoever
  deletes the files that tell of a list or a session makes a folder look like
  that too.
- The list only grows and belongs to the project folder, not to a session
  (`given.state`, `saved-format.md` section 14.16). A copy of the project
  (`Save a copy`, an offline copy, one kept because saving failed) takes it
  along. A `.hinagata` export leaves the other files out and says how many
  somebody else added or another project uses, and that adding them again
  brings them along, apart from those missing on the device. Its import is
  given what the archive holds.
- The hash says nothing about a part of a file, so the bytes of a file on
  its way are always those of one peer. A lost connection carries on in the
  middle with the peer of the same name. With any other peer, and after a
  restart of either app, the file starts again.
- Bytes that don't fit the file (past its length, of another length than
  told before, or not matching the hash once whole) are dropped at once. When
  all came by this connection its peer sent them, and the connection ends.
  When some came by an earlier one, the peer may only have taken a name that
  is not its own, so the file is asked for from the start and nobody is
  blamed.
- A peer that is asked gets 20 s, and 1 s more for every 64 KiB it sends, but
  never more than 20 s ahead. After that another connected peer is asked
  instead, from the start, and the first one is told to stop. What still
  comes of the first request counts for nothing, since pieces name the
  request they answer. Without another peer to ask, the first one goes on.
- A peer that was too slow with a file, or said it lacks it, is asked for it
  again only once every other connected peer was asked too, or did not ask
  within 20 s of its turn. One that connects anew comes after those already
  there, so answering, leaving and coming back gain it nothing. Each time the
  file went around, the time doubles, so peers that are all slow finish it
  too. A peer that has sent none of its bytes gets no more than the 20 s.
- A peer that doesn't have a file its log names (`attachments-and-step-import.md`,
  a missing file) says so. The entry then joins the log without it, as in a
  project opened with a missing file, and the file is asked for from every
  other peer. Files a log named before the connection are asked for too.
- A log can name any number of files nobody has. One call looks at 4,096 of
  them, and the next one goes on after those, so each has its turn.
- A file there is no room for beside the others of the same peer (section 6)
  is given up and asked for again once there is.
- For the total a host takes from all its guests a file on its way counts with
  what came of it, and only for its sender with the length told. So somebody
  who announces a long file and does not send it takes no room from others.
  When there is no room for a file otherwise, files of other guests of which
  nothing came for 20 s give way. One that comes slowly does not.
- Once a peer has a file it said it lacked, because another one gave it or
  its user imported it again, it tells who had asked, and that peer asks
  again if it still wants it. An entry adding the file again comes after
  that, so it waits for the file as usual. So a lost file comes back from
  whoever has it, also through others and on open connections.
- The files of an entry the project refuses are removed from the device
  again, unless its log names them. What a lost peer sent of files not in the
  project yet stays for 10 minutes, or as long as an entry waiting aside
  names it.
- A peer gives out only files its project's log names, though the device
  stores those of every project in one place.

## 5. The unsaved channel

What a peer shows to others without saving it, such as an open draft
(`sessions.md` section 4), goes into slots only that peer writes:

- Each value carries a rising number, and only a newer one replaces what
  is shown. A value taken back stays known for 30 s, so a late message
  can't bring it back.
- A value is said again every 10 s, which makes up for lost messages. One
  that nobody said for 30 s goes away.
- A new connection is told all that shows at once, over the reliable
  channel. Others joining or leaving changes nothing for who sees a value
  already.
- The host passes values on between its guests, and takes back those of a
  guest whose connection is lost. They come back when the guest connects
  again.
- A value taken back, and one too large for one message, goes over the
  reliable channel.
- Nothing of this enters the log or a file. The channel carries any JSON up
  to 4 MiB, and a larger value is refused where it is set. Peers check that
  it is JSON and keep and pass it on as text, since a parsed value can take a
  hundred times as much memory. Who shows it parses it, and has to expect
  that this fails. The slot of a draft is the id of its data, and its value holds the name of
  its writer, the branch, the module of the data, what the workspace gives
  of the draft (for a part its step and where it goes, for an assembly the
  open item, whether it is new, and what a drag moves) and, once accepted,
  the key of the entry that brought it.

## 6. Bounds

What another peer sends is untrusted. A message that can't be read, breaks
the order of section 3, lists no entries where it should or passes a bound
ends the connection, and changes nothing in the project. Without ending it,
unsaved values above their bound are left out, files there is no room for
wait, and files of lost peers go, the oldest first. A bound on what a peer
sends holds for each connection on its own, so one peer never uses up what
others may send:

| What | Bound |
|---|---|
| One frame | 64 KiB |
| The versions and a refusal | 16 KiB |
| The welcome, and a message naming one file | 1 KiB |
| One unsaved value | 4 MiB |
| Any other message, as JSON | 32 MiB, checked while it is inflated |
| Entries sent and not yet answered | 4 MiB of JSON, or one entry above it. Together 40 MiB at the receiver, each at its share of the JSON or its size in memory, whichever is more |
| Runs of clocks in what one peer says it stored, holds and refused, together | 1,048,576 |
| Entries it may say it let go | those this device's log holds |
| Reasons for refusals kept | those of the host, for this device's own entries |
| Entries whose fate a peer has not read yet, and entries refused with sessions met on one connection | 262,144 each |
| One file | 1 GiB |
| Files asked for at once | 64 |
| Files asked for in vain that a peer is told of once they are here | 16,384, for more it asks again when it connects |
| Files held that are not in the project yet, with those on their way at the length told | 4,096 and 1 GiB |
| Files and bytes of all lost peers together that are not in the project yet | 4,096 and 1 GiB |
| Files a host takes from all its guests together, each counted as 4 KiB at least | 2 GiB, in a browser 1 GiB |
| Files it is known of who was asked for them in vain, of all peers together | 4,096 |
| Unsaved values | 1,024 and 16 MiB of JSON, of a guest at its host 64 and 4 MiB |
| Entries waiting aside | 16 MiB (`saved-format.md` section 14.16) |

What a peer is to be told is kept as sets: which entries were stored, held,
refused or let go, which files it is asked for or is to stop sending. So a peer
that reads nothing, or sends one thing over and over, makes none of them
longer. Only ever new entries do, up to the bounds above.

The total for the files of guests counts those the people let in to this session
added to the project, also before a restart of the host, and all that came
since. The files of the host don't count, and neither do those from before the
session. An entry that would pass it is refused as soon as the
lengths of its files are told, before they arrive, and the work moves into its
writer's offline copy (`sessions.md` section 6). Changes without files go on.
Room is made by dropping files that stopped coming, but only when that is enough
for the new one. The host is told once, when an entry is refused and its
guests gave nine tenths of the total: files rarely add up to the last byte.
Removing a guest frees nothing, since what they added stays in the project.
Ending the session and starting a new one does: it takes as much again.

An entry above 32 MiB, or one adding more than 4,096 files, can't be shared:
its sender ends the connection and names it, and so does a receiver that is
sent one, without naming it. A file above 1 GiB counts as one the sender
doesn't have.

A host refuses an entry of a guest whose files are above 1 GiB together, also
when the project has all of them already, since every other guest would have
to hold them at once. It adds up the files the project was given and the
lengths the guest told, so nobody learns of a file of another project. An
entry of the host itself, or one that is in the project since before, goes on:
a guest takes it before its files are here, and they join the project one by
one.

## 7. What an entry may hold

Little is refused, since an entry that is takes everything its writer did
after it along. Work that small entries make grow is bounded where it
happens instead:

1. **On receipt**, an entry past a bound below is refused, like one that
   breaks a rule of the stored form (`saved-format.md` section 14.11).
2. **On replay**, a change past a bound applies less
   (`saved-format.md` section 11).
3. **In the build**, a step, a joint or an instance past a bound fails or is
   not shown, with a reason, and can be corrected by anyone (`steps.md`,
   `assembly.md`). So no count is ever refused, however high.

| What an entry holds | Bound on receipt |
|---|---|
| Any text: a name, an expression, a path, the name of a file | 64 KiB |
| A parameter's name, and the value left where a deleted one was used | 1 KiB, since each use repeats it, and 32 bytes for the number a merge puts behind a name that is taken |
| A number | finite |
| The time it was written | before the year 10000 |
| How deep its data nests, as the name of a face on a chain of Extrudes does | 1,000 levels (`saved-format.md` section 4) |

The bounds on receipt read the entry alone, so every peer refuses the same
entries in every order of arrival. The ones on replay read what the entries
before it in key order left. Neither counts time or memory.

They hold for what another peer sends. Opening a project, a second window,
joining two copies of a file and reading back what waited never refuse for
them, and a load only reports such an entry. An entry this device refused
from a peer before stays refused when a copy of the file holding it is
joined, and what builds on it waits. The app's own fields stop at
them, "Create parameter" is offered up to them, and a rename or a change of
units that would write a longer text does nothing and says so
(`design-panel.md`), so only a project from before the bounds, or one written by another
tool, holds such an entry. Sharing it ends the connection on its sender's
side, before the entry goes out, with "A change of this project holds a
text or number that can't be shared."

**Changing a bound.** Peers of one session have equal versions of the format
and of every module (section 3), so moving a bound raises one: that of the
module, or of the format for the bounds every entry has. Where the file holds
the same as before, the version of the messages is enough, which leaves older
builds the projects they can read. How deep names nest came with version 2 of
the messages: a build before it reads about 54 levels, and would lose the
connection instead of being told to update.

- One on receipt may only rise. A peer with a lower one would refuse
  what others hold already.
- One on replay comes with a migration that keeps what older changes did.
- One in the build may move freely, also between native and web, since it
  only changes what is shown.

A project remembers which versions refused an entry
(`saved-format.md` section 14.16). A build with others forgets it, so a peer
sends the entry again and it is judged anew.

## 8. A host and its guests

One peer can be the host of the project (`Peer::host`), who decides what each
other one writes. Its guests are `project::Participant`s with one of the
roles of `sessions.md` section 3. Whoever is on a connection the host didn't
name a participant for gets nothing of the project and writes nothing into it.
Two peers without a host, such as two devices of one person, take all of each
other's entries.

**Who somebody is.** The transport proves who is on a connection and names
the participant (`Peer::share_with`), an id the host gives on admission.
A display name and a user id prove nothing, since every guest knows those of
all others. Two people may have one name. A user id belongs to one person in
the session, and never to a guest when it is the host's. Whoever asks to join
under a user id that is known, of somebody in the session, somebody removed or
somebody who only wrote in the project, is admitted once the host confirmed that
they are the same (`AdmitError`, `Admission::replace`). A person has one
connection: with a new one the host ends the older, whose guest should not
connect again on its own.

**Sessions.** Every entry belongs to a session, and the session to a user and a
branch. The host gives each guest a random key once. The guest makes the ids
of its sessions from it: 6 random bytes, then a hash of the project, the branch
and those bytes under that key. So a guest can start sessions while offline,
the host sees without a list whose session it is and on which branch, and
nobody else can make such an id.

**What the host checks.** Every entry of a guest is judged when its turn comes,
before its files are asked for:

1. One the project holds already with the same content counts as accepted,
   whatever the guest may write now. Another one at a key the project holds is
   refused.
2. The stored form, the clock and the bounds of section 7 hold, and the entry
   says what its writer had seen.
3. It belongs to a session of this guest, which starts once, under the guest's
   user id, with the root of the project. A name it gives has to be the one the
   host let the guest in under. User state therefore always counts
   for the guest themselves. The start is in the project or was accepted before,
   so no entry gets in whose writer nobody knows.
4. The role allows it now: with `View only` nothing, with `Edit own branch` only
   sessions on that branch, and nothing all branches share, such as their names.
   What they share is told by the id of the data, as the replay does, whatever
   module an entry claims. The fixed ids of such data count before it is there.
   A guest who could edit everything before may have changed shared data in a
   session on that branch. In the undo scope of such a change that session writes
   nothing more, no undo, redo or change, since the replay lets an undo there
   reach every branch.
   A merge goes into the branch of its session, and a new branch gets an id no
   other has.
5. It names no refused entry in what its writer had seen, else it is refused
   with that one. One that names an entry the host doesn't have is told as gone
   and comes again later.

A refusal holds for its connection only and is told with its reason. A guest
keeps the reasons its host gives for what it wrote itself, and nobody else's
reason is kept. The project doesn't remember it (as it does in section 3): a guest can name the
key somebody else's next entry will have, and would keep that one out. After a
reconnect refused work is judged anew, by the role that holds then.

A guest trusts its host on who may write what, and checks only the form, the
clock and the bounds itself.

**A changed role** is told with the next message and holds for the next entry.
A guest starts as `View only` until the host said more. Its project follows
(`Project::set_grant`), so its app stops what the host would refuse.

**A removed guest** still learns which of their own entries the project holds,
and that the others are refused, so their app can keep them. They get no
entries, files or drafts, and nothing that tells when others work. Their side
sends and awaits word of their own entries only. Admitted again they are a new
participant with a new key. A person who lost what proves who they are asks again
under the user id they had. Once the host confirmed it they get a new place, and
the one before is removed.

**Drafts.** A guest speaks for their own drafts alone, since the host passes
them on under a name made from the participant, and a viewer shows none.

**Refused work.** Once the host answered to everything a guest sent, the guest's
app is told that some was refused, and gets a copy of the whole local project
under a new id (`Peer::refused_work`). It stores the copy and only then lets the
refused entries and all that builds on them go from the shared project
(`Peer::let_go`), which remembers their keys, so a second window or an
older file can't bring them back. When storing fails, or the design was changed on
top of them meanwhile, nothing goes and the app asks for the copy again. Neither does
anything the host has not refused on the connection open by then: after a reconnect
it may have accepted the work, when the guest got the role back. Work let go of
that the host accepted from another window comes back when the host sends it.
The same work gives a
copy of the same id, so an app that ended in between makes no second one, and
more work one of another id, so no copy somebody edited is written over.

The host's list of participants, with their roles and keys, is a file of the
host's device (`Admission::to_bytes`, `saved-format.md` section 14.16).

## 9. Limits

- The summary compares keys, not content. Two peers that already stored
  different content under one key, which no build writes, don't find out.
- A guest can't check the roles of others. It takes what the host passes on.
- The time an entry records is its writer's word.
- A guest who calls themselves something else after they were let in goes on
  under the name from then in this project, which their app does by itself. The host
  says that name whenever they come back. An app from before that starts its
  next session under the new name. The host refuses it, and the work moves into
  the guest's offline copy (`sessions.md` section 6).
- A guest sees the unsaved values of all others over its one connection to
  the host, so many guests with many values share its bound there.
- A host whose files were restored from an older backup refuses what guests
  write in sessions it gave out since. They keep it as refused work.
- A draft taken back while the host's app restarts may show again for up to
  30 s, from a guest that had not noticed the restart.
- A peer that sends just fast enough can hold up a file nobody else is asked
  for meanwhile. At 64 KiB a second a file it calls 1 GiB long takes over
  four hours.
- Several connections of one person count as several peers, so each of them
  can hold a file up for 20 s whenever its turn comes. A guest has only one.
- A file whose entry had not arrived when the app ended stays on the device
  if that entry never comes.
- Which of this device's changes the host has stored is known from what the
  host last said. The app keeps that beside the project (`join.state`,
  `saved-format.md` section 14.16), so "1 change waiting" (`sessions.md`
  section 6) survives a restart.

## 10. Checks

With several peers in memory, natively and on the web
(`crates/sync/tests/`):

1. Random edits, undos, branches, merges, imports, lost connections and
   restarts on 3 or 4 peers, with entries arriving in any order, twice or
   not at all, devices losing files and showing drafts, and a hostile peer
   that sends files of wrong lengths and bytes. Once all are connected,
   every peer holds the same entries once each, has every file somebody has,
   and shows the same drafts, branches, documents, parts, solved sketches
   down to the last bit, review items and lost edits, and a second sync
   adds nothing.
2. A connection lost after each single message: the next one brings the
   rest, no entry twice.
3. A restart between a file and its entry: the entry arrives, and between
   peers without a host the file is not sent again.
4. A host that crashes before it stored an entry has passed it to no one.
5. An older and a newer build: neither learns anything of the project, the
   older one is told to update. The bytes of the first message and of a
   refusal are those of section 3.
6. Broken and hostile messages, also from a peer nobody let in: the
   connection ends, the project is unchanged, nothing of refused entries
   stays on the device and an honest peer still gets everything. Reasons and
   lists of entries nobody has take little memory (`memory.rs`).
7. A draft shows to every other peer, goes when taken back, when its author
   disconnects and after 30 s of silence, and a late message brings
   nothing back. The host's draft stays for everyone while guests join, and
   a guest that joins sees it at once.
8. A peer that stops in the middle of a file, before or after its length: the
   next one gives the whole file and is not cut off, whatever its name.
9. A file one peer lacks comes to it over an open connection once another
   peer has it. One that a peer never sends, or a byte at a time, comes from
   another after 20 s. Neither peers that never answer nor one that says in
   turn that it lacks the file and has it, or connects again and again, keep
   it from a slow one that has it.
10. A file arrives beside more files nobody has than one call looks at, and
    asking for any number of those ends no connection.
11. Entries no build wrote (`crates/modules/tests/received_entries.rs`):
    args of every kind made from a seed, and those of the baselines with
    their numbers, texts, ids and lists changed. Two peers receive them in
    different orders. Nothing crashes, both refuse, hold aside and show the
    same, and so does a saved copy. No baseline holds an entry past a bound.
    A longer run also builds what comes out, and on Linux fails with the seeds
    of the builds once they take more than 4 GB of memory.
12. A host and its guests (`admission.rs` here and in `crates/project/tests/`):
    a viewer's write, somebody else's user state and session, a merge into a
    branch the role forbids, a valid session id on another branch, one key with
    other content, clocks and times past their bound, two guests of one name, a
    role taken away while offline, a guest removed, admitted again and given
    their place back, data created or copied at the id of the branch list, a
    session whose start never came, an undo and a redo of shared data by a guest
    lowered to their own branch, a user id the host knows already, and a
    connection lost after each message.
13. A copy that can't be written, or an app that ends right after writing it:
    nothing is lost and no second copy is made. A role given back while the
    copy is still being written, and a second window that still holds the
    work: everybody has it in the end.
14. Random edits of a host and four guests whose roles change, who lose
    connections, restart, have full disks and let refused work go late, some with
    an app that lets them write what it should stop, or that sends entries no app
    makes, also undos of shared data after their role changed. After each step the host holds nothing its writer was not allowed then,
    which the test decides on its own. In the end the host and the guests hold the
    same, everything ever stored is there or in a copy, and nobody got in what
    their role forbade.
15. A guest names a file the host has for another project, and a host one of
    its guest (`other_projects.rs`): the answers are the same as without the
    file, nothing is read for them, and nobody gets it, also after a restart.
    A file the guest does give is passed on.
16. Two guests add more files than the host takes in all (`files_total.rs`):
    it holds no more on its disk and in the project, also after a restart
    and when the files come long after the entries that name them. The
    connections go on, and so does the work without files. A file somebody
    announced and never sends holds nobody up, one that comes slowly still
    arrives, the host is told once, and a new session takes more. One that
    can't fit at all takes nobody's place, and the host isn't told. A guest
    who names more of the project's own files in one entry than a peer holds
    has it refused, and the others go on. Everybody gets such an entry of the
    host, with its files.
17. A viewer who reads nothing sends one entry over and over, refused or known,
    or makes the host ask for a file again and again (`memory.rs`): the host
    grows by nothing. One who sends ever new entries is let go, and so is one
    whose small changes would wait behind a file that never comes.
18. A host writes in the name of its guest and names a file of theirs, leaves
    that entry out of its summary, or waits until the guest hosts the project
    or a copy of it: nobody gets the file (`other_projects.rs`). Nor does
    anybody when the list of given files is damaged, can't be written, was
    never made or was last written by another window
    (`crates/session/tests/sessions.rs`), or through an export, its import or
    a copy (`crates/cadara/tests/sessions.rs`), and none of that keeps the
    user from working. A project from a second device of the user, one hosted
    since before there were lists and one whose list is lost keep their files,
    but for those another project names, and so do two projects of an older app
    that share a file. One that a log which doesn't read may name stays out
    (`crates/storage/tests/given.rs`).
