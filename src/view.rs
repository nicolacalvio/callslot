use wasm_bindgen_futures::spawn_local;
use web_sys::{HtmlInputElement, HtmlSelectElement};
use yew::prelude::*;

use crate::glue;
use crate::model::*;
use crate::text::{self, T};

fn start_link(state: &UseReducerHandle<State>, id: u32) -> Callback<MouseEvent> {
    let dispatch = state.dispatcher();
    let request = state.link_request(id);
    Callback::from(move |_| {
        let dispatch = dispatch.clone();
        match request.clone() {
            Err(note) => dispatch.dispatch(Action::Notice(note)),
            Ok(json) => {
                dispatch.dispatch(Action::AirOpening(id));
                spawn_local(async move {
                    match glue::air_open(&json).await {
                        Ok(()) => dispatch.dispatch(Action::AirOnline(id)),
                        Err(err) => dispatch.dispatch(Action::AirFailed { id, message: err }),
                    }
                });
            }
        }
    })
}

pub fn view(state: &UseReducerHandle<State>, log_node: NodeRef) -> Html {
    let tr = text::t(state.store.settings.language());
    let page = match state.top() {
        Screen::Radio => radio(state, tr, log_node),
        Screen::Profiles => profiles(state, tr),
        Screen::EditProfile => edit_profile(state, tr),
        Screen::PickServer(selected) => pick_server(state, tr, selected),
        Screen::PickTalkgroup => pick_tg(state, tr),
        Screen::Settings => settings_home(state, tr),
        Screen::Audio => audio(state, tr),
        Screen::RadioSet => radio_settings(state, tr),
        Screen::Network => network(state, tr),
        Screen::Aprs => aprs(state, tr),
        Screen::Notifications => notifications(state, tr),
        Screen::System => system(state, tr),
        Screen::Language => language(state, tr),
        Screen::DmrData => dmr_data(state, tr),
        Screen::Firmware => firmware(state, tr),
        Screen::About => about(state, tr),
        Screen::Car => car(state, tr),
        Screen::Map => aprs_map(state, tr),
        Screen::Monitor => monitor(state, tr),
        Screen::DmrSms => dmr_sms(state, tr),
    };
    html! {
        <div class={phone_class(state)}>
            <main>{page}</main>
            if state.top() != Screen::Car { {nav(state, tr)} }
            {dialog(state, tr)}
            {toast(state, tr)}
        </div>
    }
}

fn phone_class(state: &State) -> String {
    let dark = match state.store.settings.theme {
        Theme::Dark => true,
        Theme::Light => false,
        Theme::System => glue::prefers_dark(),
    };
    format!(
        "phone {} {} {}",
        if dark { "dark" } else { "light" },
        if state.store.settings.contrast == Contrast::Hard {
            "hard"
        } else {
            "soft"
        },
        if state.store.settings.onscreen_ptt {
            ""
        } else {
            "no-ptt"
        }
    )
}

fn nav(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let top = state.top();
    let item = |screen: Screen, label: &str, icon: Html| {
        let d = state.dispatcher();
        let active = match screen {
            Screen::Profiles => matches!(
                top,
                Screen::Profiles
                    | Screen::EditProfile
                    | Screen::PickServer(_)
                    | Screen::PickTalkgroup
            ),
            Screen::Settings => !matches!(
                top,
                Screen::Radio
                    | Screen::Profiles
                    | Screen::EditProfile
                    | Screen::PickServer(_)
                    | Screen::PickTalkgroup
            ),
            _ => top == Screen::Radio,
        };
        html! {
            <button class={if active { "active" } else { "" }} onclick={Callback::from(move |_| d.dispatch(Action::Tab(screen)))}>
                {icon}{label}
            </button>
        }
    };
    html! {
        <nav class="nav">
            {item(Screen::Radio, tr.radio, icon_radio())}
            {item(Screen::Profiles, tr.profiles, icon_people())}
            {item(Screen::Settings, tr.settings, icon_gear())}
        </nav>
    }
}

fn toast(state: &State, tr: &T) -> Html {
    let Some(note) = &state.notice else {
        return html! {};
    };
    html! { <div class="toast" role="status">{note_text(tr, state.store.settings.language(), note)}</div> }
}

fn note_text(tr: &T, lang: text::Lang, note: &Note) -> String {
    match note {
        Note::Busy => tr.channel_busy.into(),
        Note::NeedProfile => tr.need_profile.into(),
        Note::NeedTg => tr.need_tg.into(),
        Note::NeedEndpoint => tr.choose_endpoint.into(),
        Note::Saved => tr.saved.into(),
        Note::Deleted => tr.deleted.into(),
        Note::Copied => tr.copied.into(),
        Note::Hosts => tr.hosts_ok.into(),
        Note::Tgs => tr.tgs_ok.into(),
        Note::Ids(n) => format!("{} ({n})", tr.ids_ok),
        Note::IdsFail(err) => format!("{} {err}", tr.ids_bad),
        Note::NoUrl => tr.no_url.into(),
        Note::Imported => tr.import_ok.into(),
        Note::ImportFail => tr.import_bad.into(),
        Note::MicOk => tr.mic_ok.into(),
        Note::MicFail => tr.mic_bad.into(),
        Note::NeedHost => tr.need_host.into(),
        Note::Air(code) => match code.as_str() {
            "linking" => tr.linking.into(),
            "bridge" => tr.air_bridge.into(),
            "timeout" => tr.air_timeout.into(),
            "rejected" => tr.air_rejected.into(),
            "rejected_id" => tr.air_rejected_id.into(),
            "rejected_auth" => tr.air_rejected_auth.into(),
            "rejected_config" => tr.air_rejected_config.into(),
            "invalid_challenge" => tr.air_invalid_challenge.into(),
            "vocoder" => tr.air_vocoder.into(),
            "closed" => tr.air_closed.into(),
            "address" => tr.need_host.into(),
            "network" => tr.air_network.into(),
            "master" => tr.air_master.into(),
            "busy" => tr.air_busy.into(),
            other => other.to_string(),
        },
        Note::Tot => tr.tot_cut.into(),
        Note::EmptyDir => tr.empty_dir.into(),
        Note::ColKeep => tr.col_keep.into(),
        Note::NameNeeded => tr.name_needed.into(),
        Note::AprsNeed => tr.aprs_need.into(),
        Note::AprsOffline | Note::AprsDown => tr.aprs_offline.into(),
        Note::AprsSent => tr.aprs_sent.into(),
        Note::AprsInbox(from) => format!("APRS · {from}"),
        Note::QsoExportFailed(share) => {
            let book = text::logbook(lang);
            if *share {
                book.share_failed
            } else {
                book.copy_failed
            }
            .into()
        }
        Note::ScanNeed => tr.scan_need.into(),
        Note::ScanConnect => format!("{} · DMR", tr.connect),
        Note::ScanLive => tr.scan_live.into(),
        Note::BurstFail => tr.burst_fail.into(),
    }
}

fn radio(state: &UseReducerHandle<State>, tr: &T, log_node: NodeRef) -> Html {
    let d = state.dispatcher();
    let connected = state.store.connected;
    let muted = state.store.settings.speaker_muted;
    let hold = state.store.settings.ptt_mode == PttMode::Hold;
    let tx = state.air.tx_started;
    let busy = state.air.rx.is_some() && state.store.settings.busy_lock;
    let ptt_class = if tx.is_some() {
        "ptt tx"
    } else if !connected {
        "ptt off"
    } else if busy {
        "ptt busy"
    } else {
        "ptt"
    };
    let caption = if tx.is_some() {
        if hold {
            tr.release_to_stop
        } else {
            tr.tap_to_stop
        }
    } else if !connected {
        tr.connect_first
    } else if busy {
        tr.channel_busy
    } else if hold {
        tr.hold_to_talk
    } else {
        tr.tap_to_talk
    };
    let down = {
        let d = d.clone();
        Callback::from(move |e: PointerEvent| {
            e.prevent_default();
            d.dispatch(Action::PttDown);
        })
    };
    let up = {
        let d = d.clone();
        Callback::from(move |e: PointerEvent| {
            e.prevent_default();
            d.dispatch(Action::PttUp);
        })
    };
    let mute = {
        let d = d.clone();
        Callback::from(move |_| d.dispatch(Action::Toggle(Toggle::Mute)))
    };
    let power = {
        let d = d.clone();
        Callback::from(move |_| d.dispatch(Action::Power))
    };
    html! {
        <div class="radio-home">
            <header class="top radio-top">
                <div class="radio-brand"><h1>{tr.app}</h1>
                    <span class={if connected { "radio-state online" } else { "radio-state" }} role="status">
                        {if state.air.opening { tr.linking } else if connected { connection_label(state.active_proto()) } else { tr.not_connected }}
                    </span>
                </div>
                <span class="spacer"></span>
                <button class={if connected { "power on" } else { "power" }} onclick={power} aria-label={if connected { tr.disconnect } else { tr.profiles }}>
                    {icon_power()}
                </button>
            </header>
            <section class="radio-console" aria-label={tr.radio}>
                {banner(state, tr, muted, mute)}
                if let Some(profile) = state.active().filter(|_| !connected && !state.air.opening) {
                    <button class="wide primary radio-connect" onclick={start_link(state, profile.id)}>{tr.connect}</button>
                } else if !state.air.opening && state.store.profiles.is_empty() {
                    <button class="wide primary radio-connect" onclick={fire(state, Action::OpenEdit(None))}>{tr.add_profile}</button>
                }
            if state.active_proto().is_dmr() {
                {target_row(state, tr)}
            } else if let Some(profile) = state.active() {
                if let Some(target) = state.endpoint_target(profile) {
                    <div class="target-row">
                        <button class="chip" disabled={state.air.opening || tx.is_some()}
                            onclick={fire(state, Action::OpenEndpoint(profile.id))}>
                            <span class="grow"><small>{tr.target_h}</small><strong>{target.label}</strong></span>
                            <span class="chev">{"›"}</span>
                        </button>
                    </div>
                }
            }
            <div class={if tx.is_some() { "meter tx" } else { "meter" }}>
                {for (0..24).map(|i| html! { <span key={i} class={if i < state.air.meter as usize { "on" } else { "" }}></span> })}
            </div>
            if state.store.settings.onscreen_ptt {
                <button class={ptt_class} onpointerdown={down} onpointerup={up.clone()} onpointercancel={up.clone()} onpointerleave={up}>
                    {icon_mic()}
                    <b>{"PTT"}</b>
                    <span>{caption}</span>
                </button>
            }
            </section>
            <div class="radio-tools">
            if state.sms_available() {
                <button class="wide" disabled={tx.is_some()} onclick={fire(state, Action::Goto(Screen::DmrSms))}>{"DMR SMS · ETSI"}</button>
            }
            <div class="row">
                if state.active_proto().is_dmr() {
                <button class={if state.air.scanning { "wide primary" } else { "wide" }} onclick={fire(state, if state.air.scanning { Action::StopScan } else { Action::StartScan })}>
                    {if state.air.scanning { tr.stop_scan } else { tr.scan }}
                </button>
                <button class="wide" disabled={tx.is_some()} onclick={fire(state, Action::Goto(Screen::Monitor))}>{"Hoseline"}</button>
                }
                <button class="wide" onclick={fire(state, Action::Goto(Screen::Car))}>{tr.car_mode}</button>
            </div>
            if let Some(tg) = state.air.scan_tg {
                <p class="scan-status" role="status">
                    {format!("{} · TG {tg}", if state.air.rx.is_some() { tr.receiving } else { tr.scan })}
                </p>
            }
            if state.air.live && state.active_proto() == Proto::Iax2 {
                <details class="card">
                    <summary>{"DTMF"}</summary>
                    <div class="dtmf-grid" dir="ltr">
                        {for "123A456B789C*0#D".chars().map(|digit| html! {
                            <button type="button" class="wide" onclick={Callback::from(move |_| {
                                glue::air_control(serde_json::json!({"op":"dtmf","digits":digit}));
                            })}>{digit}</button>
                        })}
                    </div>
                </details>
            }
            </div>
            <div class="connection-chips log-switch">
                <button class="connection-chip" aria-pressed={(!state.show_logbook).to_string()}
                    onclick={fire(state, Action::ShowLogbook(false))}>{tr.activity}</button>
                <button class="connection-chip" aria-pressed={state.show_logbook.to_string()}
                    onclick={fire(state, Action::ShowLogbook(true))}>{"Logbook"}</button>
            </div>
            if state.show_logbook {
                {logbook(state, tr)}
            } else {
                <div class="section-label">
                    <span class="tools">
                        <button class="mini" aria-label={tr.columns} onclick={fire(state, Action::OpenDialog(Dialog::Columns))}>{icon_cols()}</button>
                        <button class="mini" aria-label={tr.clear} onclick={fire(state, Action::ClearLog)}>{icon_trash()}</button>
                    </span>
                </div>
                <div class="card log" ref={log_node}>
                    {log_table(state, tr)}
                </div>
            }
        </div>
    }
}

fn logbook(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let book = text::logbook(state.store.settings.language());
    let can_share = glue::can_share_qso();
    html! {
        <section class="card logbook" aria-label="Logbook">
            if let Some(qso) = &state.active_qso {
                <div class="qso-current" role="status">{qso_details(qso, book)}</div>
                <button class="wide primary" onclick={fire(state, Action::FinishQso)}>{book.finish}</button>
            } else if state.qso_armed {
                <p class="help" role="status">{if state.air.live { book.waiting } else { tr.connect }}</p>
                <button class="wide" onclick={fire(state, Action::FinishQso)}>{tr.cancel}</button>
            } else {
                <button class="wide primary" onclick={fire(state, Action::ArmQso)}>{book.start}</button>
            }
            if state.store.logbook.is_empty() && state.active_qso.is_none() {
                <p class="help">{book.empty}</p>
            }
            if !state.store.logbook.is_empty() {
                <ul class="qso-list">
                    {for state.store.logbook.iter().rev().map(|qso| {
                        let text = qso_export_text(qso, book);
                        html! {
                            <li>
                                {qso_details(qso, book)}
                                <div class="row qso-actions">
                                    if can_share {
                                        <button class="wide" onclick={qso_export(state, text.clone(), true)}>{book.share}</button>
                                    }
                                    <button class="wide" onclick={qso_export(state, text, false)}>{tr.copy}</button>
                                </div>
                            </li>
                        }
                    })}
                </ul>
            }
        </section>
    }
}

fn qso_details(qso: &Qso, book: &text::LogbookText) -> Html {
    html! {
        <>
            <strong>{fmt_utc(qso.started_ms)}</strong>
            <div>{qso_route(qso)}</div>
            <div>{qso_contacts(qso, book)}</div>
        </>
    }
}

fn qso_route(qso: &Qso) -> String {
    [
        qso.station.as_str(),
        connection_label(qso.proto),
        &qso.target,
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

fn qso_contacts(qso: &Qso, book: &text::LogbookText) -> String {
    if qso.contacts.is_empty() {
        book.no_contacts.into()
    } else {
        qso.contacts
            .iter()
            .map(|contact| contact.callsign.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn qso_export_text(qso: &Qso, book: &text::LogbookText) -> String {
    format!(
        "QSO · {}\n{}\n{}",
        fmt_utc(qso.started_ms),
        qso_route(qso),
        qso_contacts(qso, book)
    )
}

fn qso_export(state: &UseReducerHandle<State>, text: String, share: bool) -> Callback<MouseEvent> {
    let dispatch = state.dispatcher();
    Callback::from(move |_| {
        let promise = glue::export_qso(&text, share);
        let dispatch = dispatch.clone();
        spawn_local(async move {
            let result = wasm_bindgen_futures::JsFuture::from(promise)
                .await
                .ok()
                .and_then(|value| value.as_string());
            match result.as_deref() {
                Some("ok") if !share => dispatch.dispatch(Action::Notice(Note::Copied)),
                Some("ok" | "cancelled") => {}
                _ => dispatch.dispatch(Action::Notice(Note::QsoExportFailed(share))),
            }
        });
    })
}

fn banner(
    state: &UseReducerHandle<State>,
    tr: &T,
    muted: bool,
    mute: Callback<MouseEvent>,
) -> Html {
    let now = if state.air.now_ms > 0.0 {
        state.air.now_ms
    } else {
        now_ms()
    };
    let profile = state.active().map(|profile| profile.name.as_str());
    let target = state.store.target.as_ref().map_or_else(
        || "—".into(),
        |target| {
            if state.active_proto().named_target() {
                target.label.clone()
            } else if state.air.live {
                let kind = if target.kind == TargetKind::Private {
                    "PC"
                } else {
                    "TG"
                };
                format!("{kind} {}", target.number)
            } else {
                target.number.to_string()
            }
        },
    );
    let (live, kicker, who, dur) = if let Some(started) = state.air.tx_started {
        let me = state.active();
        (
            true,
            tr.transmitting.to_string(),
            me.map(|p| station_name(&p.callsign, &p.name, &state.country(p.dmr_id)))
                .unwrap_or_else(|| html! { {tr.transmitting} }),
            fmt_dur(((now - started) / 1000.0).max(0.0) as u32),
        )
    } else if let Some(rx) = &state.air.rx {
        (
            true,
            if rx.exercise {
                format!("{} · {}", tr.receiving, tr.exercise)
            } else {
                tr.receiving.into()
            },
            station_name(&rx.callsign, &rx.name, &rx.country),
            fmt_dur(((now - rx.started_ms) / 1000.0).max(0.0) as u32),
        )
    } else if let Some(last) = &state.air.last {
        (
            false,
            if last.exercise {
                format!(
                    "{} · {} · {}",
                    tr.last_heard,
                    tr.exercise,
                    fmt_clock(last.started_ms)
                )
            } else {
                format!("{} · {}", tr.last_heard, fmt_clock(last.started_ms))
            },
            station_name(&last.callsign, &last.name, &last.country),
            fmt_dur(state.air.last_dur),
        )
    } else if state.store.connected {
        (
            false,
            tr.idle.to_string(),
            html! { {tr.none_yet} },
            "0:00".into(),
        )
    } else {
        (
            false,
            tr.not_connected.to_string(),
            html! { {profile.unwrap_or(tr.create_prompt)} },
            String::new(),
        )
    };
    html! {
        <section class={if live { "card rx live" } else { "card rx" }}>
            <div>
                <div class="hint">{kicker}</div>
                <div class="who">{who}</div>
                if state.air.live {
                    <div class="help">{format!("{target} · {}", profile.unwrap_or_default())}</div>
                }
            </div>
            <div>
                <button class="speaker" onclick={mute} aria-label={if muted { tr.unmute } else { tr.mute }}>
                    {if muted { icon_speaker_off() } else { icon_speaker() }}
                </button>
                <div class="dur">{dur}</div>
            </div>
        </section>
    }
}

fn station_name(callsign: &str, name: &str, country: &str) -> Html {
    let (flag, country) = crate::country::split_flag(country);
    html! {
        <>
            <span class="station-call">
                <bdi>{callsign}</bdi>
                if let Some(flag) = flag {
                    <img class="station-flag" src={flag} alt="" width="20" height="14" loading="lazy" referrerpolicy="no-referrer" />
                }
            </span>
            if !name.is_empty() && name != callsign { {" · "}{name} }
            if !country.is_empty() { {" · "}{country} }
        </>
    }
}

fn car(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let tx = state.air.tx_started.is_some();
    let muted = state.store.settings.speaker_muted;
    html! {
        <section class={if state.car_dim { "car-mode dim" } else { "car-mode" }}>
            <header class="top"><h1>{tr.car_mode}</h1></header>
            {banner(state, tr, muted, fire(state, Action::Toggle(Toggle::Mute)))}
            <button class={if tx { "ptt tx" } else { "ptt" }} disabled={!state.air.live} onclick={fire(state, Action::CarPtt)}>
                {icon_mic()}<b>{"PTT"}</b><span>{if tx { tr.tap_to_stop } else { tr.tap_to_talk }}</span>
            </button>
            <button class="wide" aria-pressed={state.car_dim.to_string()} onclick={fire(state, Action::SetCarDim(!state.car_dim))}>{tr.car_dim}</button>
            <button class="wide" onclick={fire(state, Action::LeaveCar)}>{tr.car_exit}</button>
        </section>
    }
}

fn aprs_map(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let locator = &state.store.settings.aprs_locator;
    let center = crate::geo::locator_center(locator).or_else(|| {
        state
            .qso_stations
            .first()
            .map(|station| (station.lat, station.lon))
    });
    let stations = std::rc::Rc::new(
        state
            .aprs_stations
            .iter()
            .chain(state.qso_stations.iter())
            .cloned()
            .collect(),
    );
    html! {
        <>
            {back_title(state, &format!("{} / QSO", tr.aprs_map))}
            {toggle_row(state, tr.qso_share, tr.qso_share_help, state.store.settings.qso_share, Toggle::QsoShare, "orange")}
            if let Some((lat, lon)) = center {
                <crate::aprs_map::Map {lat} {lon} {stations}
                    title={tr.aprs_map} open={tr.aprs_map_open} empty={tr.empty_log} />
            } else {
                <p>{tr.aprs_locator_invalid}</p>
            }
        </>
    }
}

fn monitor(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let groups = state
        .store
        .favourites
        .iter()
        .filter_map(|id| state.tg(*id))
        .filter(|tg| tg.net == Net::Brandmeister)
        .map(|tg| tg.number);
    let src = hoseline_url(groups);
    html! {
        <>
            {back_title(state, "BrandMeister Hoseline")}
            <HoselinePlayers {src} add={tr.add} close={tr.close} talkgroup={tr.talkgroup} />
        </>
    }
}

#[derive(Properties, PartialEq)]
struct HoselineProps {
    src: String,
    add: &'static str,
    close: &'static str,
    talkgroup: &'static str,
}

#[function_component(HoselinePlayers)]
fn hoseline_players(props: &HoselineProps) -> Html {
    let groups = use_state(Vec::<u32>::new);
    let input = use_node_ref();
    let add = {
        let groups = groups.clone();
        let input = input.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let Some(input) = input.cast::<HtmlInputElement>() else {
                return;
            };
            let Ok(group) = input.value().parse::<u32>() else {
                return;
            };
            if (91..=0xff_ffff).contains(&group) && groups.len() < 4 && !groups.contains(&group) {
                let mut updated = (*groups).clone();
                updated.push(group);
                groups.set(updated);
                input.set_value("");
            }
        })
    };
    html! {
        <>
            <form class="row hoseline-add" onsubmit={add}>
                <input ref={input} type="number" min="91" max="16777215" required=true
                    aria-label={props.talkgroup} placeholder={props.talkgroup} />
                <button type="submit" disabled={groups.len() >= 4}>{props.add}</button>
            </form>
            <iframe class="hoseline-player" title="BrandMeister Hoseline"
                src={props.src.clone()} allow="autoplay" />
            <a href={props.src.clone()} target="_blank" rel="noopener noreferrer">{"↗ BrandMeister Hoseline"}</a>
            {for groups.iter().copied().map(|group| {
                let remove = {
                    let groups = groups.clone();
                    Callback::from(move |_| {
                        groups.set(groups.iter().copied().filter(|&selected| selected != group).collect());
                    })
                };
                let title = format!("Hoseline · TG {group}");
                html! {
                    <section class="card" key={group}>
                        <div class="row"><b>{&title}</b><span class="spacer"></span>
                            <button type="button" class="mini" aria-label={format!("{} TG {group}", props.close)}
                                onclick={remove}>{"×"}</button>
                        </div>
                        <iframe class="hoseline-player" {title}
                            src={hoseline_url(std::iter::once(group))} allow="autoplay" />
                    </section>
                }
            })}
        </>
    }
}

fn dmr_sms(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let on_to = {
        let dispatch = state.dispatcher();
        Callback::from(move |event: InputEvent| {
            let input: HtmlInputElement = event.target_unchecked_into();
            dispatch.dispatch(Action::SetSmsTo(input.value()));
        })
    };
    let on_text = {
        let dispatch = state.dispatcher();
        Callback::from(move |event: InputEvent| {
            let input: HtmlInputElement = event.target_unchecked_into();
            dispatch.dispatch(Action::SetSmsText(input.value()));
        })
    };
    let ready = state.sms_available()
        && !state.sms_pending
        && !state.sms_text.trim().is_empty()
        && state
            .sms_to
            .parse::<u32>()
            .is_ok_and(|id| (1..=0xff_ffff).contains(&id));
    html! {
        <>
            {back_title(state, "DMR SMS · ETSI")}
            <div class="field">
                <label for="sms-to">{tr.dmr_id}</label>
                <input id="sms-to" inputmode="numeric" value={state.sms_to.clone()}
                    disabled={state.sms_pending} oninput={on_to} dir="ltr" />
            </div>
            <div class="field">
                <label for="sms-text">{tr.message}</label>
                <input id="sms-text" value={state.sms_text.clone()} disabled={state.sms_pending}
                    maxlength="747" oninput={on_text} dir="auto" />
            </div>
            <button class="wide primary" disabled={!ready} onclick={fire(state, Action::SendSms)}>{tr.aprs_send}</button>
            <p role="status">{
                if state.sms_pending { "TX …" } else { match state.sms_result {
                    Some(true) => "TX ✓", Some(false) => "TX ×", None => "",
                } }
            }</p>
            <section class="card">
                if state.sms_log.is_empty() { <p class="hint">{tr.empty_log}</p> }
                {for state.sms_log.iter().rev().map(|sms| html! {
                    <p><bdi>{format!("{} · {}", if sms.outgoing { "TX" } else { "RX" }, sms.peer)}</bdi>{" · "}<bdi>{&sms.text}</bdi></p>
                })}
            </section>
        </>
    }
}

fn hoseline_url(groups: impl Iterator<Item = u32>) -> String {
    let mut selected = Vec::new();
    for group in groups.filter(|group| (91..=0xff_ffff).contains(group)) {
        if !selected.contains(&group) {
            selected.push(group);
            if selected.len() == 5 {
                break;
            }
        }
    }
    if selected.is_empty() {
        selected.push(91);
    }
    let list = selected
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    format!("https://hose.brandmeister.network/?subscribe={list}")
}

#[cfg(test)]
mod monitor_tests {
    use super::hoseline_url;

    #[test]
    fn uses_five_unique_subscribable_brandmeister_groups() {
        assert!(
            hoseline_url([1, 91, 91, 92, 93, 94, 95, 96].into_iter()).ends_with("91,92,93,94,95")
        );
        assert!(hoseline_url([1, 90].into_iter()).ends_with("=91"));
    }
}

fn log_table(state: &State, tr: &T) -> Html {
    let cols = &state.store.columns;
    let template = column_template(cols);
    if state.store.log.is_empty() {
        return html! { <div class="empty">{tr.empty_log}</div> };
    }
    html! {
        <>
            <div class="log-head" style={format!("grid-template-columns:{template}")}>
                if cols.time { <span>{tr.time_h}</span> }
                if cols.callsign { <span>{tr.callsign_h}</span> }
                if cols.target { <span>{tr.target_h}</span> }
                if cols.dur { <span>{tr.dur_h}</span> }
            </div>
            {for state.store.log.iter().enumerate().map(|(i, row)| html! {
                <div key={i} class="log-row" style={format!("grid-template-columns:{template}")}>
                    if cols.time { <span>{fmt_clock(row.at_ms)}</span> }
                    if cols.callsign { <b class={if row.mine { "mine" } else { "other" }}>{station_name(&row.callsign, &row.name, &row.country)}</b> }
                    if cols.target { <span>{format!("▣ {}", row.target)}</span> }
                    if cols.dur { <span class="dur">{fmt_dur(row.dur_secs)}</span> }
                </div>
            })}
        </>
    }
}

fn column_template(cols: &Columns) -> String {
    let mut parts = Vec::new();
    if cols.time {
        parts.push("78px");
    }
    if cols.callsign {
        parts.push("1fr");
    }
    if cols.target {
        parts.push("72px");
    }
    if cols.dur {
        parts.push("48px");
    }
    parts.join(" ")
}

fn target_row(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let kind = state
        .store
        .target
        .as_ref()
        .map(|t| t.kind)
        .unwrap_or(TargetKind::Group);
    let label = match &state.store.target {
        Some(target) if target.kind == TargetKind::Group => state
            .tg(target.id)
            .map(|tg| tg_title(tr, tg))
            .unwrap_or_else(|| target.label.clone()),
        Some(target) => target.label.clone(),
        None => tr.select_tg.to_string(),
    };
    let title = if kind == TargetKind::Private {
        tr.private_call
    } else {
        tr.group_call
    };
    html! {
        <div class="target-row">
            <button class="round" onclick={fire(state, Action::OpenDialog(Dialog::Target))} aria-label={tr.private_call}>{icon_people()}</button>
            <button class="chip" onclick={fire(state, Action::OpenDialog(Dialog::Target))}>
                <span class="grow">
                    <small>{title}</small>
                    <strong>{label}</strong>
                </span>
                <span class="chev">{"›"}</span>
            </button>
        </div>
    }
}

fn profiles(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let now = if state.air.now_ms > 0.0 {
        state.air.now_ms
    } else {
        now_ms()
    };
    html! {
        <>
            <header class="top"><h1>{tr.profiles}</h1></header>
            <button class="add" onclick={fire(state, Action::OpenEdit(None))}>{format!("+ {}", tr.add_profile)}</button>
            if state.store.profiles.is_empty() {
                <p class="hint">{tr.empty_profiles}</p>
            }
            {for state.store.profiles.iter().map(|profile| {
                let id = profile.id;
                let active = state.store.active_profile == Some(id) && state.store.connected;
                let server = state.server(profile.server_id);
                let tg = profile.talkgroup_id.and_then(|tg| state.tg(tg)).map(|tg| tg.number.to_string()).unwrap_or_else(|| "—".into());
                let d_conn = state.dispatcher();
                let d_edit = state.dispatcher();
                let d_del = state.dispatcher();
                html! {
                    <article class="card profile" key={id}>
                        <div class="row">
                            <span class="mark blue">{icon_bolt()}</span>
                            <b>{&profile.name}</b>
                            if active { <span class="badge">{tr.active}</span> }
                            if active {
                                if let Some(start) = state.store.connected_at {
                                    <span class="hint">{fmt_uptime(start, now)}</span>
                                }
                            }
                            <span class="spacer"></span>
                            <button class="mini" aria-label={tr.edit} onclick={Callback::from(move |_| d_edit.dispatch(Action::OpenEdit(Some(id))))}>{"✎"}</button>
                        </div>
                        <div class="meta">
                            <span>{match server.map(|s| s.proto) {
                                Some(proto) if proto.has_module() => format!("▣ {}", profile.m17_module),
                                Some(Proto::P25 | Proto::Nxdn) => state.endpoint_target(profile).map(|target| target.label).unwrap_or_default(),
                                Some(proto) if proto.has_node() => format!("▣ {}", profile.dmr_id),
                                Some(proto) if proto.is_fusion() => String::new(),
                                _ => format!("▣ {tg}"),
                            }}</span>
                            <span>{server.map(|s| server_name(tr, s)).unwrap_or_default()}</span>
                        </div>
                        if let Some(server) = server {
                            <span class={net_class(server.net)}>{net_label(server.net)}</span>
                            if !server.proto.is_dmr() && (!state.air.live || active) && !state.air.opening {
                                <button class="wide" disabled={state.air.tx_started.is_some()}
                                    onclick={fire(state, Action::OpenEndpoint(id))}>{tr.target_h}</button>
                            }
                        }
                        <div style="height:10px"></div>
                        if active {
                            <button class="wide disconnect" onclick={Callback::from(move |_| d_conn.dispatch(Action::Disconnect))}>{tr.disconnect}</button>
                        } else if state.air.opening && state.air.attempt == Some(id) {
                            <button class="wide" disabled=true>{tr.linking}</button>
                        } else {
                            <button class="wide connect" disabled={state.air.live || state.air.opening} onclick={start_link(state, id)}>{format!("⚡ {}", tr.connect)}</button>
                        }
                        <div style="height:8px"></div>
                        <button class="wide" onclick={Callback::from(move |_| d_del.dispatch(Action::AskDelete(id)))}>{tr.delete_b}</button>
                    </article>
                }
            })}
        </>
    }
}

fn edit_profile(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let Some(draft) = state.draft.as_ref() else {
        return html! { <p>{tr.empty_profiles}</p> };
    };
    let server = state.server(draft.server_id);
    let proto = server.map_or(Proto::Odtp, |server| server.proto);
    let step = state.profile_step;
    let next = match step {
        ProfileStep::Connection => Action::ProfileStep(ProfileStep::Station),
        ProfileStep::Station => Action::ProfileStep(ProfileStep::Target),
        ProfileStep::Target => Action::SaveDraft,
    };
    let valid = server.is_some() && (step == ProfileStep::Connection || draft.acceptable(proto));
    let group = draft.talkgroup_id.and_then(|id| state.tg(id));
    let select_server = fire(state, Action::Goto(Screen::PickServer(Some(proto))));
    let target = match proto {
        Proto::P25 | Proto::Nxdn => server
            .map(|server| format!("TG {}", server.target.parse::<u32>().unwrap_or(P25_HRV_TG))),
        _ if proto.has_node() && !matches!(draft.dmr_id.as_str(), "" | "0") => {
            Some(draft.dmr_id.clone())
        }
        _ if proto.has_module() => {
            server.map(|server| format!("{} · {}", server_name(tr, server), draft.m17_module))
        }
        _ if proto.is_fusion() => server.map(|server| server_name(tr, server)),
        _ => None,
    };
    html! {
        <div class="profile-flow">
            {back_title(state, if draft.id.is_some() { tr.edit_profile } else { tr.add_profile })}
            <ol class="profile-steps">
                {for [(ProfileStep::Connection, tr.connection), (ProfileStep::Station, tr.callsign), (ProfileStep::Target, tr.target_h)]
                    .into_iter().enumerate().map(|(index, (item, label))| html! {
                        <li aria-current={if step == item { "step" } else { "false" }}>
                            <span aria-hidden="true">{index + 1}</span><b>{label}</b>
                        </li>
                    })}
            </ol>
            <section class="profile-panel">
                {match step {
                    ProfileStep::Connection => html! {
                        <>
                            <h2>{tr.connection}</h2>
                            <button type="button" class="list-btn setting profile-server" onclick={select_server.clone()}>
                                <span class="mark blue">{icon_globe()}</span>
                                <span class="copy">
                                    <small>{connection_label(proto)}</small>
                                    <b>{server.map(|server| server_name(tr, server)).unwrap_or_else(|| tr.server.into())}</b>
                                    if server.is_some_and(|server| server.id == RECOMMENDED_MASTER_ID) {
                                        <small class="hint">{tr.recommended}</small>
                                    }
                                </span>
                                <span class="chev">{"›"}</span>
                            </button>
                            if let Some(server) = server.filter(|server| !server.is_preset()) {
                                {text_field(state, tr.address, &server.address, false, Field::Address(server.id))}
                            }
                            if proto == Proto::Iax2 {
                                {text_field(state, tr.address, &draft.iax_address, false, Field::IaxAddress)}
                            }
                        </>
                    },
                    ProfileStep::Station => html! {
                        <>
                            <h2>{tr.callsign}</h2>
                            {text_field(state, tr.callsign, &draft.callsign, false, Field::Call)}
                            if matches!(proto, Proto::Homebrew | Proto::Odtp | Proto::P25 | Proto::Nxdn) {
                                {text_field(state, match proto { Proto::Nxdn => "NXDN ID", Proto::P25 => "P25 ID", _ => tr.dmr_id }, &draft.dmr_id, false, Field::Id)}
                            }
                            if proto.is_dmr() || proto.has_node() {
                                <div class="field">
                                    <label for="profile-password">{if proto == Proto::Iax2 { "IAX2 · Token" } else { tr.password }}</label>
                                    <div class="row">
                                        <input id="profile-password" type={if draft.show_password { "text" } else { "password" }}
                                            autocomplete="off" value={draft.password.clone()} oninput={draft_input(state, Field::Pass)} />
                                        <button type="button" class="eye" onclick={fire(state, Action::TogglePass)}>
                                            {if draft.show_password { tr.hide_pw } else { tr.show_pw }}
                                        </button>
                                    </div>
                                </div>
                            }
                            {text_field(state, tr.profile_name, &draft.name, false, Field::Name)}
                            if matches!(proto, Proto::Homebrew | Proto::Nxdn) {
                                <details class="profile-advanced">
                                    <summary>{tr.advanced}</summary>
                                    if proto == Proto::Homebrew {
                                        {text_field(state, tr.essid, &draft.essid, false, Field::Essid)}
                                        <p class="help">{tr.essid_help}</p>
                                    } else {
                                        {profile_select(state, "RAN", (0..=63).map(|value| (value.to_string(), value == draft.nxdn_ran)), |value| value.parse().ok().map(Action::DraftNxdnRan))}
                                    }
                                </details>
                            }
                            if !valid && !draft.callsign.is_empty() && proto.is_dmr() {
                                <p class="help">{tr.name_needed}</p>
                            }
                        </>
                    },
                    ProfileStep::Target => html! {
                        <>
                            <h2>{tr.target_h}</h2>
                            if proto.is_dmr() {
                                <button type="button" class="list-btn setting profile-server" onclick={fire(state, Action::OpenTgPicker(false))}>
                                    <span class="mark green">{icon_people()}</span>
                                    <span class="copy"><small>{tr.talkgroup}</small><b>{group.map_or_else(|| tr.select_tg.into(), |tg| tg_title(tr, tg))}</b></span>
                                    <span class="chev">{"›"}</span>
                                </button>
                            } else if proto.has_node() {
                                {text_field(state, if proto == Proto::Iax2 { "AllStar Node" } else { "EchoLink Node" }, &draft.dmr_id, false, Field::Id)}
                                {node_directory(tr, proto)}
                            } else {
                                <button type="button" class="list-btn setting profile-server" onclick={select_server}>
                                    <span class="mark blue">{icon_globe()}</span>
                                    <span class="copy"><small>{connection_label(proto)}</small><b>{target.unwrap_or_default()}</b></span>
                                    <span class="chev">{"›"}</span>
                                </button>
                                if proto.has_module() {
                                    {profile_select(state, tr.reflector_module, ('A'..='Z').map(|value| (value.to_string(), value == draft.m17_module)), |value| value.chars().next().map(Action::DraftM17Module))}
                                }
                            }
                        </>
                    },
                }}
            </section>
            <div class="profile-actions">
                <button type="button" class="wide primary" disabled={!valid} onclick={fire(state, next)}>
                    {if step == ProfileStep::Target { tr.save } else { tr.continue_b }}
                </button>
            </div>
        </div>
    }
}

fn profile_select(
    state: &UseReducerHandle<State>,
    label: &str,
    values: impl Iterator<Item = (String, bool)>,
    action: fn(String) -> Option<Action>,
) -> Html {
    let dispatch = state.dispatcher();
    let change = Callback::from(move |event: Event| {
        let select: HtmlSelectElement = event.target_unchecked_into();
        if let Some(action) = action(select.value()) {
            dispatch.dispatch(action);
        }
    });
    html! {
        <label class="profile-select">
            <span>{label}</span>
            <select onchange={change} dir="ltr">
                {for values.map(|(value, selected)| html! {
                    <option value={value.clone()} {selected}>{value}</option>
                })}
            </select>
        </label>
    }
}

#[derive(Clone)]
enum Field {
    Name,
    Call,
    Id,
    Essid,
    Pass,
    Address(u32),
    IaxAddress,
    Url,
    Status,
    AprsLocator,
    AprsPass,
    AprsTo,
    AprsText,
    Query,
    Dial,
    ContactCall,
    ContactName,
    ContactId,
}

fn text_field(
    state: &UseReducerHandle<State>,
    label: &str,
    value: &str,
    search: bool,
    field: Field,
) -> Html {
    html! {
        <div class={if search { "field search" } else { "field" }}>
            if !search { <label>{label}</label> }
            <input
                type={if matches!(field, Field::AprsPass) { "password" } else { "text" }}
                placeholder={label.to_string()}
                aria-label={label.to_string()}
                inputmode={if matches!(field, Field::Id | Field::Essid | Field::Dial | Field::ContactId) { "numeric" } else { "text" }}
                value={value.to_string()}
                autocomplete="off"
                oninput={draft_input(state, field)}
            />
        </div>
    }
}

fn draft_input(state: &UseReducerHandle<State>, field: Field) -> Callback<InputEvent> {
    let d = state.dispatcher();
    Callback::from(move |event: InputEvent| {
        let input: HtmlInputElement = event.target_unchecked_into();
        let value = input.value();
        let action = match field.clone() {
            Field::Name => Action::DraftName(value),
            Field::Call => Action::DraftCall(value),
            Field::Id => Action::DraftId(value),
            Field::Essid => Action::DraftEssid(value),
            Field::Pass => Action::DraftPass(value),
            Field::Address(id) => Action::EditServerAddress(id, value),
            Field::IaxAddress => Action::DraftIaxAddress(value),
            Field::Url => Action::SetUrl(value),
            Field::Status => Action::SetAprsStatus(value),
            Field::AprsLocator => Action::SetAprsLocator(value),
            Field::AprsPass => Action::SetAprsPass(value),
            Field::AprsTo => Action::SetAprsTo(value),
            Field::AprsText => Action::SetAprsText(value),
            Field::Query => Action::SetQuery(value),
            Field::Dial => Action::SetDial(value),
            Field::ContactCall => Action::ContactCall(value),
            Field::ContactName => Action::ContactName(value),
            Field::ContactId => Action::ContactId(value),
        };
        d.dispatch(action);
    })
}

const CONNECTION_TYPES: [(Proto, &str); 14] = [
    (Proto::Odtp, "DMR · Open DMR Terminal"),
    (Proto::Homebrew, "DMR · Homebrew"),
    (Proto::Ysf, "Fusion · YSF DN"),
    (Proto::YsfVw, "Fusion · YSF VW"),
    (Proto::Fcs, "Fusion · FCS DN"),
    (Proto::FcsVw, "Fusion · FCS VW"),
    (Proto::Ref, "D-STAR · REF"),
    (Proto::Xrf, "D-STAR · XRF"),
    (Proto::Dcs, "D-STAR · DCS"),
    (Proto::M17, "M17"),
    (Proto::Nxdn, "NXDN"),
    (Proto::P25, "P25"),
    (Proto::Echolink, "EchoLink"),
    (Proto::Iax2, "AllStar · IAX2"),
];

fn connection_label(proto: Proto) -> &'static str {
    CONNECTION_TYPES
        .iter()
        .find(|(kind, _)| *kind == proto)
        .map_or("", |(_, label)| *label)
}

fn server_matches(tr: &T, server: &Server, query: &str) -> bool {
    query.is_empty()
        || server_name(tr, server).to_lowercase().contains(query)
        || server.address.to_lowercase().contains(query)
        || net_label(server.net).to_lowercase().contains(query)
}

fn pick_server(state: &UseReducerHandle<State>, tr: &T, selected: Option<Proto>) -> Html {
    let current = state.draft.as_ref().map(|d| d.server_id);
    let query = state.query.trim().to_lowercase();
    let mut servers: Vec<_> = state
        .servers()
        .filter(|server| Some(server.proto) == selected)
        .filter(|server| server_matches(tr, server, &query))
        .collect();
    servers.sort_by_key(|server| {
        (
            server.id != RECOMMENDED_MASTER_ID,
            current != Some(server.id),
            !state.store.starred_servers.contains(&server.id),
            server.id >= 1 << 31,
        )
    });
    html! {
            <>
                {back_title(state, tr.server)}
                <div class="field">
                    <div class="kicker" id="connection-label">{tr.connection}</div>
                    <div id="connection-types" class="connection-chips" role="group" aria-labelledby="connection-label">
                        {for CONNECTION_TYPES.into_iter().map(|(proto, label)| html! {
                            <button type="button" class="connection-chip" aria-pressed={(selected == Some(proto)).to_string()}
                                onclick={fire(state, Action::FilterServers(proto))}>{label}</button>
                        })}
                    </div>
                </div>
                {text_field(state, tr.search_ph, &state.query, true, Field::Query)}
                <div class="results">
                {for servers.iter().take(state.catalog_limit).map(|server| {
                    let id = server.id;
                    let starred = state.store.starred_servers.contains(&id);
                    html! {
                        <div class="row" key={id}>
                            <button class="srv-row grow" onclick={fire(state, Action::DraftServer(id))}>
                                <span class="grow">
                                    <b>{server_name(tr, server)}</b>
                                    <small class="hint">{&server.address}</small>
                                    if id == RECOMMENDED_MASTER_ID { <small class="hint">{tr.recommended}</small> }
                                </span>
                                <span class={net_class(server.net)}>{net_label(server.net)}</span>
                                if current == Some(id) { <span class="check">{"✓"}</span> }
                            </button>
                            <button class="mini" aria-label={tr.favourite_server} aria-pressed={starred.to_string()} onclick={fire(state, Action::ToggleServerStar(id))}>{if starred { "★" } else { "☆" }}</button>
                        </div>
                    }
                })}
                </div>
                {catalog_more(state, tr, servers.len())}
            </>
        }
}

fn catalog_more(state: &UseReducerHandle<State>, tr: &T, total: usize) -> Html {
    if total <= state.catalog_limit {
        return Html::default();
    }
    html! {
        <button type="button" class="wide catalog-more" onclick={fire(state, Action::MoreResults)}>
            {format!("{} · {} / {total}", tr.show_more, state.catalog_limit)}
        </button>
    }
}

fn pick_tg(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let q = state.query.to_lowercase();
    let rows: Vec<_> = state
        .talkgroups()
        .filter(|tg| {
            q.is_empty()
                || tg.number.to_string().contains(&q)
                || tg_title(tr, tg).to_lowercase().contains(&q)
        })
        .cloned()
        .collect();
    html! {
        <>
            {back_title(state, tr.talkgroup)}
            {text_field(state, tr.search_ph, &state.query, true, Field::Query)}
            <div class="field">
                <label>{tr.custom_tg}</label>
                <button class="wide" onclick={add_custom(state)}>{tr.add}</button>
                <p class="help">{tr.search_ph}{" · 91, 222, 9990"}</p>
            </div>
            if !state.store.favourites.is_empty() {
                <div class="kicker">{tr.favourites}</div>
                {tg_rows(state, tr, rows.iter().filter(|tg| state.store.favourites.contains(&tg.id)))}
            }
            <div class="kicker">{tr.all_list}</div>
            {tg_rows(state, tr, rows.iter().take(state.catalog_limit))}
            {catalog_more(state, tr, rows.len())}
        </>
    }
}

fn add_custom(state: &UseReducerHandle<State>) -> Callback<MouseEvent> {
    let number = state.query.trim().parse::<u32>().unwrap_or(0);
    let d = state.dispatcher();
    Callback::from(move |_| {
        if number > 0 {
            d.dispatch(Action::AddCustomTg(number));
        }
    })
}

fn tg_rows<'a>(
    state: &UseReducerHandle<State>,
    tr: &T,
    rows: impl Iterator<Item = &'a Talkgroup>,
) -> Html {
    let live = state.pick_live || matches!(state.dialog, Some(Dialog::Target));
    html! {
        <>
            {for rows.map(|tg| {
                let id = tg.id;
                let fav = state.store.favourites.contains(&id);
                let title = tg_title(tr, tg);
                let d = state.dispatcher();
                html! {
                    <div class="tg-row" key={id}>
                        <button class={if fav { "star on" } else { "star" }}
                            aria-label={format!("{} · {title}", tr.favourites)}
                            aria-pressed={fav.to_string()}
                            onclick={fire(state, Action::ToggleFav(id))}>
                            {if fav { "★" } else { "☆" }}
                        </button>
                        <button class="srv-row" onclick={Callback::from(move |_| {
                            if live {
                                d.dispatch(Action::SelectLiveTg(id));
                            } else {
                                d.dispatch(Action::DraftTg(Some(id)));
                            }
                        })}>
                            <span class="grow"><b>{title}</b></span>
                            <span class={net_class(tg.net)}>{net_label(tg.net)}</span>
                        </button>
                    </div>
                }
            })}
        </>
    }
}

fn settings_home(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let s = &state.store.settings;
    let rows = [
        (Screen::Audio, tr.audio, audio_sub(tr, s), "blue", "speaker"),
        (
            Screen::RadioSet,
            tr.radio_set,
            radio_sub(tr, s),
            "green",
            "radio",
        ),
        (
            Screen::Network,
            tr.network,
            (if s.auto_reconnect { tr.on } else { tr.off }).to_string(),
            "green",
            "globe",
        ),
        (Screen::Aprs, tr.aprs, aprs_sub(tr, s), "orange", "pin"),
        (
            Screen::Notifications,
            tr.notifications,
            (if s.incoming_alert || s.connection_alert {
                tr.alerts_on
            } else {
                tr.alerts_off
            })
            .to_string(),
            "pink",
            "bell",
        ),
        (
            Screen::System,
            tr.system,
            s.language().label().to_string(),
            "violet",
            "chip",
        ),
        (
            Screen::DmrData,
            tr.dmr_data,
            tr.backup.to_string(),
            "violet",
            "db",
        ),
        (
            Screen::Firmware,
            tr.firmware,
            fw_sub(tr, state.mic_ok).to_string(),
            "green",
            "fw",
        ),
        (
            Screen::About,
            tr.about,
            tr.about_title.to_string(),
            "blue",
            "info",
        ),
    ];
    let q = state.query.to_lowercase();
    let visible: Vec<_> = rows
        .iter()
        .filter(|row| {
            q.is_empty() || row.1.to_lowercase().contains(&q) || row.2.to_lowercase().contains(&q)
        })
        .collect();
    html! {
        <>
            <header class="top"><h1>{tr.settings}</h1></header>
            {text_field(state, tr.search, &state.query, true, Field::Query)}
            if visible.is_empty() { <p class="hint">{tr.no_results}</p> }
            {for visible.into_iter().map(|(screen, title, sub, color, icon)| {
                let screen = *screen;
                html! {
                    <button class="list-btn setting" onclick={fire(state, Action::Goto(screen))}>
                        <span class={format!("mark {color}")}>{glyph(icon)}</span>
                        <span class="copy"><b>{title}</b><small class="hint">{sub}</small></span>
                        <span class="chev">{"›"}</span>
                    </button>
                }
            })}
        </>
    }
}

fn audio(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let s = &state.store.settings;
    html! {
        <>
            {back_title(state, tr.audio)}
            {gain_card(state, tr, tr.agc_rx, s.agc_rx, s.rx_gain, Toggle::AgcRx, true)}
            {gain_card(state, tr, tr.agc_tx, s.agc_tx, s.tx_gain, Toggle::AgcTx, false)}
            <div class="kicker">{tr.sound}</div>
            {toggle_row(state, tr.key_tone, tr.key_tone_help, s.key_tone, Toggle::KeyTone, "blue")}
            {toggle_row(state, tr.ptt_tone, tr.ptt_tone_help, s.ptt_tone, Toggle::PttTone, "orange")}
            {toggle_row(state, tr.end_tone, tr.end_tone_help, s.end_tone, Toggle::EndTone, "green")}
        </>
    }
}

fn gain_card(
    state: &UseReducerHandle<State>,
    tr: &T,
    title: &str,
    on: bool,
    value: i32,
    flag: Toggle,
    rx: bool,
) -> Html {
    let d = state.dispatcher();
    html! {
        <section class="card">
            <div class="row">
                <b class="grow">{format!("{title}: {value}.0 dB")}</b>
                <span class="hint">{tr.agc}</span>
                {switch(state, on, flag)}
            </div>
            <p class="help">{tr.agc_help}</p>
            <input class="slider" type="range" min="-24" max="24" step="1" value={value.to_string()} disabled={on}
                oninput={Callback::from(move |e: InputEvent| {
                    let input: HtmlInputElement = e.target_unchecked_into();
                    if let Ok(v) = input.value().parse() {
                        d.dispatch(if rx { Action::SetGainRx(v) } else { Action::SetGainTx(v) });
                    }
                })}
            />
            <p class="help">{tr.manual_range}</p>
        </section>
    }
}

fn radio_settings(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let s = &state.store.settings;
    let key = s.hardware_key.as_deref().map(pretty_key);
    html! {
        <>
            {back_title(state, tr.radio_set)}
            <div class="kicker">{tr.ptt_mode}</div>
            <div class="seg">
                <button class={if s.ptt_mode == PttMode::Hold { "on" } else { "" }} onclick={fire(state, Action::SetPttMode(PttMode::Hold))}>{tr.hold}</button>
                <button class={if s.ptt_mode == PttMode::Toggle { "on" } else { "" }} onclick={fire(state, Action::SetPttMode(PttMode::Toggle))}>{tr.toggle}</button>
            </div>
            {toggle_row(state, tr.busy_lock, tr.busy_help, s.busy_lock, Toggle::Busy, "pink")}
            {toggle_row(state, tr.wake_focus, tr.wake_help, s.wake_focus, Toggle::WakeFocus, "green")}
            {toggle_row(state, tr.onscreen, tr.onscreen_help, s.onscreen_ptt, Toggle::Onscreen, "blue")}
            <button class="list-btn setting" onclick={fire(state, Action::StartListenKey)}>
                <span class="mark blue">{icon_radio()}</span>
                <span class="copy">
                    <b>{tr.hardware}</b>
                    <small class="hint">{key.as_ref().map(|k| format!("{} {k}", tr.bound_to)).unwrap_or_else(|| tr.unbound.into())}</small>
                </span>
            </button>
            if key.is_some() {
                <button class="wide" onclick={fire(state, Action::ClearKey)}>{tr.clear}</button>
            }
            if s.background_ptt {
                <button class="list-btn setting" onclick={fire(state, Action::SetBackground(false))}>
                    <span class="mark orange">{icon_people()}</span>
                    <span class="copy">
                        <b>{tr.background}</b>
                        <small class="hint">{tr.background_on}</small>
                    </span>
                </button>
            } else {
                <button class="list-btn setting" onclick={fire(state, Action::OpenDialog(Dialog::BackgroundPtt))}>
                    <span class="mark orange">{icon_people()}</span>
                    <span class="copy">
                        <b>{tr.background}</b>
                        <small class="hint">{tr.background_off}</small>
                    </span>
                </button>
            }
            <div class="kicker">{tr.tot}</div>
            {toggle_row(state, tr.tot, tr.tot_help, s.tot_enabled, Toggle::Tot, "orange")}
            <div class={if s.tot_enabled { "card" } else { "card dim" }}>
                <b>{format!("{}: {}s", tr.tot_limit, s.tot_secs)}</b>
                {range(state, s.tot_secs as i32, 15, 300, 15, false, Range::Tot)}
            </div>
        </>
    }
}

fn network(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let s = &state.store.settings;
    html! {
        <>
            {back_title(state, tr.network)}
            {toggle_row(state, tr.car_mode, tr.car_load, s.car_on_load, Toggle::CarLoad, "green")}
            <div class="kicker">{tr.connection}</div>
            {toggle_row(state, tr.auto_connect, tr.auto_connect_help, s.auto_connect, Toggle::AutoConnect, "green")}
            {toggle_row(state, tr.auto_reconnect, tr.auto_reconnect_help, s.auto_reconnect, Toggle::AutoReconnect, "blue")}
            <div class="card">
                <b>{format!("{}: {}", tr.retries, s.reconnect_retries)}</b>
                {range(state, s.reconnect_retries as i32, 1, 10, 1, false, Range::Retries)}
            </div>
            {toggle_row(state, tr.open_tg, tr.open_tg_help, s.open_tg, Toggle::OpenTg, "orange")}
            {toggle_row(state, tr.unlink, tr.unlink_help, s.unlink_4000, Toggle::Unlink, "violet")}
            <div class="kicker">{tr.bandwidth}</div>
            <section class="card">
                <b>{tr.data_used}</b>
                <p>{format!("TX {} · RX {}", kb(state.store.bytes_tx), kb(state.store.bytes_rx))}</p>
                <p class="help">{tr.data_help}</p>
            </section>
        </>
    }
}

fn aprs(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let s = &state.store.settings;
    let beacon = s
        .last_beacon_ms
        .map(fmt_clock)
        .unwrap_or_else(|| tr.never.into());
    html! {
        <>
            {back_title(state, tr.aprs)}
            {toggle_row(state, tr.aprs_on, tr.aprs_help, s.aprs_on, Toggle::Aprs, "orange")}
            {text_field(state, tr.aprs_locator, &s.aprs_locator, false, Field::AprsLocator)}
            {text_field(state, tr.aprs_pass, &s.aprs_pass, false, Field::AprsPass)}
            <button class="wide" onclick={fire(state, Action::Goto(Screen::Map))}>{tr.aprs_map}</button>
            <div class="kicker">{tr.station_icon}</div>
            <div class="icons">
                {icon_choice(state, tr.icon_mic, AprsIcon::Mic, s.aprs_icon)}
                {icon_choice(state, tr.icon_dx, AprsIcon::Dx, s.aprs_icon)}
                {icon_choice(state, tr.icon_star, AprsIcon::Star, s.aprs_icon)}
                {icon_choice(state, tr.icon_plane, AprsIcon::Plane, s.aprs_icon)}
                {icon_choice(state, tr.icon_car, AprsIcon::Car, s.aprs_icon)}
            </div>
            <div class="kicker">{tr.station_ssid}</div>
            <div class="ssid">
                {ssid_choice(state, -5, s.aprs_ssid)}
                {ssid_choice(state, 0, s.aprs_ssid)}
                {ssid_choice(state, -7, s.aprs_ssid)}
                {ssid_choice(state, -9, s.aprs_ssid)}
            </div>
            {text_field(state, tr.status_text, &s.aprs_status, false, Field::Status)}
            <p class="help">{tr.status_help}</p>
            <div class="kicker">{tr.beacon_every}</div>
            <div class="mins">
                {min_choice(state, tr.m1, 1, s.aprs_minutes)}
                {min_choice(state, tr.m5, 5, s.aprs_minutes)}
                {min_choice(state, tr.m10, 10, s.aprs_minutes)}
                {min_choice(state, tr.m30, 30, s.aprs_minutes)}
            </div>
            <p class="help">{format!("{} · {beacon}", tr.beacon_local)}</p>
            <div class="kicker">{tr.aprs_messages}</div>
            {text_field(state, tr.aprs_to, &state.aprs_to, false, Field::AprsTo)}
            {text_field(state, tr.aprs_message, &state.aprs_text, false, Field::AprsText)}
            <button class="wide" disabled={!state.air.aprs_up} onclick={fire(state, Action::SendAprs)}>{tr.aprs_send}</button>
            {for state.aprs_log.iter().rev().map(|msg| html! {
                <p class="card"><b>{&msg.from}</b>{" · "}{&msg.text}</p>
            })}
        </>
    }
}

fn notifications(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let s = &state.store.settings;
    html! {
        <>
            {back_title(state, tr.notifications)}
            <div class="kicker">{tr.status_note}</div>
            {toggle_row(state, tr.status_note, tr.status_note_help, s.persistent_note, Toggle::Persistent, "pink")}
            <div class="kicker">{tr.incoming}</div>
            {toggle_row(state, tr.incoming, tr.incoming_help, s.incoming_alert, Toggle::Incoming, "orange")}
            {toggle_row(state, tr.conn_alert, tr.conn_alert_help, s.connection_alert, Toggle::ConnAlert, "green")}
            <div class="kicker">{tr.alert_sound}</div>
            {toggle_row(state, tr.alert_sound, tr.dnd_note, s.alert_sound, Toggle::AlertSound, "blue")}
            {toggle_row(state, tr.vibrate, tr.dnd_note, s.vibrate, Toggle::Vibrate, "violet")}
        </>
    }
}

fn system(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let s = &state.store.settings;
    let log_text = state
        .store
        .syslog
        .iter()
        .map(|row| format!("{} {}", fmt_clock(row.at_ms), row.message))
        .collect::<Vec<_>>()
        .join("\n");
    let copy = {
        let d = state.dispatcher();
        Callback::from(move |_| {
            glue::copy(&log_text);
            d.dispatch(Action::Notice(Note::Copied));
        })
    };
    html! {
        <>
            {back_title(state, tr.system)}
            <div class="kicker">{tr.appearance}</div>
            <div class="card">
                <b>{tr.theme}</b>
                <div class="seg">
                    <button class={if s.theme == Theme::Light { "on" } else { "" }} onclick={fire(state, Action::SetTheme(Theme::Light))}>{tr.light}</button>
                    <button class={if s.theme == Theme::Dark { "on" } else { "" }} onclick={fire(state, Action::SetTheme(Theme::Dark))}>{tr.dark}</button>
                    <button class={if s.theme == Theme::System { "on" } else { "" }} onclick={fire(state, Action::SetTheme(Theme::System))}>{tr.match_system}</button>
                </div>
                <b>{tr.contrast}</b>
                <div class="seg">
                    <button class={if s.contrast == Contrast::Soft { "on" } else { "" }} onclick={fire(state, Action::SetContrast(Contrast::Soft))}>{tr.soft}</button>
                    <button class={if s.contrast == Contrast::Hard { "on" } else { "" }} onclick={fire(state, Action::SetContrast(Contrast::Hard))}>{tr.hard}</button>
                </div>
            </div>
            <div class="kicker">{tr.language}</div>
            <button class="list-btn setting" onclick={fire(state, Action::Goto(Screen::Language))}>
                <span class="copy"><b>{match s.language_override {
                    None => tr.browser_language,
                    Some(lang) => lang.label(),
                }}</b></span>
                <span class="chev">{"›"}</span>
            </button>
            {toggle_row(state, tr.keep_awake, tr.keep_awake_help, s.keep_awake, Toggle::KeepAwake, "blue")}
            <div class="section-label">
                <span>{tr.syslog}</span>
                <span class="tools">
                    <button class="mini" aria-label={tr.copy} onclick={copy}>{icon_copy()}</button>
                    <button class="mini" aria-label={tr.clear} onclick={fire(state, Action::ClearSyslog)}>{icon_trash()}</button>
                </span>
            </div>
            <div class="card syslog">
                <div class="log-head" style="grid-template-columns:78px 1fr"><span>{tr.time_h}</span><span>{tr.message}</span></div>
                {for state.store.syslog.iter().rev().take(40).map(|row| html! {
                    <div class="log-row" style="grid-template-columns:78px 1fr">
                        <span>{fmt_clock(row.at_ms)}</span>
                        <span>{&row.message}</span>
                    </div>
                })}
            </div>
        </>
    }
}

fn language(state: &UseReducerHandle<State>, tr: &T) -> Html {
    html! {
        <>
            {back_title(state, tr.language)}
            {lang_row(state, tr.browser_language, None)}
            {for Lang::ALL.iter().map(|&lang| lang_row(state, lang.label(), Some(lang)))}
        </>
    }
}

fn lang_row(state: &UseReducerHandle<State>, label: &str, lang: Option<Lang>) -> Html {
    let on = state.store.settings.language_override == lang;
    html! {
        <button class="list-btn setting" onclick={fire(state, Action::SetLang(lang))}>
            <b class="grow" dir="auto" lang={lang.map(Lang::code)}>{label}</b>
            if on { <span class="check">{"✓"}</span> }
        </button>
    }
}

fn dmr_data(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let backup = {
        let json = serde_json::to_string_pretty(&state.store).unwrap_or_else(|_| "{}".into());
        Callback::from(move |_| glue::download("callslot-backup.json", &json))
    };
    let restore = {
        let d = state.dispatcher();
        Callback::from(move |event: Event| {
            let input: HtmlInputElement = event.target_unchecked_into();
            let Some(files) = input.files() else { return };
            let Some(file) = files.get(0) else { return };
            let d = d.clone();
            spawn_local(async move {
                match glue::read_file(&file).await {
                    Ok(text) => d.dispatch(Action::Import(text)),
                    Err(err) => d.dispatch(Action::IdsFetched(Err(err))),
                }
            });
            input.set_value("");
        })
    };
    let import_ids = {
        let d = state.dispatcher();
        Callback::from(move |event: Event| {
            let input: HtmlInputElement = event.target_unchecked_into();
            let Some(file) = input.files().and_then(|files| files.get(0)) else {
                return;
            };
            input.set_value("");
            let d = d.clone();
            spawn_local(async move {
                let note = match glue::import_dmr_ids(&file).await {
                    Ok(count) => Note::Ids(count),
                    Err(error) => Note::IdsFail(error),
                };
                d.dispatch(Action::Notice(note));
            });
        })
    };
    let download = fetch_directory(state);
    html! {
        <>
            {back_title(state, tr.dmr_data)}
            <section class="card">
                <p class="help">{tr.droidstar_ids_help}</p>
                <a href="https://www.dudetronics.com/ar-dns/DMRIDs.dat" target="_blank" rel="noopener noreferrer">{"DMRIDs.dat"}</a>
                <label class="wide file">
                    {tr.import_droidstar_ids}
                    <input type="file" accept=".dat,.txt" onchange={import_ids} />
                </label>
            </section>
            <div class="kicker">{tr.custom_source}</div>
            <section class="card">
                <p class="help">{tr.custom_help}</p>
                {text_field(state, tr.address, &state.store.settings.custom_url, false, Field::Url)}
                <button class="wide" onclick={download}>{tr.save_download}</button>
                <p class="hint">{format!("{}: {}", tr.directory, state.store.directory.len())}</p>
            </section>
            <div class="kicker">{tr.manual_update}</div>
            <p class="help">{tr.manual_help}</p>
            <button class="wide" onclick={fire(state, Action::RestoreHosts)}>{tr.update_hosts}</button>
            <button class="wide" onclick={fetch_directory(state)}>{tr.update_ids}</button>
            <button class="wide" onclick={fire(state, Action::RestoreTgs)}>{tr.update_tgs}</button>
            <div class="kicker">{tr.backup}</div>
            <p class="help">{tr.backup_help}</p>
            <button class="wide primary" onclick={backup}>{tr.backup}</button>
            <label class="wide file">
                {tr.restore}
                <input type="file" accept="application/json" onchange={restore} />
            </label>
        </>
    }
}

fn firmware(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let status = fw_sub(tr, state.mic_ok);
    let busy = state.air.rx.is_some() || state.air.tx_started.is_some();
    let test = {
        let d = state.dispatcher();
        Callback::from(move |_| {
            let d = d.clone();
            spawn_local(async move {
                d.dispatch(Action::MicResult(glue::mic_ok().await));
            });
        })
    };
    html! {
        <>
            {back_title(state, tr.firmware)}
            <div class="banner-ok"><span>{"✓"}</span><div><b>{status}</b><div class="hint">{tr.fw_mic}</div></div></div>
            <section class="card">
                <button class="wide" disabled={busy} onclick={test}>{tr.vocoder_test}</button>
                if busy { <p class="help">{tr.vocoder_busy}</p> }
            </section>
            <section class="card">
                <p>{tr.fw_about}</p>
                <a class="linkish" href="dmr-vocoder-source.tar.gz" download="dmr-vocoder-source.tar.gz">
                    {"mbelib-neo · WebAssembly · "}{if state.store.settings.language() == text::Lang::It { "Codice sorgente" } else { "Source code" }}
                </a>
            </section>
        </>
    }
}

fn about(state: &UseReducerHandle<State>, tr: &T) -> Html {
    html! {
        <>
            {back_title(state, tr.about)}
            <section class="card">
                <h2>{tr.about_title}</h2>
                <p>{tr.about_body}</p>
            </section>
        </>
    }
}

fn dialog(state: &UseReducerHandle<State>, tr: &T) -> Html {
    match &state.dialog {
        None => html! {},
        Some(Dialog::Columns) => columns_dialog(state, tr),
        Some(Dialog::BindKey) => html! {
            <div class="overlay">
                <div class="sheet">
                    <h2>{tr.hardware}</h2>
                    <p>{tr.press_key}</p>
                    <div class="actions"><button class="linkish" onclick={fire(state, Action::CloseDialog)}>{tr.cancel}</button></div>
                </div>
            </div>
        },
        Some(Dialog::BackgroundPtt) => html! {
            <div class="overlay">
                <div class="sheet">
                    <h2>{tr.background_title}</h2>
                    <p>{tr.background_body}</p>
                    <div class="actions">
                        <button class="linkish" onclick={fire(state, Action::CloseDialog)}>{tr.cancel}</button>
                        <button class="wide primary" onclick={enable_background(state)}>{tr.continue_b}</button>
                    </div>
                </div>
            </div>
        },
        Some(Dialog::DeleteProfile(_)) => html! {
            <div class="overlay">
                <div class="sheet">
                    <h2>{tr.delete_ask}</h2>
                    <div class="actions">
                        <button class="linkish" onclick={fire(state, Action::CloseDialog)}>{tr.cancel}</button>
                        <button class="wide danger" onclick={fire(state, Action::ConfirmDelete)}>{tr.delete_b}</button>
                    </div>
                </div>
            </div>
        },
        Some(Dialog::AddContact) => add_contact(state, tr),
        Some(Dialog::Target) => target_dialog(state, tr),
        Some(Dialog::Endpoint(module)) => endpoint_dialog(state, tr, *module),
    }
}

fn fetch_directory(state: &UseReducerHandle<State>) -> Callback<MouseEvent> {
    let url = state.store.settings.custom_url.clone();
    let d = state.dispatcher();
    Callback::from(move |_| {
        let url = url.trim().to_string();
        if url.is_empty() {
            d.dispatch(Action::Notice(Note::NoUrl));
            return;
        }
        if !url.starts_with("http://") && !url.starts_with("https://") {
            d.dispatch(Action::IdsFetched(Err(url)));
            return;
        }
        let d = d.clone();
        spawn_local(async move {
            d.dispatch(Action::IdsFetched(glue::fetch_text(&url).await));
        });
    })
}

fn enable_background(state: &UseReducerHandle<State>) -> Callback<MouseEvent> {
    let d = state.dispatcher();
    Callback::from(move |_| d.dispatch(Action::SetBackground(true)))
}

fn columns_dialog(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let c = &state.store.columns;
    html! {
        <div class="overlay">
            <div class="sheet">
                <h2>{tr.columns}</h2>
                {col_line(state, tr.time_h, c.time, Column::Time)}
                {col_line(state, tr.callsign_h, c.callsign, Column::Callsign)}
                {col_line(state, tr.target_h, c.target, Column::Target)}
                {col_line(state, tr.dur_h, c.dur, Column::Dur)}
                <div class="actions"><button class="linkish" onclick={fire(state, Action::CloseDialog)}>{tr.done}</button></div>
            </div>
        </div>
    }
}

fn col_line(state: &UseReducerHandle<State>, label: &str, on: bool, column: Column) -> Html {
    html! {
        <div class="row" style="margin:8px 0">
            <span class="grow">{label}</span>
            <button class={if on { "switch on" } else { "switch" }} onclick={fire(state, Action::ToggleColumn(column))}><span class="knob"></span></button>
        </div>
    }
}

fn endpoint_dialog(state: &UseReducerHandle<State>, tr: &T, module: char) -> Html {
    let Some(profile) = state.active() else {
        return Html::default();
    };
    let proto = state.active_proto();
    let node = state
        .query
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|&number| number != 0);
    let query = state.query.trim().to_lowercase();
    let mut servers: Vec<_> = state
        .servers()
        .filter(|server| proto.shares_endpoints(server.proto) && server_matches(tr, server, &query))
        .collect();
    servers.sort_by_key(|server| (server.id != profile.server_id, server.id >= 1 << 31));
    html! {
            <div class="overlay">
                <div class="sheet" role="dialog" aria-modal="true" aria-labelledby="endpoint-title">
                    <h2 id="endpoint-title">{tr.target_h}</h2>
                    if proto.has_node() {
                        {text_field(state, if proto == Proto::Echolink { "EchoLink Node" } else { "AllStar Node" }, &state.query, false, Field::Query)}
                        {node_directory(tr, proto)}
                        <button class="wide primary" disabled={node.is_none()}
                            onclick={fire(state, Action::SelectEndpoint { server_id: profile.server_id, module, node })}>{tr.use_id}</button>
                    } else {
                        if proto.has_module() {
                            {profile_select(state, tr.reflector_module, ('A'..='Z').map(|value| (value.to_string(), value == module)),
                                |value| value.chars().next().map(Action::EndpointModule))}
                        }
                        {text_field(state, tr.search_ph, &state.query, true, Field::Query)}
                        <div class="results">
                    {for servers.iter().take(state.catalog_limit).map(|server| {
                            let selected = server.id == profile.server_id && (!proto.has_module() || module == profile.m17_module);
                            html! {
                                <button class="srv-row" key={server.id} aria-pressed={selected.to_string()}
                                    onclick={fire(state, Action::SelectEndpoint { server_id: server.id, module, node: None })}>
                                    <span class="grow"><b>{server_name(tr, server)}</b><small class="hint">{&server.address}</small></span>
                                    if selected { <span class="check">{"✓"}</span> }
                                </button>
                            }
                        })}
                        </div>
                    {catalog_more(state, tr, servers.len())}
                    }
                    <div class="actions"><button class="linkish" onclick={fire(state, Action::CloseDialog)}>{tr.close}</button></div>
                </div>
            </div>
        }
}

fn node_directory(tr: &T, proto: Proto) -> Html {
    let (name, url) = if proto == Proto::Echolink {
        ("EchoLink", "https://secure.echolink.org/logins.jsp")
    } else {
        ("AllStarLink", "https://nodes3.allstarlink.org/nodelist/")
    };
    html! {
        <a class="node-directory" href={url} target="_blank" rel="noopener noreferrer">
            {format!("{} · {name} ↗", tr.directory)}
        </a>
    }
}

fn target_dialog(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let q = state.query.to_lowercase();
    let groups: Vec<_> = state
        .talkgroups()
        .filter(|tg| {
            q.is_empty()
                || tg.number.to_string().contains(&q)
                || tg_title(tr, tg).to_lowercase().contains(&q)
        })
        .cloned()
        .collect();
    html! {
            <div class="overlay">
                <div class="sheet">
                    <h2>{tr.talkgroup}</h2>
                    {text_field(state, tr.search_ph, &state.query, true, Field::Query)}
                    if groups.iter().any(|tg| state.store.favourites.contains(&tg.id)) {
                        <div class="kicker">{tr.favourites}</div>
                        {tg_rows(state, tr, groups.iter().filter(|tg| state.store.favourites.contains(&tg.id)))}
                    }
                    <div class="kicker">{tr.group_call}</div>
                    <div class="results">
                        {tg_rows(state, tr, groups.iter().take(state.catalog_limit))}
                    </div>
                {catalog_more(state, tr, groups.len())}
                    <div class="kicker">{tr.private_call}</div>
                    {text_field(state, tr.dial_ph, &state.dial, false, Field::Dial)}
                    <button class="wide" onclick={fire(state, Action::DialPrivate)}>{tr.use_id}</button>
                    <div class="results">
                {for private_results(state, &q).into_iter().map(|(id, label)| html! {
                        <button class="srv-row" key={id} onclick={fire(state, Action::SelectPrivate(id, label.clone()))}>
                            <span class="grow">{label}</span><small>{id}</small>
                        </button>
                    })}
                    </div>
    <button class="wide" onclick={fire(state, Action::OpenDialog(Dialog::AddContact))}>{tr.add_contact}</button>
                    <div class="actions"><button class="linkish" onclick={fire(state, Action::CloseDialog)}>{tr.close}</button></div>
                </div>
            </div>
        }
}

fn private_results(state: &State, query: &str) -> Vec<(u32, String)> {
    let mut seen = std::collections::HashSet::new();
    let contacts = state
        .store
        .contacts
        .iter()
        .map(|c| (c.dmr_id, &c.callsign, &c.name));
    let directory = state
        .store
        .directory
        .iter()
        .filter(|_| !query.is_empty())
        .map(|c| (c.dmr_id, &c.callsign, &c.name));
    contacts
        .chain(directory)
        .filter(|(id, call, name)| {
            id.to_string().contains(query)
                || call.to_lowercase().contains(query)
                || name.to_lowercase().contains(query)
        })
        .filter(|(id, _, _)| seen.insert(*id))
        .take(30)
        .map(|(id, call, name)| (id, format!("{call} {name}")))
        .collect()
}

fn add_contact(state: &UseReducerHandle<State>, tr: &T) -> Html {
    let draft = &state.contact_draft;
    html! {
        <div class="overlay">
            <div class="sheet">
                <h2>{tr.add_contact}</h2>
                {text_field(state, tr.callsign, &draft.callsign, false, Field::ContactCall)}
                {text_field(state, tr.contact_name, &draft.name, false, Field::ContactName)}
                {text_field(state, tr.dmr_id, &draft.dmr_id, false, Field::ContactId)}
                <div class="actions">
                    <button class="linkish" onclick={fire(state, Action::OpenDialog(Dialog::Target))}>{tr.cancel}</button>
                    <button class="wide primary" onclick={fire(state, Action::SaveContact)}>{tr.save}</button>
                </div>
            </div>
        </div>
    }
}

fn back_title(state: &UseReducerHandle<State>, title: &str) -> Html {
    html! {
        <header class="top">
            <button class="back" onclick={fire(state, Action::Back)} aria-label={title.to_string()}>{"‹"}</button>
            <h1>{title}</h1>
        </header>
    }
}

fn toggle_row(
    state: &UseReducerHandle<State>,
    title: &str,
    help: &str,
    on: bool,
    flag: Toggle,
    color: &str,
) -> Html {
    html! {
        <section class="card setting">
            <div class="row">
                <span class={format!("mark {color}")}></span>
                <span class="copy"><b>{title}</b><span class="help">{help}</span></span>
                {switch(state, on, flag)}
            </div>
        </section>
    }
}

fn switch(state: &UseReducerHandle<State>, on: bool, flag: Toggle) -> Html {
    html! {
        <button class={if on { "switch on" } else { "switch" }} role="switch" aria-checked={if on { "true" } else { "false" }} onclick={fire(state, Action::Toggle(flag))}>
            <span class="knob"></span>
        </button>
    }
}

#[derive(Clone, Copy)]
enum Range {
    Tot,
    Retries,
}

fn range(
    state: &UseReducerHandle<State>,
    value: i32,
    min: i32,
    max: i32,
    step: i32,
    disabled: bool,
    kind: Range,
) -> Html {
    let d = state.dispatcher();
    html! {
        <input class="slider" type="range" min={min.to_string()} max={max.to_string()} step={step.to_string()} value={value.to_string()} {disabled}
            oninput={Callback::from(move |e: InputEvent| {
                let input: HtmlInputElement = e.target_unchecked_into();
                if let Ok(v) = input.value().parse::<i32>() {
                    d.dispatch(match kind {
                        Range::Tot => Action::SetTot(v as u32),
                        Range::Retries => Action::SetRetries(v as u32),
                    });
                }
            })}
        />
    }
}

fn icon_choice(
    state: &UseReducerHandle<State>,
    label: &str,
    icon: AprsIcon,
    current: AprsIcon,
) -> Html {
    html! { <button class={if icon == current { "on" } else { "" }} onclick={fire(state, Action::SetAprsIcon(icon))}>{label}</button> }
}
fn ssid_choice(state: &UseReducerHandle<State>, ssid: i8, current: i8) -> Html {
    html! { <button class={if ssid == current { "on" } else { "" }} onclick={fire(state, Action::SetAprsSsid(ssid))}>{ssid.to_string()}</button> }
}
fn min_choice(state: &UseReducerHandle<State>, label: &str, mins: u32, current: u32) -> Html {
    html! { <button class={if mins == current { "on" } else { "" }} onclick={fire(state, Action::SetAprsMinutes(mins))}>{label}</button> }
}

fn fire(state: &UseReducerHandle<State>, action: Action) -> Callback<MouseEvent> {
    let d = state.dispatcher();
    Callback::from(move |_| d.dispatch(action.clone()))
}

fn audio_sub(tr: &T, s: &Settings) -> String {
    format!(
        "AGC RX: {} · TX: {}",
        if s.agc_rx { tr.agc_on } else { tr.agc_off },
        if s.agc_tx { tr.agc_on } else { tr.agc_off }
    )
}
fn radio_sub(tr: &T, s: &Settings) -> String {
    let mode = if s.ptt_mode == PttMode::Hold {
        tr.hold
    } else {
        tr.toggle
    };
    format!("{mode} · TOT: {}s", s.tot_secs)
}
fn aprs_sub(tr: &T, s: &Settings) -> String {
    if s.aprs_on {
        format!("{} · {} min", tr.on, s.aprs_minutes)
    } else {
        tr.off.into()
    }
}
fn fw_sub(tr: &T, mic: Option<bool>) -> &'static str {
    match mic {
        Some(true) => tr.fw_ready,
        Some(false) => tr.fw_blocked,
        None => tr.fw_idle,
    }
}

fn server_name(tr: &T, server: &Server) -> String {
    match server.name_key.as_str() {
        "bm_italy" => tr.bm_italy,
        "bm_france" => tr.bm_france,
        "tgif_name" => tr.tgif_name,
        "ipsc_name" => tr.ipsc_name,
        _ => return server.name_key.clone(),
    }
    .to_string()
}

fn tg_title(tr: &T, tg: &Talkgroup) -> String {
    if !tg.builtin {
        return if tg.custom_name.is_empty() {
            tg.number.to_string()
        } else {
            format!("{} · {}", tg.number, tg.custom_name)
        };
    }
    let name = match tg.name_key.as_str() {
        "world" => tr.world,
        "europe" => tr.europe,
        "na" => tr.na,
        "italy" => tr.italy,
        "italy_wide" => tr.italy_wide,
        "regional" => tr.regional,
        "local_tg" => tr.local_tg,
        "parrot" => tr.parrot,
        "unlink_tg" => tr.unlink_tg,
        _ => "",
    };
    if name.is_empty() {
        tg.number.to_string()
    } else {
        format!("{} · {name}", tg.number)
    }
}

fn net_label(net: Net) -> &'static str {
    match net {
        Net::Brandmeister => "Brandmeister",
        Net::Tgif => "TGIF",
        Net::Ipsc2 => "DMR+ IPSC2",
        Net::M17 => "M17",
        Net::P25 => "P25",
        Net::Ysf => "YSF DN",
        Net::Fcs => "FCS DN",
        Net::YsfVw => "YSF VW",
        Net::FcsVw => "FCS VW",
        Net::Nxdn => "NXDN",
        Net::Ref => "D-STAR REF",
        Net::Xrf => "D-STAR XRF",
        Net::Dcs => "D-STAR DCS",
        Net::Iax2 => "AllStar / IAX2",
        Net::EchoLink => "EchoLink",
    }
}
fn net_class(net: Net) -> &'static str {
    match net {
        Net::Brandmeister => "net",
        Net::Tgif => "net tgif",
        Net::Ipsc2 => "net ipsc",
        Net::M17 => "net",
        Net::P25 => "net",
        Net::Ysf | Net::Fcs | Net::YsfVw | Net::FcsVw | Net::Nxdn => "net",
        Net::Ref | Net::Xrf | Net::Dcs | Net::Iax2 | Net::EchoLink => "net",
    }
}

fn glyph(name: &str) -> Html {
    match name {
        "speaker" => icon_speaker(),
        "radio" => icon_radio(),
        "globe" => icon_globe(),
        "pin" => icon_pin(),
        "bell" => icon_bell(),
        "chip" => icon_chip(),
        "db" => icon_db(),
        "fw" => icon_fw(),
        _ => icon_info(),
    }
}

fn svg(path: &str) -> Html {
    html! {
        <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
            <path d={path.to_string()}></path>
        </svg>
    }
}
fn icon_radio() -> Html {
    svg("M5 10v4M8 8v8M12 5v14M16 8v8M19 10v4")
}
fn icon_people() -> Html {
    svg("M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2M9 11a4 4 0 1 0 0-8 4 4 0 0 0 0 8M22 21v-2a4 4 0 0 0-3-3.87M16 3.13a4 4 0 0 1 0 7.75")
}
fn icon_gear() -> Html {
    svg("M12 15.5a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9c.3.6.9 1 1.5 1.1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z")
}
fn icon_power() -> Html {
    svg("M12 2v10M18.4 6.6a8 8 0 1 1-12.8 0")
}
fn icon_mic() -> Html {
    svg("M12 1a3 3 0 0 0-3 3v8a3 3 0 0 0 6 0V4a3 3 0 0 0-3-3M19 10v2a7 7 0 0 1-14 0v-2M12 19v4M8 23h8")
}
fn icon_speaker() -> Html {
    svg("M11 5 6 9H2v6h4l5 4V5M15.5 8.5a5 5 0 0 1 0 7M19 5a9 9 0 0 1 0 14")
}
fn icon_speaker_off() -> Html {
    svg("M11 5 6 9H2v6h4l5 4V5M23 9l-6 6M17 9l6 6")
}
fn icon_trash() -> Html {
    svg("M3 6h18M8 6V4h8v2M6 6l1 14h10l1-14")
}
fn icon_cols() -> Html {
    svg("M4 5h16M4 12h16M4 19h10")
}
fn icon_globe() -> Html {
    svg("M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20M2 12h20M12 2a15 15 0 0 1 0 20M12 2a15 15 0 0 0 0 20")
}
fn icon_bolt() -> Html {
    svg("M13 2 3 14h8l-1 8 10-12h-8l1-8")
}
fn icon_pin() -> Html {
    svg("M12 21s7-6 7-11a7 7 0 1 0-14 0c0 5 7 11 7 11M12 10a2 2 0 1 0 0-4 2 2 0 0 0 0 4")
}
fn icon_bell() -> Html {
    svg("M6 8a6 6 0 1 1 12 0c0 7 3 7 3 7H3s3 0 3-7M10 19a2 2 0 0 0 4 0")
}
fn icon_chip() -> Html {
    svg("M8 8h8v8H8zM9 2v4M15 2v4M9 18v4M15 18v4M2 9h4M2 15h4M18 9h4M18 15h4")
}
fn icon_db() -> Html {
    svg("M12 2c5 0 8 1.5 8 3s-3 3-8 3-8-1.5-8-3 3-3 8-3M4 5v6c0 1.5 3 3 8 3s8-1.5 8-3V5M4 11v6c0 1.5 3 3 8 3s8-1.5 8-3v-6")
}
fn icon_fw() -> Html {
    svg("M12 2 4 6v6c0 5 3.5 7.5 8 8 4.5-.5 8-3 8-8V6l-8-4")
}
fn icon_info() -> Html {
    svg("M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20M12 10v6M12 7h.01")
}
fn icon_copy() -> Html {
    svg("M8 8h12v12H8zM4 16V4h12")
}
