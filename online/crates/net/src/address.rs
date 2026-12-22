use claudius_protocol::DEFAULT_PORT;
use std::net::Ipv6Addr;

/// Where the player wants to go: `host`, `host:port` or `claudius://host:port#spki=<hex>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub host: String,
    pub port: u16,
    /// SHA-256 of the key that the server must have.
    pub pin: Option<[u8; 32]>,
}

impl Address {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = match text.get(..11) {
            Some(scheme) if scheme.eq_ignore_ascii_case("claudius://") => &text[11..],
            _ => text,
        };
        let (place, pin) = match text.split_once('#') {
            // a damaged pin must not turn into no pin at all
            Some((place, fragment)) => (place, Some(parse_hex(fragment.strip_prefix("spki=")?)?)),
            None => (text, None),
        };
        let place = place.strip_suffix('/').unwrap_or(place);
        let (host, port) = if let Some(rest) = place.strip_prefix('[') {
            let (host, rest) = rest.split_once(']')?;
            host.parse::<Ipv6Addr>().ok()?;
            (host, if rest.is_empty() { None } else { Some(rest.strip_prefix(':')?) })
        } else if place.parse::<Ipv6Addr>().is_ok() {
            (place, None)
        } else {
            match place.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (place, None),
            }
        };
        let port = match port {
            Some(port) if port.bytes().all(|b| b.is_ascii_digit()) => port.parse().ok().filter(|&port| port != 0)?,
            Some(_) => return None,
            None => DEFAULT_PORT,
        };
        let is_valid = |b: u8| b.is_ascii_alphanumeric() || b"-._:".contains(&b);
        let is_name = !host.is_empty() && host.len() <= 253 && host.bytes().all(is_valid);
        is_name.then(|| Address { host: host.to_ascii_lowercase(), port, pin })
    }

    /// Name of the server in the list of known ones.
    pub fn key(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

pub fn parse_hex(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0; 32];
    for (byte, digits) in bytes.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
    }
    Some(bytes)
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_every_form() {
        let pin = [0xab; 32];
        let hex = to_hex(&pin);
        for (text, host, port, expected) in [
            ("example.org", "example.org", DEFAULT_PORT, None),
            (" Example.ORG:1234 ", "example.org", 1234, None),
            ("127.0.0.1:80", "127.0.0.1", 80, None),
            ("::1", "::1", DEFAULT_PORT, None),
            ("[::1]", "::1", DEFAULT_PORT, None),
            ("[::1]:99", "::1", 99, None),
            ("claudius://example.org/", "example.org", DEFAULT_PORT, None),
            (&format!("claudius://example.org:5#spki={hex}"), "example.org", 5, Some(pin)),
            (&format!("CLAUDIUS://[::1]:5/#spki={}", hex.to_uppercase()), "::1", 5, Some(pin)),
        ] {
            assert_eq!(Address::parse(text), Some(Address { host: host.into(), port, pin: expected }), "{text}");
        }
        assert_eq!(Address::parse("[::1]:99").unwrap().key(), "[::1]:99");
        assert_eq!(Address::parse("A.b").unwrap().key(), format!("a.b:{DEFAULT_PORT}"));
    }

    #[test]
    fn refuses_nonsense() {
        let short_pin = format!("claudius://a#spki={}", &to_hex(&[1; 32])[1..]);
        for text in [
            "",
            " ",
            ":",
            "a:",
            "a:0",
            "a:65536",
            "a:+5",
            "a:b",
            "a:1:2",
            "[::1",
            "[::1]5",
            "[a]:5",
            "http://a",
            "a b",
            "ñ.org",
            "claudius://",
            "claudius://a#",
            "claudius://a#key=1",
            "a#spki=",
            &short_pin,
            "€€€€€€€€",
        ] {
            assert_eq!(Address::parse(text), None, "{text:?}");
        }
    }
}
