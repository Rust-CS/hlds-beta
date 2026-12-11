use std::hash::{BuildHasher, RandomState};
use std::net::IpAddr;

/// Stateless challenges: a keyed hash of the client IP, so spoofed
/// `getchallenge` floods cost no memory. The key changes every server start.
#[derive(Debug, Default)]
pub struct Challenges {
    key: RandomState,
}

impl Challenges {
    pub fn new() -> Self {
        Self::default()
    }

    /// Always non-negative: clients print it as unsigned and parse it back
    /// as signed, so the top bit must stay clear.
    pub fn for_ip(&self, ip: IpAddr) -> i32 {
        (self.key.hash_one(ip) & 0x7FFF_FFFF) as i32
    }

    pub fn verify(&self, ip: IpAddr, challenge: i32) -> bool {
        self.for_ip(ip) == challenge
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_per_ip_and_non_negative() {
        let c = Challenges::new();
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let b: IpAddr = "10.0.0.2".parse().unwrap();
        assert_eq!(c.for_ip(a), c.for_ip(a));
        assert_ne!(c.for_ip(a), c.for_ip(b));
        assert!(c.for_ip(a) >= 0);
        assert!(c.verify(a, c.for_ip(a)));
        assert!(!c.verify(b, c.for_ip(a)));
    }
}
