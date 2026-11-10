//! Maidenhead locator to the centre of the square.

pub fn locator_center(text: &str) -> Option<(f64, f64)> {
    let raw = text.trim();
    if raw.is_empty() || raw.len() > 8 || raw.len() < 4 || raw.len() % 2 != 0 {
        return None;
    }
    let bytes: Vec<u8> = raw.bytes().map(|b| b.to_ascii_uppercase()).collect();
    if !(bytes[0].is_ascii_uppercase()
        && bytes[1].is_ascii_uppercase()
        && bytes[2].is_ascii_digit()
        && bytes[3].is_ascii_digit())
    {
        return None;
    }
    let mut lon = f64::from(bytes[0] - b'A') * 20.0 - 180.0;
    let mut lat = f64::from(bytes[1] - b'A') * 10.0 - 90.0;
    lon += f64::from(bytes[2] - b'0') * 2.0;
    lat += f64::from(bytes[3] - b'0');
    let mut lon_size = 2.0;
    let mut lat_size = 1.0;
    if bytes.len() >= 6 {
        if !(bytes[4].is_ascii_uppercase() && bytes[5].is_ascii_uppercase()) {
            return None;
        }
        lon += f64::from(bytes[4] - b'A') * (2.0 / 24.0);
        lat += f64::from(bytes[5] - b'A') * (1.0 / 24.0);
        lon_size = 2.0 / 24.0;
        lat_size = 1.0 / 24.0;
    }
    if bytes.len() >= 8 {
        if !(bytes[6].is_ascii_digit() && bytes[7].is_ascii_digit()) {
            return None;
        }
        lon += f64::from(bytes[6] - b'0') * lon_size / 10.0;
        lat += f64::from(bytes[7] - b'0') * lat_size / 10.0;
        lon_size /= 10.0;
        lat_size /= 10.0;
    }
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    Some((lat + lat_size / 2.0, lon + lon_size / 2.0))
}

#[cfg(test)]
mod tests {
    use super::locator_center;

    #[test]
    fn known_squares() {
        let (lat, lon) = locator_center("JN45").unwrap();
        assert!((lat - 45.5).abs() < 1e-9);
        assert!((lon - 9.0).abs() < 1e-9);

        let (lat, lon) = locator_center("io91").unwrap();
        assert!((lat - 51.5).abs() < 1e-9);
        assert!((lon - -1.0).abs() < 1e-9);

        let (lat, lon) = locator_center("JN45nk").unwrap();
        assert!((lat - 45.4375).abs() < 1e-9);
        assert!((lon - 9.125).abs() < 1e-9);
    }

    #[test]
    fn rejects_blank_and_nonsense() {
        assert!(locator_center("").is_none());
        assert!(locator_center("12").is_none());
        assert!(locator_center("J45N").is_none());
        assert!(locator_center("JN45N").is_none());
    }
}
