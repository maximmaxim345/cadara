### The boxes about sessions (docs/specs/joining.md, docs/specs/sessions.md). In a session several
### people edit one project at the same time, each on their own device. The host shares a project of
### theirs, a guest joins with a code. The boxes are at most 460 pixels wide, on a phone as wide as the
### screen.

## The menu of a project, and the box in which a session starts

# Menu entry in the menu of a project, while the user shares it with nobody. It opens the box that
# starts a session. One word with three dots.
sessions-open-invite = Invite…

# Menu entry in the menu of a project that is in a session. It opens the box about the session. One
# word with three dots.
sessions-open = Session…

# Heading of the box that starts a session.
# $project: the name of the project, for example "Desk lamp".
sessions-invite = Invite to { $project }

# Sentence at the top of the box that starts a session. It has to say clearly what the user gives
# away. To admit somebody is to let them into the session. A viewer is a guest who may not edit.
sessions-invite-explained = Everyone you admit gets a full copy of the project and can keep it, even viewers. Anyone who asks to join sees your name.

# Hint below the field for the name in the box that starts a session, only for Hinagata's server and
# while the user has no relay. "Usually" matters: some networks allow more.
sessions-same-network-guests = Guests usually need to be on the same network as you.

# Hint below that one: who sees the IP address of the host, over Hinagata's server. Hinagata and
# Cloudflare are names.
sessions-invite-address-hinagata = Hinagata's server and Cloudflare see your IP address, and guests may too once you admit them.

# Hint in the place of the one above, over the server of somebody else.
sessions-invite-address-server = The session server sees your IP address, and guests may too once you admit them.

# Hint in the place of the one above, while no server is set.
sessions-invite-address = Guests may see your IP address once you admit them.

# Link in the boxes that start and join a session, below the hint about the IP address. It shows the
# rest of what others learn about the user below it, and hides it again.
sessions-others-see = What others can see

# Sentence that shows below that link in the box that starts a session. A branch is another line of
# changes in the project, a draft is a dialog that is open and not accepted yet.
sessions-invite-shares = Everyone you admit gets every branch, full history, and all available attachments, and sees your open drafts. Even viewers can keep their copy after you remove them or end the session.

# Sentence below that one and in the box of the host, only in a browser. "You" is the host. The page
# is the tab of the browser with Hinagata in it.
sessions-keep-open = Keep this page open. Others can't reach you while it is closed or your device is asleep.

# Label over the text field for the name other people in a session see.
sessions-name = Your display name

# Button that starts the session. Two short words.
sessions-start = Start session

# Button in the place of "Start session" while the session starts. It can't be pressed. One word
# with three dots.
sessions-starting = Starting…

## The box about a running session, as its host sees it

# Heading of the box about a running session.
# $project: the name of the project, for example "Desk lamp".
sessions-session = Session for { $project }

# Button beside the code of the session. It puts the code on the clipboard. Two short words.
sessions-copy-code = Copy code

# Button in the place of "Copy code" for a host with a signaling service of their own. It puts the
# code and the address of the service on the clipboard. Two short words.
sessions-copy-both = Copy both

# Hint below the address of the signaling service, in the box of a host with one of their own. "It"
# is the address, "the code" is the one of the session above it.
sessions-service-with-code = Send guests both the code and this address.

# Button in the place of "Copy code" right after the code was copied. One word.
sessions-code-copied = Copied

# Button beside the code of the session. It makes a new code, and the old one stops working. Two
# short words.
sessions-replace-code = Replace code

# Notice in the box of the host, in the place of the code. An attempt is somebody who typed a wrong
# code. "It" is the code.
sessions-code-closed = This code was disabled after too many wrong attempts. Replace it to let others join.

# Notice in the box of the host, in a browser that refused to copy.
sessions-copy-refused = Your browser blocked copying the code. Type it out or read it aloud.

# Error in the box of the host. The app tries again by itself, and the session goes on once that
# works.
# $why: a sentence with the reason, for example "The disk is full."
sessions-not-stored = The session could not be saved. Hinagata is retrying, and the session will continue once saved. { $why }

# Error when the host tries to invite again while the app retries saving End session.
# $why: a sentence with the reason, for example "The disk is full."
sessions-end-not-stored = The last session ended, but that change hasn't been saved yet. Wait for it to save before inviting anyone again. { $why }

# Hint in the box of the host, in the place of the list of guests while it is empty.
sessions-nobody = Nobody has joined yet.

# Sentence in the box of the host, below the code. "Each person" is everyone who asks to join.
sessions-approve = You approve each person before sharing starts.

# Button in the footer. It ends the session for everyone. Two short words.
sessions-end = End session

# Notice in the box of the host: guests on the same local network can't find the session. The app
# tries again by itself.
sessions-network-unreachable = People on your local network can't find this session. Retrying.

# Notice in the box of the host. The signaling service is a server in the internet through which the
# devices of a session find each other. The app tries again by itself.
sessions-service-unreachable = Can't reach the session server. Only people on your local network can join while we retry.

# Notice in the box of a host whom people on the local network can't find either, as in a browser. It
# shows in the place of the one above. To come back is to join again after the connection broke.
sessions-service-unreachable-alone = Can't reach the session server. Nobody can join or reconnect while we retry. Check your internet connection and the address in { sessions-connection }.

# Notice in the box of the host: the signaling service is newer than this app.
sessions-service-newer = Update Hinagata to connect to the session server.

# Notice in the box of the host: the signaling service is older than this app.
sessions-service-older = The session server needs an update. Ask whoever runs it to update it.

## A guest in the list of the host

# State of a guest in the list of the host, below the name: what they may do, then whether they are
# there. Small letters, separated by commas, no sentence.
# $role: what they may do, for example "View only".
# $presence: whether they are there, for example "not connected".
sessions-person = { $role }, { $presence }

# State of a guest in the list of the host, below the name, with the code they asked to join with.
# Small letters, separated by commas, no sentence.
# $state: what they may do and whether they are there, for example "View only, connected".
# $code: the code, for example "7KP-W2M".
sessions-person-code = { $state }, request code { $code }

# State of a guest whose access the host ended. It stands where else "View only, connected" is. One
# word.
sessions-person-removed = Removed

# State of a guest who is in the session now. It stands after a comma, as in "View only, connected".
sessions-person-connected = connected

# State of a guest who is not there and can come back by themselves. It stands after a comma, as in
# "View only, not connected".
sessions-person-away = not connected

# State of a guest who is not there and has to be let in anew to come back. It stands after a comma,
# as in "View only, needs to ask again".
sessions-person-asks-again = needs to ask again

# Button below a guest. It shows the buttons for what the guest may do. Two short words.
sessions-change-access = Change access

# Button below a guest. It ends the access of the guest. One word.
sessions-remove = Remove

## What a guest may do

# Button that lets a guest look at the project and change nothing. Three such buttons are in a row,
# so two or three short words.
sessions-role-view = View only

# Button that lets a guest edit a branch of their own, not the ones of the others. A branch is
# another line of changes in the project. Three such buttons are in a row, so two or three short
# words.
sessions-role-own-branch = Edit own branch

# Button that lets a guest edit every branch that all in the session see. Three such buttons are in
# a row, so two or three short words.
sessions-role-shared-branches = Edit shared branches

# Sentence that explains "View only" to the host. To orbit is to turn the view around the model, and
# to section is to cut the shown model open with a plane.
# $name: the guest, for example "Robin".
sessions-role-view-explained = { $name } can orbit, measure, section, export and keep a local copy. Nothing they do changes the shared project.

# Sentence that explains "Edit own branch" to the host. It stands alone, and "also" adds to what a
# guest with "View only" can do.
# $name: the guest, for example "Robin".
sessions-role-own-branch-explained = { $name } also gets their own branch to edit, which everyone in the session receives. Only someone who can edit another branch can merge their work into it.

# Sentence that explains "Edit shared branches" to the host.
# $name: the guest, for example "Robin".
sessions-role-shared-branches-explained = { $name } can edit and merge into every shared branch, including the main branch. Only you can admit guests and set their access.

# Hint below the three buttons for what a guest may do, in the box that asks the host to let somebody
# in. Each button is an access level.
sessions-roles-all = Even viewers get every branch, the full history and all available attachments. Ending access can't take those back.

# Notice after a session ends before the guest knows which edits arrived.
# $host: who ended the session, for example Robin.
# $name: the separate project, for example Shop (offline copy).
sessions-copy-ended = { $host } ended the session. Your work is in { $name }. Some of it may have reached the host, so ask before you do it again.

# Notice when the host's name is unknown.
# $name: the separate project, for example Shop (offline copy).
sessions-copy-ended-unnamed = The host ended the session. Your work is in { $name }. Some of it may have reached the host, so ask before you do it again.

# Notice after access ends before the guest knows which edits arrived.
# $host: who removed the guest, for example Robin.
# $name: the separate project, for example Shop (offline copy).
sessions-copy-removed = { $host } ended your access. Your work is in { $name }. Some of it may have reached the host, so ask before you do it again.

# Notice when the host's name is unknown.
# $name: the separate project, for example Shop (offline copy).
sessions-copy-removed-unnamed = The host ended your access. Your work is in { $name }. Some of it may have reached the host, so ask before you do it again.

## What the user may do in the session of somebody else

# Sentence for a guest with the role "View only".
# $project: the name of the project, for example "Desk lamp".
# $host: the host, for example "Robin".
sessions-access-view = You can view { $project }. { $host } decides who can edit.

# Sentence for a guest with the role "View only", where the name of the host is not known.
# $project: the name of the project, for example "Desk lamp".
sessions-access-view-unnamed = You can view { $project }. The host decides who can edit.

# Sentence for a guest with the role "Edit own branch".
# $branch: the name of the guest's branch, for example "Robin's changes".
sessions-access-own-branch = You can edit the branch { $branch }. Only someone who can edit another branch can merge your work into it.

# Sentence for a guest with the role "Edit own branch", where the name of the branch is not known.
sessions-access-own-branch-unnamed = You can edit your own branch. Only someone who can edit another branch can merge your work into it.

# Sentence for a guest with the role "Edit shared branches".
# $project: the name of the project, for example "Desk lamp".
sessions-access-shared-branches = You can edit every shared branch of { $project }, including the main branch.

## The box in which a guest joins

# Heading of the box in which the user joins the session of somebody else.
sessions-join = Join a session

# Sentence at the top of the box in which the user joins.
sessions-join-explained = You'll get a full copy of the project. The host sees your name and chooses what you can edit.

# Hint below the field for the name in the box in which the user joins, only for Hinagata's server
# and while the user has no relay. The two devices are the ones of the user and the host. "Usually"
# matters: some networks allow more.
sessions-same-network = Usually only works when both devices are on the same network.

# Hint below that one: who sees the IP address of the guest, over Hinagata's server. Hinagata and
# Cloudflare are names.
sessions-join-address-hinagata = Hinagata's server and Cloudflare see your IP address, and the host may too once you're admitted.

# Hint in the place of the one above, over the server of somebody else.
sessions-join-address-server = The session server sees your IP address, and the host may too once you're admitted.

# Hint in the place of the one above, while no server is set.
sessions-join-address = The host may see your IP address once you're admitted.

# Sentence that shows below the link "What others can see" in the box in which the user joins. A
# branch is another line of changes in the project, a draft is a dialog that is open and not accepted
# yet.
sessions-join-shares = Asking to join shares your display name and user ID with the host and shows you their name. Once you join, you'll get every branch, full history, and all available attachments, while the host chooses what you can edit. Everyone sees your name and open drafts, and history keeps your name on your changes.

# Label over the field for the code the host tells the user, which has a box for each of its signs.
sessions-code = Session code

# Link in the Join dialog that reveals the host's server address field and Connection settings.
sessions-advanced = Advanced

# Link when the app has no default server, uses another one or couldn't connect.
sessions-other-service = Use a different server

# Label over the text field for the address of the signaling service that the host uses.
sessions-host-service = Host's server address

# Hint below that field, in the box where a guest joins with a code.
sessions-host-service-hint = This address applies only to this session. Your saved settings won't change.

# Error in Connection settings for an invalid server address. Keep the example as typed.
sessions-service-address-error = Use a server address like wss://meet.example.com without a username or password.

# Error in Connection settings for an invalid relay address. Keep the examples as typed.
sessions-relay-address-error = Use your relay's address, like turn:relay.example.com:3478 or turns:relay.example.com:5349. Enter the username and password separately.

# Error below a field for the address of the signaling service. ws:// and wss:// are typed as they
# stand here. An address with ws:// is not encrypted.
sessions-service-unencrypted = An address that starts with ws:// only works on your local network. Enter one that starts with wss://.

# Button that asks the host to let the user in. A few short words.
sessions-ask = Request to join

# Sentence while the app looks for the session with the typed code.
sessions-looking = Looking for the session…

# Sentence in large letters while the host has not answered the request yet.
# $host: the host, for example "Robin".
sessions-waiting = Waiting for { $host } to let you in

# Sentence in large letters while the host has not answered the request yet, where the name of the
# host is not known.
sessions-waiting-unnamed = Waiting for the host to let you in

# Label in large letters: the code by which the host tells the user's request from others. The host
# sees the same code beside the request.
# $code: the code, for example "7KP-W2M".
sessions-request-code = Request code { $code }

# Sentence below the request code.
# $host: the host, for example "Robin".
sessions-request-code-explained = { $host } sees this code beside your request.

# Sentence below the request code, where the name of the host is not known.
sessions-request-code-explained-unnamed = The host sees this code beside your request.

# Sentence after the host answered with yes.
# $host: the host, for example "Robin".
sessions-let-in = { $host } let you in.

# Sentence after the host answered with yes, where the name of the host is not known.
sessions-let-in-unnamed = The host let you in.

# Button that closes the box while the app goes on asking. A few short words.
sessions-wait = Wait in the background

# Sentence while the project comes from the host.
# $project: the name of the project, for example "Desk lamp".
sessions-receiving = Receiving { $project }

# Sentence while the project comes from the host, with how much of it is there. The two parts say
# "so many of so many".
# $project: the name of the project, for example "Desk lamp".
# $changes (number): how many changes of its history are there, for example 120.
# $all-changes (number): how many changes its history has, for example 300.
# $files (number): how many attached files are there, for example 1.
# $all-files (number): how many attached files it has, for example 4.
sessions-receiving-progress = Receiving { $project } · Changes { $changes }/{ $all-changes } · Files { $files }/{ $all-files }

# Hint below "Receiving Desk lamp", while the project comes from the host.
sessions-receiving-hint = The project will open once the download finishes.

# Notice while the project comes from the host and the connection broke. The app tries again by
# itself.
# $host: the host, for example "Robin".
# $project: the name of the project, for example "Desk lamp".
sessions-receiving-lost = Lost connection to { $host }. The download of { $project } will resume when you reconnect.

# Notice while the project comes from the host and the connection broke, where the name of the host is
# not known. The app tries again by itself.
# $project: the name of the project, for example "Desk lamp".
sessions-receiving-lost-unnamed = Lost connection to the host. The download of { $project } will resume when you reconnect.

# Link below that notice. It opens the box for a code again.
sessions-join-another = Join another session

## The box about the session of somebody else

# Sentence at the top of the box while the user is in the session.
# $host: the host, for example "Robin".
sessions-connected = Connected to { $host }.

# Sentence at the top of the box while the user is in the session, where the name of the host is not
# known.
sessions-connected-unnamed = Connected to the host.

# Button that leaves the session. The project stays on the device. One word.
sessions-disconnect = Disconnect

# Sentence after the user left the session. "Your copy" is the one of the project.
# $host: the host, for example "Robin".
sessions-disconnected = You are not connected to { $host }. Your copy stays on this device.

# Sentence after the user left the session, where the name of the host is not known. "Your copy" is
# the one of the project.
sessions-disconnected-unnamed = You are not connected to the host. Your copy stays on this device.

# Button that goes back into the session. One word.
sessions-connect = Connect

# Notice: the app of the host is closed or has no connection. The session goes on once it is back. A
# host who only closed the project is still there.
# $host: the host, for example "Robin".
sessions-host-away = { $host } isn't available right now.

# Notice: the app of the host is closed or has no connection, where the name of the host is not known.
sessions-host-away-unnamed = The host isn't available right now.

# Sentence below a notice that says why the connection broke. "Your copy" is the one of the project.
sessions-retries = Hinagata will try again automatically. Your copy stays on this device.

# Button that tries to connect at once and does not wait. A few short words.
sessions-retry = Try again now

# Sentence: the user has the app open twice, and the other window is in the session.
# $host: the host, for example "Robin".
sessions-other-window = Another Hinagata window is currently in the session with { $host }.

# Sentence: the user has the app open twice, and the other window is in the session. The name of the
# host is not known.
sessions-other-window-unnamed = Another Hinagata window is currently in the session with the host.

# Sentence for a host who has the app open twice: the other window runs the session now.
sessions-other-window-hosts = Another Hinagata window took over this session, so guests are connected there.

# Button that moves the session from the other window into this one. A few short words.
sessions-take-back = Move session here

# Sentence while the app looks for the host. Three dots at the end.
# $host: the host, for example "Robin".
sessions-looking-for-host = Looking for { $host }…

# Sentence while the app looks for the host, whose name is not known. Three dots at the end.
sessions-looking-for-host-unnamed = Looking for the host…

## Why the user is not in the session

# Error: no server in the internet through which the devices find each other answers.
sessions-no-service = Can't reach the session server. Check your internet connection or the address in { sessions-connection }.

# Error of a guest: the signaling service of the host, whose address the guest typed or pasted, does
# not answer.
# $host: the host, for example "Robin".
# $address: the address of the service, for example "wss://meet.example.com".
sessions-no-host-service = Can't reach { $host }'s server ({ $address }). Check your internet connection or ask { $host } if the address is right.

# Error of a guest, the same as the one above, where the name of the host is not known.
# $address: the address of the service, for example "wss://meet.example.com".
sessions-no-host-service-unnamed = Can't reach the host's server ({ $address }). Check your internet connection or ask the host if the address is right.

# Error: the two devices can't reach each other. A relay is a server that passes data on between
# devices which can't connect directly.
# $host: the host, for example "Robin".
sessions-no-way-over-relay = Couldn't connect to { $host }, even through the relay. Check the relay address in { sessions-connection }.

# Error: the two devices can't reach each other, and the name of the host is not known. A relay is a
# server that passes data on between devices which can't connect directly.
sessions-no-way-over-relay-unnamed = Couldn't connect to the host, even through the relay. Check the relay address in { sessions-connection }.

# Error: the two devices can't connect directly. A relay is a server that passes data on between
# them.
# $host: the host, for example "Robin".
sessions-no-way = Couldn't connect to { $host }. Try another network, or set up a relay in { sessions-connection }.

# Error: the two devices can't connect directly, and the name of the host is not known. A relay is a
# server that passes data on between them.
sessions-no-way-unnamed = Couldn't connect to the host. Try another network, or set up a relay in { sessions-connection }.

# Error in the box in which the user joins: the two devices found each other through Hinagata's own
# server, but can't connect. That server passes no project on, a relay is a server of the user's that
# does. "The same network" is for example one Wi-Fi.
# $host: the host, for example "Robin".
sessions-no-way-free = Couldn't connect to { $host }. Your devices are probably on different networks. Use the same network, or set up a relay in { sessions-connection }.

# Error, the same as the one above, where the name of the host is not known.
sessions-no-way-free-unnamed = Couldn't connect to the host. Your devices are probably on different networks. Use the same network, or set up a relay in { sessions-connection }.

# Error after the user pressed Enter before the code had all its signs. A code is written in two
# groups of four with a dash between, as in the example.
sessions-no-code = Enter all 8 characters, as in 4K7P-WQ2M. You can leave out the dash.

# Error after the user typed a code.
sessions-absent = No open session matches that code. Check the code and ask the host if the session is still open.

# Error after the user typed a code.
sessions-wrong-code = The code doesn't match. Check both groups of four and try again.

# Error after the user typed a code that the host replaced or that is too old.
sessions-ended = This code is no longer valid. Ask the host for a new one.

# Error after the user typed a code.
sessions-busy = Too many people are trying to join at once. Try again in a moment.

# Error: the host said no to the user's request.
# $host: the host, for example "Robin".
sessions-declined = { $host } declined your request.

# Error: the host said no to the user's request. The name of the host is not known.
sessions-declined-unnamed = The host declined your request.

# Error: the host ended the access of the user, who was in the session.
# $host: the host, for example "Robin".
sessions-removed = { $host } ended your access to this project.

# Error: the host ended the access of the user, who was in the session. The name of the host is not
# known.
sessions-removed-unnamed = The host ended your access to this project.

# Error: the user has the app open twice, and the other window went into the session.
sessions-elsewhere = Another Hinagata window is now in this session.

# Error: the connection broke while the user joined.
# $host: the host, for example "Robin".
sessions-broke = Lost connection to { $host }. Try again.

# Error: the connection broke while the user joined. The name of the host is not known.
sessions-broke-unnamed = Lost connection to the host. Try again.

# Error: the app of the host is newer than the one of the user.
sessions-update = Update Hinagata to join this session.

# Error: the app of the host is older than the one of the user.
# $host: the host, for example "Robin".
sessions-host-older = Ask { $host } to update the app so you can join.

# Error: the app of the host is older than the one of the user. The name of the host is not known.
sessions-host-older-unnamed = Ask the host to update the app so you can join.

# Error with a guess after it: somebody on the same local network has a newer app, which may be the
# host.
# $why: the error before, one or two sentences, for example "This code isn't right. Check it and
# try again."
sessions-nearby-newer = { $why } Someone on your local network is running a newer version of Hinagata. If that is the host, update Hinagata.

# Error with a guess after it: somebody on the same local network has an older app, which may be the
# host.
# $why: the error before, one or two sentences, for example "This code isn't right. Check it and
# try again."
sessions-nearby-older = { $why } Someone on your local network is running an older version of Hinagata. If that is the host, they need to update.

## The box "Connection settings"

# Heading of the box with the addresses of the servers a session uses. Errors name this box.
sessions-connection = Connection settings

# Link in the boxes about sessions and in App settings. It opens the box Connection settings. The
# three dots say that a box opens.
sessions-open-connection = { sessions-connection }…

# Label over the text field for the address of the signaling service, a server in the internet
# through which the devices of a session find each other.
sessions-service = Session server

# Notice about Hinagata's server, below its address in Connection settings and below the link "What
# others can see". "Our server" is Hinagata's. Cloudflare may keep separate logs. An edit ID is the
# number of a change, a delivery receipt says that it arrived.
sessions-hinagata-notice = Hinagata's server runs behind Cloudflare to help your devices connect, so both see your IP address and Cloudflare may log connection details. Our server sees the first half of the session code, doesn't keep connection history, and never receives your project. After a guest is removed, the server can still carry encrypted edit IDs and delivery receipts.

# Notice in the place of the one above, about the server of somebody else.
sessions-server-notice = The session server sees your IP address and the first half of the session code. After a guest is removed, it can still carry encrypted edit IDs and delivery receipts.

# Notice in Connection settings above the field for the relay, only for Hinagata's server and while
# that field is empty.
sessions-direct-explained = To stay free, Hinagata's server only helps your devices find each other while the project goes straight between them. Devices on different networks usually can't connect directly, so use the same network or enter your own relay (a server that forwards encrypted data) below. Hinagata doesn't offer one.

# Label over the text field for the address of the relay, a server that passes data on between
# devices which can't connect directly.
sessions-relay = Relay address

# Hint below the address of the relay. "It" is the relay.
sessions-relay-hint = Only needed when devices can't connect directly. It forwards all session data, encrypted.

# Label over the text field for the user name the relay asks for.
sessions-relay-user = Relay username

# Label over the text field for the password the relay asks for.
sessions-relay-password = Relay password

# Hint below Relay password in the browser's Connection settings.
sessions-relay-password-hint = This tab keeps the password in memory if you enter one. Enter it here again after a reload or in a new tab. Close older versions that may still save it.

# Notice on opening a page that could not read or clean the connection settings.
sessions-connection-unchecked = Connections are paused. An old relay password may still be saved. Close older tabs, reload and check { sessions-connection }.

# Notice when the stored relay address is invalid or contained credentials.
sessions-relay-invalid = Connections are paused. Fix or clear the relay address in { sessions-connection }.

# Hint below the address when a saved relay needs repair.
sessions-relay-repair = Enter a valid relay address, or clear the address to remove the relay.

# Error after another tab changed the connection settings.
sessions-connection-changed = Another tab changed these settings. This tab has paused new connections. Existing connections stay open. Reload to see the changes.

# Error if checking or saving the settings failed in browser storage.
sessions-connection-save-failed = Couldn't check or save these settings. This tab has paused new connections. Existing connections stay open. Close older tabs and reload.

# Notice in the session boxes after the page forgot a relay password.
sessions-relay-paused = Connections are paused. Enter your relay password or change the relay in { sessions-connection }.

# Label for the browser checkbox that explicitly replaces a protected relay.
sessions-relay-without-password = Use this relay without a password

# Error on saving Connection settings with a previously protected relay and no password.
sessions-relay-required = Enter the relay password or clear the address to remove the relay. If the relay needs no password, check the box.

# Label of a checkbox. With it people on the same local network find each other without the signaling
# service.
sessions-find-nearby = Find people on the local network

# Notice at the top of Connection settings when the saved settings cannot be used. The fields
# start empty and local discovery is off. Saving replaces the file.
# $why: a sentence with the reason, for example "The file is damaged."
sessions-connection-unread = Your saved connection settings could not be read. { $why } Save to replace them.

# Button that keeps what the user typed. One word.
sessions-save = Save

# Notice in the boxes that start and join a session, while no server is set in Connection settings.
sessions-only-nearby = Only people on your local network can connect. To reach others, enter a server address in { sessions-connection }.

# Notice in the boxes that start and join a session, while no server is set in Connection settings and
# people on the local network can't be found either.
sessions-no-reach = To connect, enter a server address in { sessions-connection }. Use the same address on both devices.

## The box that asks the host to let somebody in

# Heading of the box that asks the host.
# $name: who asks, for example "Robin".
# $project: the name of the project, for example "Desk lamp".
sessions-wants-to-join = { $name } wants to join { $project }

# Sentence below the request code of somebody who asks. "Their screen" is the one of the person who
# asks. Anybody can type any name, so the code tells who it is.
# $name: who asks, for example "Robin".
# $project: the name of the project, for example "Desk lamp".
sessions-check = Confirm who is asking before sharing { $project }. { $name } is just a display name, so ask { $name } which request code is on their screen.

# Label over the three buttons for what the person may do.
# $name: who asks, for example "Robin".
sessions-access-for = Access for { $name }

# Notice: the person has the user ID of somebody who was in the project before, but could not prove to
# be the same. It may be the same person on another device, or somebody who only pretends to be. The
# two names can be the same.
# $before: the name of the former guest, for example "Kim".
# $name: who asks now, for example "Robin".
sessions-same-id = Someone named { $before } was in this project with the same user ID. Everyone who had this project knows that ID, so admit { $name } only if you're sure it is the same person. Their previous access will end.

# Button that lets the person in.
# $name: who asks, cut after 24 letters, for example "Robin".
sessions-admit = Admit { $name }

# Button that lets the person in although they have the user ID of somebody who was in the project
# before, after the notice that warns of it.
# $name: who asks, cut after 24 letters, for example "Robin".
sessions-admit-anyway = Yes, admit { $name }

# Button that refuses the person. One word.
sessions-decline = Decline

# Label for which of several requests shows.
# $at (number): its place, for example 1.
# $count (number): how many people ask, for example 3.
sessions-request-place = { $at } of { $count }

# Link that shows the request of the next person. Two short words.
sessions-next-request = Next request

# Notice in Join, below the link "What others can see" and while the guest waits for the answer.
sessions-guest-ip = Once admitted, you and the host may see each other's IP addresses.

# Notice on a request, before the host decides whether to admit the guest.
sessions-host-ip = If you admit this guest, you may see each other's IP addresses.

# Notice on desktop while people on the local network find each other, below each notice that says
# when a guest and the host see each other's IP addresses. "That" is the admission.
sessions-nearby-ip = On your local network, IP addresses may be visible before that.

## What a host hears while the session runs

# Notice for the host of a session, once, when the people in it have added as many files, such as
# imported parts and pictures, as one session takes, 2 GB together. "It" is the session. What they
# add from then on is kept on their own devices, in a separate project. The two sentences have to
# say what still works and how to go on.
# $project: the name of the project, for example "Desk lamp".
sessions-files-full = Guests can't add more files to { $project } in this session. To take more, end it and start a new one. Files they add until then stay in copies on their devices.

## What was typed for something another person deleted

# Sentence of a notice. The user typed a new name for this thing, an answer to this comment, or a
# text into the dialog of this note, and it was deleted before that was saved.
# $thing: the name of the thing, cut after 40 letters, for example "Extrude 1", "Comment 3" or "Sheet 2".
# $name: who deleted it, for example "Robin".
sessions-deleted-by = “{ $thing }” was deleted by { $name }.

# Sentence, the same when nobody knows the name of who deleted it.
# $thing: the name of the thing, cut after 40 letters, for example "Extrude 1", "Comment 3" or "Sheet 2".
sessions-deleted-by-somebody = “{ $thing }” was deleted by another person.

# Sentence, the same when the user deleted it in another window of Hinagata.
# $thing: the name of the thing, cut after 40 letters, for example "Extrude 1", "Comment 3" or "Sheet 2".
sessions-deleted-in-window = “{ $thing }” was deleted in another window.

# Sentence, the same when it can't be told who deleted it.
# $thing: the name of the thing, cut after 40 letters, for example "Extrude 1", "Comment 3" or "Sheet 2".
sessions-deleted = “{ $thing }” was deleted.

# Sentence, where the user typed something into a part inside an assembly and what placed that part
# there now places another one, so editing the part ended.
# $thing: the name of the placed part or assembly, cut after 40 letters, for example "Pedestal".
sessions-replaced = “{ $thing }” was replaced.

# Label over the typed text, below one of the sentences above. "It" is the deleted thing.
sessions-typed-for-it = What you typed for it:

# Hint below one of the sentences above, where the user typed nothing but changed something
# in a dialog about the thing.
sessions-choices-lost = Its dialog closed, and what you changed there was not saved.

# Button below the typed text. It puts the text on the clipboard. One word.
sessions-typed-copy = Copy

# Button in the place of "Copy" right after the text was copied. One word.
sessions-typed-copied = Copied

# Button in the place of "Copy" when the browser did not let the text be copied. Another press tries
# again. Two or three short words.
sessions-typed-not-copied = Couldn't copy

# Hint beside the buttons of such a notice when more of them wait. The next shows once this one is
# closed.
# $count (number): how many wait, for example 2.
sessions-more-deleted = { $count } more
