use chrono::{DateTime, SecondsFormat, Utc};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::Mutex;
use std::time::SystemTime;

pub struct UsageLog(Mutex<File>);

impl UsageLog {
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path)?;
        if file.metadata()?.len() == 0 {
            file.write_all(b"timestamp_utc,callsign\n")?;
        }
        Ok(Self(Mutex::new(file)))
    }

    pub fn record(&self, at: SystemTime, callsign: &str) -> io::Result<()> {
        let callsign = callsign.trim().to_ascii_uppercase();
        // Keep each callsign to a single safe CSV cell, including in spreadsheets.
        let valid = (1..=16).contains(&callsign.len())
            && callsign
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            && callsign
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-'));
        let callsign = if valid { &callsign } else { "UNKNOWN" };
        let timestamp = DateTime::<Utc>::from(at).to_rfc3339_opts(SecondsFormat::Secs, true);
        let row = format!("{timestamp},{callsign}\n");
        self.0
            .lock()
            .map_err(|_| io::Error::other("usage log lock poisoned"))?
            .write_all(row.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn appends_timestamp_and_callsign_and_keeps_one_header() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("callslot-usage-{}-{nonce}.csv", std::process::id()));
        let at = UNIX_EPOCH + Duration::from_secs(86_400 + 3_661);
        let log = UsageLog::open(&path).unwrap();
        log.record(at, " iu3nnx/p ").unwrap();
        drop(log);
        let log = UsageLog::open(&path).unwrap();
        log.record(at, "=FORMULA(1,2)\r\n").unwrap();
        drop(log);
        let csv = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            csv,
            "timestamp_utc,callsign\n1970-01-02T01:01:01Z,IU3NNX/P\n1970-01-02T01:01:01Z,UNKNOWN\n",
        );
    }
}
