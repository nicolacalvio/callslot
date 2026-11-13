use crate::model::{fmt_clock, now_ms, AprsStation};
use std::rc::Rc;
use yew::prelude::*;

const TILE: f64 = 256.0;
const START_ZOOM: u8 = 9;

#[derive(Properties, PartialEq)]
pub struct MapProps {
    pub lat: f64,
    pub lon: f64,
    pub stations: Rc<Vec<AprsStation>>,
    pub title: &'static str,
    pub open: &'static str,
    pub empty: &'static str,
}

#[derive(Clone, Copy)]
struct Viewport {
    x: f64,
    y: f64,
    zoom: u8,
}

#[function_component]
pub fn Map(props: &MapProps) -> Html {
    let (home_x, home_y) = project(props.lat, props.lon);
    let home = Viewport {
        x: home_x,
        y: home_y,
        zoom: START_ZOOM,
    };
    let viewport = use_state(|| home);
    let current = *viewport;
    let tile_count = 1i32 << current.zoom;
    let pixels = f64::from(tile_count) * TILE;
    let px = current.x * pixels;
    let py = current.y * pixels;
    let column = (px / TILE).floor() as i32;
    let row = (py / TILE).floor() as i32;
    let zoom = |delta: i8| {
        let viewport = viewport.clone();
        Callback::from(move |_| {
            let previous = *viewport;
            viewport.set(Viewport {
                zoom: (previous.zoom as i8 + delta).clamp(4, 15) as u8,
                ..previous
            });
        })
    };
    let pan = |dx: f64, dy: f64| {
        let viewport = viewport.clone();
        Callback::from(move |_| {
            let previous = *viewport;
            let pixels = f64::from(1u32 << previous.zoom) * TILE;
            viewport.set(Viewport {
                x: (previous.x + dx / pixels).rem_euclid(1.0),
                y: (previous.y + dy / pixels).clamp(0.0, 1.0 - 1.0 / pixels),
                ..previous
            });
        })
    };
    let reset = {
        let viewport = viewport.clone();
        Callback::from(move |_| viewport.set(home))
    };
    let now = now_ms();
    let stations: Vec<_> = props
        .stations
        .iter()
        .rev()
        .filter(|station| now - station.heard_ms < 30.0 * 60_000.0)
        .collect();
    let offset = |lat: f64, lon: f64| {
        let (x, y) = project(lat, lon);
        (wrap_delta(x - current.x) * pixels, (y - current.y) * pixels)
    };
    let (home_dx, home_dy) = offset(props.lat, props.lon);
    html! {
        <section class="aprs-map card">
            <div class="aprs-map-surface" dir="ltr" role="group" aria-label={props.title}>
                {for (row-1..=row+1).filter(|y| (0..tile_count).contains(y)).flat_map(|y| {
                    (column-1..=column+1).map(move |x| {
                        let tile_x = x.rem_euclid(tile_count);
                        let dx = f64::from(x)*TILE - px;
                        let dy = f64::from(y)*TILE - py;
                        let src = format!("https://tile.openstreetmap.org/{}/{tile_x}/{y}.png", current.zoom);
                        html! { <img key={src.clone()} class="aprs-map-tile" src={src} alt="" draggable="false"
                            style={offset_style(dx, dy)} width="256" height="256" /> }
                    })
                })}
                <span class="aprs-map-marker aprs-map-home" style={offset_style(home_dx, home_dy)} aria-hidden="true">{"◆"}</span>
                {for stations.iter().filter_map(|station| {
                    let (x, y) = offset(station.lat, station.lon);
                    (x.abs() <= 256.0 && y.abs() <= 192.0).then(|| html! {
                        <a key={format!("{}:{}", station.call, station.symbol)} class="aprs-map-marker" style={offset_style(x, y)}
                            href={osm_link(station.lat, station.lon)} target="_blank" rel="noopener noreferrer"
                            title={station.call.clone()}>{format!("{} {}", station.symbol, station.call)}</a>
                    })
                })}
                <div class="aprs-map-controls">
                    <button type="button" onclick={zoom(1)} disabled={current.zoom == 15}>{"+"}</button>
                    <button type="button" onclick={zoom(-1)} disabled={current.zoom == 4}>{"−"}</button>
                    <button type="button" onclick={pan(-128.0, 0.0)}>{"←"}</button>
                    <button type="button" onclick={pan(128.0, 0.0)}>{"→"}</button>
                    <button type="button" onclick={pan(0.0, -128.0)}>{"↑"}</button>
                    <button type="button" onclick={pan(0.0, 128.0)}>{"↓"}</button>
                    <button type="button" onclick={reset} title={props.title}>{"⌖"}</button>
                </div>
                <a class="aprs-map-credit" href="https://www.openstreetmap.org/copyright"
                    target="_blank" rel="noopener noreferrer">{"© OpenStreetMap contributors"}</a>
            </div>
            <p><a href={osm_link(props.lat, props.lon)} target="_blank" rel="noopener noreferrer">{props.open}</a></p>
            if stations.is_empty() {
                <p class="hint">{props.empty}</p>
            } else {
                <ul class="aprs-stations">
                    {for stations.iter().take(20).map(|station| html! {
                        <li key={format!("{}:{}", station.call, station.symbol)}>
                            <a href={osm_link(station.lat, station.lon)} target="_blank" rel="noopener noreferrer">
                                <bdi>{format!("{} {}", station.symbol, station.call)}</bdi>
                            </a>
                            <time>{fmt_clock(station.heard_ms)}</time>
                        </li>
                    })}
                </ul>
            }
        </section>
    }
}

fn offset_style(x: f64, y: f64) -> String {
    format!("left:calc(50% + {x:.2}px);top:calc(50% + {y:.2}px)")
}

fn project(lat: f64, lon: f64) -> (f64, f64) {
    let lat = lat.clamp(-85.051_128_78, 85.051_128_78).to_radians();
    (
        (lon + 180.0).rem_euclid(360.0) / 360.0,
        ((1.0 - lat.tan().asinh() / std::f64::consts::PI) / 2.0).clamp(0.0, 1.0),
    )
}

fn wrap_delta(delta: f64) -> f64 {
    (delta + 0.5).rem_euclid(1.0) - 0.5
}

fn osm_link(lat: f64, lon: f64) -> String {
    format!("https://www.openstreetmap.org/?mlat={lat:.5}&mlon={lon:.5}#map=12/{lat:.5}/{lon:.5}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_and_wraps_map_coordinates() {
        assert_eq!(project(0.0, 0.0), (0.5, 0.5));
        assert_eq!(project(90.0, 180.0).0, 0.0);
        assert!(project(90.0, 0.0).1 < 1e-9);
        assert!((wrap_delta(0.98) + 0.02).abs() < 1e-9);
    }
}
