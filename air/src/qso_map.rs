use crate::geo;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Directory {
    next_id: AtomicUsize,
    entries: Mutex<BTreeMap<usize, Station>>,
}

struct Station {
    callsign: String,
    mode: &'static str,
    lat: f64,
    lon: f64,
    transmitting: bool,
}

pub struct Member {
    directory: Arc<Directory>,
    id: usize,
    callsign: String,
    mode: &'static str,
    position: Option<(f64, f64)>,
    watch: bool,
    published: Option<(f64, f64, bool)>,
    next_snapshot: Instant,
}

impl Directory {
    pub fn join(self: &Arc<Self>) -> Member {
        Member {
            directory: self.clone(),
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            callsign: String::new(),
            mode: "",
            position: None,
            watch: false,
            published: None,
            next_snapshot: Instant::now(),
        }
    }
}

impl Member {
    pub fn identify(&mut self, callsign: &str, mode: &'static str) {
        let call = callsign.trim();
        if (1..=16).contains(&call.len())
            && call
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-/.".contains(&byte))
        {
            self.callsign = call.to_ascii_uppercase();
            self.mode = mode;
        }
    }

    /// Handles map preferences and publishes only the centre of a four-character grid square.
    pub fn command(&mut self, text: &str) -> bool {
        let Ok(message) = serde_json::from_str::<Value>(text) else {
            return false;
        };
        if message["op"] != "qso" {
            return false;
        }
        self.watch = message["watch"].as_bool().unwrap_or(false);
        if self.watch {
            self.next_snapshot = Instant::now();
        }
        self.position = if message["share"].as_bool() == Some(true) && !self.callsign.is_empty() {
            message["locator"].as_str().and_then(coarse_position)
        } else {
            None
        };
        true
    }

    pub fn poll(&mut self, online: bool, transmitting: bool) -> Option<Value> {
        let desired = if online {
            self.position.map(|(lat, lon)| (lat, lon, transmitting))
        } else {
            None
        };
        if self.published != desired {
            let mut entries = self.directory.entries.lock().ok()?;
            if let Some((lat, lon, transmitting)) = desired {
                entries.insert(
                    self.id,
                    Station {
                        callsign: self.callsign.clone(),
                        mode: self.mode,
                        lat,
                        lon,
                        transmitting,
                    },
                );
            } else {
                entries.remove(&self.id);
            }
            self.published = desired;
        }
        if !online || !self.watch || Instant::now() < self.next_snapshot {
            return None;
        }
        self.next_snapshot = Instant::now() + Duration::from_secs(2);
        let entries = self.directory.entries.lock().ok()?;
        let stations: Vec<_> = entries.values().map(|entry| json!({
            "call": entry.callsign, "mode": entry.mode, "lat": entry.lat, "lon": entry.lon, "tx": entry.transmitting,
        })).collect();
        Some(json!({"op":"qso","stations":stations}))
    }
}

impl Drop for Member {
    fn drop(&mut self) {
        if let Ok(mut entries) = self.directory.entries.lock() {
            entries.remove(&self.id);
        }
    }
}

fn coarse_position(locator: &str) -> Option<(f64, f64)> {
    let grid = locator.trim().get(..4)?;
    if !grid.as_bytes()[..2]
        .iter()
        .all(|byte| (b'A'..=b'R').contains(&byte.to_ascii_uppercase()))
    {
        return None;
    }
    geo::locator_center(grid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broadcasts_opt_in_coarse_locations_and_removes_disconnected_members() {
        let directory = Arc::new(Directory::default());
        let mut viewer = directory.join();
        let mut station = directory.join();
        station.identify("AB1CD", "nxdn");
        assert!(station.poll(true, false).is_none());
        viewer.command(r#"{"op":"qso","watch":true}"#);
        assert_eq!(viewer.poll(true, false).unwrap()["stations"], json!([]));
        station.command(r#"{"op":"qso","share":true,"locator":"JN55kx"}"#);
        station.poll(true, true);
        viewer.command(r#"{"op":"qso","watch":true}"#);
        let value = viewer.poll(true, false).unwrap();
        let (lat, lon) = geo::locator_center("JN55").unwrap();
        assert_eq!(
            value["stations"][0],
            json!({"call":"AB1CD","mode":"nxdn","lat":lat,"lon":lon,"tx":true})
        );
        station.command(r#"{"op":"qso","share":false}"#);
        station.poll(true, false);
        viewer.command(r#"{"op":"qso","watch":true}"#);
        assert_eq!(viewer.poll(true, false).unwrap()["stations"], json!([]));
        station.command(r#"{"op":"qso","share":true,"locator":"JN55kx"}"#);
        station.poll(true, false);
        drop(station);
        viewer.command(r#"{"op":"qso","watch":true}"#);
        assert_eq!(viewer.poll(true, false).unwrap()["stations"], json!([]));
    }
}
