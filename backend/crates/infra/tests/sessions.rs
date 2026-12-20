//! Integration tests on a real Valkey: sessions and rate limits. Each test
//! uses its own key prefix (`testkit::valkey`).

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use fred::prelude::KeysInterface;
use infra::id::new_id;
use infra::rate_limit::RateLimiter;
use infra::sessions::{SessionLifetime, SessionStage, SessionStore};

const LONG: SessionLifetime = SessionLifetime {
    idle: Duration::from_secs(600),
    max_age: Duration::from_secs(3600),
};

async fn store(lifetime: SessionLifetime) -> (SessionStore, infra::valkey::Valkey, String) {
    let (valkey, prefix) = testkit::valkey().await;
    (
        SessionStore::new(valkey.clone(), prefix.clone(), lifetime),
        valkey,
        prefix,
    )
}

#[tokio::test]
async fn a_session_is_found_by_its_token_and_stored_under_its_hash() {
    let (store, valkey, prefix) = store(LONG).await;
    let (account, tenant) = (new_id(), new_id());
    let created = store.create(account, tenant).await.unwrap();

    let found = store.get(&created.token).await.unwrap().unwrap();
    assert_eq!(found, created.session);
    assert_eq!((found.account_id, found.tenant_id), (account, tenant));
    assert_ne!(found.csrf_token, created.token);
    assert!(store.get("not-a-token").await.unwrap().is_none());

    let raw: i64 = valkey
        .exists(format!("{prefix}session:{}", created.token))
        .await
        .unwrap();
    assert_eq!(raw, 0, "the token itself is never a key");
    let hashed: i64 = valkey
        .exists(format!(
            "{prefix}session:{}",
            infra::credentials::token_hash_hex(&created.token)
        ))
        .await
        .unwrap();
    assert_eq!(hashed, 1);
}

#[tokio::test]
async fn a_session_ends_after_its_idle_time_unless_used() {
    let (store, _, _) = store(SessionLifetime {
        idle: Duration::from_secs(2),
        max_age: Duration::from_secs(3600),
    })
    .await;
    let used = store.create(new_id(), new_id()).await.unwrap();
    let unused = store.create(new_id(), new_id()).await.unwrap();

    for _ in 0..3 {
        tokio::time::sleep(Duration::from_millis(900)).await;
        assert!(store.get(&used.token).await.unwrap().is_some(), "use extends it");
    }
    assert!(
        store.get(&unused.token).await.unwrap().is_none(),
        "idle for 2.7 s"
    );
}

#[tokio::test]
async fn a_session_ends_at_its_maximum_age_even_when_used() {
    let (store, _, _) = store(SessionLifetime {
        idle: Duration::from_secs(600),
        max_age: Duration::from_secs(1),
    })
    .await;
    let created = store.create(new_id(), new_id()).await.unwrap();
    assert!(store.get(&created.token).await.unwrap().is_some());
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert!(store.get(&created.token).await.unwrap().is_none());
}

#[tokio::test]
async fn sign_out_ends_one_session_and_a_reset_ends_all_of_the_account() {
    let (store, _, _) = store(LONG).await;
    let (account, other) = (new_id(), new_id());
    let first = store.create(account, new_id()).await.unwrap();
    let second = store.create(account, new_id()).await.unwrap();
    let third = store.create(account, new_id()).await.unwrap();
    let others = store.create(other, new_id()).await.unwrap();

    store.delete(&first.token).await.unwrap();
    assert!(store.get(&first.token).await.unwrap().is_none());
    assert!(store.get(&second.token).await.unwrap().is_some());
    store.delete(&first.token).await.unwrap();

    assert_eq!(store.delete_all(account).await.unwrap(), 2);
    assert!(store.get(&second.token).await.unwrap().is_none());
    assert!(store.get(&third.token).await.unwrap().is_none());
    assert!(
        store.get(&others.token).await.unwrap().is_some(),
        "other accounts keep their sessions"
    );
    assert_eq!(store.delete_all(account).await.unwrap(), 0);
}

#[tokio::test]
async fn rate_limits_count_hits_in_a_fixed_window() {
    let (valkey, prefix) = testkit::valkey().await;
    let limiter = RateLimiter::new(valkey, prefix);
    let window = Duration::from_secs(60);

    assert_eq!(limiter.count("sign-in:a").await.unwrap(), 0);
    for expected in 1..=5 {
        assert_eq!(limiter.hit("sign-in:a", window).await.unwrap(), expected);
    }
    assert_eq!(limiter.count("sign-in:a").await.unwrap(), 5);
    assert_eq!(
        limiter.count("sign-in:b").await.unwrap(),
        0,
        "counters are separate"
    );
    let retry = limiter.retry_after("sign-in:a").await.unwrap();
    assert!(retry > Duration::from_secs(50) && retry <= window, "{retry:?}");

    limiter.clear("sign-in:a").await.unwrap();
    assert_eq!(limiter.count("sign-in:a").await.unwrap(), 0);
}

#[tokio::test]
async fn tries_are_taken_before_they_are_checked_and_given_back() {
    let (valkey, prefix) = testkit::valkey().await;
    let limiter = RateLimiter::new(valkey.clone(), prefix.clone());
    let window = Duration::from_secs(60);
    // Taken at once, as by requests in flight together: 3 of 10 get one.
    let mut takes = tokio::task::JoinSet::new();
    for _ in 0..10 {
        let limiter = limiter.clone();
        takes.spawn(async move { limiter.take("verify", window, 3).await.unwrap() });
    }
    let mut taken = 0;
    while let Some(got) = takes.join_next().await {
        taken += usize::from(got.unwrap());
    }
    assert_eq!(taken, 3);
    // A try that does not count is given back, never below zero.
    limiter.clear("verify").await.unwrap();
    assert!(limiter.take("verify", window, 1).await.unwrap());
    assert!(!limiter.take("verify", window, 1).await.unwrap());
    limiter.release("verify").await.unwrap();
    limiter.release("verify").await.unwrap();
    assert_eq!(limiter.count("verify").await.unwrap(), 0);
    // A window gone is not recreated without expiry.
    limiter.release("gone").await.unwrap();
    let ttl: i64 = valkey.ttl(format!("{prefix}rate:gone")).await.unwrap();
    assert_eq!(ttl, -2, "no key");
}

#[tokio::test]
async fn a_rate_limit_window_does_not_slide_with_new_hits() {
    let (valkey, prefix) = testkit::valkey().await;
    let limiter = RateLimiter::new(valkey, prefix);
    let window = Duration::from_secs(1);
    limiter.hit("ip", window).await.unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    limiter.hit("ip", window).await.unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(
        limiter.count("ip").await.unwrap(),
        0,
        "the window started at the first hit"
    );
}

#[tokio::test]
async fn a_session_waiting_for_its_second_factor_is_short_lived() {
    let (store, valkey, prefix) = store(LONG).await;
    let pending = store
        .create_staged(new_id(), new_id(), SessionStage::MfaChallenge)
        .await
        .unwrap();
    assert_eq!(pending.session.stage, SessionStage::MfaChallenge);
    let found = store.get(&pending.token).await.unwrap().unwrap();
    assert_eq!(found.stage, SessionStage::MfaChallenge);
    let lifetime = (found.expires_at - found.created_at).whole_seconds();
    assert_eq!(lifetime, 300, "5 minutes, not the configured hour");
    let key = format!(
        "{prefix}session:{}",
        infra::credentials::token_hash_hex(&pending.token)
    );
    let ttl: i64 = valkey.ttl(&key).await.unwrap();
    assert!((1..=300).contains(&ttl), "{ttl}");

    let enrolling = store
        .create_staged(new_id(), new_id(), SessionStage::MfaEnrollment)
        .await
        .unwrap();
    assert_eq!(
        (enrolling.session.expires_at - enrolling.session.created_at).whole_seconds(),
        900
    );
    let complete = store.create(new_id(), new_id()).await.unwrap();
    assert_eq!(complete.session.stage, SessionStage::Complete);
}

#[tokio::test]
async fn sessions_stored_before_stages_existed_are_complete() {
    let (store, valkey, prefix) = store(LONG).await;
    let created = store.create(new_id(), new_id()).await.unwrap();
    let key = format!(
        "{prefix}session:{}",
        infra::credentials::token_hash_hex(&created.token)
    );
    let mut json: serde_json::Value =
        serde_json::from_str(&valkey.get::<String, _>(&key).await.unwrap()).unwrap();
    json.as_object_mut().unwrap().remove("stage");
    let _: () = valkey
        .set(&key, json.to_string(), None, None, false)
        .await
        .unwrap();
    assert_eq!(
        store.get(&created.token).await.unwrap().unwrap().stage,
        SessionStage::Complete
    );
}

#[tokio::test]
async fn a_request_records_the_device_and_the_activity_at_most_once_a_minute() {
    let (store, _, _) = store(LONG).await;
    let created = store.create(new_id(), new_id()).await.unwrap();
    assert_eq!(created.session.user_agent, None);
    let signed_in = created.session.last_seen_at.unwrap();

    let touched = store
        .touch(&created.token, Some("  Firefox/133.0 "))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        touched.user_agent.as_deref(),
        Some("Firefox/133.0"),
        "a new device is written at once"
    );
    let stored = store.get(&created.token).await.unwrap().unwrap();
    assert_eq!(stored.user_agent.as_deref(), Some("Firefox/133.0"));
    assert!(stored.last_seen_at.unwrap() >= signed_in);

    // Within the minute, the same device: nothing written.
    let again = store
        .touch(&created.token, Some("Firefox/133.0"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(again.last_seen_at, stored.last_seen_at);
    // Without a header, the device stays.
    let anonymous = store.touch(&created.token, None).await.unwrap().unwrap();
    assert_eq!(anonymous.user_agent.as_deref(), Some("Firefox/133.0"));
    assert!(
        store
            .touch("not-a-token", Some("Firefox/133.0"))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn sessions_are_listed_and_revoked_by_their_public_id() {
    let (store, valkey, prefix) = store(LONG).await;
    let (account, someone_else, tenant) = (new_id(), new_id(), new_id());
    let first = store.create(account, tenant).await.unwrap();
    let second = store.create(account, new_id()).await.unwrap();
    let foreign = store.create(someone_else, tenant).await.unwrap();

    let listed = store.list(account).await.unwrap();
    let mut ids: Vec<&str> = listed.iter().map(|l| l.id.as_str()).collect();
    ids.sort_unstable();
    let mut expected = [
        SessionStore::id_of(&first.token),
        SessionStore::id_of(&second.token),
    ];
    expected.sort_unstable();
    assert_eq!(ids, expected);
    for listed in &listed {
        assert_eq!(listed.id.len(), 32);
        assert_ne!(listed.id, first.token, "the id is not the token");
        let raw: i64 = valkey
            .exists(format!("{prefix}session:{}", listed.id))
            .await
            .unwrap();
        assert_eq!(raw, 0, "nor the storage key");
    }

    // Another account's id ends nothing.
    assert!(
        !store
            .delete_by_id(account, &SessionStore::id_of(&foreign.token))
            .await
            .unwrap()
    );
    assert!(store.get(&foreign.token).await.unwrap().is_some());

    assert!(
        store
            .delete_by_id(account, &SessionStore::id_of(&second.token))
            .await
            .unwrap()
    );
    assert!(store.get(&second.token).await.unwrap().is_none());
    assert!(store.get(&first.token).await.unwrap().is_some());
    assert_eq!(store.list(account).await.unwrap().len(), 1);
    assert!(
        !store
            .delete_by_id(account, &SessionStore::id_of(&second.token))
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn other_sessions_end_and_the_kept_one_stays() {
    let (store, _, _) = store(LONG).await;
    let (account, someone_else) = (new_id(), new_id());
    let kept = store.create(account, new_id()).await.unwrap();
    let others = [
        store.create(account, new_id()).await.unwrap(),
        store.create(account, new_id()).await.unwrap(),
    ];
    let foreign = store.create(someone_else, new_id()).await.unwrap();

    assert_eq!(store.delete_others(account, &kept.token).await.unwrap(), 2);
    assert!(store.get(&kept.token).await.unwrap().is_some());
    for other in &others {
        assert!(store.get(&other.token).await.unwrap().is_none());
    }
    assert!(store.get(&foreign.token).await.unwrap().is_some());
    assert_eq!(store.list(account).await.unwrap().len(), 1);
}

// --- Sliding windows of the API's quotas (L15-US06) ---------------------------

fn total(count: &domain::api_quota::Count) -> u32 {
    // Robust to a minute ending during the test: the count moves to the
    // previous window, the sum stays.
    count.previous + count.current
}

#[tokio::test]
async fn a_request_counts_in_every_sliding_window_or_in_none() {
    let (valkey, prefix) = testkit::valkey().await;
    let limiter = RateLimiter::new(valkey, prefix);
    let counters = [("api:token:a".to_owned(), 3), ("api:tenant:t".to_owned(), 10)];
    for n in 1..=3 {
        let slide = limiter.slide(&counters).await.unwrap();
        assert!(slide.allowed, "request {n}");
        assert_eq!(slide.counts.iter().map(total).collect::<Vec<_>>(), [n, n]);
        assert!(slide.elapsed_ms < domain::api_quota::WINDOW_MS);
    }
    // The token is full: refused, and the tenant does not count it.
    let refused = limiter.slide(&counters).await.unwrap();
    assert!(!refused.allowed);
    assert_eq!(refused.counts.iter().map(total).collect::<Vec<_>>(), [3, 3]);
    assert_eq!(refused.counts[0].limit, 3);
    // Another token of the tenant still goes through.
    let other = [("api:token:b".to_owned(), 3), ("api:tenant:t".to_owned(), 10)];
    let slide = limiter.slide(&other).await.unwrap();
    assert!(slide.allowed);
    assert_eq!(slide.counts.iter().map(total).collect::<Vec<_>>(), [1, 4]);
}

#[tokio::test]
async fn two_instances_share_the_same_sliding_windows() {
    let (first, prefix) = testkit::valkey().await;
    let (second, _) = testkit::valkey().await;
    let (one, two) = (
        RateLimiter::new(first, prefix.clone()),
        RateLimiter::new(second, prefix),
    );
    let counters = [("api:user:u".to_owned(), 2)];
    assert!(one.slide(&counters).await.unwrap().allowed);
    assert!(two.slide(&counters).await.unwrap().allowed);
    assert!(!one.slide(&counters).await.unwrap().allowed);
    assert!(!two.slide(&counters).await.unwrap().allowed);
    assert!(one.is_connected());
}

#[tokio::test]
async fn a_window_is_kept_two_minutes_at_most() {
    let (valkey, prefix) = testkit::valkey().await;
    let limiter = RateLimiter::new(valkey.clone(), prefix.clone());
    limiter
        .slide(&[("api:address:192.0.2.1".to_owned(), 5)])
        .await
        .unwrap();
    let keys: Vec<String> = fred::prelude::LuaInterface::eval(
        &valkey,
        "return redis.call('KEYS', ARGV[1])",
        Vec::<String>::new(),
        vec![format!("{prefix}rate:api:address:*")],
    )
    .await
    .unwrap();
    assert_eq!(keys.len(), 1, "{keys:?}");
    let ttl: i64 = valkey.pttl(&keys[0]).await.unwrap();
    assert!(ttl > 0 && ttl <= 121_000, "{ttl}");
}
