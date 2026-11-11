//! DMR ID → callsign lookup from the RadioID `user.csv` export.
//!
//! The host refreshes the file (see `scripts/update-dmr-ids.sh`); the bridge
//! reloads it when its modification time changes, checking at most every
//! ten minutes, so RX events can carry a callsign even when the network only
//! sends the numeric source ID.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

const RECHECK: Duration = Duration::from_secs(600);

fn directory() -> &'static Mutex<HashMap<u32, String>> {
    static DIRECTORY: OnceLock<Mutex<HashMap<u32, String>>> = OnceLock::new();
    DIRECTORY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Parses `RADIO_ID,CALLSIGN,...` rows, skipping the header and malformed lines.
pub fn parse(text: &str) -> HashMap<u32, String> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split(',');
            let id = fields.next()?.trim().parse::<u32>().ok()?;
            let call = fields.next()?.trim().trim_matches('"').to_ascii_uppercase();
            let valid = (3..=10).contains(&call.len())
                && call.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'/');
            (id > 0 && valid).then_some((id, call))
        })
        .collect()
}

/// Reloads the file when its modification time changes; parsing happens
/// outside the lock so RX lookups never wait on it.
fn refresh(path: &Path, loaded: &mut Option<SystemTime>) {
    let Ok(modified) = std::fs::metadata(path).and_then(|meta| meta.modified()) else {
        return;
    };
    if *loaded == Some(modified) {
        return;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    let calls = parse(&text);
    if calls.is_empty() {
        return;
    }
    eprintln!("DMR ID directory loaded: {} callsigns", calls.len());
    *loaded = Some(modified);
    if let Ok(mut current) = directory().lock() {
        *current = calls;
    }
}

/// Loads the directory in the background and reloads it when the file changes.
pub fn watch() {
    let Some(path) = std::env::var_os("CALLSLOT_DMR_IDS").map(PathBuf::from) else {
        return;
    };
    std::thread::spawn(move || {
        let mut loaded = None;
        loop {
            refresh(&path, &mut loaded);
            std::thread::sleep(RECHECK);
        }
    });
}

/// Callsign registered for a DMR ID, if the directory knows it.
pub fn callsign(id: u32) -> Option<String> {
    if id == 0 {
        return None;
    }
    directory().lock().ok()?.get(&id).cloned()
}

/// Adds the callsign to an active RX event that only carries a numeric source.
pub fn annotate(value: &serde_json::Value) -> Option<serde_json::Value> {
    if value["op"] != "rx" || value["active"] != true {
        return None;
    }
    if value["callsign"]
        .as_str()
        .is_some_and(|call| !call.is_empty())
    {
        return None;
    }
    let src = u32::try_from(value["src"].as_u64()?).ok()?;
    let call = callsign(src)?;
    let mut value = value.clone();
    value["callsign"] = serde_json::Value::String(call);
    Some(value)
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_radioid_rows() {
        let calls = super::parse(
            "RADIO_ID,CALLSIGN,FIRST_NAME,LAST_NAME,CITY,STATE,COUNTRY\n\
             2225715,iu3nnx,Nicola,,Venice,Veneto,Italy\n\
             bad,row\n\
             3100001,\"N0CALL\",A,B,C,D,United States\n",
        );
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[&2225715], "IU3NNX");
        assert_eq!(calls[&3100001], "N0CALL");
    }

    #[test]
    fn fills_the_callsign_of_numeric_rx_events() {
        super::directory()
            .lock()
            .unwrap()
            .insert(2225715, "IU3NNX".into());
        let event =
            serde_json::json!({"op":"rx","active":true,"src":2225715,"dst":91,"callsign":""});
        let named = super::annotate(&event).unwrap();
        assert_eq!(named["callsign"], "IU3NNX");
        assert_eq!(named["src"], 2225715);
        let unknown = serde_json::json!({"op":"rx","active":true,"src":9999999,"dst":91});
        assert!(super::annotate(&unknown).is_none());
    }

    #[test]
    fn leaves_events_with_a_callsign_alone() {
        let event = serde_json::json!({"op":"rx","active":true,"src":1,"callsign":"AB1CD"});
        assert!(super::annotate(&event).is_none());
        let end = serde_json::json!({"op":"rx","active":false});
        assert!(super::annotate(&end).is_none());
    }
}
