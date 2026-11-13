const DATA: &str = include_str!("../radio_catalog.tsv");

pub struct Entry<'a> {
    pub id: u32,
    pub protocol: &'a str,
    pub name: &'a str,
    pub host: &'a str,
    pub port: u16,
    pub target: &'a str,
}

pub fn entries() -> impl Iterator<Item = Entry<'static>> {
    DATA.lines().filter_map(|line| {
        let mut fields = line.split('\t');
        Some(Entry {
            id: fields.next()?.parse().ok()?,
            protocol: fields.next()?,
            name: fields.next()?,
            host: fields.next()?,
            port: fields.next()?.parse().ok()?,
            target: fields.next().unwrap_or_default(),
        })
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub fn allows(protocol: &str, host: &str, port: u16, target: &str) -> bool {
    entries().any(|entry| {
        entry.protocol == protocol
            && entry.host.eq_ignore_ascii_case(host)
            && entry.port == port
            && entry.target == target
    })
}

pub fn talkgroups() -> impl Iterator<Item = (u32, &'static str)> {
    DATA.lines().filter_map(|line| {
        let mut fields = line.splitn(3, '\t');
        let number = fields.next()?.parse().ok()?;
        (fields.next()? == "tg").then_some((number, fields.next()?))
    })
}
