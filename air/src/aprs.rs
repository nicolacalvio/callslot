//! One APRS-IS TCP session for the signed-in station. The passcode lives in
//! this task's memory and is never written to the log.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

pub struct Config {
    full_call: String,
    base_call: String,
    passcode: String,
    comment: String,
    symbol_table: char,
    symbol_code: char,
    lat: f64,
    lon: f64,
    interval: Duration,
}

impl Config {
    pub fn new(
        callsign: &str,
        ssid: i8,
        passcode: &str,
        comment: &str,
        icon: &str,
        lat: f64,
        lon: f64,
        interval: Duration,
    ) -> Option<Self> {
        let base = clean_call(callsign);
        let passcode = passcode.trim().to_string();
        if base.is_empty()
            || passcode.is_empty()
            || !passcode.bytes().all(|byte| byte.is_ascii_digit())
            || passcode.len() > 5
            || ssid.unsigned_abs() > 15
            || !(lat.abs() > 0.0001 || lon.abs() > 0.0001)
        {
            return None;
        }
        let (symbol_table, symbol_code) = symbol(icon);
        let n = ssid.unsigned_abs();
        let full_call = if n == 0 {
            base.clone()
        } else {
            format!("{base}-{n}")
        };
        let comment: String = comment
            .chars()
            .filter(|ch| !ch.is_control())
            .take(40)
            .collect();
        Some(Self {
            full_call,
            base_call: base,
            passcode,
            comment,
            symbol_table,
            symbol_code,
            lat,
            lon,
            interval: if interval < Duration::from_secs(60) {
                Duration::from_secs(60)
            } else {
                interval
            },
        })
    }

    fn beacon(&self) -> String {
        let (lat, ns) = dm(self.lat, true);
        let (lon, ew) = dm(self.lon, false);
        format!(
            "{call}>APRS,TCPIP*:!{lat}{ns}{table}{lon}{ew}{code}{comment}\r\n",
            call = self.full_call,
            table = self.symbol_table,
            code = self.symbol_code,
            comment = self.comment,
        )
    }

    fn login(&self) -> String {
        format!(
            "user {} pass {} vers Callslot 0.1 filter r/{:.4}/{:.4}/100\r\n",
            self.full_call, self.passcode, self.lat, self.lon
        )
    }
}

enum Cmd {
    Message { to: String, text: String },
    Stop,
}

pub struct Handle {
    cmd: Sender<Cmd>,
    events: Receiver<serde_json::Value>,
}

impl Handle {
    pub fn start(config: Config) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (ev_tx, ev_rx) = mpsc::channel();
        thread::spawn(move || run(config, cmd_rx, ev_tx));
        Self {
            cmd: cmd_tx,
            events: ev_rx,
        }
    }

    pub fn send_message(&self, to: String, text: String) {
        let _ = self.cmd.send(Cmd::Message { to, text });
    }

    pub fn poll(&self) -> Option<serde_json::Value> {
        self.events.try_recv().ok()
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = self.cmd.send(Cmd::Stop);
    }
}

fn run(config: Config, cmd: Receiver<Cmd>, events: Sender<serde_json::Value>) {
    let Some(addr) = "rotate.aprs2.net:14580"
        .to_socket_addrs()
        .ok()
        .and_then(|mut it| it.next())
    else {
        let _ = events.send(state("down", false, "dns"));
        return;
    };
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(5)) else {
        let _ = events.send(state("down", false, "connect"));
        return;
    };
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    if stream.write_all(config.login().as_bytes()).is_err() {
        let _ = events.send(state("down", false, "connect"));
        return;
    }

    let mut buf = Vec::new();
    let mut logged = false;
    let mut next = Instant::now();
    let mut seq: u16 = 1;
    let mut failed = false;
    let mut next_position = Instant::now();
    loop {
        match cmd.try_recv() {
            Ok(Cmd::Stop) | Err(TryRecvError::Disconnected) => break,
            Ok(Cmd::Message { to, text }) => {
                if !logged {
                    let _ = events.send(message_result(false));
                } else if !write_message(&mut stream, &config, &to, &text, &mut seq) {
                    let _ = events.send(message_result(false));
                    failed = true;
                    break;
                } else {
                    let _ = events.send(message_result(true));
                }
            }
            Err(TryRecvError::Empty) => {}
        }

        let mut tmp = [0u8; 1024];
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => {
                failed = true;
                break;
            }
        }

        while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if !logged {
                let lower = line.to_ascii_lowercase();
                if lower.contains("unverified") {
                    let _ = events.send(state("down", false, "login"));
                    return;
                }
                if lower.contains("logresp") && lower.contains("verified") {
                    logged = true;
                    let _ = events.send(state("up", true, ""));
                    if stream.write_all(config.beacon().as_bytes()).is_err() {
                        failed = true;
                        break;
                    }
                    let _ = events.send(serde_json::json!({"op":"aprs","state":"beacon"}));
                    next = Instant::now() + config.interval;
                }
                continue;
            }
            if let Some((from, to, text, id)) = incoming_message(line) {
                if addressed_to_us(&to, &config) && !text.is_empty() {
                    let _ = events.send(serde_json::json!({
                        "op": "aprs",
                        "state": "inbox",
                        "from": from,
                        "text": text,
                    }));
                    if !id.is_empty() {
                        let _ = stream.write_all(ack_line(&config, &from, &id).as_bytes());
                    }
                }
            }
            if Instant::now() >= next_position {
                if let Some((from, lat, lon, table, symbol)) = incoming_position(line) {
                    let _ = events.send(serde_json::json!({
                        "op":"aprs", "state":"position", "from":from,
                        "lat":lat, "lon":lon, "table":table, "symbol":symbol,
                    }));
                    next_position = Instant::now() + Duration::from_millis(150);
                }
            }
        }
        if buf.len() > 4096 {
            break;
        }
        if failed {
            break;
        }
        if logged && Instant::now() >= next {
            if stream.write_all(config.beacon().as_bytes()).is_err() {
                break;
            }
            let _ = events.send(serde_json::json!({"op":"aprs","state":"beacon"}));
            next = Instant::now() + config.interval;
        }
    }
    if logged || failed {
        let _ = events.send(state("down", false, "closed"));
    }
}

fn write_message(
    stream: &mut TcpStream,
    config: &Config,
    to: &str,
    text: &str,
    seq: &mut u16,
) -> bool {
    let to = pad_call(to);
    if to.trim().is_empty() {
        return false;
    }
    let text: String = text
        .chars()
        .filter(|ch| !ch.is_control())
        .take(67)
        .collect();
    if text.is_empty() {
        return false;
    }
    let id = format!("{:02}", *seq % 100);
    *seq = seq.wrapping_add(1);
    let line = format!("{}>APRS,TCPIP*::{to}:{text}{{{id}\r\n", config.full_call);
    stream.write_all(line.as_bytes()).is_ok()
}

fn ack_line(config: &Config, from: &str, id: &str) -> String {
    let to = pad_call(from);
    let id: String = id
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .take(5)
        .collect();
    format!("{}>APRS,TCPIP*::{to}:ack{id}\r\n", config.full_call)
}

fn incoming_message(line: &str) -> Option<(String, String, String, String)> {
    if line.starts_with('#') {
        return None;
    }
    let (from, rest) = line.split_once('>')?;
    let body = rest.split_once(':')?.1;
    let body = body.strip_prefix(':')?;
    if body.len() < 10 || !body.as_bytes().get(9).is_some_and(|b| *b == b':') {
        return None;
    }
    let to = body.get(..9)?.trim().to_string();
    let mut text = body.get(10..)?.trim().to_string();
    if text.starts_with("ack") || text.starts_with("rej") {
        return None;
    }
    let mut id = String::new();
    if let Some(pos) = text.rfind('{') {
        if text.len() - pos <= 6 {
            id = text[pos + 1..].trim().to_string();
            text.truncate(pos);
        }
    }
    let from = from.trim().to_string();
    if from.is_empty() || to.is_empty() {
        return None;
    }
    Some((from, to, text, id))
}

// APRS 1.0.1 chapters 8 and 9, https://www.aprs.org/doc/APRS101.PDF
fn incoming_position(line: &str) -> Option<(&str, f64, f64, char, char)> {
    let (from, rest) = line.split_once('>')?;
    if !(1..=9).contains(&from.len())
        || !from
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return None;
    }
    let body = rest.split_once(':')?.1.as_bytes();
    let offset = match body.first()? {
        b'!' | b'=' => 1,
        b'/' | b'@' => 8,
        _ => return None,
    };
    let data = body.get(offset..)?;
    let uncompressed = matches!(data.get(7), Some(b'N' | b'S'))
        && matches!(data.get(17), Some(b'E' | b'W'))
        && data.get(4) == Some(&b'.')
        && data.get(14) == Some(&b'.');
    let (lat, lon, table, symbol) = if uncompressed {
        (
            degrees_minutes(data.get(..8)?, 2, b'N', b'S')?,
            degrees_minutes(data.get(9..18)?, 3, b'E', b'W')?,
            *data.get(8)?,
            *data.get(18)?,
        )
    } else {
        let table = *data.first()?;
        if !(table == b'/' || table == b'\\' || table.is_ascii_alphanumeric()) {
            return None;
        }
        (
            90.0 - base91(data.get(1..5)?)? / 380_926.0,
            -180.0 + base91(data.get(5..9)?)? / 190_463.0,
            table,
            *data.get(9)?,
        )
    };
    if !(-90.0..=90.0).contains(&lat)
        || !(-180.0..=180.0).contains(&lon)
        || !table.is_ascii_graphic()
        || !symbol.is_ascii_graphic()
    {
        return None;
    }
    Some((from, lat, lon, char::from(table), char::from(symbol)))
}

fn degrees_minutes(data: &[u8], deg: usize, positive: u8, negative: u8) -> Option<f64> {
    let (hemisphere, body) = data.split_last()?;
    let (degrees, minutes) = body.split_at_checked(deg)?;
    if !degrees.iter().all(u8::is_ascii_digit)
        || minutes.len() != 5
        || minutes[2] != b'.'
        || ![0, 1, 3, 4]
            .into_iter()
            .all(|i| minutes[i].is_ascii_digit())
    {
        return None;
    }
    let degrees = std::str::from_utf8(degrees).ok()?.parse::<f64>().ok()?;
    let minutes = std::str::from_utf8(minutes).ok()?.parse::<f64>().ok()?;
    if minutes >= 60.0 {
        return None;
    }
    let sign = match *hemisphere {
        ch if ch == positive => 1.0,
        ch if ch == negative => -1.0,
        _ => return None,
    };
    Some(sign * (degrees + minutes / 60.0))
}

fn base91(bytes: &[u8]) -> Option<f64> {
    bytes.iter().try_fold(0.0, |value, byte| {
        (33..=123)
            .contains(byte)
            .then(|| value * 91.0 + f64::from(byte - 33))
    })
}

fn addressed_to_us(to: &str, config: &Config) -> bool {
    let to = to.trim().to_ascii_uppercase();
    to == config.full_call.to_ascii_uppercase() || to == config.base_call.to_ascii_uppercase()
}

fn pad_call(call: &str) -> String {
    let call: String = call
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-')
        .take(9)
        .collect();
    format!("{call:<9}")
}

fn state(name: &str, ok: bool, detail: &str) -> serde_json::Value {
    serde_json::json!({"op":"aprs","state":name,"ok":ok,"detail":detail})
}

fn message_result(ok: bool) -> serde_json::Value {
    serde_json::json!({"op":"aprs","state":"message","ok":ok})
}

fn clean_call(call: &str) -> String {
    call.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .take(6)
        .collect::<String>()
        .to_ascii_uppercase()
}

fn symbol(icon: &str) -> (char, char) {
    match icon {
        "dx" => ('/', 'y'),
        "star" => ('/', '*'),
        "plane" => ('/', '\''),
        "car" => ('/', '>'),
        _ => ('/', '-'),
    }
}

fn dm(value: f64, lat: bool) -> (String, char) {
    let hemi = if lat {
        if value >= 0.0 {
            'N'
        } else {
            'S'
        }
    } else if value >= 0.0 {
        'E'
    } else {
        'W'
    };
    let value = value.abs();
    let deg = value.floor() as u32;
    let minutes = (value - f64::from(deg)) * 60.0;
    let text = if lat {
        format!("{deg:02}{minutes:05.2}")
    } else {
        format!("{deg:03}{minutes:05.2}")
    };
    (text, hemi)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_aprs_station_positions_and_rejects_invalid_coordinates() {
        assert_eq!(
            incoming_position("IU3NNX-5>APRS,TCPIP*:!4530.00N/00900.00E>"),
            Some(("IU3NNX-5", 45.5, 9.0, '/', '>'))
        );
        assert_eq!(
            incoming_position("AB1CD>APRS:/111830z4530.00S\\00900.00W-"),
            Some(("AB1CD", -45.5, -9.0, '\\', '-'))
        );
        let (_, lat, lon, table, symbol) = incoming_position("AB1CD>APRS:!/5L!!<*e7>7P[").unwrap();
        assert!((lat - 49.5).abs() < 0.1 && (lon + 72.75).abs() < 0.1);
        assert_eq!((table, symbol), ('/', '>'));
        assert!(incoming_position("AB1CD>APRS:!4560.00N/00900.00E>").is_none());
        assert!(incoming_position("AB1CD>APRS::TEST     :hello").is_none());
        assert!(incoming_position("AB1CD>APRS:!").is_none());
    }

    #[test]
    fn beacon_carries_position_and_not_the_passcode() {
        let cfg = Config::new(
            "iu3nnx",
            -5,
            "12345",
            "desk",
            "car",
            45.5,
            9.0,
            Duration::from_secs(300),
        )
        .unwrap();
        let line = cfg.beacon();
        assert!(line.starts_with("IU3NNX-5>APRS,TCPIP*:!4530.00N/00900.00E>desk"));
        assert!(!line.contains("12345"));
        assert!(cfg.login().contains("12345"));
        assert!(!cfg.beacon().contains("12345"));
    }

    #[test]
    fn no_config_without_passcode_or_position() {
        assert!(Config::new(
            "IU3NNX",
            -5,
            "",
            "x",
            "mic",
            45.0,
            9.0,
            Duration::from_secs(60)
        )
        .is_none());
        assert!(Config::new(
            "IU3NNX",
            -5,
            "1",
            "x",
            "mic",
            0.0,
            0.0,
            Duration::from_secs(60)
        )
        .is_none());
    }

    #[test]
    fn parses_a_message_addressed_to_the_station() {
        let (from, to, text, id) =
            incoming_message("IZ2AAA>APRS,TCPIP*::IU3NNX   :ciao{07").unwrap();
        assert_eq!(from, "IZ2AAA");
        assert_eq!(to, "IU3NNX");
        assert_eq!(text, "ciao");
        assert_eq!(id, "07");
        assert!(incoming_message("# logresp IU3NNX verified").is_none());
    }
}
