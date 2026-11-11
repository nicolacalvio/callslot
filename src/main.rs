mod aprs_map;
mod country;
mod geo;
mod glue;
mod model;
#[path = "../air/src/radio_catalog.rs"]
mod radio_catalog;
mod text;
mod view;

use gloo_events::EventListener;
use gloo_timers::callback::{Interval, Timeout};
use model::{Action, PttMode, Screen, State};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Element, HtmlElement, KeyboardEvent};
use yew::prelude::*;

#[function_component(App)]
fn app() -> Html {
    let state = use_reducer(State::load);
    let log_node = use_node_ref();

    use_effect_with(
        (
            state.air.live,
            state.top() == Screen::Map,
            state.store.settings.qso_share,
            state.store.settings.aprs_locator.clone(),
        ),
        |(online, watch, share, locator)| {
            if *online {
                glue::air_control(
                    serde_json::json!({"op":"qso", "watch":watch, "share":share, "locator":locator}),
                );
            }
        },
    );

    use_effect_with(state.store.settings.language(), |lang| {
        if let Some(root) = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.document_element())
        {
            let _ = root.set_attribute("lang", lang.code());
            let _ = root.set_attribute("dir", lang.direction());
        }
    });

    {
        let kick = state.air.kick;
        let retry = state
            .air
            .reconnect_id
            .and_then(|id| state.link_request(id).ok().map(|request| (id, request)));
        let dispatch = state.dispatcher();
        use_effect_with(kick, move |&kick| {
            if kick != 0 {
                if let Some((id, request)) = retry {
                    spawn_local(async move {
                        match glue::air_open(&request).await {
                            Ok(()) => dispatch.dispatch(Action::AirOnline(id)),
                            Err(message) => dispatch.dispatch(Action::AirFailed { id, message }),
                        }
                    });
                }
            }
            || ()
        });
    }

    {
        let boot = if state.store.settings.auto_connect {
            state
                .store
                .active_profile
                .map(|id| (id, state.link_request(id)))
        } else {
            None
        };
        let dispatch = state.dispatcher();
        use_effect_with((), move |_| {
            if let Some((id, request)) = boot {
                match request {
                    Ok(json) => {
                        dispatch.dispatch(Action::AirOpening(id));
                        let dispatch = dispatch.clone();
                        spawn_local(async move {
                            match glue::air_open(&json).await {
                                Ok(()) => dispatch.dispatch(Action::AirOnline(id)),
                                Err(err) => {
                                    dispatch.dispatch(Action::AirFailed { id, message: err })
                                }
                            }
                        });
                    }
                    Err(note) => dispatch.dispatch(Action::Notice(note)),
                }
            }
            || ()
        });
    }

    {
        let dispatch = state.dispatcher();
        use_effect_with((), move |_| {
            let window = web_sys::window().expect("window");
            let listener = EventListener::new(&window, "callslot-air", move |event| {
                let Some(custom) = event.dyn_ref::<web_sys::CustomEvent>() else {
                    return;
                };
                if let Some(detail) = custom.detail().as_string() {
                    if !detail.is_empty() {
                        dispatch.dispatch(Action::AirEvent(detail));
                    }
                }
            });
            move || drop(listener)
        });
    }

    {
        let dispatch = state.dispatcher();
        use_effect_with((), move |_| {
            let tick = dispatch.clone();
            let interval = Interval::new(500, move || tick.dispatch(Action::Tick));
            move || drop(interval)
        });
    }

    {
        let dispatch = state.dispatcher();
        let note = state.notice.clone();
        use_effect_with(note, move |note| {
            let timer = if note.is_some() {
                let clear = dispatch.clone();
                Some(Timeout::new(2400, move || {
                    clear.dispatch(Action::ClearNotice)
                }))
            } else {
                None
            };
            move || drop(timer)
        });
    }

    {
        let awake = state.store.settings.keep_awake;
        use_effect_with(awake, |awake| {
            glue::wake(*awake);
            || ()
        });
    }

    {
        let dispatch = state.dispatcher();
        let bound = state.store.settings.hardware_key.clone();
        let hold = state.store.settings.ptt_mode == PttMode::Hold;
        let background = state.store.settings.background_ptt;
        let listening = state.listening_key;
        let dep = (bound.clone(), hold, background, listening);
        use_effect_with(dep, move |(bound, hold, background, listening)| {
            let window = web_sys::window().expect("window");
            let bound_down = bound.clone();
            let bound_up = bound.clone();
            let hold = *hold;
            let background = *background;
            let listening = *listening;
            let on_down = dispatch.clone();
            let on_up = dispatch.clone();
            let down = EventListener::new(&window, "keydown", move |event| {
                let Some(event) = event.dyn_ref::<KeyboardEvent>() else {
                    return;
                };
                if listening {
                    if event.repeat() {
                        return;
                    }
                    let code = event.code();
                    if !code.is_empty() && !typing(event) {
                        on_down.dispatch(Action::BindKey(code));
                    }
                    return;
                }
                if bound_down.as_deref() != Some(event.code().as_str()) || event.repeat() {
                    return;
                }
                if !background && glue::hidden() {
                    return;
                }
                if typing(event) {
                    return;
                }
                event.prevent_default();
                on_down.dispatch(Action::PttDown);
            });
            let up = EventListener::new(&window, "keyup", move |event| {
                if listening || !hold {
                    return;
                }
                let Some(event) = event.dyn_ref::<KeyboardEvent>() else {
                    return;
                };
                if bound_up.as_deref() != Some(event.code().as_str()) {
                    return;
                }
                on_up.dispatch(Action::PttUp);
            });
            move || {
                drop(down);
                drop(up);
            }
        });
    }

    {
        let len = state.store.log.len();
        let node = log_node.clone();
        use_effect_with(len, move |_| {
            if let Some(el) = node.cast::<Element>() {
                el.set_scroll_top(el.scroll_height());
            }
            || ()
        });
    }

    view::view(&state, log_node)
}

fn typing(event: &KeyboardEvent) -> bool {
    let Some(target) = event.target() else {
        return false;
    };
    let Ok(element) = target.dyn_into::<HtmlElement>() else {
        return false;
    };
    let tag = element.tag_name();
    tag == "INPUT" || tag == "TEXTAREA"
}

fn main() {
    yew::Renderer::<App>::new().render();
}
