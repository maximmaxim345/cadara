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
it runs or while someone joins. The system may ask whether Hinagata may use
the local network or accept connections. After a no, the service still
works.

| When | What it says |
|---|---|
| Desktop, no service set | In the Invite, Session and Join boxes: "Only people on your local network can connect. To reach others, add a signaling service in Connection settings." |
| Browser, or a desktop app told not to use the local network, no service set | In the same boxes: "To connect, add a signaling service in Connection settings. Use the same address on both devices." |
| The host's app can't reach the service | In the Session box: "Can't reach the signaling service. Only people on your local network can join while we retry." In a browser, or with the local network turned off: "Can't reach the signaling service. Nobody can join or reconnect while we retry. Check your internet connection and the address in Connection settings." |
| The host's app and the service are of different versions | In the Session box: "Update Hinagata to reach people over the signaling service.", or "This version of the signaling service is too old. Ask the operator to update it." |
| The host's app can't be found on the local network | In the Session box: "People on your local network can't find this session. Retrying." |
| The guest's app can't reach the service | In the Join box, after `Request to join`: "Can't reach the signaling service. Check your internet connection or the address in Connection settings." Over a service of the host: "Can't reach the host's signaling service (wss://meet.example.com). Check your internet connection or ask the host if the address is right." |

## 2. The code

- A code is 8 letters and digits in two groups of 4 with a dash between, such
  as `4K7P-WQ2M`, without O, 0, I and 1. Case, spaces and dashes don't matter
  when it is typed or pasted. The field of the Join box has a box for each of
  the 8 (`sessions.md` section 2).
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
  and the Session box shows "This code was disabled after too many wrong
  attempts. Replace it to let others join." in its place. People already
  admitted notice nothing.
  Tries with a replaced code count the same way. After 20 of them the host
  no longer answers for it.
- A request is sent to at most 5 hosts that show the same first group. With a
  service set, one of the 5 is kept for the host found over it. When
  the connection breaks while a host is answering, the app doesn't try the
  code again by itself, since each try lets a false host guess the second
  group once.

| When | The guest sees |
|---|---|
| Enter is pressed before the code has 8 signs | "Enter all 8 characters, as in 4K7P-WQ2M. You can leave out the dash." |
| No session has the first group | "No open session matches that code. Check the code and ask the host if the session is still open." |
| The second group is wrong | "The code doesn't match. Check both groups of four and try again." |
| The code was replaced or the session ended | "This code is no longer valid. Ask the host for a new one." |
| Too many people ask at once | "Too many people are trying to join at once. Try again in a moment." |

Only the host's app knows that a code was replaced or its session ended. It
says so for 30 days, or until 20 tries with a wrong second group. After
that, and while it is closed, such a code reads as one nobody hosts.

## 3. Connection settings

`Connection settings…` in the Invite, Session and Join boxes and in the
settings of the app (`settings.md`) opens the fields below, and `Save` keeps
them. They belong to the install, not to a project, and are never part of a
project's files.

- `Signaling service`: the address of the service. It starts with the one the
  app was built with, or empty, and emptied it means none. Host and guest need
  the same one for a session. When the host uses their own, the Session box
  names it under the code as `Signaling service`, wss://meet.example.com, with
  "Send guests both the code and this address." `Copy code` then reads `Copy both`,
  and the copied text is "4K7P-WQ2M, signaling service
  wss://meet.example.com".
- A guest pastes that text into `Session code` as it is. The code fills its boxes,
  and the address goes into a field of its own under it, `Host's signaling
  service`. To type the address instead, the guest selects
  `Enter the host's signaling address`. The guest's
  app looks for the host over that service, and on the local network as always, for this
  session only, also when it comes back to it. The connection settings stay as
  they are. The hint says "This address applies only to this session. Your
  saved settings won't change." An empty field uses the guest's own service.
- Only `wss://signal.hinagata.app` has a notice about Hinagata and Cloudflare.
  The comparison ignores a URL fragment such as `#example`. A different
  port, path or query identifies a different address.
  Connection settings shows it while that address is in the field. Join
  shows it when it will use that service. An address the guest types or
  pastes with the code takes precedence over the saved setting. Showing
  the notice contacts neither service.
  When connecting, both services see the device's IP address. Cloudflare
  may log connection details.
  Hinagata's signaling server sees the first half of the code, keeps no
  connection history and never receives the project.
- `Relay address`, `Relay username` and `Relay password`: a relay (TURN)
  of the user's own, empty by default. Some networks let no direct
  connection through, and then the project passes through the relay. One
  relay, on either side, is enough.
  In a browser the password stays in the tab that entered it. After a reload
  or in another tab, Hinagata keeps the address and username and pauses
  connections. This includes hosts and returning guests, even with a
  separate address for the host. In `Connection settings…`, enter the
  password again and press `Save`. To remove the relay, clear its address
  and save.
  Changing the address clears the password field. To switch to a relay
  without a password, enter its address, leave the password empty, check
  `Use this relay without a password` and save once. A returning guest
  waits for the replacement before reconnecting. Leaving the field empty
  alone does not remove a password. Editing the address, username or
  password resets the checkbox.
  A relay set up without a password keeps working without one.
  A browser refuses embedded credentials. For an invalid saved relay the
  address field starts with `turn:`. Replace it and supply the password or
  check the box, or clear the address to remove the relay. Saving waits
  for the browser to check for changes in other tabs. A conflict pauses
  connections and asks the user to reload. If it interrupts a request
  to join with a code, the guest must request access again. Only guests
  already admitted reconnect automatically after the settings are fixed.
- `Find people on the local network`, on at first, only in the desktop app.
  Off, the app neither looks there nor can be found there.
- An address the app can't use says so in the box: "Enter an address
  that starts with wss://." or "Enter an address that starts with turn: or
  turns:." The desktop app also takes `ws://`, a browser doesn't.

On first use the hosted editor at `cad.hinagata.app` uses
`wss://signal.hinagata.app/`, so the code alone is enough. Desktop and
downloadable builds leave the service empty by default. Clearing the address
disables the service, including on the next visit. If the saved
settings can't be read or an address in them is invalid, the box says so.
On desktop the app leaves the signaling service and relay empty and local
discovery off. The saved values stay untouched until the user presses `Save`.
A desktop guest can still use the host's address for one session, also
when returning to it. In a browser unreadable settings pause connections
even for that guest. The browser removes old passwords on open (`web.md`).

If a direct connection fails, the guest sees "Couldn't connect directly to
the host. Try another network or add a relay in Connection settings."
With a relay set, the message is "Can't connect to the host, even through the relay. Check
the relay address in Connection settings." Once the app knows the host's name it
stands in place of "the host".

## 4. Who sees what

| | Sees | Doesn't see |
|---|---|---|
| The signaling service | the first group of the code, the network address of both, when and how much they exchange | the second group, names, the project, the addresses on the local network |
| A relay | the network address of both, when and how much they exchange | everything else |
| Others on the local network | that a Hinagata session runs on this device, and those who run one too see the first group of a code while someone joins with it, and that somebody comes back to a session | whose, which project, the second group, which session somebody comes back to |
| People in the session | each other's network address, name and drafts | |

- Whoever runs the service, or breaks into it, can stop people from
  joining. To get between two people they have to know the whole code, and
  then the request codes on the two screens differ (`sessions.md`, "Request
  codes"). So comparing them is worth it when a code was passed around.
- In [Hinagata's deployment](../signaling-tunnel.md#what-the-deployment-keeps)
  the signaling server keeps its working data in memory and discards logs.
  Cloudflare may keep separate logs. Other operators choose their own
  logging and retention policies.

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
  the connection over. The first one says "Another Hinagata window took over
  the session for Workshop. Open Session… in the project's menu to move it back.",
  and the box there offers `Move session here`. Which window of
  a host hosts is in `sessions.md` section 1.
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
  you while it is closed or your device is asleep." On a computer the page may be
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
