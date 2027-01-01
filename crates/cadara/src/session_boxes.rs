//! The boxes of live sessions (`docs/specs/sessions.md` sections 1 to 3): inviting people and the
//! list of who came, joining with a code, the connection settings, and the requests of people who
//! want to join.

use crate::sessions::{Role, SessionMessage};
use crate::{App, Message};
use icara::StatusLine;
use iced::time::{Duration, Instant};
use iced::widget::{column, container, row, scrollable, space, text, Id};
use iced::{Element, Fill};
use project::{Access, ParticipantId};
use session::{
    Caller, Code, GuestSession, HostSession, HostedElsewhere, Name, NotJoined, Participant,
    Refusal, Relay, Request, Service, ServiceAddress, ServiceState, Settings, Stage, Trouble,
    CODE_SIGNS,
};
use std::path::{Path, PathBuf};
use texts::common::{common_cancel, common_close};

texts::area!(pub(crate) words, "sessions");

const BOX_WIDTH: f32 = 460.0;
/// How long the buttons of a request stay grey once it shows somebody else or its warning. The
/// second press of a double click would answer what nobody read.
const SETTLES: Duration = Duration::from_millis(500);

struct Settles(Duration);

impl Default for Settles {
    fn default() -> Self {
        Self(SETTLES)
    }
}

const MARGIN: f32 = 16.0;
/// Between what scrolls in a box or a card and its bar.
pub const SCROLLBAR_GAP: f32 = 8.0;
/// The most bytes of a name, whose characters have at most four each.
pub const MAX_NAME: usize = 4 * 60;
/// The most bytes of an address, a user or a password.
const MAX_SETTING: usize = 512;

/// How a session code looks, two groups of four.
const CODE: icara::CodeSigns = icara::CodeSigns {
    allowed: CODE_SIGNS,
    groups: &[4, 4],
};

const CODE_ID: &str = "session-code";
const HOST_SERVICE_ID: &str = "session-host-service";
const NAME_ID: &str = "session-name";
const SERVICE_ID: &str = "session-service";
const RELAY_ID: &str = "session-relay";
const RELAY_USER_ID: &str = "session-relay-user";
const RELAY_PASSWORD_ID: &str = "session-relay-password";

/// Between a code and the signaling service it is found over, in what `Copy code` copies. The
/// app of the guest reads it, so it is the same in every language.
const FOUND_OVER: &str = texts::untranslated(", signaling service ");

/// What the user typed, which no log shows, since codes and passwords are among it.
#[derive(Clone)]
pub struct Typed(pub String);

impl std::fmt::Debug for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(texts::untranslated("Typed"))
    }
}

/// A text field of the boxes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Code,
    /// The signaling service of the host, for this session only.
    HostService,
    Name,
    /// The one of the connection settings.
    Service,
    Relay,
    RelayUser,
    RelayPassword,
}

/// Actions in the boxes, see `App::update_session_boxes`.
#[derive(Clone, Debug)]
pub enum BoxMessage {
    /// Shows the session of the project at this path, or offers to start one.
    Invite(PathBuf),
    Join,
    Settings,
    /// Goes back from the connection settings, else closes the box. Nothing it shows ends.
    Close,
    Type(Field, Typed),
    LocalNetwork(bool),
    PasswordlessRelay(bool),
    /// Does what the button at the bottom right of the box does.
    Submit,
    CopyCode,
    /// Shows the field for the signaling service of the host.
    OtherService,
    /// Shows or hides the rest of what a session shows of the user.
    OthersSee(bool),
    /// Whether the browser put the code on the clipboard.
    Copied(u64, bool),
    /// The browser has checked the settings and committed any changes.
    #[cfg(target_arch = "wasm32")]
    Stored(Result<Settings, &'static str>),
    /// Shows the roles for this person, or hides them.
    ChangeAccess(ParticipantId),
    /// Gives up the project that arrives, to join another session.
    JoinAnother,
    /// The role for the person whose request shows.
    Choose(Asker, Role),
    NextRequest,
    Admit(Asker),
    Decline(Asker),
    /// Folds the request to its title line on Compact and Phone, or opens it.
    Fold(bool),
    /// Says from now on what the boxes say in a browser.
    #[cfg(debug_driver)]
    AsInBrowser,
    /// Shows what the Join box says when the devices could not reach each other over the server of
    /// the settings, with the name of the host once it is known.
    #[cfg(debug_driver)]
    NoWay(Option<Name>),
}

/// Whom the request box showed when one of its buttons was drawn. A press answers only them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asker {
    path: PathBuf,
    caller: Caller,
    /// It warned that somebody had the same user id.
    warned: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Shown {
    /// The session of the project at this path.
    Session(PathBuf),
    Join,
}

/// What the fields of the boxes hold.
#[derive(Default)]
struct Form {
    /// The signs of a code typed so far.
    code: String,
    /// `None` while the Join box has no field for it.
    host_service: Option<String>,
    name: String,
    service: String,
    relay: String,
    relay_user: String,
    relay_password: String,
    passwordless_relay: bool,
    local_network: bool,
}

impl Form {
    fn type_field(&mut self, field: Field, typed: String, in_browser: bool) {
        if matches!(
            field,
            Field::Relay | Field::RelayUser | Field::RelayPassword
        ) {
            self.passwordless_relay = false;
        }
        let held = match field {
            Field::Code => {
                self.type_code(&typed);
                return;
            }
            Field::HostService => self.host_service.get_or_insert_default(),
            Field::Name => &mut self.name,
            Field::Service => &mut self.service,
            Field::Relay => {
                // Never send the previous relay's password to a new address.
                if in_browser && self.relay != typed {
                    self.relay_password.clear();
                }
                &mut self.relay
            }
            Field::RelayUser => &mut self.relay_user,
            Field::RelayPassword => &mut self.relay_password,
        };
        *held = typed;
    }

    /// Takes the signs of a code out of `typed`, and the address that was copied with it.
    fn type_code(&mut self, typed: &str) {
        let (typed, address) = pasted(typed);
        if let Some(address) = address {
            let end = address.floor_char_boundary(MAX_SETTING);
            self.host_service = Some(address[..end].into());
        }
        self.code = CODE.read(typed);
    }
}

/// The request on screen.
struct Asked {
    path: PathBuf,
    request: Request,
    role: Role,
    /// What somebody with the same user id was called before, once the host said to admit them.
    before: Option<String>,
    /// The label that admits them.
    admit: String,
    /// When its buttons take presses.
    ready: Instant,
}

impl Asked {
    fn new(path: &Path, request: &Request, settles: &Settles) -> Self {
        Self {
            path: path.to_path_buf(),
            request: request.clone(),
            // Editing is always granted on purpose.
            role: Role::ViewOnly,
            before: None,
            admit: words::sessions_admit(short(request.person.name.as_str())),
            ready: Instant::now() + settles.0,
        }
    }

    fn asker(&self) -> Asker {
        Asker {
            path: self.path.clone(),
            caller: self.request.caller,
            warned: self.before.is_some(),
        }
    }

    fn settles(&self) -> bool {
        Instant::now() < self.ready
    }

    fn is(&self, path: &Path, request: &Request) -> bool {
        self.path == path && self.request.caller == request.caller
    }
}

/// The boxes on screen.
#[derive(Default)]
pub struct Boxes {
    shown: Option<Shown>,
    /// The connection settings show, over the box they were opened from.
    settings: bool,
    /// The rest of what others can see shows below its link.
    others_see: bool,
    #[cfg(target_arch = "wasm32")]
    saving: bool,
    form: Form,
    /// Why the last thing the user did in the box did not happen.
    error: Option<String>,
    /// Whether the code reached the clipboard, once the user copied it.
    pub(crate) copy: crate::clipboard::CopyStatus,
    /// Whose roles show in the list of people.
    changing: Option<ParticipantId>,
    asked: Option<Asked>,
    /// The request shows only its title line on Compact and Phone.
    folded: bool,
    /// Everybody who waits, to tell a new request.
    waiting: Vec<(PathBuf, Caller)>,
    settles: Settles,
    in_browser: InBrowser,
}

/// Whether the boxes say what holds in a browser, which finds nobody on the local network.
struct InBrowser(bool);

#[allow(
    clippy::derivable_impls,
    reason = "it is true in the build for the web"
)]
impl Default for InBrowser {
    fn default() -> Self {
        Self(cfg!(target_arch = "wasm32"))
    }
}

impl Boxes {
    /// Whether people on the local network find each other with these settings.
    const fn finds_nearby(&self, settings: &Settings) -> bool {
        settings.local_network && !self.in_browser.0
    }

    /// Whether a box covers the page.
    pub const fn is_open(&self) -> bool {
        self.settings || self.shown.is_some()
    }

    /// Whether the user sees how joining goes on.
    pub fn shows_joining(&self) -> bool {
        self.shown == Some(Shown::Join)
    }

    /// How long the buttons of a request stay grey once it shows something new.
    #[cfg(not(target_arch = "wasm32"))]
    pub const fn settle_time(&self) -> Duration {
        self.settles.0
    }

    /// Whether somebody who wants to join waits for an answer.
    #[cfg(not(target_arch = "wasm32"))]
    pub const fn asks(&self) -> bool {
        self.asked.is_some()
    }

    /// Whether the buttons of the request on screen are still grey.
    pub fn settles(&self) -> bool {
        self.asked.as_ref().is_some_and(Asked::settles)
    }

    /// Keeps the buttons of what a request shows from now on grey for `time`, also those that are
    /// grey now.
    #[cfg(debug_driver)]
    pub fn settle_for(&mut self, time: Duration) {
        self.settles = Settles(time);
        if let Some(asked) = self.asked.as_mut().filter(|asked| asked.settles()) {
            asked.ready = Instant::now() + time;
        }
    }

    /// The request on screen, when it still is the one `whom` stands for.
    fn answered(&self, whom: &Asker) -> Option<&Asked> {
        let asked = self.asked.as_ref();
        asked.filter(|asked| !asked.settles() && asked.asker() == *whom)
    }

    pub fn close(&mut self) {
        self.shown = None;
        self.settings = false;
        self.others_see = false;
        self.error = None;
        self.copy.clear();
        self.changing = None;
        // The next person at this device joins another session.
        self.form.code.clear();
        self.form.relay_password.clear();
        self.form.host_service = None;
    }

    /// Shows why something did not happen in the open box.
    pub fn say(&mut self, why: String) {
        self.error = Some(why);
    }

    /// Forgets what the box said of the last action.
    pub fn act(&mut self) {
        self.error = None;
        self.copy.clear();
        self.changing = None;
    }

    /// Asks whether the person whose request with `caller` shows is who was called `name` before.
    pub fn ask_whether_same(&mut self, caller: Caller, name: String) -> bool {
        let asked = self.asked.as_mut();
        let Some(asked) = asked.filter(|asked| asked.request.caller == caller) else {
            return false;
        };
        asked.admit = words::sessions_admit_anyway(short(asked.request.person.name.as_str()));
        asked.before = Some(name);
        asked.ready = Instant::now() + self.settles.0;
        true
    }
}

const fn boxed(message: BoxMessage) -> Message {
    Message::SessionBox(message)
}

/// `name` for a button, which has no room for a long one.
pub fn short(name: &str) -> String {
    const MOST: usize = 24;
    if name.chars().count() <= MOST {
        return name.to_owned();
    }
    let cut: String = name.chars().take(MOST).collect();
    format!("{}\u{2026}", cut.trim_end())
}

/// Text that holds what somebody typed, which breaks also within a word.
fn said<'a>(content: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(content)
        .size(icara::theme::TEXT_BODY)
        .wrapping(text::Wrapping::WordOrGlyph)
}

fn hint<'a>(content: impl text::IntoFragment<'a>) -> text::Text<'a> {
    said(content)
        .size(icara::theme::TEXT_SMALL)
        .color(icara::theme::DIMMED_INK)
}

fn field<'a>(
    label: &'static str,
    id: &'static str,
    kind: Field,
    value: &str,
    placeholder: &str,
) -> Element<'a, Message> {
    let max = match kind {
        Field::Name => MAX_NAME,
        _ => MAX_SETTING,
    };
    let input = icara::inline_text_hint(
        placeholder,
        max,
        id,
        value,
        move |typed| boxed(BoxMessage::Type(kind, Typed(typed))),
        boxed(BoxMessage::Submit),
    );
    let input = if kind == Field::RelayPassword {
        icara::system_keyboard::password(input.secure(true), value)
    } else {
        icara::system_keyboard(input, value)
    };
    icara::caption(label, input)
}

/// A code as it was pasted, and the address of the signaling service that was copied with it.
fn pasted(text: &str) -> (&str, Option<&str>) {
    text.split_once(FOUND_OVER)
        .map_or((text, None), |(code, address)| (code, Some(address.trim())))
}

/// Whether `service` is the one Hinagata runs.
///
/// A URL fragment never reaches the server. The proxy accepts only the root without a query.
fn is_hinagatas(service: &ServiceAddress) -> bool {
    let endpoint = service.as_str().split('#').next();
    endpoint == Some("wss://signal.hinagata.app/")
}

/// Who runs the signaling service, by what the boxes say of it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Server {
    None,
    Hinagatas,
    Other,
}

impl Server {
    fn of(service: Option<&ServiceAddress>) -> Self {
        match service {
            None => Self::None,
            Some(service) if is_hinagatas(service) => Self::Hinagatas,
            Some(_) => Self::Other,
        }
    }

    /// The one at `address` as the user types it.
    fn typed(address: &str) -> Self {
        match address.trim() {
            "" => Self::None,
            address => ServiceAddress::parse(address)
                .map_or(Self::Other, |address| Self::of(Some(&address))),
        }
    }

    /// What it learns, and what it can still do once a guest is removed.
    fn notice(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Hinagatas => Some(words::sessions_hinagata_notice()),
            Self::Other => Some(words::sessions_server_notice()),
        }
    }

    /// Whether only devices that reach each other by themselves can connect. Hinagata runs no
    /// relay and tells no device its public address.
    fn needs_same_network(self, settings: &Settings) -> bool {
        self == Self::Hinagatas && settings.relay.is_none()
    }
}

/// An address as people read it.
fn shown_address(address: &ServiceAddress) -> &str {
    address.as_str().trim_end_matches('/')
}

/// What is said about the host, `unnamed` before the name is known.
fn about(
    host: Option<&Name>,
    named: impl Fn(&str) -> String,
    unnamed: impl Fn() -> &'static str,
) -> String {
    host.map_or_else(|| unnamed().to_owned(), |host| named(host.as_str()))
}

/// That the devices could not reach each other, which found each other over `server`.
fn no_way(host: Option<&Name>, server: Server, settings: &Settings) -> String {
    if settings.relay.is_some() {
        let named = |host: &str| words::sessions_no_way_over_relay(host);
        return about(host, named, words::sessions_no_way_over_relay_unnamed);
    }
    if server.needs_same_network(settings) {
        let named = |host: &str| words::sessions_no_way_free(host);
        return about(host, named, words::sessions_no_way_free_unnamed);
    }
    let named = |host: &str| words::sessions_no_way(host);
    about(host, named, words::sessions_no_way_unnamed)
}

/// Why `guest` is not in a session.
pub fn not_joined(why: NotJoined, guest: &GuestSession, settings: &Settings) -> String {
    let host = guest.host();
    let refusal = match why {
        NotJoined::NoService => {
            let other = guest.service();
            let other = other.filter(|other| settings.service.as_ref() != Some(other));
            let Some(address) = other.map(shown_address) else {
                return words::sessions_no_service().into();
            };
            return host.map_or_else(
                || words::sessions_no_host_service_unnamed(address),
                |host| words::sessions_no_host_service(host.as_str(), address),
            );
        }
        NotJoined::NoWay { nearby } => {
            let server = Server::of(guest.service().filter(|_| !nearby));
            return no_way(host, server, settings);
        }
        NotJoined::Refused(refusal) => refusal,
    };
    let told = match refusal {
        Refusal::Absent => words::sessions_absent().into(),
        Refusal::Wrong => words::sessions_wrong_code().into(),
        Refusal::Ended => words::sessions_ended().into(),
        Refusal::Busy => words::sessions_busy().into(),
        Refusal::Declined => about(
            host,
            |h| words::sessions_declined(h),
            words::sessions_declined_unnamed,
        ),
        Refusal::Removed => about(
            host,
            |h| words::sessions_removed(h),
            words::sessions_removed_unnamed,
        ),
        Refusal::Elsewhere => words::sessions_elsewhere().into(),
        Refusal::Lost | Refusal::Broken => about(
            host,
            |h| words::sessions_broke(h),
            words::sessions_broke_unnamed,
        ),
        Refusal::Update => words::sessions_update().into(),
        Refusal::OtherIsOlder => about(
            host,
            |h| words::sessions_host_older(h),
            words::sessions_host_older_unnamed,
        ),
    };
    // Said by anybody nearby, so it may have nothing to do with the session.
    match guest.other_version() {
        Some(Refusal::Update) => words::sessions_nearby_newer(told),
        Some(_) => words::sessions_nearby_older(told),
        None => told,
    }
}

fn role_label(role: Role) -> &'static str {
    match role {
        Role::ViewOnly => words::sessions_role_view(),
        Role::OwnBranch => words::sessions_role_own_branch(),
        Role::SharedBranches => words::sessions_role_shared_branches(),
    }
}

fn role_text(role: Role, name: &str) -> String {
    match role {
        Role::ViewOnly => words::sessions_role_view_explained(name),
        Role::OwnBranch => words::sessions_role_own_branch_explained(name),
        Role::SharedBranches => words::sessions_role_shared_branches_explained(name),
    }
}

const fn role_of(access: Access) -> Role {
    match access {
        Access::View => Role::ViewOnly,
        Access::OwnBranch(_) => Role::OwnBranch,
        Access::Edit => Role::SharedBranches,
    }
}

/// The three roles as buttons in a row, or below each other where they don't fit.
fn roles<'a>(chosen: Role, message: impl Fn(Role) -> Message) -> Element<'a, Message> {
    let each = [Role::ViewOnly, Role::OwnBranch, Role::SharedBranches];
    each.into_iter()
        .fold(row![], |roles, role| {
            let on = role == chosen;
            roles.push(icara::segment_button(
                role_label(role),
                on,
                Some(message(role)),
            ))
        })
        .wrap()
        .into()
}

/// A box in the middle of the window that keeps presses from the page behind it.
pub fn modal<'a>(
    title: String,
    content: iced::widget::Column<'a, Message>,
    footer: Element<'a, Message>,
    close: Message,
) -> Element<'a, Message> {
    // Where it scrolls the bar stands beside the content, not over it.
    let content = icara::scrollable(content.width(Fill)).spacing(SCROLLBAR_GAP);
    let panel = icara::footed_panel(title, content, footer);
    let panel = panel.width(Fill).max_width(BOX_WIDTH);
    let covering = icara::shield(container(panel).padding(MARGIN).center(Fill));
    // Else the first Esc in a field only leaves the field.
    icara::on_escape(covering, close)
}

/// A [`modal`] about sessions.
fn session_modal<'a>(
    title: String,
    content: iced::widget::Column<'a, Message>,
    footer: Element<'a, Message>,
) -> Element<'a, Message> {
    modal(title, content.spacing(12), footer, boxed(BoxMessage::Close))
}

fn close_footer<'a>() -> Element<'a, Message> {
    icara::lone_footer(icara::pill_button(
        common_close(),
        Some(boxed(BoxMessage::Close)),
    ))
}

/// The footer of a box about a running session: what ends or resumes it, and `Close`.
fn session_footer(label: &str, action: Option<SessionMessage>) -> Element<'_, Message> {
    icara::dialog_footer(
        (label, action.map(Message::Session)),
        (common_close(), Some(boxed(BoxMessage::Close))),
    )
}

fn settings_link<'a>() -> Element<'a, Message> {
    icara::link_button(
        words::sessions_open_connection(),
        Some(boxed(BoxMessage::Settings)),
    )
    .into()
}

/// Whether nobody can be found, or only people `nearby`, with these settings.
fn reach(settings: &Settings, nearby: bool) -> Option<&'static str> {
    match (&settings.service, nearby) {
        (Some(_), _) => None,
        (None, true) => Some(words::sessions_only_nearby()),
        (None, false) => Some(words::sessions_no_reach()),
    }
}

impl App {
    pub(crate) fn update_session_boxes(&mut self, message: BoxMessage) -> iced::Task<Message> {
        #[cfg(target_arch = "wasm32")]
        if self.boxes.saving && !matches!(message, BoxMessage::Stored(_)) {
            return iced::Task::none();
        }
        match message {
            #[cfg(target_arch = "wasm32")]
            BoxMessage::Stored(result) => return self.settings_stored(result),
            BoxMessage::Invite(path) => return self.open_session_box(Shown::Session(path)),
            BoxMessage::Join => return self.open_session_box(Shown::Join),
            BoxMessage::Settings => {
                let settings = self.sessions.settings();
                let form = &mut self.boxes.form;
                let service = settings.service.as_ref();
                form.service = service.map_or("", ServiceAddress::as_str).into();
                let relay = settings.relay.as_ref();
                form.relay = relay.map_or("", Relay::address).into();
                form.relay_user = relay.map_or("", Relay::user).into();
                form.relay_password = relay.map_or("", Relay::password).into();
                form.passwordless_relay = false;
                form.local_network = settings.local_network;
                self.boxes.settings = true;
                self.boxes.error = None;
                return icara::system_keyboard::focus(SERVICE_ID)
                    .chain(icara::scrollable::show_focused());
            }
            BoxMessage::Close => self.close_session_box(),
            BoxMessage::Type(field, Typed(typed)) => {
                self.boxes.error = None;
                self.boxes
                    .form
                    .type_field(field, typed, self.boxes.in_browser.0);
            }
            BoxMessage::OtherService => {
                self.boxes.form.host_service.get_or_insert_default();
                return icara::system_keyboard::focus(HOST_SERVICE_ID)
                    .chain(icara::scrollable::show_focused());
            }
            BoxMessage::OthersSee(open) => self.boxes.others_see = open,
            BoxMessage::PasswordlessRelay(on) => {
                self.boxes.error = None;
                self.boxes.form.passwordless_relay = on;
            }
            BoxMessage::LocalNetwork(on) => self.boxes.form.local_network = on,
            BoxMessage::Submit => return self.submit_session_box(),
            BoxMessage::CopyCode => return self.copy_session_code(),
            BoxMessage::Copied(request, done) => self.boxes.copy.finish(request, done),
            BoxMessage::ChangeAccess(who) => {
                let shown = self.boxes.changing.take_if(|shown| *shown == who);
                if shown.is_none() {
                    self.boxes.changing = Some(who);
                }
            }
            BoxMessage::JoinAnother => {
                self.sessions.show_no_arrival();
                return self.open_session_box(Shown::Join);
            }
            BoxMessage::Choose(whom, role) => {
                let asked = self.boxes.asked.as_mut();
                if let Some(asked) = asked.filter(|asked| asked.asker() == whom) {
                    asked.role = role;
                }
            }
            BoxMessage::NextRequest => self.next_request(),
            BoxMessage::Admit(whom) => {
                if let Some(role) = self.boxes.answered(&whom).map(|asked| asked.role) {
                    let Asker {
                        path,
                        caller,
                        warned,
                    } = whom;
                    return self.update_sessions(SessionMessage::Admit(path, caller, role, warned));
                }
            }
            BoxMessage::Decline(whom) => {
                if self.boxes.answered(&whom).is_some() {
                    return self.update_sessions(SessionMessage::Decline(whom.path, whom.caller));
                }
            }
            BoxMessage::Fold(folded) => self.boxes.folded = folded,
            #[cfg(debug_driver)]
            BoxMessage::AsInBrowser => self.boxes.in_browser = InBrowser(true),
            #[cfg(debug_driver)]
            BoxMessage::NoWay(host) => {
                let settings = self.sessions.settings();
                let server = Server::of(settings.service.as_ref());
                self.boxes.error = Some(no_way(host.as_ref(), server, &settings));
            }
        }
        iced::Task::none()
    }

    fn open_session_box(&mut self, shown: Shown) -> iced::Task<Message> {
        self.boxes.close();
        self.close_menus();
        let known = self.user.user().name.clone();
        self.boxes.form.name = known.unwrap_or_default();
        let first = if shown == Shown::Join {
            CODE_ID
        } else {
            NAME_ID
        };
        self.boxes.shown = Some(shown);
        icara::system_keyboard::focus(first).chain(icara::scrollable::show_focused())
    }

    /// Closes every menu and search a box would lie over.
    pub(crate) fn close_menus(&mut self) {
        self.home.menu = None;
        self.gallery = None;
        self.tool_search = None;
        self.share_open = false;
        if let Some(tab) = self.tab_mut() {
            tab.menu = None;
        }
    }

    fn close_session_box(&mut self) {
        if self.boxes.settings && self.boxes.shown.is_some() {
            self.boxes.settings = false;
            self.boxes.form.relay_password.clear();
            self.boxes.error = None;
            return;
        }
        if let Some(Shown::Session(path)) = &self.boxes.shown {
            self.sessions.cancel_start(path);
        }
        self.boxes.close();
        // The user read why.
        self.sessions.forget_not_joined();
    }

    /// Closes the box of a project whose folder another window moved or deleted.
    pub(crate) fn close_lost_session_box(&mut self) {
        if let Some(Shown::Session(path)) = &self.boxes.shown {
            if !storage::fs::store().exists(path) {
                self.boxes.close();
            }
        }
    }

    /// What becomes of a key, page or tab message that must not reach what an open box covers, the
    /// settings of the app among them. Esc closes the box, and Tab goes on in it.
    pub(crate) fn session_box_takes(&mut self, message: &Message) -> Option<iced::Task<Message>> {
        use crate::home::HomeMessage;
        use crate::tabs::TabMessage;
        use iced::keyboard::{key::Named, Key};
        if !self.boxes.is_open() && self.settings.is_none() {
            return self.share_menu_takes(message);
        }
        match message {
            Message::Key(Key::Named(Named::Tab), modifiers) => {
                let direction = icara::modifiers::tab_direction(*modifiers);
                direction.map(|to| icara::focus::step(to, None, true).discard())
            }
            Message::Escape | Message::Key(Key::Named(Named::Escape), _) => {
                #[cfg(target_arch = "wasm32")]
                if self.boxes.saving {
                    return Some(iced::Task::none());
                }
                if self.boxes.is_open() {
                    self.close_session_box();
                } else if !self.close_settings_list() {
                    self.close_settings();
                }
                Some(iced::Task::none())
            }
            Message::Key(..)
            | Message::Home(
                HomeMessage::Escape
                | HomeMessage::Key(_)
                | HomeMessage::Search(_)
                | HomeMessage::Press
                | HomeMessage::Back
                | HomeMessage::Forward,
            )
            | Message::Tab(
                TabMessage::CloseActive
                | TabMessage::Reopen
                | TabMessage::Cycle(_)
                | TabMessage::Jump(_),
            ) => Some(iced::Task::none()),
            _ => None,
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn settings_stored(&mut self, result: Result<Settings, &'static str>) -> iced::Task<Message> {
        self.boxes.saving = false;
        match result {
            Ok(settings) => {
                let task = self.update_sessions(SessionMessage::Settings(settings));
                self.sessions.forget_not_joined();
                if self.boxes.settings {
                    self.close_session_box();
                }
                task
            }
            Err(why) => {
                // Do not keep connecting with stale settings after a conflict.
                let paused = Settings {
                    relay: Some(Relay::invalid()),
                    ..Settings::default()
                };
                let task = self.update_sessions(SessionMessage::Settings(paused));
                self.boxes.form.relay_password.clear();
                self.refuse(why.into());
                task
            }
        }
    }

    fn submit_session_box(&mut self) -> iced::Task<Message> {
        self.boxes.error = None;
        let message = if self.boxes.settings {
            self.typed_settings()
        } else {
            self.typed_session()
        };
        match message {
            #[cfg(target_arch = "wasm32")]
            Ok(Some(SessionMessage::Settings(settings))) => {
                self.boxes.saving = true;
                let passwordless = self.boxes.form.passwordless_relay;
                return iced::Task::perform(
                    async move {
                        match settings
                            .store_with_relay_choice(
                                &storage::layout::projects_root(),
                                passwordless,
                            )
                            .await
                        {
                            Ok(true) => Ok(settings),
                            Ok(false) => Err(words::sessions_connection_changed()),
                            Err(_) => Err(words::sessions_connection_save_failed()),
                        }
                    },
                    |result| boxed(BoxMessage::Stored(result)),
                );
            }
            Ok(Some(message)) => {
                let stores = matches!(message, SessionMessage::Settings(_));
                let task = self.update_sessions(message);
                if stores && self.boxes.error.is_none() {
                    // It failed with the settings before.
                    self.sessions.forget_not_joined();
                    self.close_session_box();
                }
                return task;
            }
            Ok(None) => {}
            Err(why) => self.boxes.error = Some(why),
        }
        iced::Task::none()
    }

    /// A blank field alone cannot remove the password of a protected relay.
    fn needs_password_choice(&self) -> bool {
        let form = &self.boxes.form;
        self.boxes.in_browser.0
            && !form.relay.trim().is_empty()
            && form.relay_password.is_empty()
            && self
                .sessions
                .settings()
                .relay
                .is_some_and(|relay| relay.needs_password() || !relay.password().is_empty())
    }

    fn typed_settings(&self) -> Result<Option<SessionMessage>, String> {
        let form = &self.boxes.form;
        let service = match form.service.trim() {
            "" => None,
            address => Some(ServiceAddress::parse(address).map_err(|e| e.to_string())?),
        };
        let relay = match form.relay.trim() {
            "" => None,
            address => {
                if self.needs_password_choice() && !form.passwordless_relay {
                    return Err(words::sessions_relay_required().into());
                }
                let relay = Relay::new(address, &form.relay_user, &form.relay_password);
                Some(relay.map_err(|e| e.to_string())?)
            }
        };
        Ok(Some(SessionMessage::Settings(Settings {
            service,
            relay,
            local_network: form.local_network,
        })))
    }

    /// What the button of the Invite or Join box does, `None` where it has none now.
    fn typed_session(&self) -> Result<Option<SessionMessage>, String> {
        if self.sessions.settings().needs_relay_password() {
            return Ok(None);
        }
        let form = &self.boxes.form;
        let name = || Name::try_from(form.name.clone()).map_err(|e| e.to_string());
        match &self.boxes.shown {
            Some(Shown::Session(path)) if self.offers_session(path) => {
                Ok(Some(SessionMessage::Start(path.clone(), name()?)))
            }
            Some(Shown::Join) if self.asks_for_code() => {
                let code = Code::parse(&form.code).map_err(|_| words::sessions_no_code())?;
                let service = form.host_service.as_deref().map(str::trim);
                let service = service.filter(|address| !address.is_empty());
                let service = service.map(ServiceAddress::parse).transpose();
                let service = service.map_err(|e| e.to_string())?;
                Ok(Some(SessionMessage::Join(code, name()?, service)))
            }
            _ => Ok(None),
        }
    }

    /// Whether the box of the project at `path` offers to start a session.
    pub(crate) fn offers_session(&self, path: &Path) -> bool {
        self.joined(path).is_none()
            && !self.sessions.starts(path)
            && self
                .sessions
                .host(path)
                .is_none_or(|host| !host.runs() && !host.is_elsewhere())
    }

    /// The session of somebody else the project at `path` is part of.
    fn joined(&self, path: &Path) -> Option<&GuestSession> {
        let guest = self.sessions.guest(path);
        guest.filter(|guest| !matches!(guest.stage(), Stage::Over(_)))
    }

    /// Whether the Join box shows its fields.
    fn asks_for_code(&self) -> bool {
        self.sessions.joining().map_or_else(
            || self.sessions.arriving().is_none(),
            |joining| matches!(joining.stage(), Stage::NotJoined(_)),
        )
    }

    /// What `Copy code` copies: the code, and the signaling service unless it is the one of
    /// this build.
    pub(crate) fn invitation(&self, path: &Path) -> Option<String> {
        let code = self.sessions.host(path)?.code()?.text();
        let settings = self.sessions.settings();
        Some(match settings.own_service() {
            Some(service) => format!("{code}{FOUND_OVER}{}", shown_address(service)),
            None => code,
        })
    }

    /// What the fields of the Join box hold for the code and the signaling service of the host.
    #[cfg(debug_driver)]
    pub(crate) fn debug_join_fields(&self) -> (String, Option<String>) {
        let form = &self.boxes.form;
        (form.code.clone(), form.host_service.clone())
    }

    fn keep_open_line(&self) -> Option<Element<'_, Message>> {
        self.boxes
            .in_browser
            .0
            .then(|| said(words::sessions_keep_open()).into())
    }

    fn copy_session_code(&mut self) -> iced::Task<Message> {
        let Some(Shown::Session(path)) = &self.boxes.shown else {
            return iced::Task::none();
        };
        let Some(code) = self.invitation(path) else {
            return iced::Task::none();
        };
        self.boxes.copy.write(code, |request, done| {
            boxed(BoxMessage::Copied(request, done))
        })
    }

    /// Shows the first request once the one on screen is answered or gone. A new one opens a
    /// folded box.
    pub(crate) fn sync_requests(&mut self) {
        let waiting = self.sessions.requests();
        let waiting: Vec<_> = waiting
            .map(|(path, request)| (path.to_path_buf(), request.caller))
            .collect();
        let known = &self.boxes.waiting;
        if waiting.iter().any(|one| !known.contains(one)) {
            self.boxes.folded = false;
        }
        self.boxes.waiting = waiting;
        let mut all = self.sessions.requests();
        let asked = self.boxes.asked.as_ref();
        if asked.is_some_and(|asked| all.any(|(path, request)| asked.is(path, request))) {
            return;
        }
        let mut all = self.sessions.requests();
        let asked = all.next();
        self.boxes.asked =
            asked.map(|(path, request)| Asked::new(path, request, &self.boxes.settles));
    }

    fn next_request(&mut self) {
        let all: Vec<_> = self.sessions.requests().collect();
        let shown = self.boxes.asked.as_ref();
        let at = all
            .iter()
            .position(|(path, request)| shown.is_some_and(|shown| shown.is(path, request)));
        let next = at.map_or(0, |at| (at + 1) % all.len().max(1));
        self.boxes.asked = all
            .get(next)
            .map(|(path, request)| Asked::new(path, request, &self.boxes.settles));
    }

    /// The entry of a project's menu for its session.
    pub(crate) fn session_entry(&self, path: &Path) -> icara::MenuItem<Message> {
        let label = if self.offers_session(path) {
            words::sessions_open_invite()
        } else {
            words::sessions_open()
        };
        icara::menu_item(label, Some(boxed(BoxMessage::Invite(path.to_path_buf()))))
    }

    /// Says what the user may do in a project of somebody else's session.
    pub(crate) fn access_text(&self, path: &Path) -> Option<String> {
        let host = self.sessions.guest(path).and_then(GuestSession::host);
        let project = self.project_of(path)?.0;
        let title = workspace_kit::ui::library::project_name(path);
        Some(match project.access() {
            Access::View => host.map_or_else(
                || words::sessions_access_view_unnamed(&title),
                |host| words::sessions_access_view(&title, host.as_str()),
            ),
            Access::OwnBranch(own) => {
                let branches = project.branches(&self.reg).unwrap_or_default();
                let own = branches.into_iter().find(|branch| branch.id == own);
                own.map_or_else(
                    || words::sessions_access_own_branch_unnamed().to_owned(),
                    |own| words::sessions_access_own_branch(own.name),
                )
            }
            Access::Edit => words::sessions_access_shared_branches(title),
        })
    }

    /// The box that covers the page.
    pub(crate) fn session_box(&self) -> Option<Element<'_, Message>> {
        if self.boxes.settings {
            return Some(self.connection_box());
        }
        Some(match self.boxes.shown.as_ref()? {
            Shown::Session(path) => match (self.joined(path), self.sessions.host(path)) {
                (Some(guest), _) => self.joined_box(path, guest),
                (None, Some(host)) if host.is_elsewhere() => self.elsewhere_box(path, host),
                (None, Some(host)) if host.runs() => self.hosted_box(path, host),
                _ => self.invite_box(path),
            },
            Shown::Join => self.join_box(),
        })
    }

    fn error_line(&self) -> Option<Element<'_, Message>> {
        let error = self.boxes.error.clone()?;
        Some(icara::status_block([StatusLine::error(error)]))
    }

    fn reach_line(&self) -> Option<Element<'_, Message>> {
        let settings = self.sessions.settings();
        let reach = if settings.needs_relay_password() {
            self.sessions.paused_message()
        } else {
            reach(&settings, self.boxes.finds_nearby(&settings))?
        };
        Some(icara::status_block([StatusLine::warning(reach)]))
    }

    fn name_field(&self) -> Element<'_, Message> {
        let name = &self.boxes.form.name;
        field(words::sessions_name(), NAME_ID, Field::Name, name, "")
    }

    fn invite_box(&self, path: &Path) -> Element<'_, Message> {
        let title = workspace_kit::ui::library::project_name(path);
        let starts = self.sessions.starts(path);
        let start = if starts {
            words::sessions_starting()
        } else {
            words::sessions_start()
        };
        let settings = self.sessions.settings();
        let server = Server::of(settings.service.as_ref());
        let direct = server
            .needs_same_network(&settings)
            .then(|| hint(words::sessions_same_network_guests()));
        let address = match server {
            Server::None => words::sessions_invite_address(),
            Server::Hinagatas => words::sessions_invite_address_hinagata(),
            Server::Other => words::sessions_invite_address_server(),
        };
        let rest = std::iter::once(words::sessions_invite_shares()).chain(server.notice());
        let ready =
            !starts && !self.boxes.form.name.trim().is_empty() && !settings.needs_relay_password();
        session_modal(
            words::sessions_invite(title),
            column![said(words::sessions_invite_explained())]
                .push(self.keep_open_line())
                .push(self.name_field())
                .push(direct)
                .push(self.others_see(address, rest))
                .push(self.error_line())
                .push(self.reach_line())
                .push(settings_link()),
            icara::dialog_footer(
                (common_cancel(), Some(boxed(BoxMessage::Close))),
                (start, ready.then_some(boxed(BoxMessage::Submit))),
            ),
        )
    }

    fn hosted_box<'a>(&'a self, path: &Path, host: &'a HostSession) -> Element<'a, Message> {
        let title = workspace_kit::ui::library::project_name(path);
        let shown = host.code();
        let settings = self.sessions.settings();
        let service = settings.own_service().filter(|_| shown.is_some());
        let copy = shown.map(|_| {
            let label = match self.boxes.copy.result {
                Some(true) => words::sessions_code_copied(),
                _ if service.is_some() => words::sessions_copy_both(),
                _ => words::sessions_copy_code(),
            };
            icara::pill_button(label, Some(boxed(BoxMessage::CopyCode)))
        });
        let replace = Message::Session(SessionMessage::ReplaceCode(path.into()));
        let actions = row![].push(copy).push(icara::pill_button(
            words::sessions_replace_code(),
            Some(replace),
        ));
        let code = row![]
            .push(shown.map(|code| text(code.text()).size(icara::theme::TEXT_DISPLAY)))
            .push(actions.spacing(8))
            .spacing(16)
            .align_y(iced::Alignment::Center)
            .wrap()
            .vertical_spacing(8);
        let mut lines = Vec::new();
        if host.code().is_none() {
            lines.push(StatusLine::warning(words::sessions_code_closed()));
        }
        if self.boxes.copy.result == Some(false) {
            lines.push(StatusLine::warning(words::sessions_copy_refused()));
        }
        let nearby = self.boxes.finds_nearby(&settings);
        lines.extend((host.services()).filter_map(|service| service_line(service, nearby)));
        let service = service.map(|service| {
            let address = said(shown_address(service).to_owned());
            column![
                icara::caption(words::sessions_service(), address),
                hint(words::sessions_service_with_code()),
            ]
            .spacing(4)
        });
        if let Some(why) = host.not_stored() {
            lines.push(StatusLine::error(words::sessions_not_stored(why)));
        }
        let people = host.participants();
        let list = if people.is_empty() {
            column![hint(words::sessions_nobody())]
        } else {
            let rows = people.iter().map(|person| self.person_row(path, person));
            column(rows).spacing(10)
        };
        session_modal(
            words::sessions_session(title),
            column![]
                .push(code)
                .push(service)
                .push(said(words::sessions_approve()))
                .push(self.keep_open_line())
                .push(self.error_line())
                .push((!lines.is_empty()).then(|| icara::status_block(lines)))
                .push(self.reach_line())
                .push(icara::hairline(icara::theme::SEPARATOR))
                .push(list)
                .push(icara::hairline(icara::theme::SEPARATOR))
                .push(settings_link()),
            session_footer(
                words::sessions_end(),
                Some(SessionMessage::End(path.into())),
            ),
        )
    }

    /// Somebody the host let in, with what the host can change about them.
    fn person_row(&self, path: &Path, person: &Participant) -> Element<'_, Message> {
        let who = person.id;
        let role = role_of(person.access);
        let state = if person.is_removed {
            words::sessions_person_removed().to_owned()
        } else {
            let here = match (person.is_connected, person.can_return) {
                (true, _) => words::sessions_person_connected(),
                (false, true) => words::sessions_person_away(),
                (false, false) => words::sessions_person_asks_again(),
            };
            words::sessions_person(role_label(role), here)
        };
        let code = person.code.as_ref();
        let state = code.map_or_else(
            || state.clone(),
            |code| words::sessions_person_code(&state, code.as_str()),
        );
        let changing = self.boxes.changing == Some(who);
        let actions = (!person.is_removed).then(|| {
            row![
                icara::pill_button(
                    words::sessions_change_access(),
                    Some(boxed(BoxMessage::ChangeAccess(who)))
                ),
                icara::pill_button(
                    words::sessions_remove(),
                    Some(Message::Session(SessionMessage::Remove(path.into(), who))),
                ),
            ]
            .spacing(8)
        });
        let choice = (changing && !person.is_removed).then(|| {
            column![
                roles(role, |role| {
                    Message::Session(SessionMessage::SetRole(path.into(), who, role))
                }),
                hint(role_text(role, &person.name)),
            ]
            .spacing(6)
        });
        column![
            said(person.name.clone()).size(icara::theme::TEXT_ROW),
            hint(state)
        ]
        .push(actions)
        .push(choice)
        .spacing(4)
        .into()
    }

    /// The box in a window that does not host the session itself.
    fn elsewhere_box(&self, path: &Path, host: &HostSession) -> Element<'_, Message> {
        let title = workspace_kit::ui::library::project_name(path);
        let (content, footer) = if host.waits() {
            (said(HostedElsewhere.to_string()), close_footer())
        } else {
            (
                said(words::sessions_other_window_hosts()),
                self.take_back(path),
            )
        };
        session_modal(
            words::sessions_session(title),
            column![content].push(self.error_line()),
            footer,
        )
    }

    fn take_back(&self, path: &Path) -> Element<'_, Message> {
        let starts = self.sessions.returns(path);
        let take = SessionMessage::Connect(path.into());
        session_footer(words::sessions_take_back(), (!starts).then_some(take))
    }

    /// The box of a project from the session of somebody else.
    fn joined_box(&self, path: &Path, guest: &GuestSession) -> Element<'_, Message> {
        let title = workspace_kit::ui::library::project_name(path);
        let host = guest.host();
        let connect = |label| session_footer(label, Some(SessionMessage::Connect(path.into())));
        let (content, footer) = match guest.stage() {
            Stage::Looking if self.sessions.settings().needs_relay_password() => {
                (column![self.reach_line()], close_footer())
            }
            Stage::In => (
                column![said(about(
                    host,
                    |host| words::sessions_connected(host),
                    words::sessions_connected_unnamed
                ))]
                .push(self.access_text(path).map(said)),
                session_footer(
                    words::sessions_disconnect(),
                    Some(SessionMessage::Disconnect(path.into())),
                ),
            ),
            Stage::Away(None) => (
                column![said(about(
                    host,
                    |host| words::sessions_disconnected(host),
                    words::sessions_disconnected_unnamed
                ))],
                connect(words::sessions_connect()),
            ),
            Stage::Away(Some(trouble)) => {
                let why = match trouble {
                    Trouble::Host(NotJoined::Refused(Refusal::Absent)) => about(
                        host,
                        |host| words::sessions_host_away(host),
                        words::sessions_host_away_unnamed,
                    ),
                    Trouble::Host(why) => not_joined(*why, guest, &self.sessions.settings()),
                    Trouble::Exchange(error) => error.to_string(),
                };
                let content = column![
                    icara::status_block([StatusLine::warning(why)]),
                    said(words::sessions_retries()),
                ];
                (content, connect(words::sessions_retry()))
            }
            Stage::Elsewhere => (
                column![said(about(
                    host,
                    |host| words::sessions_other_window(host),
                    words::sessions_other_window_unnamed
                ))],
                connect(words::sessions_take_back()),
            ),
            Stage::Looking | Stage::Waiting { .. } | Stage::Over(_) | Stage::NotJoined(_) => (
                column![said(about(
                    host,
                    |host| words::sessions_looking_for_host(host),
                    words::sessions_looking_for_host_unnamed
                ))],
                close_footer(),
            ),
        };
        session_modal(
            words::sessions_session(title),
            content.push(self.error_line()).push(settings_link()),
            footer,
        )
    }

    fn nearby_notice(&self) -> Option<&'static str> {
        self.boxes
            .finds_nearby(&self.sessions.settings())
            .then(words::sessions_nearby_ip)
    }

    /// Who sees the IP `address` of the user, and behind a link the `rest` of what others see.
    fn others_see(
        &self,
        address: &'static str,
        rest: impl Iterator<Item = &'static str>,
    ) -> Element<'_, Message> {
        let open = self.boxes.others_see;
        let link = icara::disclosure_link(
            words::sessions_others_see(),
            open,
            boxed(BoxMessage::OthersSee(!open)),
        );
        let seen = column![hint(address)]
            .push(self.nearby_notice().map(hint))
            .push(link)
            .spacing(4);
        // Below the link, which so keeps its place and the keyboard.
        let rest = open.then(|| column(rest.map(|text| hint(text).into())).spacing(8));
        column![seen].push(rest).spacing(4).into()
    }

    fn join_box(&self) -> Element<'_, Message> {
        let title = words::sessions_join().to_owned();
        if self.asks_for_code() {
            return self.code_box(title);
        }
        let Some(joining) = self.sessions.joining() else {
            return self.receiving_box(title);
        };
        let host = joining.host();
        let content = match joining.stage() {
            Stage::Waiting { code, .. } => column![
                said(about(
                    host,
                    |host| words::sessions_waiting(host),
                    words::sessions_waiting_unnamed
                ))
                .size(icara::theme::TEXT_ROW),
                text(words::sessions_request_code(code.as_str())).size(icara::theme::TEXT_HEADING),
                said(about(
                    host,
                    |host| words::sessions_request_code_explained(host),
                    words::sessions_request_code_explained_unnamed
                )),
                hint(words::sessions_guest_ip()),
            ],
            Stage::In => column![said(about(
                host,
                |host| words::sessions_let_in(host),
                words::sessions_let_in_unnamed
            ))],
            _ => column![said(words::sessions_looking())],
        };
        let cancel = Message::Session(SessionMessage::CancelJoin);
        session_modal(
            title,
            content.push(self.error_line()),
            icara::dialog_footer(
                (common_cancel(), Some(cancel)),
                (words::sessions_wait(), Some(boxed(BoxMessage::Close))),
            ),
        )
    }

    fn code_box(&self, title: String) -> Element<'_, Message> {
        let form = &self.boxes.form;
        let failed = self.sessions.joining().and_then(|joining| {
            let Stage::NotJoined(why) = joining.stage() else {
                return None;
            };
            Some(not_joined(*why, joining, &self.sessions.settings()))
        });
        let error = self.boxes.error.clone().or(failed);
        let error = error.map(|error| icara::status_block([StatusLine::error(error)]));
        let code = icara::code_field(
            CODE,
            CODE_ID,
            &form.code,
            |typed| boxed(BoxMessage::Type(Field::Code, Typed(typed))),
            boxed(BoxMessage::Submit),
        );
        let code = column![icara::caption(words::sessions_code(), code)];
        let service = form.host_service.as_ref().map(|address| {
            column![
                field(
                    words::sessions_host_service(),
                    HOST_SERVICE_ID,
                    Field::HostService,
                    address,
                    "wss://"
                ),
                hint(words::sessions_host_service_hint()),
            ]
            .spacing(4)
        });
        let paused = self.sessions.settings().needs_relay_password();
        let ready = !paused && form.code.len() == CODE.count() && !form.name.trim().is_empty();
        let host = form.host_service.as_deref().unwrap_or_default().trim();
        let reach = if host.is_empty() || paused {
            self.reach_line()
        } else {
            None
        };
        let settings = self.sessions.settings();
        let server = if host.is_empty() {
            Server::of(settings.service.as_ref())
        } else {
            Server::typed(host)
        };
        let simple = server == Server::Hinagatas
            && form.host_service.is_none()
            && !paused
            && error.is_none();
        // An error after a try says it with what to do now.
        let direct = error.or_else(|| {
            let direct = server.needs_same_network(&settings);
            direct.then(|| hint(words::sessions_same_network()).into())
        });
        let address = match server {
            Server::None => words::sessions_join_address(),
            Server::Hinagatas => words::sessions_join_address_hinagata(),
            Server::Other => words::sessions_join_address_server(),
        };
        let rest = std::iter::once(words::sessions_join_shares())
            .chain(server.notice())
            .chain([words::sessions_guest_ip()]);
        let has_service = service.is_some();
        let other_server = (!has_service).then(|| {
            let label = if simple {
                words::sessions_advanced()
            } else {
                words::sessions_other_service()
            };
            icara::link_button(label, Some(boxed(BoxMessage::OtherService)))
        });
        let fields = column![code]
            .push(service)
            .push(self.name_field())
            .spacing(12);
        let fields = if has_service {
            icara::tab_along(fields, [CODE_ID, HOST_SERVICE_ID, NAME_ID].map(Id::new))
        } else {
            icara::tab_along(fields, [CODE_ID, NAME_ID].map(Id::new))
        };
        session_modal(
            title,
            column![said(words::sessions_join_explained()), fields]
                .push(direct)
                .push(self.others_see(address, rest))
                .push(reach)
                .push(other_server)
                .push((!simple).then(settings_link)),
            icara::dialog_footer(
                (common_cancel(), Some(boxed(BoxMessage::Close))),
                (
                    words::sessions_ask(),
                    ready.then_some(boxed(BoxMessage::Submit)),
                ),
            ),
        )
    }

    /// The project of a session just joined, as it arrives.
    fn receiving_box(&self, title: String) -> Element<'_, Message> {
        let path = self.sessions.arriving();
        let guest = path.and_then(|path| self.sessions.guest(path));
        let name = path.map_or_else(String::new, workspace_kit::ui::library::project_name);
        let host = guest.and_then(GuestSession::host);
        let connected = guest.is_some_and(|guest| matches!(guest.stage(), Stage::In));
        let count = guest.and_then(GuestSession::progress).map_or_else(
            || words::sessions_receiving(&name),
            |now| {
                let (entries, files) = (now.entries, now.files);
                words::sessions_receiving_progress(&name, entries.0, entries.1, files.0, files.1)
            },
        );
        let content = if connected {
            column![said(count), hint(words::sessions_receiving_hint())]
        } else {
            column![
                said(host.map_or_else(
                    || words::sessions_receiving_lost_unnamed(&name),
                    |host| words::sessions_receiving_lost(host.as_str(), &name)
                )),
                icara::link_button(
                    words::sessions_join_another(),
                    Some(boxed(BoxMessage::JoinAnother))
                ),
            ]
        };
        session_modal(title, content, close_footer())
    }

    fn connection_box(&self) -> Element<'_, Message> {
        let form = &self.boxes.form;
        let service = field(
            words::sessions_service(),
            SERVICE_ID,
            Field::Service,
            &form.service,
            "wss://",
        );
        let server = Server::typed(&form.service);
        let relay = field(
            words::sessions_relay(),
            RELAY_ID,
            Field::Relay,
            &form.relay,
            "turn:",
        );
        let user = field(
            words::sessions_relay_user(),
            RELAY_USER_ID,
            Field::RelayUser,
            &form.relay_user,
            "",
        );
        let password = field(
            words::sessions_relay_password(),
            RELAY_PASSWORD_ID,
            Field::RelayPassword,
            &form.relay_password,
            "",
        );
        let relay_hint = if self
            .sessions
            .settings()
            .relay
            .is_some_and(|r| r.needs_address())
        {
            words::sessions_relay_repair()
        } else {
            words::sessions_relay_hint()
        };
        let direct = form.relay.trim().is_empty() && server == Server::Hinagatas;
        let direct = direct.then(|| hint(words::sessions_direct_explained()));
        let fields = column![
            column![service]
                .push(server.notice().map(hint))
                .push(direct)
                .spacing(4),
            column![relay, hint(relay_hint)].spacing(4),
            user,
            column![password]
                .push(self.needs_password_choice().then(|| {
                    icara::checkbox(
                        words::sessions_relay_without_password(),
                        form.passwordless_relay,
                        |on| boxed(BoxMessage::PasswordlessRelay(on)),
                    )
                }))
                .push(
                    self.boxes
                        .in_browser
                        .0
                        .then(|| hint(words::sessions_relay_password_hint()))
                )
                .spacing(4),
        ]
        .spacing(12);
        let fields = icara::tab_along(
            fields,
            [SERVICE_ID, RELAY_ID, RELAY_USER_ID, RELAY_PASSWORD_ID].map(Id::new),
        );
        let nearby = (!self.boxes.in_browser.0).then(|| {
            icara::checkbox(words::sessions_find_nearby(), form.local_network, |on| {
                boxed(BoxMessage::LocalNetwork(on))
            })
        });
        let unread = self.sessions.settings_unread().map(|why| {
            icara::status_block([StatusLine::warning(words::sessions_connection_unread(why))])
        });
        session_modal(
            words::sessions_connection().into(),
            column![]
                .push(unread)
                .push(fields)
                .push(nearby)
                .push(self.error_line()),
            icara::dialog_footer(
                (common_cancel(), Some(boxed(BoxMessage::Close))),
                (words::sessions_save(), Some(boxed(BoxMessage::Submit))),
            ),
        )
    }

    /// The request of somebody who wants to join, over every page until it is answered. The page
    /// beside it goes on working.
    pub(crate) fn request_box(&self) -> Option<Element<'_, Message>> {
        let asked = self.boxes.asked.as_ref()?;
        let title = workspace_kit::ui::library::project_name(&asked.path);
        let whom = asked.asker();
        let name = asked.request.person.name.as_str();
        let count = self.sessions.requests().count();
        let mut requests = self.sessions.requests();
        let at = requests.position(|(path, request)| asked.is(path, request))?;
        let others = (count > 1).then(|| {
            row![
                hint(words::sessions_request_place(at + 1, count)),
                icara::link_button(
                    words::sessions_next_request(),
                    Some(boxed(BoxMessage::NextRequest))
                ),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)
        });
        let same = asked.before.as_ref().map(|before| {
            icara::status_block([StatusLine::warning(words::sessions_same_id(before, name))])
        });
        let access = column![
            said(words::sessions_access_for(name)).size(icara::theme::TEXT_SMALL),
            roles(asked.role, |role| {
                boxed(BoxMessage::Choose(whom.clone(), role))
            }),
        ];
        let content = column![
            text(words::sessions_request_code(asked.request.code.as_str()))
                .size(icara::theme::TEXT_HEADING),
            said(words::sessions_check(name, &title)),
            hint(words::sessions_host_ip()),
        ]
        .push(self.nearby_notice().map(hint))
        .push(access.spacing(2))
        .push(said(role_text(asked.role, name)))
        .push(hint(words::sessions_roles_all()))
        .push(same)
        .push(others);
        let settles = asked.settles();
        let answer = |message| (!settles).then_some(boxed(message));
        let footer = icara::dialog_footer(
            (
                words::sessions_decline(),
                answer(BoxMessage::Decline(whom.clone())),
            ),
            (&asked.admit, answer(BoxMessage::Admit(whom.clone()))),
        );
        // Another widget around it, so a button held since before forgets that it is.
        let footer = if settles {
            iced::widget::mouse_area(footer).into()
        } else {
            footer
        };
        let title = words::sessions_wants_to_join(name, title);
        let content = scrollable(content.spacing(10).width(Fill));
        let small = self.page().small();
        let folded = small && self.boxes.folded;
        let panel = if small {
            let fold = boxed(BoxMessage::Fold(!folded));
            icara::folding_footed_panel(title, folded, fold, content, footer)
        } else {
            icara::footed_panel(title, content, footer)
        };
        Some(self.place_request(panel, folded))
    }

    /// The card of a request where it lies, on a small window also `folded` to its title line.
    pub(crate) fn place_request<'a>(
        &self,
        card: container::Container<'a, Message>,
        folded: bool,
    ) -> Element<'a, Message> {
        let card = icara::shield(card.width(Fill).max_width(BOX_WIDTH));
        let (x, y, padding) = self.request_place(folded);
        let placed = container(card).width(Fill).height(Fill);
        placed.align_x(x).align_y(y).padding(padding).into()
    }

    /// A card that asks for nothing where a request lies, on every size of window clear of the
    /// tools and buttons at the bottom.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn place_notice<'a>(
        &self,
        card: container::Container<'a, Message>,
    ) -> Element<'a, Message> {
        let page = self.page();
        let mut layout = page.layout();
        let on_home = self.active_tab == crate::home::ActiveTab::Projects;
        if page.class == crate::layout::SizeClass::Phone {
            layout = layout.with_strip();
        }
        let bottom = if on_home {
            layout.bottom.max(MARGIN)
        } else {
            workspace_kit::view_frame::bar_above_buttons(&layout, false) + layout.bottom
        };
        let side = if page.small() {
            iced::Alignment::Center
        } else {
            iced::Alignment::End
        };
        let card = icara::shield(card.width(Fill).max_width(BOX_WIDTH));
        let placed = container(card).width(Fill).height(Fill);
        let around = iced::Padding::new(MARGIN);
        placed
            .align_x(side)
            .align_y(iced::Alignment::End)
            .padding(iced::Padding { bottom, ..around })
            .into()
    }

    /// Where the request box lies in the window, on a small one also `folded` to its title line.
    fn request_place(&self, folded: bool) -> (iced::Alignment, iced::Alignment, iced::Padding) {
        use iced::Alignment::{Center, End, Start};
        let layout = self.page().layout();
        let small = self.page().small();
        let on_home = self.active_tab == crate::home::ActiveTab::Projects;
        let around = iced::Padding::new(MARGIN);
        if folded && !on_home {
            // Left of the view cube, under the chip of a dialog and beside a side sheet, where
            // nothing else lies.
            let chip = layout
                .chip
                .map_or(0.0, |_| icara::floating::FLOATING_HEIGHT + 8.0);
            let sheet = match layout.dialog {
                workspace::DialogPlace::Side { width, .. } => width,
                _ => 0.0,
            };
            let place = iced::Padding {
                top: layout.top + chip,
                right: 2.0f32.mul_add(MARGIN, layout.cube),
                left: sheet + MARGIN,
                ..around
            };
            return (End, Start, place);
        }
        let bottom = if folded {
            layout.bottom
        } else if small || on_home {
            MARGIN
        } else {
            // Above the suggestion bar, so its tools stay in reach.
            workspace_kit::view_frame::bar_above_buttons(&layout, false) + layout.bottom
        };
        let side = if small { Center } else { End };
        (side, End, iced::Padding { bottom, ..around })
    }

    /// The boxes over `page`, whose slots stay so that one coming or going resets nothing.
    pub(crate) fn with_session_boxes<'a>(
        &'a self,
        page: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let covered = self.session_box().map(|shown| {
            let key = icara::dialog::key_of(&(self.boxes.settings, &self.boxes.shown));
            let area = icara::focus::Area::Modal;
            self.in_safe_area(icara::focus::area(shown, area, key))
        });
        // The connection settings open over the ones of the app.
        let covered = covered.or_else(|| {
            let key = icara::dialog::key_of(&crate::settings::BOX_KEY);
            let area = icara::focus::Area::Modal;
            let shown = self.settings_box()?;
            Some(self.in_safe_area(icara::focus::area(shown, area, key)))
        });
        let asked = self.request_box();
        // Who wants to join comes first.
        #[cfg(not(target_arch = "wasm32"))]
        let asked = asked.or_else(|| self.assistant_card().map(icara::focus::alert));
        let asked = asked.map(|shown| {
            // It is no dialog: Tab goes on where the user works, and F6 gets here.
            let card = icara::focus::Part::Card;
            self.in_safe_area(match self.active_tab {
                crate::home::ActiveTab::Projects => self.home_part(card, shown),
                crate::home::ActiveTab::Document => self.page_part(card, shown),
            })
        });
        let share = self.share_menu().map(|menu| self.in_safe_area(menu));
        iced::widget::stack![
            page,
            share.unwrap_or_else(|| space().into()),
            covered.unwrap_or_else(|| space().into()),
            asked.unwrap_or_else(|| space().into()),
        ]
        .into()
    }

    /// The lines `dump` logs of the boxes on screen, without what is typed there.
    #[cfg(debug_driver)]
    pub(crate) fn debug_box_dump(&self) -> Vec<String> {
        let shown = match &self.boxes.shown {
            _ if self.boxes.settings => Some("settings"),
            Some(Shown::Join) => Some("join"),
            Some(Shown::Session(_)) => Some("session"),
            None => None,
        };
        let mut lines: Vec<_> = shown
            .map(|shown| format!("box {shown}"))
            .into_iter()
            .collect();
        if let Some(error) = &self.boxes.error {
            lines.push(format!("box error={error}"));
        }
        if let Some(asked) = &self.boxes.asked {
            lines.push(format!(
                "box request code={} role={:?} before={:?} ready={} folded={}",
                asked.request.code.as_str(),
                asked.role,
                asked.before,
                !asked.settles(),
                self.boxes.folded
            ));
        }
        lines
    }
}

/// What a host hears of one way guests come, when they can't. Whether people `nearby` find them
/// tells who still can.
fn service_line<'a>(
    (service, state): (Service, ServiceState),
    nearby: bool,
) -> Option<StatusLine<'a, Message>> {
    let line = match state {
        ServiceState::Reached => return None,
        ServiceState::Unreachable if service == Service::LocalNetwork => {
            words::sessions_network_unreachable()
        }
        ServiceState::Unreachable if nearby => words::sessions_service_unreachable(),
        ServiceState::Unreachable => words::sessions_service_unreachable_alone(),
        ServiceState::Update => words::sessions_service_newer(),
        ServiceState::OtherIsOlder => words::sessions_service_older(),
    };
    Some(StatusLine::warning(line))
}
