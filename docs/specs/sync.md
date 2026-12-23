# Sync: what peers of one project send each other

Status: built as the `sync` crate (step 28 of the foundations plan), with
peers in memory. Nothing in the app uses it yet: the transport, admission,
roles and every part of the UI follow (`sessions.md`).

Scope: the messages between two peers that share a project, from the check
of versions to a state in which both hold the same entries and files, what
is passed on without being saved, how a lost connection carries on, and
the bounds on what a peer accepts.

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
   is named. The older build says "Update CADara to join this session.", the
   newer one that the other needs an update first, and two builds that are
   each newer in something that both need one.
2. **Welcome.** Once the caller lets the project pass (`Peer::share`, for a
   host after it admitted the guest), a peer names the project, the root of
   its fixed ids and itself, by a name that is new whenever its app starts.
   A guest without a copy makes an empty project from them. Peers of two
   projects end the connection.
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
| Versions | `0`, `0`, then `{"protocol":1,"format":2,"modules":{"<module id>":2},"unsaved":1}` |
| Refusal | `0`, `1`, then `{"reason":"older"}` |

The first byte is that of a last frame, the second names the message, and
the rest is plain JSON. A later version may add fields and other reasons.
This version reads at most 16 KiB of either, and of the first message only
one that has all four fields with the types above, so later versions keep
both. The reasons say what the one reading them is: `older`, `newer` or
`different`. One it doesn't know reads as "The other peer refused the
connection."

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
  the entry joins the log. After a restart it is there and not asked for
  again.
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
  that this fails. What a draft's value holds comes with drafts (step 33).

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
| Entries sent and not yet answered | 4 MiB of JSON, or one entry above it |
| Runs of clocks in a summary | 1,048,576 |
| Entries it may say it let go | those this device's log holds |
| One file | 1 GiB |
| Files asked for at once | 64 |
| Files asked for in vain that a peer is told of once they are here | 16,384, for more it asks again when it connects |
| Files held that are not in the project yet, with those on their way at the length told | 4,096 and 1 GiB |
| Files and bytes of all lost peers together that are not in the project yet | 4,096 and 1 GiB |
| Files it is known of who was asked for them in vain, of all peers together | 4,096 |
| Unsaved values | 1,024 and 16 MiB of JSON |
| Entries waiting aside | 16 MiB (`saved-format.md` section 14.16) |

An entry above 32 MiB, or one adding more than 4,096 files or 1 GiB of them,
can't be shared: its sender ends the connection and names it, and so does a
receiver that is sent one, without naming it. A larger file
counts as one the sender doesn't have.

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
module, or of the format for the bounds every entry has.

- One on receipt may only rise. A peer with a lower one would refuse
  what others hold already.
- One on replay comes with a migration that keeps what older changes did.
- One in the build may move freely, also between native and web, since it
  only changes what is shown.

A project remembers which versions refused an entry
(`saved-format.md` section 14.16). A build with others forgets it, so a peer
sends the entry again and it is judged anew.

## 8. Limits

- The summary compares keys, not content. Two peers that already stored
  different content under one key, which no build writes, don't find out.
- Every guest is taken to write what it sends: which guest may write what,
  under which user and session, and which slots it may speak for is
  checked with admission (step 29).
- A guest sees the unsaved values of all others over its one connection to
  the host, so many guests with many values share its bound there. Shares
  per guest come with admission (step 29).
- A draft taken back while the host's app restarts may show again for up to
  30 s, from a guest that had not noticed the restart.
- A peer that sends just fast enough can hold up a file nobody else is asked
  for meanwhile. At 64 KiB a second a file it calls 1 GiB long takes over
  four hours.
- Several connections of one person count as several peers, so each of them
  can hold a file up for 20 s whenever its turn comes. How many one may open
  is up to admission (step 29).
- A file whose entry had not arrived when the app ended stays on the device
  if that entry never comes.
- Which of this device's changes the host has stored is known while they
  are connected. A status that survives a restart ("1 change waiting",
  `sessions.md` section 6) needs the app to keep it.

## 9. Checks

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
3. A restart between a file and its entry: the file is not sent again, and
   the entry arrives.
4. A host that crashes before it stored an entry has passed it to no one.
5. An older and a newer build: neither learns anything of the project, the
   older one is told to update. The bytes of the first message and of a
   refusal are those of section 3.
6. Broken and hostile messages, also from a peer nobody let in: the
   connection ends, the project is unchanged, nothing of refused entries
   stays on the device and an honest peer still gets everything.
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
    A longer run by hand also builds what comes out.
