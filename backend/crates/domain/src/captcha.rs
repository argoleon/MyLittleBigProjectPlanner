//! The self-hosted proof-of-work captcha of anonymous portal requests
//! (specification §11, L13-US05).
//!
//! The server hands out a challenge: a random salt and a difficulty, kept
//! for [`CHALLENGE_LIFETIME`] and usable once. The browser looks for a
//! nonce, a decimal number, such that SHA-256 of `"{salt}:{nonce}"` starts
//! with at least `difficulty` zero bits (hashcash): about `2^difficulty`
//! hashes, a second or so in a browser, then sends it with the request.
//! Checking it takes one hash. Nothing is asked of the person, so the
//! captcha needs no image or puzzle and is accessible as it is.
//!
//! The hashing itself lives where the I/O does (`infra::captcha`); here are
//! the rules.

use std::time::Duration;

/// Zero bits a solution's hash starts with: about 260,000 hashes.
pub const DEFAULT_DIFFICULTY: u8 = 18;

/// Highest difficulty: anything above takes minutes in a browser.
pub const MAX_DIFFICULTY: u8 = 24;

/// How long a challenge waits for its solution.
pub const CHALLENGE_LIFETIME: Duration = Duration::from_secs(10 * 60);

/// Longest nonce: a `u64` in decimal.
pub const MAX_NONCE_LEN: usize = 20;

/// What is hashed for the `nonce` of the challenge `salt`.
pub fn payload(salt: &str, nonce: &str) -> String {
    format!("{salt}:{nonce}")
}

/// Whether `nonce` is shaped as a solution: 1 to 20 decimal digits.
pub fn nonce_is_well_formed(nonce: &str) -> bool {
    !nonce.is_empty() && nonce.len() <= MAX_NONCE_LEN && nonce.bytes().all(|b| b.is_ascii_digit())
}

/// Number of zero bits `hash` starts with.
pub fn leading_zero_bits(hash: &[u8]) -> u32 {
    let mut bits = 0;
    for byte in hash {
        if *byte == 0 {
            bits += 8;
        } else {
            return bits + byte.leading_zeros();
        }
    }
    bits
}

/// Whether `hash`, the SHA-256 of the payload, meets `difficulty`.
pub fn meets(hash: &[u8], difficulty: u8) -> bool {
    leading_zero_bits(hash) >= u32::from(difficulty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_bits_are_counted_across_bytes() {
        assert_eq!(leading_zero_bits(&[0xff, 0x00]), 0);
        assert_eq!(leading_zero_bits(&[0x7f]), 1);
        assert_eq!(leading_zero_bits(&[0x00, 0x01]), 15);
        assert_eq!(leading_zero_bits(&[0x00, 0x00, 0x20]), 18);
        assert_eq!(leading_zero_bits(&[0x00, 0x00]), 16);
        assert_eq!(leading_zero_bits(&[]), 0);
    }

    #[test]
    fn a_hash_meets_the_difficulty_with_at_least_as_many_zero_bits() {
        assert!(meets(&[0x00, 0x00, 0x20], 18));
        assert!(meets(&[0x00, 0x00, 0x20], 17));
        assert!(!meets(&[0x00, 0x00, 0x40], 18));
        assert!(meets(&[0xff], 0));
    }

    #[test]
    fn a_nonce_is_a_decimal_number() {
        assert!(nonce_is_well_formed("0"));
        assert!(nonce_is_well_formed("18446744073709551615"));
        assert!(!nonce_is_well_formed(""));
        assert!(!nonce_is_well_formed("184467440737095516150"));
        assert!(!nonce_is_well_formed("-1"));
        assert!(!nonce_is_well_formed("1e5"));
        assert!(!nonce_is_well_formed(" 12"));
    }

    #[test]
    fn the_payload_joins_salt_and_nonce() {
        assert_eq!(payload("abc", "42"), "abc:42");
    }

    #[test]
    fn the_default_difficulty_stays_within_reach_of_a_browser() {
        const { assert!(DEFAULT_DIFFICULTY <= MAX_DIFFICULTY) };
        assert_eq!(CHALLENGE_LIFETIME.as_secs(), 600);
    }
}
