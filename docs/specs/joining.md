# Joining: finding each other, the code, coming back

Status: built (step 32 of the foundations plan).

Scope: how two people who share a session find each other, what the code
is and what it protects, the settings for the connection, joining without
the internet, and what happens when a connection is lost, a session ends
or the host's device sleeps.

Builds on: what the host and the guests see and may do (`sessions.md`),
what peers send each other once connected (`sync.md`), the files of a
project (`saved-format.md` section 1), the web app (`web.md`).

## 1. How people find each other

The project goes directly from one device to the other, encrypted. To
find each other, the two need one of these:

- **The signaling service**, a small server both can reach. It passes a
  few sealed messages between the two and then has nothing more to do with
  them.
- **The local network**, for two desktop apps on it. They find each other
  without any service and without the internet.

The desktop app tries both at once and takes the first that works. A
browser can neither search the local network nor be called from it, so in
a browser the service is always needed. The project still goes directly
between two devices on one network.

The desktop app looks for others and can be called only while a session of
it runs or while someone joins. The system may ask whether CADara may use
the local network or accept connections. After a no, the service still
works.

| When | What it says |
|---|---|
| Desktop, no service set | In the Invite, Session and Join boxes: "No signaling service is set, so only people on your local network can meet. Add one in Connection settings to reach others." |
| Browser, or a desktop app told not to use the local network, no service set | In the same boxes: "No signaling service is set, so no session can be found. Add one in Connection settings." |
| The host's app can't reach the service | In the Session box: "The signaling service can't be reached, retrying. Until it is, only people on your local network can join." In a browser, or with the local network turned off: "The signaling service can't be reached, retrying. Until it is, nobody can join or come back. Check your internet connection, or the address in Connection settings." |
| The host's app and the service are of different versions | In the Session box: "Update CADara to reach people over the signaling service.", or "The signaling service is older than this CADara and can't be used until it is updated." |
| The host's app can't be found on the local network | In the Session box: "People on your local network can't find this session, retrying." |
| The guest's app can't reach the service | In the Join box, after `Request to join`: "The signaling service can't be reached. Check your internet connection, or the address in Connection settings." |

## 2. The code

- A code is 8 letters and digits in two groups of 4, such as `4K7P WQ2M`,
  without O, 0, I and 1. Case, spaces and dashes don't matter when it is
  typed or pasted.
- The first group finds the session. The second group never leaves the
  devices: both sides prove to each other that they know it, without
  sending it. What they tell each other to connect is sealed with it.
- A code is valid until the host replaces it or ends the session, also
  after the host's app was closed and started again. If the first group
  was taken by someone else meanwhile, the Session box shows a new code and
  a notice says "The session of Workshop has a new code, since somebody else
  uses the old one. People who are in stay."
- The code only lets someone ask. The host admits each person
  (`sessions.md` section 2).
- After 20 tries with a wrong second group the code is closed. A notice tells
  the host "The code of the session of Workshop was closed after many wrong
  tries. Replace it under Session… in the project's menu to let others join.",
  and the Session box shows "This code was closed after many wrong tries.
  Replace it to let others join." in its place. People already admitted notice
  nothing.
  Tries with a replaced code count the same way. After 20 of them the host
  no longer answers for it.
- A request is sent to at most 5 hosts that show the same first group. With a
  service set, one of the 5 is kept for the host found over it. When
  the connection breaks while a host is answering, the app doesn't try the
  code again by itself, since each try lets a false host guess the second
  group once.

| When | The guest sees |
|---|---|
| What was typed is no code | "A session code has 8 letters and digits, such as 4K7P WQ2M." |
| No session has the first group | "Nobody hosts a session with this code now. Check the code, and ask the host whether the session is open." |
| The second group is wrong | "This code is not right. Check it and try again." |
| The code was replaced or the session ended | "This code is no longer valid. Ask the host for a new one." |
| Too many people ask at once | "Too many people ask to join at once. Try again in a moment." |

Only the host's app knows that a code was replaced or its session ended. It
says so for 30 days, or until 20 tries with a wrong second group. After
that, and while it is closed, such a code reads as one nobody hosts.

## 3. Connection settings

`Connection settings…` in the Invite, Session and Join boxes opens the
fields below, and `Save` keeps them. They belong to the install, not to a
project, and are never part of a project's files.

- `Signaling service`: the address of the service. It starts with the one the
  app was built with, or empty, and emptied it means none. Host and guest need
  the same one. When the host uses their own, the Session box says under
  the code "Guests find you over your signaling service,
  wss://meet.example.com. Copy code copies its address too.", and the copied
  text is "4K7P WQ2M, signaling service wss://meet.example.com".
- A guest pastes that text into the code field as it is. When they use another
  service, the desktop app looks for the host on the local network first. In a
  browser, with the local network turned off or when nobody there has the code,
  the Join box says "The host uses another signaling service,
  wss://meet.example.com. Press Save in Connection settings to use it, then
  request to join again.", after "Nobody on your local network has this code."
  where it looked. For an address the guest can't use it says "The host uses
  the signaling service ws://meet.example.com, which this CADara can't use. Ask
  them for a code over another one."
- Connection settings then opens with the address of the code filled in, and
  says under it "This address comes from the code you pasted. Save puts it in
  place of wss://own.example.com, also for your own sessions.", or, for a guest
  without a service, "Once you save it, your own sessions use it too." Nothing
  changes until they save it.
- `Relay address`, `Relay user` and `Relay password`: a relay (TURN)
  of the user's own, empty by default. Some networks let no direct
  connection through, and then the project passes through the relay. One
  relay, on either side, is enough.
- `Find people on the local network`, on at first, only in the desktop app.
  Off, the app neither looks there nor can be found there.
- An address the app can't use says so in the box: "Enter an address
  that starts with wss://." or "Enter an address that starts with turn: or
  turns:." The desktop app also takes `ws://`, a browser doesn't.

When no direct connection is possible, the guest sees "This network needs
a relay to reach the host. Add a relay address in Connection settings.",
and with a relay set "No connection to the host works, also not over the
relay. Check the relay address in Connection settings." Once the app knows the
host's name it stands in place of "the host".

## 4. Who sees what

| | Sees | Doesn't see |
|---|---|---|
| The signaling service | the first group of the code, the network address of both, when and how much they exchange | the second group, names, the project, the addresses on the local network |
| A relay | the network address of both, when and how much they exchange | everything else |
| Others on the local network | that a CADara session runs on this device, and those who run one too see the first group of a code while someone joins with it, and that somebody comes back to a session | whose, which project, the second group, which session somebody comes back to |
| People in the session | each other's network address, name and drafts | |

- Whoever runs the service, or breaks into it, can stop people from
  joining. To get between two people they have to know the whole code, and
  then the request codes on the two screens differ (`sessions.md`, "Request
  codes"). So comparing them is worth it when a code was passed around.
- The service keeps nothing on disk and writes no address and no code into
  its log.

## 5. Coming back

- An admitted guest needs the code no more. Their app and the host's keep a
  secret made for this guest, and each proves to the other that it has it.
  The host sees no new request, and the guest has the access the host gives
  them now.
- The app connects again on its own while the project is open: after 1 s,
  then after twice as long each time, at most every minute. `Try again now` in
  the box that `Session…` in the project's menu opens tries at once.
- The secret belongs to the install. On another device, in another browser
  or after the browser's data was cleared, the guest asks again with the
  code. When the host already has a person of the same install, `Admit Alex`
  first warns that someone with the same user id was in the project before,
  and `Yes, admit Alex` ends the old access (`sessions.md` section 2).
- One guest is connected once. A second window of the same install takes
  the connection over. The first one says "Another window of CADara has the
  session of Workshop now. Take it back under Session… in the project's menu.",
  and the box there offers `Take it back here`. Which window of a host hosts is
  in `sessions.md` section 1.
- The secrets lie beside the project in the projects folder, in files that
  are in no `.cadara`, no copy made with `Save a copy` or Duplicate, and not
  in the project's history. Whoever gets the whole project folder gets them
  too, so a project is passed on with `Export project…`, not by copying its
  folder.

## 6. Ending, and when the host is away

- `End session` tells everyone connected: "Robin ended the session of
  Workshop. Your copy stays on this device." Someone who was away
  learns it when they connect again within 30 days while the host's app is
  open. After that they stay `Offline`.
- `Replace code` changes only the code. People already admitted stay and
  come back as before.
- A session goes on until the host ends it. When the host's app is closed,
  everyone is `Offline` and keeps working (`sessions.md` section 6). When it
  starts again its sessions go on, without opening the project first, and
  the project's menu has `Session…` in place of `Invite…`.
- After 15 s without a sign of life the others see the host as `Offline`,
  and the host's list of people says `not connected` beside a guest.
- A browser hosts only while its page is open and awake. The Invite box and
  the Session box in a browser say "Keep this page open. Others can't reach
  you while it's closed or your device sleeps." On a computer the page may be
  in the background. A phone or tablet stops it soon after another app or tab
  is shown, also when the screen locks. Back on the page it connects again at
  once.

## 7. Acceptance

1. Two desktop apps on one network without internet and without a service
   set: the guest joins with the code.
2. A desktop app and a browser with a service: joining works in both
   directions, also with a relay as the only way.
3. A browser without a service: the box says what is missing, and nothing
   can be sent.
4. A right first group with a wrong second one: the guest sees that the code
   isn't right, the host sees no request. After 20 of them the code is
   closed, and a guest admitted before still comes back.
5. A service that changes what it passes on, or answers in place of the
   host: nobody gets connected.
6. Someone in the middle who knows the whole code: the two screens show
   different request codes.
7. A guest loses the connection and comes back, also after both apps were
   restarted: no request box, the access the host gives now.
8. A guest without the secret but with the same user id: a request box that
   says it can't be proven, never a silent return.
9. `End session` while a guest is away: the guest learns it at the next
   connection.
10. A `.cadara` export, a saved copy and a duplicate of a hosted and of a
    joined project hold no code and no secret.

## 8. Debug driver

`msg signaling:<address>` and `msg relay:<address>:<user>:<password>` set the
fields of section 3 and `msg localnetwork:on` or `:off` its checkbox. The
projects folder keeps them. The other messages and what `dump` logs are in
`docs/debug-driver.md`, Sessions.
