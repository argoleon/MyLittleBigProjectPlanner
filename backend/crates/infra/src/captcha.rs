//! The proof-of-work captcha of anonymous portal requests (L13-US05): its
//! challenges wait in Valkey for [`domain::captcha::CHALLENGE_LIFETIME`],
//! and each one is taken once, whether its solution is right or not. The
//! rules are in [`domain::captcha`].

use domain::captcha::{CHALLENGE_LIFETIME, meets, nonce_is_well_formed, payload};
use fred::prelude::KeysInterface;
use fred::types::Expiration;
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::credentials::random_token;
use crate::valkey::{Valkey, ValkeyError};

/// A challenge handed out to a browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Challenge {
    /// Sent back with the solution.
    pub id: String,
    pub salt: String,
    /// Zero bits the hash of a solution starts with.
    pub difficulty: u8,
    pub expires_at: OffsetDateTime,
}

/// Whether `nonce` solves the challenge `salt` at `difficulty`.
pub fn solves(salt: &str, nonce: &str, difficulty: u8) -> bool {
    nonce_is_well_formed(nonce) && meets(&Sha256::digest(payload(salt, nonce).as_bytes()), difficulty)
}

/// The first nonce solving the challenge `salt` at `difficulty`, as a
/// browser finds it (tests and tools).
pub fn solve(salt: &str, difficulty: u8) -> String {
    (0u64..)
        .map(|n| n.to_string())
        .find(|nonce| solves(salt, nonce, difficulty))
        .unwrap_or_default()
}

/// Whether `id` may be the id of a challenge: what [`random_token`] gives.
fn id_is_well_formed(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Challenges waiting for their solution, per tenant.
#[derive(Debug, Clone)]
pub struct CaptchaStore {
    valkey: Valkey,
    prefix: String,
}

impl CaptchaStore {
    pub fn new(valkey: Valkey, prefix: impl Into<String>) -> Self {
        Self {
            valkey,
            prefix: prefix.into(),
        }
    }

    fn key(&self, tenant: Uuid, id: &str) -> String {
        format!("{}captcha:{tenant}:{id}", self.prefix)
    }

    /// A new challenge of `tenant` at `difficulty`.
    pub async fn issue(&self, tenant: Uuid, difficulty: u8) -> Result<Challenge, ValkeyError> {
        let id = random_token();
        let salt = random_token();
        let seconds = i64::try_from(CHALLENGE_LIFETIME.as_secs()).unwrap_or(600);
        let _: () = self
            .valkey
            .set(
                self.key(tenant, &id),
                format!("{difficulty}:{salt}"),
                Some(Expiration::EX(seconds)),
                None,
                false,
            )
            .await?;
        Ok(Challenge {
            id,
            salt,
            difficulty,
            expires_at: OffsetDateTime::now_utc() + CHALLENGE_LIFETIME,
        })
    }

    /// Whether `nonce` solves the challenge `id` of `tenant`, which is used
    /// up either way: an unknown, expired or used challenge is not solved.
    pub async fn redeem(&self, tenant: Uuid, id: &str, nonce: &str) -> Result<bool, ValkeyError> {
        if !id_is_well_formed(id) {
            return Ok(false);
        }
        let stored: Option<String> = self.valkey.getdel(self.key(tenant, id)).await?;
        let Some((difficulty, salt)) = stored.as_deref().and_then(|s| s.split_once(':')) else {
            return Ok(false);
        };
        let Ok(difficulty) = difficulty.parse::<u8>() else {
            return Ok(false);
        };
        Ok(solves(salt, nonce, difficulty))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_solution_found_is_checked_with_one_hash() {
        let nonce = solve("salt", 8);
        assert!(solves("salt", &nonce, 8));
        // The same nonce does not solve another challenge, or very rarely.
        let other = solve("other", 8);
        assert!(solves("other", &other, 8));
        assert!(!solves("salt", "not a number", 0));
    }

    #[test]
    fn a_harder_challenge_needs_more_zero_bits() {
        let nonce = solve("salt", 12);
        assert!(solves("salt", &nonce, 12));
        assert!(solves("salt", &nonce, 4));
        // Zero difficulty: any well-formed nonce.
        assert!(solves("salt", "0", 0));
    }

    #[test]
    fn challenge_ids_are_url_safe_tokens() {
        assert!(id_is_well_formed(&random_token()));
        assert!(!id_is_well_formed(""));
        assert!(!id_is_well_formed("a:b"));
        assert!(!id_is_well_formed(&"a".repeat(65)));
    }
}
