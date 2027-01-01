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
works. The desktop app of a host refuses web pages that call it, also one open
in a browser on the same machine. It takes 100 connections, at most 8 of each
other device and 60 of all others together, so the app itself always reaches
its own listener.

| When | What it says |
|---|---|
| Desktop, no service set | In the Invite, Session and Join boxes: "Only people on your local network can connect. To reach others, enter a server address in Connection settings." |
| Browser, or a desktop app told not to use the local network, no service set | In the same boxes: "To connect, enter a server address in Connection settings. Use the same address on both devices." |
| The host's app can't reach the service | In the Session box: "Can't reach the session server. Only people on your local network can join while we retry." In a browser, or with the local network turned off: "Can't reach the session server. Nobody can join or reconnect while we retry. Check your internet connection and the address in Connection settings." |
| The host's app and the service are of different versions | In the Session box: "Update Hinagata to connect to the session server.", or "The session server needs an update. Ask whoever runs it to update it." |
| The host's app can't be found on the local network | In the Session box: "People on your local network can't find this session. Retrying." |
| The guest's app can't reach the service | In the Join box, after `Request to join`: "Can't reach the session server. Check your internet connection or the address in Connection settings." Over a service of the host: "Can't reach the host's server (wss://meet.example.com). Check your internet connection or ask the host if the address is right." |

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
- The code only lets someone ask. Both apps prove they know it before
  exchanging names and the guest's user id over the encrypted signaling
  link. Asking to join is the guest's consent to connect if admitted.
  The two people can compare the request code before the host decides.
  The app cannot tell whether they did (`sessions.md` section 2). The service
  gives a link two minutes in all, including the decision. Cancel, losing the link or running out of time
  withdraws a pending request. A new attempt needs the user.
- Both apps must support approval before connecting. An older app needs
  an update, even for a return with a pass. Neither side falls back to
  exchanging addresses first.
- After 20 tries with a wrong second group the code is closed. A notice tells
  the host "The code of the session of Workshop was closed after many wrong
  tries. Replace it under Session… in the project's menu to let others join.",
  and the Session box shows "This code was disabled after too many wrong
  attempts. Replace it to let others join." in its place. People already
  admitted notice nothing.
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
| A request already in progress receives an end notice, including from an older host | "This code is no longer valid. Ask the host for a new one." |
| Too many people ask at once | "Too many people are trying to join at once. Try again in a moment." |

The host stops listening on the old code as soon as it replaces or closes
it. A later request normally finds no open session. Another host may use
the same first group. An older host may still say the code is invalid.

## 3. Connection settings

`Connection settings…` in the Invite, Session and Join boxes and in the
settings of the app (`settings.md`) opens the fields below, and `Save` keeps
them. They belong to the install, not to a project, and are never part of a
project's files.

- `Session server`: the address of the service. It starts with the one the
  app was built with, or empty, and emptied it means none. Host and guest need
  the same one for a session. When the host uses their own, the Session box
  names it under the code as `Session server`, wss://meet.example.com, with
  "Send guests both the code and this address." `Copy code` then reads `Copy both`,
  and the copied text is "4K7P-WQ2M, signaling service
  wss://meet.example.com".
- Pasting the invitation fills in `Session code` and `Host's server address`.
  To type an address instead, select `Advanced` when using Hinagata's server
  or `Use a different server` otherwise. After a failed attempt or while
  waiting for a relay password, the box shows `Connection settings…`
  directly. Leaving the field empty uses the
  guest's saved server. A different address applies to this session only,
  including when the guest returns. Local discovery works as usual.
  The hint reads "This address applies only to this session. Your saved
  settings won't change."
- Invite and Join say in sight who sees the user's IP address, before
  connecting. Over `wss://signal.hinagata.app` Join says "Hinagata's server and
  Cloudflare see your IP address, and the host may too once you're admitted.",
  over another service "The session server sees your IP address, and the host
  may too once you're admitted.", and without one only that the host may.
  Invite says the same of the guests the host admits.
- What the service learns shows in Connection settings below its address, and
  in Invite and Join below `What others can see` (`sessions.md` sections 1 and
  2). For Hinagata's own that is "Hinagata's server runs behind Cloudflare to
  help your devices connect, so both see your IP address and Cloudflare may log
  connection details. Our server sees the first half of the session code,
  doesn't keep connection history, and never receives your project. After a
  guest is removed, the server can still carry encrypted edit IDs and delivery
  receipts." For another it is "The session server sees your IP address and the
  first half of the session code. After a guest is removed, it can still carry
  encrypted edit IDs and delivery receipts." Without a server none of this shows.
- The comparison with Hinagata's address ignores a URL fragment such as
  `#example`. A different port, path or query identifies a different address.
  An address the guest types or pastes with the code takes precedence over the
  saved setting. Showing a notice contacts no service.
- Over Hinagata's service, and only while no relay is set, the boxes also say
  what a free service can't do. Join says "Usually only works when both devices
  are on the same network.", or in its place the error after a try, and Invite
  "Guests usually need to be on the same network as you." Connection settings
  says while the field for the relay is empty: "To stay free, Hinagata's server
  only helps your devices find each other while the project goes straight
  between them. Devices on different networks usually can't connect directly,
  so use the same network or enter your own relay (a server that forwards
  encrypted data) below. Hinagata doesn't offer one." The reason is that
  Hinagata's service tells no device its public address (STUN,
  [signaling-tunnel.md](../signaling-tunnel.md#where-traffic-goes)). That fails
  between two home networks too, and in browsers nearly always.
- `Relay address`, `Relay username` and `Relay password`: a relay (TURN)
  of the user's own, empty by default. Some networks let no direct
  connection through, and then the project passes through the relay. One
  relay, on either side, is enough. If the guest changes or clears the
  relay while waiting for admission, the connection uses the settings
  in effect when the guest receives approval.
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
- An address the app can't use says so in the box: "Use a server address
  like wss://meet.example.com without a username or password." or "Use your
  relay's address, like turn:relay.example.com:3478 or turns:relay.example.com:5349.
  Enter the username and password separately." A browser takes only `wss://`.
  The desktop app also takes `ws://`,
  which is not encrypted, for an address that can only be local: this
  device, a private or link-local address, one of a VPN (`100.64.0.0/10`), a
  name of one word or one ending in `.local`, `.lan`, `.internal`
  or `.home.arpa`. For any other it says "An address that starts with ws://
  only works on your local network. Enter one that starts with wss://." Saved
  settings with such an address count as settings with an invalid one, and
  a project joined over one says so when it opens and does not go back to
  its session.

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

If the devices can't connect, the guest sees "Couldn't connect to the host.
Try another network, or set up a relay in Connection settings." When both found
each other over Hinagata's own service and not on the local network, it is
"Couldn't connect to the host. Your devices are probably on different networks.
Use the same network, or set up a relay in Connection settings." With a relay
set, it is "Couldn't connect to the host, even through the relay. Check the
relay address in Connection settings." Once the app knows the host's name it
stands in place of "the host".

## 4. Who sees what

| | Sees | Doesn't see |
|---|---|---|
| The signaling service | the first group of the code, the network address of both, when and how much they exchange | the second group, names, the project, the addresses on the local network |
| A relay | the network address of both, when and how much they exchange | everything else |
| Others on the local network | that a Hinagata session runs on this device, and those who run one too see the first group of a code while someone joins with it, and that somebody comes back to a session | whose, which project, the second group, which session somebody comes back to |
| Host and guest | each other's display name while comparing request codes, and possibly each other's IP address after admission | |
| People in the session | each other's name and shared drafts | |

- Over the signaling service, neither device starts WebRTC, gathers
  candidates or sends a connection description before approval. The
  service and its proxy still see the addresses of their own connections.
  Someone operating the service can see them even if also a requester.
- Desktop discovery uses local addresses to find hosts and reach their
  signaling services. This happens before admission, also when the app
  tries an internet service at the same time. Turn off `Find people on
  the local network` to skip it. The same approval rule applies to WebRTC
  whichever way the apps found each other.

- Whoever runs the service, or breaks into it, can stop people from
  joining. To get between two people they have to know the whole code, and
  comparing the request codes can reveal the substitution (`sessions.md`,
  "Request codes"). This comparison is up to the two people.
- In [Hinagata's deployment](../signaling-tunnel.md#what-the-deployment-keeps)
  the signaling server keeps its working data in memory and discards logs.
  Cloudflare may keep separate logs. Other operators choose their own
  logging and retention policies.

## 5. Coming back

- An admitted guest needs the code no more. Their app and the host's keep a
  secret made for this guest, and each proves to the other that it has it.
  The host sees no new request, and the guest has the access the host gives
  them now. Before either side starts WebRTC the host checks the pass,
  the user id bound to it and the current admission in the project.
  While the project is unavailable the guest tries later.
- Removed guests can no longer start WebRTC with their passes. The host
  tells them of the removal over the encrypted signaling link. To check
  which offline edits arrived, they can ask over that service about their
  own entry ids. Only receipts come back (`sessions.md` section 6).
  Forgotten passes and ended sessions cannot start a connection.
- Removal, cancellation and expiry discard unsent offers and answers
  when the app learns of them. They cannot recall an approval or addresses
  already sent. In particular a guest that already got approval may send
  an offer before it hears that access ended.
- When one service tells the host that another window took over, the old
  window stops answering guests on every service at once, even during a
  pending write. Losing contact with one service only cancels introductions
  on that service. In case a window missed the takeover, it also checks
  ownership before gathering its addresses, sending the answer or telling
  a guest their access ended.
- The app connects again on its own while the project is open: after 1 s,
  then after twice as long each time, at most every minute. `Try again now` in
  the box that `Session…` in the project's menu opens tries at once.
- A host has a key pair for each project it hosts, made with the first session
  and kept for the later ones. It proves with every admission and every
  return that it has the key, and the guest's app keeps the public half with
  its copy. Which project a host names proves nothing, since everybody who was
  ever in it knows its id. So a guest who joins with a code goes on in the
  copy they have only when the host proves the key of that copy. Otherwise the
  project arrives in a new folder, the copy stays as it is, and nothing of it
  is sent (`sessions.md` section 2). A copy of an older build learns the key
  when its pass brings it back. A host with an older app proves none, so
  joining it with a code always makes a new folder.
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
  are in no `.hinagata`, no copy made with `Save a copy` or Duplicate, and not
  in the project's history. Whoever gets the whole project folder gets them
  too, so a project is passed on with `Export project…`, not by copying its
  folder.

## 6. Ending, and when the host is away

- `End session` tries to tell everyone connected "Robin ended the session of
  Workshop. Your copy stays on this device." The host closes this session's
  rooms and connections immediately, even while saving. It stops announcing
  itself nearby when its last hosted session ends. It never reconnects for
  an ended session. A guest who misses the notice stays `Offline` with
  their local work. As when the host is away, their app can still try to
  reconnect while the project is open.
- `Replace code` changes the invitation. People already admitted stay and
  come back as before. Requests already shown stay. The signaling service
  gets a new random claim for the new invitation. The claim used to reclaim
  returning guests' rooms lasts for this session, including restarts.
  Starting another session makes new claims. The service can still associate
  rooms on one connection and observe addresses and timing.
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
9. After `End session`, the host makes no further connection for it, even
   after restarting. A guest who was away keeps their local work offline.
10. A `.hinagata` export, a saved copy and a duplicate of a hosted and of a
    joined project hold no code and no secret.
11. Somebody who has the project hosts it with a code of their own, and a
    guest of the first host joins there: it arrives in a new folder, and
    nothing the guest wrote in the first copy reaches the second host.

## 8. Debug driver

`msg signaling:<address>` and `msg relay:<address>:<user>:<password>` set the
fields of section 3 and `msg localnetwork:on` or `:off` its checkbox. The
projects folder keeps them. The other messages and what `dump` logs are in
`docs/debug-driver.md`, Sessions.
