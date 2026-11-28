//! Short random session ids, used in folder names like `2026-12-03T19-05-12_a1b2c3`.

use std::collections::hash_map::RandomState;
use std::fmt;
use std::hash::{BuildHasher, Hasher};
use std::str::FromStr;

/// A 6-hex-digit session id. Unique enough for one person's sessions; not a security token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(u32);

impl SessionId {
    const MASK: u32 = 0x00FF_FFFF;

    /// A new random id (from the standard library's per-process random hash seeds).
    pub fn random() -> Self {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()),
        );
        Self((h.finish() as u32) & Self::MASK)
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:06x}", self.0)
    }
}

/// Error returned when a string is not a 6-digit hexadecimal session id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseSessionIdError(String);

impl fmt::Display for ParseSessionIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid session id {:?} (expected 6 hex digits like a1b2c3)", self.0)
    }
}

impl std::error::Error for ParseSessionIdError {}

impl FromStr for SessionId {
    type Err = ParseSessionIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let ok = s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit());
        let value = ok.then(|| u32::from_str_radix(s, 16).ok()).flatten();
        value.map(Self).ok_or_else(|| ParseSessionIdError(s.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_parse_round_trip() {
        for _ in 0..100 {
            let id = SessionId::random();
            let s = id.to_string();
            assert_eq!(s.len(), 6);
            assert_eq!(s.parse::<SessionId>().unwrap(), id);
        }
    }

    #[test]
    fn ids_differ() {
        let ids: std::collections::HashSet<_> = (0..50).map(|_| SessionId::random()).collect();
        assert!(ids.len() > 45);
    }

    #[test]
    fn rejects_bad_ids() {
        for bad in ["", "abc", "abcdefg", "zzzzzz"] {
            assert!(bad.parse::<SessionId>().is_err(), "{bad:?}");
        }
    }
}
