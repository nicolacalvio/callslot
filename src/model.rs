use gloo_storage::{LocalStorage, Storage};
use serde::{Deserialize, Serialize};

use crate::glue;
pub use crate::text::Lang;

pub const STORE_KEY: &str = "callslot.v1";

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Contrast {
    Soft,
    Hard,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PttMode {
    Hold,
    Toggle,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Net {
    Brandmeister,
    Tgif,
    Ipsc2,
    M17,
    P25,
    Ysf,
    Fcs,
    YsfVw,
    FcsVw,
    Nxdn,
    Ref,
    Xrf,
    Dcs,
    Iax2,
    EchoLink,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Proto {
    #[default]
    Homebrew,
    Odtp,
    M17,
    P25,
    Ysf,
    Fcs,
    YsfVw,
    FcsVw,
    Nxdn,
    Ref,
    Xrf,
    Dcs,
    Iax2,
    Echolink,
}

impl Proto {
    pub fn is_dmr(self) -> bool {
        matches!(self, Self::Homebrew | Self::Odtp)
    }

    pub fn named_target(self) -> bool {
        self.has_module() || self.is_fusion() || self.has_node()
    }

    pub fn has_node(self) -> bool {
        matches!(self, Self::Iax2 | Self::Echolink)
    }

    pub fn has_module(self) -> bool {
        matches!(self, Self::M17 | Self::Ref | Self::Xrf | Self::Dcs)
    }

    pub fn is_fusion(self) -> bool {
        matches!(self, Self::Ysf | Self::Fcs | Self::YsfVw | Self::FcsVw)
    }

    pub fn shares_endpoints(self, other: Self) -> bool {
        self == other
            || (self.is_fusion() && other.is_fusion())
            || (matches!(self, Self::Ref | Self::Xrf | Self::Dcs)
                && matches!(other, Self::Ref | Self::Xrf | Self::Dcs))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AprsIcon {
    Mic,
    Dx,
    Star,
    Plane,
    Car,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Radio,
    Profiles,
    EditProfile,
    PickServer(Option<Proto>),
    PickTalkgroup,
    Settings,
    Audio,
    RadioSet,
    Network,
    Aprs,
    Notifications,
    System,
    Language,
    DmrData,
    Firmware,
    About,
    Car,
    Map,
    Monitor,
    DmrSms,
}

#[derive(Clone, PartialEq)]
pub enum Dialog {
    Columns,
    Target,
    Endpoint(char),
    BindKey,
    BackgroundPtt,
    DeleteProfile(u32),
    AddContact,
}

#[derive(Clone, PartialEq)]
pub enum Note {
    QsoExportFailed(bool),
    Busy,
    NeedProfile,
    NeedTg,
    NeedEndpoint,
    Saved,
    Deleted,
    Copied,
    Hosts,
    Tgs,
    Ids(usize),
    IdsFail(String),
    NoUrl,
    Imported,
    ImportFail,
    MicOk,
    MicFail,
    NeedHost,
    Air(String),
    Tot,
    EmptyDir,
    ColKeep,
    NameNeeded,
    AprsNeed,
    AprsOffline,
    AprsSent,
    AprsDown,
    AprsInbox(String),
    ScanNeed,
    ScanConnect,
    ScanLive,
    BurstFail,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Server {
    pub id: u32,
    pub name_key: String,
    pub address: String,
    pub net: Net,
    #[serde(default)]
    pub proto: Proto,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Talkgroup {
    pub id: u32,
    pub number: u32,
    pub name_key: String,
    pub custom_name: String,
    pub net: Net,
    pub builtin: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Contact {
    pub id: u32,
    pub callsign: String,
    pub name: String,
    pub dmr_id: u32,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Dmrid {
    pub dmr_id: u32,
    pub callsign: String,
    pub name: String,
    #[serde(default)]
    pub country: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: u32,
    pub name: String,
    pub callsign: String,
    pub dmr_id: u32,
    pub essid: u8,
    pub server_id: u32,
    pub password: String,
    pub talkgroup_id: Option<u32>,
    #[serde(default = "default_m17_module")]
    pub m17_module: char,
    #[serde(default = "default_nxdn_ran")]
    pub nxdn_ran: u8,
    #[serde(default)]
    pub iax_address: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetKind {
    Group,
    Private,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Target {
    pub kind: TargetKind,
    pub id: u32,
    pub label: String,
    pub number: u32,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct LogRow {
    pub at_ms: f64,
    pub callsign: String,
    pub name: String,
    pub target: String,
    pub dur_secs: u32,
    pub mine: bool,
    #[serde(default)]
    pub country: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SysRow {
    pub at_ms: f64,
    pub message: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Columns {
    pub time: bool,
    pub callsign: bool,
    pub target: bool,
    pub dur: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Settings {
    // Older saves stored English even when the user never selected a language.
    #[serde(default)]
    pub language_override: Option<Lang>,
    pub theme: Theme,
    pub contrast: Contrast,
    pub agc_rx: bool,
    pub agc_tx: bool,
    pub rx_gain: i32,
    pub tx_gain: i32,
    pub key_tone: bool,
    pub ptt_tone: bool,
    pub end_tone: bool,
    pub ptt_mode: PttMode,
    pub busy_lock: bool,
    pub wake_focus: bool,
    pub onscreen_ptt: bool,
    pub hardware_key: Option<String>,
    pub background_ptt: bool,
    pub tot_enabled: bool,
    pub tot_secs: u32,
    pub auto_connect: bool,
    pub auto_reconnect: bool,
    pub reconnect_retries: u32,
    #[serde(default, rename = "open_tg_on_network")]
    pub open_tg: bool,
    #[serde(default, rename = "unlink_4000_on_network")]
    pub unlink_4000: bool,
    pub aprs_on: bool,
    pub aprs_icon: AprsIcon,
    pub aprs_ssid: i8,
    pub aprs_status: String,
    pub aprs_minutes: u32,
    pub last_beacon_ms: Option<f64>,
    pub persistent_note: bool,
    pub incoming_alert: bool,
    pub connection_alert: bool,
    pub alert_sound: bool,
    pub vibrate: bool,
    pub keep_awake: bool,
    pub custom_url: String,
    pub speaker_muted: bool,
    #[serde(default)]
    pub aprs_locator: String,
    #[serde(default)]
    pub aprs_pass: String,
    #[serde(default)]
    pub car_on_load: bool,
    #[serde(default)]
    pub qso_share: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Store {
    pub version: u32,
    pub next_id: u32,
    pub profiles: Vec<Profile>,
    pub active_profile: Option<u32>,
    pub connected: bool,
    pub connected_at: Option<f64>,
    pub servers: Vec<Server>,
    pub talkgroups: Vec<Talkgroup>,
    pub favourites: Vec<u32>,
    #[serde(default)]
    pub starred_servers: Vec<u32>,
    pub recents: Vec<u32>,
    pub contacts: Vec<Contact>,
    pub directory: Vec<Dmrid>,
    pub target: Option<Target>,
    pub log: Vec<LogRow>,
    #[serde(default)]
    pub logbook: Vec<Qso>,
    pub syslog: Vec<SysRow>,
    pub columns: Columns,
    pub settings: Settings,
    pub bytes_tx: u64,
    pub bytes_rx: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Qso {
    pub started_ms: f64,
    pub proto: Proto,
    pub station: String,
    pub target: String,
    #[serde(default)]
    group: Option<u32>,
    pub contacts: Vec<QsoContact>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct QsoContact {
    id: u32,
    pub callsign: String,
}

impl Qso {
    fn add_contact(&mut self, id: u32, callsign: &str) -> bool {
        if id != 0 && self.contacts.iter().any(|contact| contact.id == id) {
            return self.resolve_contact(id, callsign);
        }
        if self
            .contacts
            .iter()
            .any(|contact| contact.callsign.eq_ignore_ascii_case(callsign))
        {
            return false;
        }
        self.contacts.push(QsoContact {
            id,
            callsign: callsign.into(),
        });
        true
    }

    fn resolve_contact(&mut self, id: u32, callsign: &str) -> bool {
        let numeric = id.to_string();
        let Some(index) = self
            .contacts
            .iter()
            .position(|contact| contact.id == id && contact.callsign == numeric)
        else {
            return false;
        };
        if callsign.bytes().all(|byte| byte.is_ascii_digit()) {
            return false;
        }
        if self
            .contacts
            .iter()
            .any(|contact| contact.callsign.eq_ignore_ascii_case(callsign))
        {
            self.contacts.remove(index);
        } else {
            self.contacts[index].callsign = callsign.into();
        }
        true
    }
}

#[derive(Clone)]
pub struct Heard {
    pub dmr_id: u32,
    pub exercise: bool,
    pub callsign: String,
    pub name: String,
    pub country: String,
    pub started_ms: f64,
    pub planned_ms: f64,
}

#[derive(Clone)]
pub struct Air {
    pub rx: Option<Heard>,
    pub tx_started: Option<f64>,
    pub last: Option<Heard>,
    pub last_dur: u32,
    pub meter: u8,
    pub rng: u32,
    pub now_ms: f64,
    pub quiet_until: f64,
    pub live: bool,
    pub opening: bool,
    pub attempt: Option<u32>,
    pub odtp: bool,
    pub scanning: bool,
    pub scan_index: usize,
    pub scan_at: f64,
    pub scan_tg: Option<u32>,
    pub reconnect_left: u32,
    pub reconnect_at: f64,
    pub reconnect_id: Option<u32>,
    pub kick: u32,
    pub user_hangup: bool,
    pub aprs_up: bool,
}

#[derive(Clone)]
pub struct AprsMsg {
    pub from: String,
    pub text: String,
}

#[derive(Clone, PartialEq)]
pub struct AprsStation {
    pub call: String,
    pub lat: f64,
    pub lon: f64,
    pub symbol: String,
    pub heard_ms: f64,
}

#[derive(Clone)]
pub struct DmrSms {
    pub peer: u32,
    pub text: String,
    pub outgoing: bool,
}

#[derive(Clone)]
pub struct Draft {
    pub id: Option<u32>,
    pub name: String,
    pub callsign: String,
    pub dmr_id: String,
    pub essid: String,
    pub server_id: u32,
    pub password: String,
    pub show_password: bool,
    pub talkgroup_id: Option<u32>,
    pub m17_module: char,
    pub nxdn_ran: u8,
    pub iax_address: String,
}

#[derive(Clone, Default)]
pub struct ContactDraft {
    pub callsign: String,
    pub name: String,
    pub dmr_id: String,
}

#[derive(Clone)]
pub struct State {
    pub store: Store,
    pub air: Air,
    pub screen: Vec<Screen>,
    pub dialog: Option<Dialog>,
    pub query: String,
    pub catalog_limit: usize,
    pub profile_step: ProfileStep,
    pub draft: Option<Draft>,
    pub contact_draft: ContactDraft,
    pub dial: String,
    pub pick_live: bool,
    pub listening_key: bool,
    pub notice: Option<Note>,
    pub mic_ok: Option<bool>,
    pub aprs_log: Vec<AprsMsg>,
    pub aprs_stations: std::rc::Rc<Vec<AprsStation>>,
    pub qso_stations: std::rc::Rc<Vec<AprsStation>>,
    pub sms_log: Vec<DmrSms>,
    pub sms_to: String,
    pub sms_text: String,
    pub sms_pending: bool,
    pub sms_result: Option<bool>,
    pub aprs_to: String,
    pub aprs_text: String,
    pub car_dim: bool,
    pub show_logbook: bool,
    pub qso_armed: bool,
    pub active_qso: Option<Qso>,
}

#[derive(Clone)]
pub enum Action {
    Tick,
    ShowLogbook(bool),
    ArmQso,
    FinishQso,
    ClearNotice,
    Goto(Screen),
    Back,
    Tab(Screen),
    Power,
    OpenEdit(Option<u32>),
    ProfileStep(ProfileStep),
    MoreResults,
    EndpointModule(char),
    DraftName(String),
    DraftCall(String),
    DraftId(String),
    DraftEssid(String),
    DraftM17Module(char),
    DraftNxdnRan(u8),
    DraftIaxAddress(String),
    DraftPass(String),
    TogglePass,
    FilterServers(Proto),
    DraftServer(u32),
    DraftTg(Option<u32>),
    SaveDraft,
    Disconnect,
    AskDelete(u32),
    ConfirmDelete,
    ToggleFav(u32),
    SelectLiveTg(u32),
    OpenEndpoint(u32),
    SelectEndpoint {
        server_id: u32,
        module: char,
        node: Option<u32>,
    },
    SelectPrivate(u32, String),
    DialPrivate,
    SetQuery(String),
    OpenDialog(Dialog),
    CloseDialog,
    Toggle(Toggle),
    SetGainRx(i32),
    SetGainTx(i32),
    SetTot(u32),
    SetRetries(u32),
    SetAprsIcon(AprsIcon),
    SetAprsSsid(i8),
    SetAprsStatus(String),
    SetAprsMinutes(u32),
    SetLang(Option<Lang>),
    SetTheme(Theme),
    SetContrast(Contrast),
    SetPttMode(PttMode),
    BindKey(String),
    ClearKey,
    StartListenKey,
    PttDown,
    PttUp,
    ToggleColumn(Column),
    ClearLog,
    ClearSyslog,
    SetUrl(String),
    RestoreHosts,
    RestoreTgs,
    IdsFetched(Result<String, String>),
    Import(String),
    MicResult(bool),
    ContactCall(String),
    ContactName(String),
    ContactId(String),
    SaveContact,
    SetDial(String),
    EditServerAddress(u32, String),
    AddCustomTg(u32),
    OpenTgPicker(bool),
    Notice(Note),
    SetBackground(bool),
    ToggleServerStar(u32),
    StartScan,
    StopScan,
    SetAprsLocator(String),
    SetAprsPass(String),
    SetAprsTo(String),
    SetSmsTo(String),
    SetSmsText(String),
    SendSms,
    SetAprsText(String),
    SendAprs,
    CarPtt,
    LeaveCar,
    SetCarDim(bool),
    AirOpening(u32),
    AirOnline(u32),
    AirFailed {
        id: u32,
        message: String,
    },
    AirEvent(String),
}

pub const CATALOG_PAGE_SIZE: usize = 40;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ProfileStep {
    Connection,
    Station,
    Target,
}

#[derive(Clone, Copy)]
pub enum Toggle {
    AgcRx,
    AgcTx,
    KeyTone,
    PttTone,
    EndTone,
    Busy,
    WakeFocus,
    Onscreen,
    Tot,
    AutoConnect,
    AutoReconnect,
    OpenTg,
    Unlink,
    Aprs,
    QsoShare,
    Persistent,
    Incoming,
    ConnAlert,
    AlertSound,
    Vibrate,
    KeepAwake,
    Mute,
    CarLoad,
}

#[derive(Clone, Copy)]
pub enum Column {
    Time,
    Callsign,
    Target,
    Dur,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language_override: None,
            theme: Theme::Dark,
            contrast: Contrast::Soft,
            agc_rx: true,
            agc_tx: true,
            rx_gain: 12,
            tx_gain: 13,
            key_tone: true,
            ptt_tone: true,
            end_tone: false,
            ptt_mode: PttMode::Hold,
            busy_lock: true,
            wake_focus: false,
            onscreen_ptt: true,
            hardware_key: None,
            background_ptt: false,
            tot_enabled: true,
            tot_secs: 180,
            auto_connect: false,
            auto_reconnect: true,
            reconnect_retries: 5,
            open_tg: false,
            unlink_4000: false,
            aprs_on: false,
            aprs_icon: AprsIcon::Mic,
            aprs_ssid: -5,
            aprs_status: String::new(),
            aprs_minutes: 5,
            last_beacon_ms: None,
            persistent_note: true,
            incoming_alert: false,
            connection_alert: false,
            alert_sound: false,
            vibrate: false,
            keep_awake: true,
            custom_url: String::new(),
            speaker_muted: false,
            aprs_locator: String::new(),
            aprs_pass: String::new(),
            car_on_load: false,
            qso_share: false,
        }
    }
}

impl Settings {
    pub fn language(&self) -> Lang {
        self.language_override.unwrap_or_else(|| {
            web_sys::window()
                .and_then(|window| {
                    let navigator = window.navigator();
                    navigator
                        .languages()
                        .iter()
                        .filter_map(|tag| tag.as_string())
                        .find_map(|tag| Lang::from_browser_tag(&tag))
                        .or_else(|| Lang::from_browser_tag(&navigator.language()?))
                })
                .unwrap_or(Lang::En)
        })
    }
}

impl Default for Air {
    fn default() -> Self {
        Self {
            rx: None,
            tx_started: None,
            last: None,
            last_dur: 0,
            meter: 2,
            rng: 1,
            now_ms: 0.0,
            quiet_until: 0.0,
            live: false,
            opening: false,
            attempt: None,
            odtp: false,
            scanning: false,
            scan_index: 0,
            scan_at: 0.0,
            scan_tg: None,
            reconnect_left: 0,
            reconnect_at: 0.0,
            reconnect_id: None,
            kick: 0,
            user_hangup: false,
            aprs_up: false,
        }
    }
}

impl Store {
    pub fn fresh() -> Self {
        Self {
            version: 1,
            next_id: 1000,
            profiles: Vec::new(),
            active_profile: None,
            connected: false,
            connected_at: None,
            servers: builtin_servers(),
            talkgroups: builtin_tgs(),
            favourites: Vec::new(),
            starred_servers: Vec::new(),
            recents: Vec::new(),
            contacts: Vec::new(),
            directory: Vec::new(),
            target: None,
            log: Vec::new(),
            logbook: Vec::new(),
            syslog: Vec::new(),
            columns: Columns {
                time: true,
                callsign: true,
                target: true,
                dur: true,
            },
            settings: Settings::default(),
            bytes_tx: 0,
            bytes_rx: 0,
        }
    }

    pub fn load() -> Self {
        let mut store = match LocalStorage::get::<Store>(STORE_KEY) {
            Ok(store) if store.version == 1 => store,
            _ => Self::fresh(),
        };
        store.ensure_builtin();
        store.connected = false;
        store.connected_at = None;
        store
    }

    pub fn save(&self) {
        let _ = LocalStorage::set(STORE_KEY, self);
    }

    fn ensure_builtin(&mut self) {
        if self.servers.is_empty() {
            self.servers = builtin_servers();
        } else {
            for builtin in builtin_servers() {
                if let Some(existing) = self.servers.iter_mut().find(|server| {
                    server.name_key == builtin.name_key
                        || (server.id == builtin.id
                            && matches!(
                                (server.id, server.name_key.as_str()),
                                (8, "FCS00299 · Echo") | (10, "FCS00299 · Echo VW")
                            ))
                }) {
                    existing.name_key = builtin.name_key;
                    existing.address = builtin.address;
                    existing.net = builtin.net;
                    existing.proto = builtin.proto;
                } else {
                    self.servers.push(builtin);
                }
            }
        }
        if self.talkgroups.is_empty() {
            self.talkgroups = builtin_tgs();
        }
        if self.next_id < 1000 {
            self.next_id = 1000;
        }
    }

    fn alloc(&mut self) -> u32 {
        self.next_id = self.next_id.saturating_add(1);
        self.next_id
    }
}

impl State {
    pub fn load() -> Self {
        let store = Store::load();
        let screen = if store.settings.car_on_load {
            vec![Screen::Car]
        } else {
            vec![Screen::Radio]
        };
        Self {
            store,
            air: Air {
                rng: (now_ms() as u32).wrapping_mul(17).max(1),
                now_ms: now_ms(),
                ..Air::default()
            },
            screen,
            dialog: None,
            query: String::new(),
            catalog_limit: CATALOG_PAGE_SIZE,
            profile_step: ProfileStep::Connection,
            draft: None,
            contact_draft: ContactDraft::default(),
            dial: String::new(),
            pick_live: false,
            listening_key: false,
            notice: None,
            mic_ok: None,
            aprs_log: Vec::new(),
            aprs_stations: std::rc::Rc::default(),
            qso_stations: std::rc::Rc::default(),
            sms_log: Vec::new(),
            sms_to: String::new(),
            sms_text: String::new(),
            sms_pending: false,
            sms_result: None,
            aprs_to: String::new(),
            aprs_text: String::new(),
            car_dim: false,
            show_logbook: false,
            qso_armed: false,
            active_qso: None,
        }
    }

    pub fn top(&self) -> Screen {
        self.screen.last().cloned().unwrap_or(Screen::Radio)
    }

    pub fn pause_tick(&self) -> bool {
        if self.air.tx_started.is_some()
            || self.air.rx.is_some()
            || self.air.scanning
            || self.air.reconnect_at > 0.0
            || self.air.opening
        {
            return false;
        }
        if self.dialog.is_some() {
            return true;
        }
        !matches!(self.top(), Screen::Radio | Screen::Profiles | Screen::Car)
    }

    pub fn active(&self) -> Option<&Profile> {
        let id = self.store.active_profile?;
        self.store.profiles.iter().find(|p| p.id == id)
    }

    pub fn server(&self, id: u32) -> Option<&Server> {
        self.servers().find(|s| s.id == id)
    }

    pub fn servers(&self) -> impl Iterator<Item = &Server> {
        self.store.servers.iter().chain(catalog_servers().iter())
    }

    pub fn active_proto(&self) -> Proto {
        self.active()
            .and_then(|profile| self.server(profile.server_id))
            .map_or(Proto::Homebrew, |server| server.proto)
    }

    pub fn endpoint_target(&self, profile: &Profile) -> Option<Target> {
        let server = self.server(profile.server_id)?;
        let (label, number) = match server.proto {
            proto if proto.has_module() => {
                (format!("{} {}", server.name_key, profile.m17_module), 0)
            }
            Proto::P25 | Proto::Nxdn => {
                let number = server.target.parse().unwrap_or(P25_HRV_TG);
                (format!("TG {number}"), number)
            }
            proto if proto.has_node() => {
                let name = if proto == Proto::Iax2 {
                    "AllStar"
                } else {
                    "EchoLink"
                };
                if profile.dmr_id == 0 {
                    (name.into(), 0)
                } else {
                    (format!("{name} {}", profile.dmr_id), profile.dmr_id)
                }
            }
            proto if proto.is_fusion() => (server.name_key.clone(), 0),
            _ => return None,
        };
        Some(Target {
            kind: TargetKind::Group,
            id: 0,
            label,
            number,
        })
    }

    pub fn sms_available(&self) -> bool {
        self.air.live && self.active_proto() == Proto::Homebrew
    }

    pub fn tg(&self, id: u32) -> Option<&Talkgroup> {
        self.talkgroups().find(|t| t.id == id)
    }

    pub fn talkgroups(&self) -> impl Iterator<Item = &Talkgroup> {
        self.store
            .talkgroups
            .iter()
            .chain(catalog_talkgroups().iter())
    }
}

impl yew::Reducible for State {
    type Action = Action;

    fn reduce(self: std::rc::Rc<Self>, action: Action) -> std::rc::Rc<Self> {
        if matches!(action, Action::Tick) && self.pause_tick() {
            return self;
        }
        let mut next = (*self).clone();
        let persist = next.handle(action);
        if persist {
            next.store.save();
        }
        std::rc::Rc::new(next)
    }
}

impl Draft {
    fn from_profile(profile: &Profile) -> Self {
        Self {
            id: Some(profile.id),
            name: profile.name.clone(),
            callsign: profile.callsign.clone(),
            dmr_id: profile.dmr_id.to_string(),
            essid: if profile.essid == 0 {
                String::new()
            } else {
                format!("{:02}", profile.essid)
            },
            server_id: profile.server_id,
            password: profile.password.clone(),
            show_password: false,
            talkgroup_id: profile.talkgroup_id,
            m17_module: profile.m17_module,
            nxdn_ran: profile.nxdn_ran,
            iax_address: profile.iax_address.clone(),
        }
    }

    pub fn acceptable(&self, proto: Proto) -> bool {
        if proto.is_fusion() {
            let callsign = self.callsign.trim();
            let max = if matches!(proto, Proto::Fcs | Proto::FcsVw) {
                6
            } else {
                10
            };
            return (1..=max).contains(&callsign.len())
                && callsign.as_bytes()[0].is_ascii_alphanumeric()
                && callsign
                    .bytes()
                    .all(|ch| ch.is_ascii_alphanumeric() || b"-/.".contains(&ch));
        }
        if proto == Proto::M17 {
            let callsign = self.callsign.trim();
            return (1..=9).contains(&callsign.len())
                && callsign.as_bytes()[0].is_ascii_alphanumeric()
                && callsign
                    .bytes()
                    .all(|ch| ch.is_ascii_alphanumeric() || b"-/.".contains(&ch))
                && self.m17_module.is_ascii_uppercase();
        }
        if proto.has_module() {
            let call = self.callsign.trim();
            return (3..=7).contains(&call.len())
                && call.bytes().all(|byte| byte.is_ascii_alphanumeric())
                && self.m17_module.is_ascii_uppercase();
        }
        if proto == Proto::Iax2 {
            let call = self.callsign.trim();
            return (1..=16).contains(&call.len())
                && call
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-/".contains(&byte))
                && split_master(&self.iax_address, 4569).is_some()
                && (self.dmr_id.is_empty() || self.dmr_id.parse::<u32>().is_ok())
                && self.password.len() >= 24;
        }
        if proto == Proto::Echolink {
            let call = self.callsign.trim();
            let base = call
                .strip_suffix("-L")
                .or_else(|| call.strip_suffix("-R"))
                .unwrap_or(call);
            return (3..=7).contains(&base.len())
                && base.bytes().all(|byte| byte.is_ascii_alphanumeric())
                && base.bytes().any(|byte| byte.is_ascii_digit())
                && base.bytes().any(|byte| byte.is_ascii_alphabetic())
                && (self.dmr_id.is_empty() || self.dmr_id.parse::<u32>().is_ok())
                && !self.password.trim().is_empty();
        }
        if matches!(proto, Proto::P25 | Proto::Nxdn) {
            let callsign = self.callsign.trim();
            let max_id = if proto == Proto::Nxdn {
                u32::from(u16::MAX)
            } else {
                0x00ff_ffff
            };
            return (1..=10).contains(&callsign.len())
                && callsign.as_bytes()[0].is_ascii_alphanumeric()
                && callsign
                    .bytes()
                    .all(|ch| ch.is_ascii_alphanumeric() || b"-/.".contains(&ch))
                && self
                    .dmr_id
                    .parse::<u32>()
                    .is_ok_and(|id| (1..=max_id).contains(&id))
                && (proto != Proto::Nxdn || self.nxdn_ran <= 63);
        }
        !self.callsign.trim().is_empty()
            && self.dmr_id.len() == 7
            && self.dmr_id.chars().all(|c| c.is_ascii_digit())
            && self.essid_value().is_some()
            && self.server_id != 0
    }

    fn essid_value(&self) -> Option<u8> {
        let text = self.essid.trim();
        if text.is_empty() {
            return Some(0);
        }
        match text.parse::<u8>() {
            Ok(n) if (1..=99).contains(&n) => Some(n),
            _ => None,
        }
    }
}

impl State {
    fn handle(&mut self, action: Action) -> bool {
        match action {
            Action::Tick => self.tick(),
            Action::ShowLogbook(show) => {
                self.show_logbook = show;
                false
            }
            Action::ArmQso => {
                if self.active_qso.is_none() {
                    self.qso_armed = true;
                }
                false
            }
            Action::FinishQso => {
                self.qso_armed = false;
                if let Some(qso) = self.active_qso.take() {
                    self.store.logbook.push(qso);
                    true
                } else {
                    false
                }
            }
            Action::ClearNotice => {
                self.notice = None;
                false
            }
            Action::Goto(screen) => {
                self.tap();
                self.query.clear();
                self.catalog_limit = CATALOG_PAGE_SIZE;
                self.screen.push(screen);
                false
            }
            Action::Back => {
                self.tap();
                self.listening_key = false;
                if self.dialog.is_some() {
                    self.dialog = None;
                } else if self.top() == Screen::EditProfile
                    && self.profile_step != ProfileStep::Connection
                {
                    self.profile_step = match self.profile_step {
                        ProfileStep::Target => ProfileStep::Station,
                        _ => ProfileStep::Connection,
                    };
                } else if self.screen.len() > 1 {
                    self.screen.pop();
                }
                false
            }
            Action::Tab(screen) => {
                self.tap();
                self.dialog = None;
                self.listening_key = false;
                self.query.clear();
                self.screen = vec![screen];
                false
            }
            Action::Power => {
                self.tap();
                if self.store.connected || self.air.live || self.air.opening {
                    self.hangup();
                    true
                } else {
                    self.screen = vec![Screen::Profiles];
                    false
                }
            }
            Action::OpenEdit(id) => {
                self.tap();
                self.profile_step = ProfileStep::Connection;
                self.draft = Some(match id {
                    Some(id) => self
                        .store
                        .profiles
                        .iter()
                        .find(|p| p.id == id)
                        .map(Draft::from_profile)
                        .unwrap_or_else(|| self.blank_draft()),
                    None => self.blank_draft(),
                });
                self.screen.push(Screen::EditProfile);
                false
            }
            Action::ProfileStep(step) => {
                self.profile_step = step;
                false
            }
            Action::MoreResults => {
                self.catalog_limit = self.catalog_limit.saturating_add(CATALOG_PAGE_SIZE);
                false
            }
            Action::EndpointModule(module) => {
                if matches!(self.dialog, Some(Dialog::Endpoint(_))) {
                    self.dialog = Some(Dialog::Endpoint(module));
                }
                false
            }
            Action::DraftName(v) => self.map_draft(|d| d.name = v),
            Action::DraftCall(v) => self.map_draft(|d| d.callsign = v.to_uppercase()),
            Action::DraftId(v) => {
                let proto = self
                    .draft
                    .as_ref()
                    .and_then(|d| self.server(d.server_id))
                    .map(|server| server.proto);
                let max_digits = match proto {
                    Some(Proto::P25) => 8,
                    Some(Proto::Nxdn) => 5,
                    Some(Proto::Iax2 | Proto::Echolink) => 10,
                    _ => 7,
                };
                self.map_draft(|d| {
                    d.dmr_id = v
                        .chars()
                        .filter(|c| c.is_ascii_digit())
                        .take(max_digits)
                        .collect();
                })
            }
            Action::DraftEssid(v) => self.map_draft(|d| {
                d.essid = v.chars().filter(|c| c.is_ascii_digit()).take(2).collect();
            }),
            Action::DraftPass(v) => self.map_draft(|d| d.password = v),
            Action::TogglePass => self.map_draft(|d| d.show_password = !d.show_password),
            Action::DraftM17Module(module) => self.map_draft(|d| d.m17_module = module),
            Action::DraftNxdnRan(ran) => self.map_draft(|d| d.nxdn_ran = ran),
            Action::DraftIaxAddress(address) => self.map_draft(|d| d.iax_address = address),
            Action::FilterServers(proto) => {
                if let Some(Screen::PickServer(selected)) = self.screen.last_mut() {
                    *selected = Some(proto);
                    self.query.clear();
                    self.catalog_limit = CATALOG_PAGE_SIZE;
                }
                false
            }
            Action::DraftServer(id) => {
                self.tap();
                self.map_draft(|d| d.server_id = id);
                if matches!(self.top(), Screen::PickServer(_)) {
                    self.screen.pop();
                }
                false
            }
            Action::DraftTg(id) => {
                self.tap();
                self.map_draft(|d| d.talkgroup_id = id);
                if self.top() == Screen::PickTalkgroup {
                    self.screen.pop();
                }
                false
            }
            Action::SaveDraft => self.save_draft(),
            Action::Disconnect => {
                self.tap();
                self.hangup();
                true
            }
            Action::AirOpening(id) => {
                self.air.user_hangup = false;
                self.air.reconnect_at = 0.0;
                self.air.reconnect_left = 0;
                self.air.reconnect_id = None;
                self.air.opening = true;
                self.air.attempt = Some(id);
                self.notice = Some(Note::Air("linking".into()));
                false
            }
            Action::AirOnline(id) => {
                if self.air.user_hangup {
                    glue::air_close();
                    return false;
                }
                if self.air.opening && self.air.attempt == Some(id) {
                    self.air.opening = false;
                    self.air.live = true;
                    self.air.reconnect_id = None;
                    self.air.reconnect_left = self.store.settings.reconnect_retries;
                    self.air.odtp = self
                        .store
                        .profiles
                        .iter()
                        .find(|p| p.id == id)
                        .and_then(|p| self.server(p.server_id))
                        .is_some_and(|s| s.proto == Proto::Odtp);
                    let linked = self.connect(id);
                    if !linked {
                        self.air.live = false;
                        glue::air_close();
                    }
                    linked
                } else {
                    false
                }
            }
            Action::AirFailed { id, message } => self.air_failed(id, message),
            Action::AirEvent(raw) => self.on_air_event(&raw),
            Action::AskDelete(id) => {
                self.tap();
                self.dialog = Some(Dialog::DeleteProfile(id));
                false
            }
            Action::ConfirmDelete => self.delete_profile(),
            Action::ToggleFav(id) => {
                self.tap();
                if let Some(pos) = self.store.favourites.iter().position(|x| *x == id) {
                    self.store.favourites.remove(pos);
                } else {
                    self.store.favourites.push(id);
                }
                true
            }
            Action::SelectLiveTg(id) => self.select_live_tg(id),
            Action::OpenEndpoint(id) => self.open_endpoint(id),
            Action::SelectEndpoint {
                server_id,
                module,
                node,
            } => self.select_endpoint(server_id, module, node),
            Action::SelectPrivate(id, label) => {
                return self.select_private(id, label);
            }
            Action::DialPrivate => self.dial_private(),
            Action::SetQuery(v) => {
                self.query = v;
                self.catalog_limit = CATALOG_PAGE_SIZE;
                false
            }
            Action::OpenDialog(dialog) => {
                self.tap();
                self.query.clear();
                self.catalog_limit = CATALOG_PAGE_SIZE;
                self.dialog = Some(dialog);
                false
            }
            Action::CloseDialog => {
                self.tap();
                self.dialog = None;
                self.listening_key = false;
                false
            }
            Action::Toggle(flag) => self.toggle(flag),
            Action::SetGainRx(v) => {
                self.store.settings.rx_gain = v.clamp(-24, 24);
                glue::air_gain(self.store.settings.rx_gain, self.store.settings.tx_gain);
                true
            }
            Action::SetGainTx(v) => {
                self.store.settings.tx_gain = v.clamp(-24, 24);
                glue::air_gain(self.store.settings.rx_gain, self.store.settings.tx_gain);
                true
            }
            Action::SetTot(v) => {
                self.store.settings.tot_secs = v.clamp(15, 300);
                true
            }
            Action::SetRetries(v) => {
                self.store.settings.reconnect_retries = v.clamp(1, 10);
                true
            }
            Action::SetAprsIcon(icon) => {
                self.tap();
                self.store.settings.aprs_icon = icon;
                true
            }
            Action::SetAprsSsid(ssid) => {
                self.tap();
                self.store.settings.aprs_ssid = ssid;
                true
            }
            Action::SetAprsStatus(v) => {
                self.store.settings.aprs_status = v.chars().take(48).collect();
                true
            }
            Action::SetAprsMinutes(mins) => {
                self.tap();
                self.store.settings.aprs_minutes = mins;
                true
            }
            Action::SetLang(lang) => {
                self.tap();
                self.store.settings.language_override = lang;
                true
            }
            Action::SetTheme(theme) => {
                self.tap();
                self.store.settings.theme = theme;
                true
            }
            Action::SetContrast(contrast) => {
                self.tap();
                self.store.settings.contrast = contrast;
                true
            }
            Action::SetPttMode(mode) => {
                self.tap();
                self.store.settings.ptt_mode = mode;
                true
            }
            Action::StartListenKey => {
                self.tap();
                self.listening_key = true;
                self.dialog = Some(Dialog::BindKey);
                false
            }
            Action::BindKey(code) => {
                self.store.settings.hardware_key = Some(code);
                self.listening_key = false;
                self.dialog = None;
                true
            }
            Action::ClearKey => {
                self.tap();
                self.store.settings.hardware_key = None;
                true
            }
            Action::PttDown => self.ptt_down(),
            Action::PttUp => self.ptt_up(),
            Action::ToggleColumn(column) => self.toggle_column(column),
            Action::ClearLog => {
                self.tap();
                self.store.log.clear();
                true
            }
            Action::ClearSyslog => {
                self.tap();
                self.store.syslog.clear();
                true
            }
            Action::SetUrl(v) => {
                self.store.settings.custom_url = v.trim().to_string();
                true
            }
            Action::RestoreHosts => {
                self.tap();
                self.store.ensure_builtin();
                self.notice = Some(Note::Hosts);
                true
            }
            Action::RestoreTgs => {
                self.tap();
                let custom: Vec<_> = self
                    .store
                    .talkgroups
                    .iter()
                    .filter(|tg| !tg.builtin)
                    .cloned()
                    .collect();
                self.store.talkgroups = builtin_tgs();
                self.store.talkgroups.extend(custom);
                self.notice = Some(Note::Tgs);
                true
            }
            Action::IdsFetched(result) => self.store_ids(result),
            Action::Import(text) => self.import_backup(&text),
            Action::MicResult(ok) => {
                self.mic_ok = Some(ok);
                self.notice = Some(if ok { Note::MicOk } else { Note::MicFail });
                false
            }
            Action::ContactCall(v) => {
                self.contact_draft.callsign = v.to_uppercase();
                false
            }
            Action::ContactName(v) => {
                self.contact_draft.name = v;
                false
            }
            Action::ContactId(v) => {
                self.contact_draft.dmr_id =
                    v.chars().filter(|c| c.is_ascii_digit()).take(7).collect();
                false
            }
            Action::SaveContact => self.save_contact(),
            Action::SetDial(v) => {
                self.dial = v.chars().filter(|c| c.is_ascii_digit()).take(7).collect();
                false
            }
            Action::EditServerAddress(id, address) => {
                if let Some(server) = self.store.servers.iter_mut().find(|s| s.id == id) {
                    if !server.is_preset() {
                        server.address = address;
                        return true;
                    }
                }
                false
            }
            Action::AddCustomTg(number) => self.add_custom_tg(number),
            Action::OpenTgPicker(live) => {
                self.tap();
                self.pick_live = live;
                self.query.clear();
                self.catalog_limit = CATALOG_PAGE_SIZE;
                self.screen.push(Screen::PickTalkgroup);
                false
            }
            Action::Notice(note) => {
                self.notice = Some(note);
                false
            }
            Action::SetBackground(on) => {
                self.tap();
                self.store.settings.background_ptt = on;
                self.dialog = None;
                true
            }
            Action::ToggleServerStar(id) => {
                self.tap();
                if let Some(pos) = self
                    .store
                    .starred_servers
                    .iter()
                    .position(|item| *item == id)
                {
                    self.store.starred_servers.remove(pos);
                } else {
                    self.store.starred_servers.push(id);
                }
                true
            }
            Action::StartScan => self.start_scan(),
            Action::StopScan => {
                self.tap();
                self.stop_scan_user();
                true
            }
            Action::SetAprsLocator(v) => {
                self.store.settings.aprs_locator = v
                    .chars()
                    .filter(|ch| ch.is_ascii_alphanumeric())
                    .take(8)
                    .collect::<String>()
                    .to_ascii_uppercase();
                true
            }
            Action::SetAprsPass(v) => {
                self.store.settings.aprs_pass =
                    v.chars().filter(|ch| !ch.is_control()).take(16).collect();
                true
            }
            Action::SetAprsTo(v) => {
                self.aprs_to = v
                    .chars()
                    .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-')
                    .take(9)
                    .collect::<String>()
                    .to_ascii_uppercase();
                false
            }
            Action::SetSmsTo(value) => {
                self.sms_to = value.chars().filter(char::is_ascii_digit).take(8).collect();
                false
            }
            Action::SetSmsText(value) => {
                self.sms_text = value.chars().take(747).collect();
                false
            }
            Action::SendSms => self.send_sms(),
            Action::SetAprsText(v) => {
                self.aprs_text = v.chars().filter(|ch| !ch.is_control()).take(67).collect();
                false
            }
            Action::SendAprs => self.send_aprs(),
            Action::CarPtt => {
                if self.air.tx_started.is_some() {
                    self.stop_tx(true);
                    true
                } else {
                    self.start_tx()
                }
            }
            Action::LeaveCar => {
                self.end_tx(false);
                self.tap();
                self.screen = vec![Screen::Radio];
                false
            }
            Action::SetCarDim(on) => {
                self.tap();
                self.car_dim = on;
                false
            }
        }
    }

    fn map_draft(&mut self, f: impl FnOnce(&mut Draft)) -> bool {
        if let Some(draft) = self.draft.as_mut() {
            f(draft);
        }
        false
    }

    fn blank_draft(&self) -> Draft {
        Draft {
            id: None,
            name: String::new(),
            callsign: String::new(),
            dmr_id: String::new(),
            essid: String::new(),
            server_id: self
                .store
                .servers
                .iter()
                .find(|s| s.name_key == "bm_italy")
                .map_or(1, |s| s.id),
            password: String::new(),
            show_password: false,
            talkgroup_id: None,
            m17_module: default_m17_module(),
            nxdn_ran: default_nxdn_ran(),
            iax_address: String::new(),
        }
    }

    fn tap(&self) {
        if self.store.settings.key_tone {
            glue::beep("key");
        }
    }

    fn save_draft(&mut self) -> bool {
        let Some(draft) = self.draft.clone() else {
            return false;
        };
        let proto = self
            .server(draft.server_id)
            .map_or(Proto::Homebrew, |server| server.proto);
        if !draft.acceptable(proto) {
            self.notice = Some(if proto == Proto::M17 {
                Note::NeedProfile
            } else {
                Note::NameNeeded
            });
            return false;
        }
        self.tap();
        let essid = draft.essid_value().unwrap_or(0);
        let dmr_id = draft.dmr_id.parse::<u32>().unwrap_or(0);
        let name = {
            let trimmed = draft.name.trim();
            if trimmed.is_empty() {
                draft.callsign.trim().to_string()
            } else {
                trimmed.to_string()
            }
        };
        if let Some(id) = draft.id {
            if self.store.connected
                && self.store.active_profile == Some(id)
                && (!self.active_proto().is_dmr() || !proto.is_dmr())
            {
                self.hangup();
            }
            if let Some(profile) = self.store.profiles.iter_mut().find(|p| p.id == id) {
                profile.name = name;
                profile.callsign = draft.callsign.trim().to_string();
                profile.dmr_id = dmr_id;
                profile.essid = essid;
                profile.server_id = draft.server_id;
                profile.password = draft.password;
                profile.talkgroup_id = draft.talkgroup_id;
                profile.m17_module = draft.m17_module;
                profile.nxdn_ran = draft.nxdn_ran;
                profile.iax_address = draft.iax_address;
            }
            if self.store.active_profile == Some(id) && proto.is_dmr() {
                if let Some(tg_id) = draft.talkgroup_id {
                    self.apply_group_target(tg_id);
                }
            }
        } else {
            let id = self.store.alloc();
            self.store.profiles.push(Profile {
                id,
                name,
                callsign: draft.callsign.trim().to_string(),
                dmr_id,
                essid,
                server_id: draft.server_id,
                password: draft.password,
                talkgroup_id: draft.talkgroup_id,
                m17_module: draft.m17_module,
                nxdn_ran: draft.nxdn_ran,
                iax_address: draft.iax_address,
            });
            if self.store.active_profile.is_none() {
                self.store.active_profile = Some(id);
            }
        }
        self.draft = None;
        self.screen.pop();
        self.notice = Some(Note::Saved);
        true
    }

    pub fn link_request(&self, id: u32) -> Result<String, Note> {
        let profile = self
            .store
            .profiles
            .iter()
            .find(|profile| profile.id == id)
            .ok_or(Note::NeedProfile)?;
        let server = self.server(profile.server_id).ok_or(Note::NeedHost)?;
        let address = if server.proto == Proto::Iax2 {
            profile.iax_address.as_str()
        } else {
            server.address.as_str()
        };
        let default_port = if server.proto == Proto::Iax2 {
            4569
        } else {
            62030
        };
        let (host, port) = split_master(address, default_port).ok_or(Note::NeedHost)?;
        let settings = &self.store.settings;
        let positioned = crate::geo::locator_center(&settings.aprs_locator).is_some();
        let aprs =
            (settings.aprs_on && positioned && !settings.aprs_pass.trim().is_empty()).then(|| {
                serde_json::json!({
                    "on": true, "callsign": profile.callsign, "passcode": settings.aprs_pass,
                    "ssid": settings.aprs_ssid, "comment": settings.aprs_status,
                    "icon": aprs_icon_name(settings.aprs_icon), "minutes": settings.aprs_minutes,
                })
            });
        let mut request = serde_json::json!({
            "op": "open", "host": host, "port": port, "proto": server.proto,
            "callsign": profile.callsign, "rx_db": settings.rx_gain,
            "tx_db": settings.tx_gain, "muted": settings.speaker_muted,
            "locator": settings.aprs_locator, "aprs": aprs,
        });
        if !server.target.is_empty() {
            request["target"] = serde_json::json!(server.target);
        }
        match server.proto {
            Proto::M17 => {
                request["reflector"] = serde_json::json!(if server.target.is_empty() {
                    &server.name_key
                } else {
                    &server.target
                });
                request["module"] = serde_json::json!(profile.m17_module);
            }
            Proto::Ref | Proto::Xrf | Proto::Dcs => {
                request["module"] = serde_json::json!(profile.m17_module);
            }
            Proto::P25 | Proto::Nxdn => {
                request["dmr_id"] = serde_json::json!(profile.dmr_id);
                if server.proto == Proto::Nxdn {
                    request["dst"] =
                        serde_json::json!(server.target.parse().unwrap_or(NXDN_HRV_TG));
                    request["ran"] = serde_json::json!(profile.nxdn_ran);
                } else {
                    request["dst"] = serde_json::json!(server.target.parse().unwrap_or(P25_HRV_TG));
                }
            }
            Proto::Iax2 | Proto::Echolink => {
                if profile.dmr_id == 0 {
                    return Err(Note::NeedEndpoint);
                }
                request["dst"] = serde_json::json!(profile.dmr_id);
                request["password"] = serde_json::json!(profile.password);
            }
            Proto::Homebrew | Proto::Odtp => {
                let tg = profile
                    .talkgroup_id
                    .and_then(|id| self.tg(id))
                    .ok_or(Note::NeedTg)?;
                request["dmr_id"] = serde_json::json!(profile.dmr_id);
                request["essid"] = serde_json::json!(profile.essid);
                request["password"] = serde_json::json!(profile.password);
                request["dst"] = serde_json::json!(tg.number);
                request["slot"] = serde_json::json!(2);
                request["cc"] = serde_json::json!(1);
                request["private"] = serde_json::json!(is_parrot(server.net, tg.number));
            }
            Proto::Ysf | Proto::Fcs | Proto::YsfVw | Proto::FcsVw => {}
        }
        Ok(request.to_string())
    }

    fn connect(&mut self, id: u32) -> bool {
        self.tap();
        let Some(profile) = self.store.profiles.iter().find(|p| p.id == id).cloned() else {
            return false;
        };
        let reflector_target = self.endpoint_target(&profile);
        if reflector_target.is_none() && profile.talkgroup_id.is_none() {
            self.notice = Some(Note::NeedTg);
            return false;
        }
        self.end_tx(false);
        self.end_rx();
        self.store.active_profile = Some(id);
        self.store.connected = true;
        self.store.connected_at = Some(self.clock());
        if let Some(target) = reflector_target {
            self.store.target = Some(target);
        } else if let Some(tg_id) = profile.talkgroup_id {
            self.apply_group_target(tg_id);
        }
        self.sys("connect");
        if self.store.settings.open_tg && self.active_proto().is_dmr() {
            self.open_target();
        }
        if self.store.settings.connection_alert {
            self.alert_connection(true);
        }
        if self.top() != Screen::Car {
            self.screen = vec![Screen::Radio];
        }
        self.notice = None;
        true
    }

    fn hangup(&mut self) {
        self.air.user_hangup = true;
        self.air.reconnect_at = 0.0;
        self.air.reconnect_id = None;
        self.drop_link();
    }

    fn schedule_reconnect(&mut self, id: u32, detail: &str) {
        if self.store.settings.auto_reconnect
            && !self.air.user_hangup
            && self.air.reconnect_left > 0
            && !detail.starts_with("rejected")
            && !matches!(
                detail,
                "master" | "vocoder" | "address" | "invalid_challenge"
            )
        {
            let used = self
                .store
                .settings
                .reconnect_retries
                .saturating_sub(self.air.reconnect_left);
            self.air.reconnect_id = Some(id);
            self.air.reconnect_at = self.clock() + f64::from(2000u32 << used.min(4));
        } else {
            self.air.reconnect_id = None;
            self.air.reconnect_at = 0.0;
        }
    }

    fn drop_link(&mut self) {
        self.stop_scan_user();
        self.air.aprs_up = false;
        self.aprs_stations = std::rc::Rc::default();
        self.qso_stations = std::rc::Rc::default();
        if self.sms_pending {
            self.sms_pending = false;
            self.sms_result = Some(false);
        }
        let linked = self.air.live || self.air.opening;
        self.air.live = false;
        self.air.opening = false;
        self.air.attempt = None;
        if linked {
            glue::air_close();
        }
        if self.store.connected {
            self.disconnect();
        }
    }

    fn air_failed(&mut self, id: u32, message: String) -> bool {
        if message == "replaced" || self.air.attempt != Some(id) {
            return false;
        }
        if self.air.opening && self.air.attempt == Some(id) {
            self.air.opening = false;
            self.air.attempt = None;
            glue::air_close();
            self.schedule_reconnect(id, &message);
            self.notice = Some(Note::Air(message));
            return false;
        }
        if self.air.live {
            self.drop_link();
            self.notice = Some(Note::Air(message));
            return true;
        }
        false
    }

    fn on_air_event(&mut self, raw: &str) -> bool {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
            return false;
        };
        match value.get("op").and_then(|item| item.as_str()) {
            Some("qso") if self.air.live => {
                let Some(stations) = value["stations"].as_array() else {
                    return false;
                };
                let heard_ms = now_ms();
                self.qso_stations = std::rc::Rc::new(
                    stations
                        .iter()
                        .take(8)
                        .filter_map(|station| {
                            let call = station["call"].as_str()?.to_owned();
                            let lat = station["lat"]
                                .as_f64()
                                .filter(|lat| (-90.0..=90.0).contains(lat))?;
                            let lon = station["lon"]
                                .as_f64()
                                .filter(|lon| (-180.0..=180.0).contains(lon))?;
                            let mode = station["mode"].as_str()?.to_ascii_uppercase();
                            let symbol = if station["tx"].as_bool() == Some(true) {
                                format!("QSO {mode} TX")
                            } else {
                                format!("QSO {mode}")
                            };
                            Some(AprsStation {
                                call,
                                lat,
                                lon,
                                symbol,
                                heard_ms,
                            })
                        })
                        .collect(),
                );
                false
            }
            Some("rx") if self.air.live => {
                let active = value
                    .get("active")
                    .and_then(|item| item.as_bool())
                    .unwrap_or(false);
                if !active {
                    if self.air.rx.is_some() {
                        self.end_rx();
                        return true;
                    }
                    return false;
                }
                let src = value.get("src").and_then(|item| item.as_u64()).unwrap_or(0) as u32;
                let dst = value.get("dst").and_then(|item| item.as_u64()).unwrap_or(0) as u32;
                self.hear(src, dst, value["callsign"].as_str().unwrap_or_default())
            }
            Some("tune") if self.air.scanning && self.air.odtp => {
                if value["ok"].as_bool() == Some(false)
                    && value["dst"].as_u64() == self.air.scan_tg.map(u64::from)
                {
                    self.stop_scan_user();
                    self.notice = Some(Note::Busy);
                }
                false
            }
            Some("caller") if self.air.live => {
                let Some(src) = value["src"].as_u64().and_then(|id| u32::try_from(id).ok()) else {
                    return false;
                };
                let Some(callsign) =
                    normalize_callsign(value["callsign"].as_str().unwrap_or_default())
                else {
                    return false;
                };
                let numeric = src.to_string();
                let mut changed = false;
                if let Some(qso) = self.active_qso.as_mut() {
                    changed |= qso.resolve_contact(src, &callsign);
                }
                for qso in &mut self.store.logbook {
                    changed |= qso.resolve_contact(src, &callsign);
                }
                for row in &mut self.store.log {
                    if !row.mine && row.callsign == numeric {
                        row.callsign.clone_from(&callsign);
                        changed = true;
                    }
                }
                for heard in [&mut self.air.rx, &mut self.air.last].into_iter().flatten() {
                    if heard.dmr_id == src && heard.callsign == numeric {
                        let country = heard.country.clone();
                        update_rx_identity(
                            heard,
                            &mut self.store.log,
                            src,
                            &callsign,
                            "",
                            &country,
                        );
                        changed = true;
                    }
                }
                changed
            }
            Some("burst") if self.air.live => {
                if value["ok"].as_bool() == Some(true) {
                    match value["why"].as_str() {
                        Some("open") => self.sys("open"),
                        Some("unlink") => self.sys("unlink"),
                        _ => return false,
                    }
                    true
                } else {
                    self.notice = Some(Note::BurstFail);
                    false
                }
            }
            Some("aprs") if self.air.live => {
                match value["state"].as_str() {
                    Some("up") => self.air.aprs_up = true,
                    Some("down") => {
                        self.air.aprs_up = false;
                        self.notice = Some(Note::AprsDown);
                    }
                    Some("beacon") => {
                        self.store.settings.last_beacon_ms = Some(self.clock());
                        self.sys("beacon");
                        return true;
                    }
                    Some("inbox") => {
                        let from = value["from"].as_str().unwrap_or_default().to_owned();
                        let text = value["text"].as_str().unwrap_or_default().to_owned();
                        if self.aprs_log.len() >= 50 {
                            self.aprs_log.remove(0);
                        }
                        self.notice = Some(Note::AprsInbox(from.clone()));
                        self.aprs_log.push(AprsMsg { from, text });
                    }
                    Some("position") => {
                        let Some(call) = value["from"].as_str().filter(|call| {
                            (1..=9).contains(&call.len())
                                && call.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                        }) else {
                            return false;
                        };
                        let Some(lat) = value["lat"]
                            .as_f64()
                            .filter(|lat| (-90.0..=90.0).contains(lat))
                        else {
                            return false;
                        };
                        let Some(lon) = value["lon"]
                            .as_f64()
                            .filter(|lon| (-180.0..=180.0).contains(lon))
                        else {
                            return false;
                        };
                        let heard_ms = now_ms();
                        let stations = std::rc::Rc::make_mut(&mut self.aprs_stations);
                        stations.retain(|station| {
                            station.call != call && heard_ms - station.heard_ms < 30.0 * 60_000.0
                        });
                        if stations.len() == 250 {
                            stations.remove(0);
                        }
                        stations.push(AprsStation {
                            call: call.to_owned(),
                            lat,
                            lon,
                            symbol: value["symbol"]
                                .as_str()
                                .unwrap_or_default()
                                .chars()
                                .filter(char::is_ascii_graphic)
                                .take(1)
                                .collect(),
                            heard_ms,
                        });
                    }
                    Some("message") => {
                        self.notice = Some(if value["ok"].as_bool() == Some(true) {
                            self.aprs_text.clear();
                            Note::AprsSent
                        } else {
                            Note::AprsOffline
                        });
                    }
                    _ => {}
                }
                false
            }
            Some("sms") if self.sms_available() => {
                match value["state"].as_str() {
                    Some("rx") => {
                        if let (Some(peer), Some(text)) = (
                            value["src"]
                                .as_u64()
                                .and_then(|src| u32::try_from(src).ok()),
                            value["text"].as_str(),
                        ) {
                            self.record_sms(DmrSms {
                                peer,
                                text: text.to_owned(),
                                outgoing: false,
                            });
                        }
                    }
                    Some("sent") if self.sms_pending => {
                        self.sms_pending = false;
                        self.sms_result = Some(true);
                        let text = std::mem::take(&mut self.sms_text);
                        self.record_sms(DmrSms {
                            peer: self.sms_to.parse().unwrap_or_default(),
                            text,
                            outgoing: true,
                        });
                    }
                    Some("failed") if self.sms_pending => {
                        self.sms_pending = false;
                        self.sms_result = Some(false);
                    }
                    _ => {}
                }
                false
            }
            Some("mic") => {
                self.mic_ok = Some(false);
                self.notice = Some(Note::MicFail);
                false
            }
            Some("status") if self.air.live => {
                let state = value
                    .get("state")
                    .and_then(|item| item.as_str())
                    .unwrap_or("");
                if matches!(state, "closed" | "fail") {
                    let detail = value
                        .get("detail")
                        .and_then(|item| item.as_str())
                        .filter(|text| !text.is_empty())
                        .unwrap_or(state)
                        .to_string();
                    let id = self.store.active_profile;
                    self.drop_link();
                    if let Some(id) = id {
                        self.schedule_reconnect(id, &detail);
                    }
                    self.notice = Some(Note::Air(detail));
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    fn air_target_label(&self, dst: u32) -> String {
        if self.active_proto().named_target() {
            return self
                .store
                .target
                .as_ref()
                .map(|target| target.label.clone())
                .unwrap_or_default();
        }
        dst.to_string()
    }

    fn hear(&mut self, src: u32, dst: u32, network_call: &str) -> bool {
        if self.air.tx_started.is_some() {
            return false;
        }
        let network_call = normalize_callsign(network_call);
        let (mut callsign, name) = if src == 0 {
            (
                crate::text::t(self.store.settings.language())
                    .unknown_caller
                    .into(),
                String::new(),
            )
        } else if src == 9990 {
            ("Parrot".into(), String::new())
        } else {
            self.lookup_id(src)
        };
        if let Some(call) = &network_call {
            callsign = call.clone();
        }
        let proto = self.active_proto();
        let station = self.active().map(|profile| profile.callsign.clone());
        if let Some(qso) = self.active_qso.as_mut().filter(|qso| {
            qso.proto == proto
                && station.as_deref() == Some(qso.station.as_str())
                && qso.group.is_none_or(|group| group == dst)
        }) {
            if (src != 0 || network_call.is_some())
                && !qso.station.eq_ignore_ascii_case(&callsign)
                && !callsign.eq_ignore_ascii_case("Parrot")
            {
                qso.add_contact(src, &callsign);
            }
        }
        let country = self.country(src);
        if let Some(heard) = self.air.rx.as_mut() {
            if heard.dmr_id == src {
                if network_call.is_none() || heard.callsign == callsign {
                    return false;
                }
            } else if heard.dmr_id != 0 || src == 0 {
                self.end_rx();
            }
        }
        if let Some(heard) = self.air.rx.as_mut() {
            update_rx_identity(heard, &mut self.store.log, src, &callsign, &name, &country);
            return true;
        }
        let started = self.clock();
        self.push_log(LogRow {
            at_ms: started,
            callsign: callsign.clone(),
            name: name.clone(),
            target: self.air_target_label(dst),
            dur_secs: 0,
            mine: false,
            country: country.clone(),
        });
        self.air.rx = Some(Heard {
            dmr_id: src,
            exercise: false,
            country,
            callsign,
            name,
            started_ms: started,
            planned_ms: 86_400_000.0,
        });
        self.air.meter = 16;
        self.sys("rx");
        if self.store.settings.incoming_alert {
            if self.store.settings.alert_sound && !self.store.settings.speaker_muted {
                glue::beep("alert");
            }
            if self.store.settings.vibrate {
                glue::vibrate(70);
            }
            if glue::hidden() {
                glue::notify("Callslot", "RX");
            }
        }
        true
    }

    pub fn country(&self, id: u32) -> String {
        let country = self
            .store
            .directory
            .iter()
            .find(|row| row.dmr_id == id)
            .map_or("", |row| row.country.as_str());
        crate::country::label(id, country, self.store.settings.language())
    }

    fn lookup_id(&self, id: u32) -> (String, String) {
        if let Some(row) = self.store.directory.iter().find(|row| row.dmr_id == id) {
            return (row.callsign.clone(), row.name.clone());
        }
        if let Some(contact) = self
            .store
            .contacts
            .iter()
            .find(|contact| contact.dmr_id == id)
        {
            return (contact.callsign.clone(), contact.name.clone());
        }
        (id.to_string(), String::new())
    }

    fn retune(&self) {
        if !self.air.live {
            return;
        }
        if let Some(target) = &self.store.target {
            glue::air_tune(target.number, target.kind == TargetKind::Private);
        }
    }

    fn disconnect(&mut self) {
        self.end_tx(false);
        self.end_rx();
        self.store.connected = false;
        self.store.connected_at = None;
        self.sys("disconnect");
        if self.store.settings.connection_alert {
            self.alert_connection(false);
        }
    }

    fn delete_profile(&mut self) -> bool {
        let Some(Dialog::DeleteProfile(id)) = self.dialog.clone() else {
            return false;
        };
        self.tap();
        if self.air.attempt == Some(id) || self.air.reconnect_id == Some(id) {
            self.hangup();
        }
        if self.store.active_profile == Some(id) {
            self.store.active_profile = None;
            self.store.target = None;
        }
        self.store.profiles.retain(|p| p.id != id);
        self.dialog = None;
        self.notice = Some(Note::Deleted);
        true
    }

    fn open_endpoint(&mut self, id: u32) -> bool {
        if self.air.opening
            || self.air.tx_started.is_some()
            || (self.air.live && self.store.active_profile != Some(id))
        {
            return false;
        }
        let Some(profile) = self.store.profiles.iter().find(|profile| profile.id == id) else {
            return false;
        };
        let Some(target) = self.endpoint_target(profile) else {
            return false;
        };
        let module = profile.m17_module;
        let node = self
            .server(profile.server_id)
            .filter(|server| server.proto.has_node())
            .map(|_| profile.dmr_id);
        self.tap();
        if self.store.active_profile != Some(id) {
            self.air.reconnect_at = 0.0;
            self.air.reconnect_id = None;
            self.store.active_profile = Some(id);
        }
        self.store.target = Some(target);
        self.screen = vec![Screen::Radio];
        self.catalog_limit = CATALOG_PAGE_SIZE;
        self.query = node
            .filter(|&value| value != 0)
            .map_or_else(String::new, |value| value.to_string());
        self.dialog = Some(Dialog::Endpoint(module));
        true
    }

    fn select_endpoint(&mut self, server_id: u32, module: char, node: Option<u32>) -> bool {
        if self.air.opening || self.air.tx_started.is_some() {
            return false;
        }
        let Some(mut profile) = self.active().cloned() else {
            return false;
        };
        let Some(server) = self.server(server_id) else {
            return false;
        };
        let proto = server.proto;
        if proto.is_dmr() || !self.active_proto().shares_endpoints(proto) {
            return false;
        }
        let changed = server_id != profile.server_id
            || (proto.has_module() && module != profile.m17_module)
            || (proto.has_node() && node != Some(profile.dmr_id));
        if !changed {
            self.dialog = None;
            return false;
        }
        profile.server_id = server_id;
        if proto.has_module() {
            profile.m17_module = module;
        }
        if proto.has_node() {
            let Some(node) = node.filter(|&value| value != 0) else {
                return false;
            };
            profile.dmr_id = node;
        }
        if !Draft::from_profile(&profile).acceptable(proto) {
            self.notice = Some(Note::NeedEndpoint);
            return false;
        }
        let was_live = self.air.live;
        if was_live {
            self.drop_link();
        }
        let id = profile.id;
        self.store.target = self.endpoint_target(&profile);
        if let Some(saved) = self.store.profiles.iter_mut().find(|item| item.id == id) {
            *saved = profile;
        }
        self.dialog = None;
        if was_live {
            self.handle(Action::AirOpening(id));
            self.air.reconnect_id = Some(id);
            self.air.kick = self.air.kick.wrapping_add(1);
        }
        true
    }

    fn select_live_tg(&mut self, id: u32) -> bool {
        self.tap();
        if self.tg(id).is_none() || self.air.tx_started.is_some() {
            return false;
        }
        self.stop_scan_user();
        let previous = self.store.target.as_ref().map(|t| t.number);
        self.apply_group_target(id);
        if let Some(pid) = self.store.active_profile {
            if let Some(profile) = self.store.profiles.iter_mut().find(|p| p.id == pid) {
                profile.talkgroup_id = Some(id);
            }
        }
        if let Some(draft) = self.draft.as_mut() {
            if self.pick_live {
                // live selection should not rewrite an open draft of another profile
            } else {
                draft.talkgroup_id = Some(id);
            }
        }
        self.remember_recent(id);
        self.end_rx();
        if self.top() == Screen::PickTalkgroup {
            self.screen.pop();
        }
        self.dialog = None;
        self.retune();
        if self.air.live
            && !self.air.odtp
            && previous != self.store.target.as_ref().map(|t| t.number)
        {
            if self.store.settings.unlink_4000 && previous != Some(4000) {
                glue::air_control(serde_json::json!({"op":"burst","dst":4000,"why":"unlink"}));
            }
            if self.store.settings.open_tg {
                self.open_target();
            }
        }
        true
    }

    fn open_target(&self) {
        if let Some(target) = self
            .store
            .target
            .as_ref()
            .filter(|target| target.kind == TargetKind::Group && target.number != 4000)
        {
            if self.air.live && !self.air.odtp && self.active_proto().is_dmr() {
                glue::air_control(
                    serde_json::json!({"op":"burst","dst":target.number,"why":"open"}),
                );
            }
        }
    }

    fn send_aprs(&mut self) -> bool {
        if !self.air.aprs_up {
            self.notice = Some(Note::AprsOffline);
        } else if self.aprs_to.is_empty() || self.aprs_text.trim().is_empty() {
            self.notice = Some(Note::AprsNeed);
        } else {
            glue::air_control(
                serde_json::json!({"op":"aprs","to":self.aprs_to,"text":self.aprs_text}),
            );
        }
        false
    }

    fn send_sms(&mut self) -> bool {
        let Ok(dst) = self.sms_to.parse::<u32>() else {
            return false;
        };
        if self.sms_available()
            && !self.sms_pending
            && self.air.tx_started.is_none()
            && (1..=0xff_ffff).contains(&dst)
            && !self.sms_text.trim().is_empty()
        {
            self.sms_pending = true;
            self.sms_result = None;
            glue::air_control(serde_json::json!({"op":"sms","dst":dst,"text":self.sms_text}));
        }
        false
    }

    fn record_sms(&mut self, message: DmrSms) {
        if self.sms_log.len() >= 50 {
            self.sms_log.remove(0);
        }
        self.sms_log.push(message);
    }

    fn start_scan(&mut self) -> bool {
        if !self.air.live || !self.active_proto().is_dmr() {
            self.notice = Some(Note::ScanConnect);
            return false;
        }
        if self.sms_pending || self.air.tx_started.is_some() || self.air.rx.is_some() {
            self.notice = Some(if self.air.odtp {
                Note::Busy
            } else {
                Note::ScanLive
            });
            return false;
        }
        self.notice = None;
        self.air.scan_index = 0;
        self.scan_step(self.clock());
        false
    }

    fn scan_step(&mut self, now: f64) {
        let net = self
            .active()
            .and_then(|profile| self.server(profile.server_id))
            .map(|server| server.net);
        let mut groups = Vec::new();
        for number in self
            .store
            .favourites
            .iter()
            .filter_map(|&id| self.tg(id).map(|tg| tg.number))
        {
            if (1..=0xFF_FFFF).contains(&number)
                && number != 4000
                && !net.is_some_and(|net| is_parrot(net, number))
                && !groups.contains(&number)
            {
                groups.push(number);
            }
        }
        if groups.is_empty() {
            self.stop_scan_user();
            self.notice = Some(Note::ScanNeed);
            return;
        }
        self.air.scanning = true;
        let number = groups[self.air.scan_index % groups.len()];
        self.air.scan_index = (self.air.scan_index + 1) % groups.len();
        self.air.scan_at = now + 5000.0;
        if self.air.scan_tg != Some(number) {
            self.air.scan_tg = Some(number);
            if self.air.odtp {
                glue::air_tune(number, false);
            } else {
                glue::air_control(serde_json::json!({"op":"scan","dst":number}));
            }
        }
    }

    fn stop_scan_user(&mut self) {
        if self.air.scanning {
            self.air.scanning = false;
            self.air.scan_tg = None;
            if self.air.odtp {
                self.retune();
            } else {
                glue::air_control(serde_json::json!({"op":"scan","dst":0}));
            }
        }
    }

    fn apply_group_target(&mut self, id: u32) {
        let Some(tg) = self.tg(id).cloned() else {
            return;
        };
        let parrot = self
            .active()
            .and_then(|profile| self.server(profile.server_id))
            .is_some_and(|server| is_parrot(server.net, tg.number));
        self.store.target = Some(Target {
            kind: if parrot {
                TargetKind::Private
            } else {
                TargetKind::Group
            },
            id: tg.id,
            number: tg.number,
            label: if parrot {
                "Parrot · 9990".into()
            } else if tg.custom_name.is_empty() {
                tg.number.to_string()
            } else {
                tg.custom_name
            },
        });
    }

    fn remember_recent(&mut self, id: u32) {
        self.store.recents.retain(|x| *x != id);
        self.store.recents.insert(0, id);
        self.store.recents.truncate(8);
    }

    fn dial_private(&mut self) -> bool {
        let Ok(id) = self.dial.parse::<u32>() else {
            self.notice = Some(Note::NameNeeded);
            return false;
        };
        if self.dial.len() != 7 && id != 9990 {
            self.notice = Some(Note::NameNeeded);
            return false;
        }
        self.tap();
        let label = self
            .store
            .directory
            .iter()
            .find(|row| row.dmr_id == id)
            .map(|row| format!("{} {}", row.callsign, row.name))
            .or_else(|| {
                self.store
                    .contacts
                    .iter()
                    .find(|c| c.dmr_id == id)
                    .map(|c| format!("{} {}", c.callsign, c.name))
            })
            .unwrap_or_else(|| id.to_string());
        self.select_private(id, label)
    }

    fn select_private(&mut self, id: u32, label: String) -> bool {
        if self.air.tx_started.is_some() {
            self.notice = Some(Note::Busy);
            return false;
        }
        self.stop_scan_user();
        self.store.target = Some(Target {
            kind: TargetKind::Private,
            id,
            number: id,
            label,
        });
        self.dialog = None;
        self.end_rx();
        self.retune();
        true
    }

    fn save_contact(&mut self) -> bool {
        let callsign = self.contact_draft.callsign.trim().to_string();
        let dmr = self.contact_draft.dmr_id.clone();
        if callsign.is_empty() || dmr.len() != 7 {
            self.notice = Some(Note::NameNeeded);
            return false;
        }
        self.tap();
        let id = self.store.alloc();
        let dmr_id = dmr.parse().unwrap_or(0);
        let name = {
            let trimmed = self.contact_draft.name.trim();
            if trimmed.is_empty() {
                callsign.clone()
            } else {
                trimmed.to_string()
            }
        };
        self.store.contacts.push(Contact {
            id,
            callsign: callsign.clone(),
            name: name.clone(),
            dmr_id,
        });
        self.contact_draft = ContactDraft::default();
        self.store.target = Some(Target {
            kind: TargetKind::Private,
            id: dmr_id,
            number: dmr_id,
            label: format!("{callsign} {name}"),
        });
        self.dialog = Some(Dialog::Target);
        self.notice = Some(Note::Saved);
        true
    }

    fn add_custom_tg(&mut self, number: u32) -> bool {
        if number == 0 {
            return false;
        }
        self.tap();
        let existing = self
            .talkgroups()
            .find(|t| t.number == number)
            .map(|tg| tg.id);
        let id = if let Some(existing) = existing {
            existing
        } else {
            let id = self.store.alloc();
            self.store.talkgroups.push(Talkgroup {
                id,
                number,
                name_key: String::new(),
                custom_name: number.to_string(),
                net: Net::Brandmeister,
                builtin: false,
            });
            id
        };
        if self.pick_live || self.dialog.is_some() {
            self.select_live_tg(id)
        } else {
            self.map_draft(|d| d.talkgroup_id = Some(id));
            if self.top() == Screen::PickTalkgroup {
                self.screen.pop();
            }
            true
        }
    }

    fn toggle(&mut self, flag: Toggle) -> bool {
        self.tap();
        let settings = &mut self.store.settings;
        match flag {
            Toggle::AgcRx => settings.agc_rx = !settings.agc_rx,
            Toggle::AgcTx => settings.agc_tx = !settings.agc_tx,
            Toggle::KeyTone => settings.key_tone = !settings.key_tone,
            Toggle::PttTone => settings.ptt_tone = !settings.ptt_tone,
            Toggle::EndTone => settings.end_tone = !settings.end_tone,
            Toggle::Busy => settings.busy_lock = !settings.busy_lock,
            Toggle::WakeFocus => settings.wake_focus = !settings.wake_focus,
            Toggle::Onscreen => settings.onscreen_ptt = !settings.onscreen_ptt,
            Toggle::Tot => settings.tot_enabled = !settings.tot_enabled,
            Toggle::AutoConnect => settings.auto_connect = !settings.auto_connect,
            Toggle::AutoReconnect => settings.auto_reconnect = !settings.auto_reconnect,
            Toggle::OpenTg => settings.open_tg = !settings.open_tg,
            Toggle::Unlink => settings.unlink_4000 = !settings.unlink_4000,
            Toggle::Aprs => settings.aprs_on = !settings.aprs_on,
            Toggle::QsoShare => settings.qso_share = !settings.qso_share,
            Toggle::Persistent => settings.persistent_note = !settings.persistent_note,
            Toggle::Incoming => settings.incoming_alert = !settings.incoming_alert,
            Toggle::ConnAlert => settings.connection_alert = !settings.connection_alert,
            Toggle::AlertSound => settings.alert_sound = !settings.alert_sound,
            Toggle::Vibrate => settings.vibrate = !settings.vibrate,
            Toggle::KeepAwake => {
                settings.keep_awake = !settings.keep_awake;
                glue::wake(settings.keep_awake);
            }
            Toggle::CarLoad => settings.car_on_load = !settings.car_on_load,
            Toggle::Mute => {
                settings.speaker_muted = !settings.speaker_muted;
                glue::air_mute(settings.speaker_muted);
            }
        }
        true
    }

    fn toggle_column(&mut self, column: Column) -> bool {
        self.tap();
        let columns = &mut self.store.columns;
        let (current, count) = match column {
            Column::Time => (columns.time, vis(columns)),
            Column::Callsign => (columns.callsign, vis(columns)),
            Column::Target => (columns.target, vis(columns)),
            Column::Dur => (columns.dur, vis(columns)),
        };
        if current && count == 1 {
            self.notice = Some(Note::ColKeep);
            return true;
        }
        match column {
            Column::Time => columns.time = !columns.time,
            Column::Callsign => columns.callsign = !columns.callsign,
            Column::Target => columns.target = !columns.target,
            Column::Dur => columns.dur = !columns.dur,
        }
        true
    }

    fn ptt_down(&mut self) -> bool {
        if self.store.settings.wake_focus {
            glue::focus();
        }
        match self.store.settings.ptt_mode {
            PttMode::Hold => {
                if self.air.tx_started.is_none() {
                    self.start_tx();
                }
                false
            }
            PttMode::Toggle => {
                if self.air.tx_started.is_some() {
                    self.stop_tx(true);
                    true
                } else {
                    self.start_tx();
                    false
                }
            }
        }
    }

    fn ptt_up(&mut self) -> bool {
        if self.store.settings.ptt_mode == PttMode::Hold && self.air.tx_started.is_some() {
            self.stop_tx(true);
            true
        } else {
            false
        }
    }

    fn start_tx(&mut self) -> bool {
        if self.sms_pending {
            self.notice = Some(Note::Busy);
            return false;
        }
        if !self.store.connected || self.active().is_none() {
            self.notice = Some(Note::NeedProfile);
            return false;
        }
        if self.store.target.is_none() {
            self.notice = Some(Note::NeedTg);
            return false;
        }
        if self.air.rx.is_some() && self.store.settings.busy_lock {
            self.notice = Some(Note::Busy);
            return false;
        }
        self.stop_scan_user();
        self.end_rx();
        let now = self.clock();
        if self.qso_armed && self.air.live {
            if let Some(profile) = self.active() {
                let target = self.store.target.as_ref();
                let proto = self.active_proto();
                self.active_qso = Some(Qso {
                    started_ms: now_ms(),
                    proto,
                    station: profile.callsign.clone(),
                    target: target
                        .map(|target| target.label.clone())
                        .unwrap_or_default(),
                    group: target
                        .filter(|target| proto.is_dmr() && target.kind == TargetKind::Group)
                        .map(|target| target.number),
                    contacts: Vec::new(),
                });
                self.qso_armed = false;
            }
        }
        self.air.tx_started = Some(now);
        self.air.meter = 18;
        if self.air.live {
            glue::air_ptt(true);
        }
        if self.store.settings.ptt_tone && !self.store.settings.speaker_muted {
            glue::beep("ptt");
        }
        self.sys("tx");
        if self.store.settings.persistent_note && glue::hidden() {
            glue::notify("Callslot", "TX");
        }
        false
    }

    fn stop_tx(&mut self, tone: bool) {
        let Some(started) = self.air.tx_started.take() else {
            return;
        };
        if self.air.live {
            glue::air_ptt(false);
        }
        let now = self.clock();
        let secs = ((now - started) / 1000.0).round().max(0.0) as u32;
        self.store.bytes_tx = self.store.bytes_tx.saturating_add(secs as u64 * 450);
        if let Some(profile) = self.active().cloned() {
            let target = self
                .store
                .target
                .as_ref()
                .map(|t| self.air_target_label(t.number))
                .unwrap_or_default();
            self.push_log(LogRow {
                at_ms: started,
                callsign: profile.callsign,
                name: profile.name,
                target,
                dur_secs: secs,
                mine: true,
                country: self.country(profile.dmr_id),
            });
        }
        if tone && self.store.settings.end_tone && !self.store.settings.speaker_muted {
            glue::beep("end");
        }
        self.air.meter = 3;
    }

    fn end_tx(&mut self, tone: bool) {
        if self.air.tx_started.is_some() {
            self.stop_tx(tone);
        }
    }

    fn end_rx(&mut self) {
        if let Some(heard) = self.air.rx.take() {
            let secs = ((self.clock() - heard.started_ms) / 1000.0)
                .round()
                .max(0.0) as u32;
            self.air.last_dur = secs;
            self.air.last = Some(heard);
            self.air.quiet_until = self.clock() + 2500.0;
        }
    }

    fn tick(&mut self) -> bool {
        let now = now_ms();
        self.air.now_ms = now;
        self.air.rng = self.air.rng.wrapping_mul(1664525).wrapping_add(1013904223);
        let mut persist = false;
        if let Some(started) = self.air.tx_started {
            self.air.meter = 12 + (self.air.rng % 12) as u8;
            let limit_ms = self.store.settings.tot_secs as f64 * 1000.0;
            if self.store.settings.tot_enabled && now - started >= limit_ms {
                self.stop_tx(true);
                self.sys("tot");
                self.notice = Some(Note::Tot);
                persist = true;
            }
            return persist;
        }
        if let Some(heard) = self.air.rx.clone() {
            self.air.meter = 8 + (self.air.rng % 14) as u8;
            self.store.bytes_rx = self.store.bytes_rx.saturating_add(220);
            let secs = ((now - heard.started_ms) / 1000.0).max(0.0) as u32;
            if let Some(row) = self.store.log.last_mut() {
                if !row.mine && row.callsign == heard.callsign {
                    row.dur_secs = secs;
                }
            }
            if now - heard.started_ms >= heard.planned_ms {
                self.end_rx();
                self.air.meter = 3;
                persist = true;
            }
            return persist;
        }
        self.air.meter = 2;
        if self.air.reconnect_at > 0.0 && now >= self.air.reconnect_at {
            self.air.reconnect_at = 0.0;
            if self.store.settings.auto_reconnect {
                if let Some(id) = self.air.reconnect_id {
                    self.air.reconnect_left = self.air.reconnect_left.saturating_sub(1);
                    self.air.opening = true;
                    self.air.attempt = Some(id);
                    self.air.kick = self.air.kick.wrapping_add(1);
                }
            }
        }
        if self.air.scanning && now >= self.air.scan_at {
            self.scan_step(now);
        }
        if self.store.connected
            && !self.air.live
            && self.group_target()
            && now >= self.air.quiet_until
            && self.air.rng % 7 == 0
        {
            self.start_exercise();
            persist = true;
        }
        persist
    }

    fn group_target(&self) -> bool {
        matches!(
            self.store.target,
            Some(Target {
                kind: TargetKind::Group,
                ..
            })
        )
    }

    fn start_exercise(&mut self) {
        const NAMES: [&str; 5] = ["EX-1", "EX-2", "EX-3", "EX-4", "EX-5"];
        let index = (self.air.rng as usize) % NAMES.len();
        let planned = 4000.0 + (self.air.rng % 7000) as f64;
        let callsign = NAMES[index].to_string();
        let person = format!(
            "{} {}",
            crate::text::t(self.store.settings.language()).exercise,
            index + 1
        );
        let target = self
            .store
            .target
            .as_ref()
            .map(|t| t.number.to_string())
            .unwrap_or_else(|| "91".into());
        let started = self.clock();
        self.push_log(LogRow {
            at_ms: started,
            callsign: callsign.clone(),
            name: person.clone(),
            target: target.clone(),
            dur_secs: 0,
            mine: false,
            country: String::new(),
        });
        self.air.rx = Some(Heard {
            dmr_id: 0,
            exercise: true,
            country: String::new(),
            callsign,
            name: person,
            started_ms: started,
            planned_ms: planned,
        });
        self.air.meter = 16;
        self.sys("rx");
        if self.store.settings.incoming_alert {
            if self.store.settings.alert_sound && !self.store.settings.speaker_muted {
                glue::beep("alert");
            }
            if self.store.settings.vibrate {
                glue::vibrate(70);
            }
            if glue::hidden() {
                glue::notify("Callslot", "RX");
            }
        }
    }

    fn store_ids(&mut self, result: Result<String, String>) -> bool {
        match result.and_then(|text| parse_ids(&text)) {
            Ok(rows) => {
                let count = rows.len();
                self.store.directory = rows;
                self.notice = Some(Note::Ids(count));
                true
            }
            Err(err) => {
                let note = if err == "empty" {
                    Note::EmptyDir
                } else {
                    Note::IdsFail(err)
                };
                self.notice = Some(note);
                false
            }
        }
    }

    fn import_backup(&mut self, text: &str) -> bool {
        match serde_json::from_str::<Store>(text) {
            Ok(mut store) if store.version == 1 => {
                self.hangup();
                store.ensure_builtin();
                store.connected = false;
                store.connected_at = None;
                self.store = store;
                self.air = Air::default();
                self.air.now_ms = now_ms();
                self.dialog = None;
                self.draft = None;
                self.screen = vec![Screen::DmrData];
                self.notice = Some(Note::Imported);
                true
            }
            _ => {
                self.notice = Some(Note::ImportFail);
                false
            }
        }
    }

    fn push_log(&mut self, row: LogRow) {
        self.store.log.push(row);
        if self.store.log.len() > 300 {
            let extra = self.store.log.len() - 300;
            self.store.log.drain(0..extra);
        }
    }

    fn sys(&mut self, kind: &str) {
        let target = self
            .store
            .target
            .as_ref()
            .map(|t| t.number.to_string())
            .unwrap_or_else(|| "-".into());
        let who = self
            .active()
            .map(|p| p.callsign.clone())
            .unwrap_or_else(|| "-".into());
        let rx = self
            .air
            .rx
            .as_ref()
            .map(|h| h.callsign.clone())
            .unwrap_or_else(|| "EX".into());
        let message = match kind {
            "connect" => format!("connect {who}"),
            "disconnect" => "disconnect".to_string(),
            "open" => format!("open TG {target}"),
            "unlink" => "unlink 4000".to_string(),
            "beacon" => "APRS beacon stored".to_string(),
            "tx" => format!("TX {who} TG {target}"),
            "rx" => format!("RX {rx} TG {target}"),
            "tot" => "TOT".to_string(),
            other => other.to_string(),
        };
        self.store.syslog.push(SysRow {
            at_ms: self.clock(),
            message,
        });
        if self.store.syslog.len() > 400 {
            let extra = self.store.syslog.len() - 400;
            self.store.syslog.drain(0..extra);
        }
    }

    fn alert_connection(&self, up: bool) {
        if self.store.settings.alert_sound && !self.store.settings.speaker_muted {
            glue::beep(if up { "ptt" } else { "end" });
        }
        if self.store.settings.vibrate {
            glue::vibrate(40);
        }
    }

    fn clock(&self) -> f64 {
        if self.air.now_ms > 0.0 {
            self.air.now_ms
        } else {
            now_ms()
        }
    }
}

fn vis(columns: &Columns) -> usize {
    usize::from(columns.time)
        + usize::from(columns.callsign)
        + usize::from(columns.target)
        + usize::from(columns.dur)
}

pub fn now_ms() -> f64 {
    js_sys::Date::now()
}

pub fn fmt_clock(ms: f64) -> String {
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(ms));
    format!(
        "{:02}:{:02}:{:02}",
        date.get_hours(),
        date.get_minutes(),
        date.get_seconds()
    )
}

pub fn fmt_utc(ms: f64) -> String {
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(ms));
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
        date.get_utc_full_year(),
        date.get_utc_month() + 1,
        date.get_utc_date(),
        date.get_utc_hours(),
        date.get_utc_minutes(),
        date.get_utc_seconds()
    )
}

pub fn fmt_dur(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

pub fn fmt_uptime(start: f64, now: f64) -> String {
    let secs = ((now - start) / 1000.0).max(0.0) as u64;
    format!(
        "{:02}:{:02}:{:02}",
        secs / 3600,
        (secs / 60) % 60,
        secs % 60
    )
}

pub fn pretty_key(code: &str) -> String {
    if let Some(rest) = code.strip_prefix("Key") {
        return rest.to_string();
    }
    if let Some(rest) = code.strip_prefix("Digit") {
        return rest.to_string();
    }
    match code {
        "AudioVolumeUp" => "Volume Up".into(),
        "AudioVolumeDown" => "Volume Down".into(),
        "Space" => "Space".into(),
        other => other.to_string(),
    }
}

pub fn kb(bytes: u64) -> String {
    format!("{:.1} KB", bytes as f64 / 1024.0)
}

fn aprs_icon_name(icon: AprsIcon) -> &'static str {
    match icon {
        AprsIcon::Mic => "mic",
        AprsIcon::Dx => "dx",
        AprsIcon::Star => "star",
        AprsIcon::Plane => "plane",
        AprsIcon::Car => "car",
    }
}

fn normalize_callsign(value: &str) -> Option<String> {
    let value = value.trim();
    ((3..=10).contains(&value.len())
        && value.bytes().any(|byte| byte.is_ascii_alphabetic())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-')))
    .then(|| value.to_ascii_uppercase())
}

fn update_rx_identity(
    heard: &mut Heard,
    log: &mut [LogRow],
    src: u32,
    callsign: &str,
    name: &str,
    country: &str,
) {
    heard.dmr_id = src;
    heard.callsign = callsign.into();
    heard.name = name.into();
    heard.country = country.into();
    if let Some(row) = log
        .iter_mut()
        .rev()
        .find(|row| !row.mine && row.at_ms == heard.started_ms)
    {
        row.callsign = callsign.into();
        row.name = name.into();
        row.country = country.into();
    }
}

fn is_parrot(net: Net, number: u32) -> bool {
    net == Net::Brandmeister && number == 9990
}

fn split_master(address: &str, default_port: u16) -> Option<(String, u16)> {
    let address = address.trim();
    if address.is_empty() || address.chars().any(|ch| ch.is_whitespace()) {
        return None;
    }
    if let Some((host, port)) = address.rsplit_once(':') {
        let port = port.parse::<u16>().ok().filter(|port| *port > 0)?;
        if host.is_empty() {
            return None;
        }
        return Some((host.to_string(), port));
    }
    Some((address.to_string(), default_port))
}

const MASTER_PRESETS: &[(u32, &str, &str, Net)] = &[
    (
        1,
        "bm_italy",
        "2222.master.brandmeister.network:54006",
        Net::Brandmeister,
    ),
    (
        2,
        "bm_france",
        "2081.master.brandmeister.network:54006",
        Net::Brandmeister,
    ),
    (3, "tgif_name", "tgif.network:62031", Net::Tgif),
    (
        4,
        "ipsc_name",
        "ipsc2-dl-hotspot.xreflector.net:55555",
        Net::Ipsc2,
    ),
    (5, "M17-M17", "m17.openquad.net:17000", Net::M17),
    (
        6,
        "Ham Radio Village · TG 478",
        "urf.hamvillage.org:41000",
        Net::P25,
    ),
    (
        7,
        "US Ham Vill · YSF 74306",
        "urf.hamvillage.org:42000",
        Net::Ysf,
    ),
    (
        8,
        "FCS00299 · DG-ID 99",
        "fcs002.xreflector.net:62500",
        Net::Fcs,
    ),
    (
        9,
        "US Ham Vill · YSF 74306 VW",
        "urf.hamvillage.org:42000",
        Net::YsfVw,
    ),
    (
        10,
        "FCS00299 · DG-ID 99 VW",
        "fcs002.xreflector.net:62500",
        Net::FcsVw,
    ),
    (
        11,
        "Ham Radio Village · NXDN 478",
        "urf.hamvillage.org:41400",
        Net::Nxdn,
    ),
    (12, "REF478", "urf.hamvillage.org:20001", Net::Ref),
    (13, "XRF478", "urf.hamvillage.org:30001", Net::Xrf),
    (14, "DCS478", "urf.hamvillage.org:30051", Net::Dcs),
    (15, "AllStar / IAX2", "", Net::Iax2),
    (
        16,
        "BM 2222 · Homebrew",
        "2222.master.brandmeister.network:62031",
        Net::Brandmeister,
    ),
    (17, "EchoLink", "echolink.org:5200", Net::EchoLink),
    (18, "CQ-UK-ECHO · YSF 00052", "81.150.10.62:42495", Net::Ysf),
];

pub const P25_HRV_TG: u32 = 478;
pub const NXDN_HRV_TG: u32 = 478;
pub const RECOMMENDED_MASTER_ID: u32 = 1;

fn default_nxdn_ran() -> u8 {
    1
}

fn default_m17_module() -> char {
    'A'
}

impl Server {
    pub fn is_preset(&self) -> bool {
        self.id >= 1 << 31
            || MASTER_PRESETS
                .iter()
                .any(|&(_, key, _, _)| key == self.name_key)
    }
}

fn builtin_servers() -> Vec<Server> {
    MASTER_PRESETS
        .iter()
        .map(|&(id, name_key, address, net)| Server {
            id,
            name_key: name_key.into(),
            address: address.into(),
            net,
            target: String::new(),
            proto: match net {
                Net::Brandmeister if id == 16 => Proto::Homebrew,
                Net::Brandmeister => Proto::Odtp,
                Net::M17 => Proto::M17,
                Net::P25 => Proto::P25,
                Net::Ysf => Proto::Ysf,
                Net::Fcs => Proto::Fcs,
                Net::YsfVw => Proto::YsfVw,
                Net::FcsVw => Proto::FcsVw,
                Net::Nxdn => Proto::Nxdn,
                Net::Ref => Proto::Ref,
                Net::Xrf => Proto::Xrf,
                Net::Dcs => Proto::Dcs,
                Net::Iax2 => Proto::Iax2,
                Net::EchoLink => Proto::Echolink,
                _ => Proto::Homebrew,
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Proto, Store};

    #[test]
    fn renames_saved_fcs_presets_without_changing_profile_server_ids() {
        let mut store = Store::fresh();
        for (id, name) in [(8, "FCS00299 · Echo"), (10, "FCS00299 · Echo VW")] {
            store
                .servers
                .iter_mut()
                .find(|server| server.id == id)
                .unwrap()
                .name_key = name.into();
        }
        store.ensure_builtin();
        for id in [8, 10] {
            let mut entries = store.servers.iter().filter(|server| server.id == id);
            let server = entries.next().unwrap();
            assert!(server.name_key.starts_with("FCS00299 · DG-ID 99"));
            assert!(entries.next().is_none());
        }
    }

    #[test]
    fn resets_preset_overrides_and_keeps_custom_servers() {
        let mut store = Store::fresh();
        store.servers[0].address = "https://brandmeister.network/?page=masters".into();
        store.servers[0].proto = Proto::Homebrew;
        store.servers[1].address = "2081.master.brandmeister.network:62030".into();
        let mut custom = store.servers[0].clone();
        custom.id = 1001;
        custom.name_key = "Custom master".into();
        custom.address = "31.14.134.183:62031".into();
        store.servers.push(custom);

        store.ensure_builtin();

        assert_eq!(store.servers[0].id, 1);
        assert_eq!(
            store.servers[0].address,
            "2222.master.brandmeister.network:54006"
        );
        assert_eq!(
            store.servers[1].address,
            "2081.master.brandmeister.network:54006"
        );
        assert!(store.servers[0].proto == Proto::Odtp);
        assert!(store.servers[1].proto == Proto::Odtp);
        assert!(store.servers[2].proto == Proto::Homebrew);
        assert!(store
            .servers
            .iter()
            .any(|s| s.address == "31.14.134.183:62031"));
        assert!(store.servers.iter().any(|s| s.proto == Proto::M17));
    }
}

fn catalog_servers() -> &'static [Server] {
    static SERVERS: std::sync::OnceLock<Vec<Server>> = std::sync::OnceLock::new();
    SERVERS.get_or_init(|| {
        crate::radio_catalog::entries()
            .filter_map(|entry| {
                let (proto, net) = match entry.protocol {
                    "odtp" => (Proto::Odtp, Net::Brandmeister),
                    "ysf" => (Proto::Ysf, Net::Ysf),
                    "ysfvw" => (Proto::YsfVw, Net::YsfVw),
                    "fcs" => (Proto::Fcs, Net::Fcs),
                    "fcsvw" => (Proto::FcsVw, Net::FcsVw),
                    "m17" => (Proto::M17, Net::M17),
                    "p25" => (Proto::P25, Net::P25),
                    "nxdn" => (Proto::Nxdn, Net::Nxdn),
                    "ref" => (Proto::Ref, Net::Ref),
                    "xrf" => (Proto::Xrf, Net::Xrf),
                    "dcs" => (Proto::Dcs, Net::Dcs),
                    _ => return None,
                };
                Some(Server {
                    id: entry.id,
                    name_key: entry.name.into(),
                    address: format!("{}:{}", entry.host, entry.port),
                    proto,
                    net,
                    target: entry.target.into(),
                })
            })
            .collect()
    })
}

fn catalog_talkgroups() -> &'static [Talkgroup] {
    static GROUPS: std::sync::OnceLock<Vec<Talkgroup>> = std::sync::OnceLock::new();
    GROUPS.get_or_init(|| {
        let existing = builtin_tgs();
        crate::radio_catalog::talkgroups()
            .filter(|(number, _)| !existing.iter().any(|tg| tg.number == *number))
            .map(|(number, label)| Talkgroup {
                id: (1 << 31) | number,
                number,
                name_key: String::new(),
                custom_name: label.into(),
                net: Net::Brandmeister,
                builtin: false,
            })
            .collect()
    })
}

fn builtin_tgs() -> Vec<Talkgroup> {
    let rows = [
        (1, 91, "world"),
        (2, 92, "europe"),
        (3, 93, "na"),
        (4, 222, "italy"),
        (5, 2222, "italy_wide"),
        (6, 8, "regional"),
        (7, 9, "local_tg"),
        (8, 9990, "parrot"),
        (9, 4000, "unlink_tg"),
    ];
    rows.into_iter()
        .map(|(id, number, key)| Talkgroup {
            id,
            number,
            name_key: key.into(),
            custom_name: String::new(),
            net: Net::Brandmeister,
            builtin: true,
        })
        .collect()
}

fn parse_ids(text: &str) -> Result<Vec<Dmrid>, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let arr = value
        .as_array()
        .cloned()
        .or_else(|| value.get("users").and_then(|v| v.as_array()).cloned())
        .or_else(|| value.get("records").and_then(|v| v.as_array()).cloned())
        .ok_or_else(|| "JSON array expected".to_string())?;
    let mut out = Vec::new();
    for item in arr.into_iter().take(2000) {
        let id = item
            .get("id")
            .or_else(|| item.get("dmr_id"))
            .or_else(|| item.get("radio_id"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        let callsign = item
            .get("callsign")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if id > 0 && !callsign.is_empty() {
            out.push(Dmrid {
                dmr_id: id,
                callsign,
                name,
                country: item["country"].as_str().unwrap_or_default().to_owned(),
            });
        }
    }
    if out.is_empty() {
        Err("empty".into())
    } else {
        Ok(out)
    }
}
