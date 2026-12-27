//! What the load scenarios (L17-US01-T02) are judged by: the targets of
//! the specification (§19), the 95th percentile of each request, and the
//! report of a run.

use std::fmt::Write as _;
use std::time::Duration;

use crate::manifest::{Manifest, TenantData};

/// API reads, 95th percentile (§19).
pub const READ_P95_MS: u64 = 200;
/// Writes with a load check, 95th percentile (§19); the other writes too.
pub const WRITE_P95_MS: u64 = 500;
/// The heatmap of every resource over 3 months: 200 resources over 3 months
/// displayed in under a second (§19), half for the answer (the full dataset
/// has 500 resources), half for the drawing (`web/bench/heatmap.bench.ts`).
pub const HEATMAP_ALL_P95_MS: u64 = 500;
/// The name of that request in the report.
pub const HEATMAP_ALL: &str = "read: heatmap (all resources, 3 months)";
/// At most this share of a request's answers may be unexpected.
pub const ERROR_SHARE: f64 = 0.01;
/// How long a member waits between two requests, by default: from 5 to
/// 15 s, as people at work. "1,000 simultaneous users" (§19) are a thousand
/// people working at once, about 100 requests a second, not a thousand
/// requests a second (decided 2026-12-18).
pub const THINK_TIME: (Duration, Duration) = (Duration::from_secs(5), Duration::from_secs(15));

/// A think time written `MIN-MAX` in seconds, such as `0.5-1.5` or `5-25`.
pub fn think_time(text: &str) -> Result<(Duration, Duration), String> {
    let invalid = || format!("think time {text:?}: expected MIN-MAX in seconds, such as 0.5-1.5");
    let (min, max) = text.split_once('-').ok_or_else(invalid)?;
    let seconds = |part: &str| {
        part.trim()
            .parse::<f64>()
            .ok()
            .filter(|s| s.is_finite() && *s >= 0.0)
            .map(Duration::from_secs_f64)
            .ok_or_else(invalid)
    };
    let (min, max) = (seconds(min)?, seconds(max)?);
    if min > max {
        return Err(invalid());
    }
    Ok((min, max))
}
/// "A few seconds" for the aggregates after a change (§19), 95th percentile.
pub const AGGREGATE_P95_MS: u64 = 5_000;

/// What one user works on: their token, and the projects, boards,
/// resources and teams of their organization.
#[derive(Debug, Clone)]
pub struct Plan {
    pub tenant: TenantData,
    pub today: time::Date,
}

impl Plan {
    /// The tenant `slug` of `manifest`, its first one when `None`.
    pub fn of(manifest: &Manifest, slug: Option<&str>) -> Result<Self, String> {
        let tenant = match slug {
            Some(slug) => manifest.tenants.iter().find(|t| t.slug == slug),
            None => manifest.tenants.first(),
        }
        .ok_or_else(|| format!("no tenant {} in the manifest", slug.unwrap_or("at all")))?;
        if tenant.users.is_empty() || tenant.projects.is_empty() {
            return Err(format!("tenant {} has no users or projects", tenant.slug));
        }
        let today = time::Date::parse(
            &manifest.today,
            time::macros::format_description!("[year]-[month]-[day]"),
        )
        .map_err(|_| format!("the manifest's day is not a date: {}", manifest.today))?;
        Ok(Self {
            tenant: tenant.clone(),
            today,
        })
    }

    /// The projects of the portfolio `portfolio`, all of them if it has none.
    pub fn projects_of(&self, portfolio: usize) -> Vec<usize> {
        let mine: Vec<usize> = (0..self.tenant.projects.len())
            .filter(|i| self.tenant.projects[*i].portfolio == portfolio)
            .collect();
        if mine.is_empty() {
            (0..self.tenant.projects.len()).collect()
        } else {
            mine
        }
    }
}

/// The time under which `percent` % of the requests answered, in
/// microseconds, from buckets keyed by their fastest time: the upper bound
/// of the bucket it falls in (the next bucket's start, else the slowest
/// time), so that it never reads faster than it was.
pub fn percentile_us(buckets: &[(u64, usize)], slowest_us: u64, percent: u64) -> u64 {
    let mut sorted = buckets.to_vec();
    sorted.sort_unstable();
    let total: usize = sorted.iter().map(|(_, count)| count).sum();
    if total == 0 {
        return 0;
    }
    let wanted = (total * usize::try_from(percent).unwrap_or(100)).div_ceil(100);
    let mut seen = 0;
    for (index, (_, count)) in sorted.iter().enumerate() {
        seen += count;
        if seen >= wanted {
            return sorted
                .get(index + 1)
                .map_or(slowest_us, |(next, _)| (*next).min(slowest_us));
        }
    }
    slowest_us
}

/// The days of an assignment segment of up to 5 days on a ticket, `draw`
/// choosing where: within the ticket's dates when it has both, after
/// `today` when it has none, `None` when it has only one.
pub fn segment_days(
    start: Option<time::Date>,
    due: Option<time::Date>,
    today: time::Date,
    draw: u64,
) -> Option<(time::Date, time::Date)> {
    let (first, last) = match (start, due) {
        (Some(start), Some(due)) if start <= due => (start, due),
        (None, None) => (today + time::Duration::days(7), today + time::Duration::days(120)),
        _ => return None,
    };
    let span = u64::try_from((last - first).whole_days()).unwrap_or(0) + 1;
    let from = first + time::Duration::days(i64::try_from(draw % span).unwrap_or(0));
    Some((from, (from + time::Duration::days(4)).min(last)))
}

/// Whether an answer comes from the API: JSON (or Problem Details), or no
/// content. A proxy that no longer routes to the API answers with the front
/// end's page, `200` and HTML: a failure, not a fast read.
pub fn from_the_api(status: u16, content_type: Option<&str>) -> bool {
    status == 204 || content_type.is_some_and(|t| t.starts_with("application/") && t.contains("json"))
}

/// One line of the verdict: a kind of request, or the aggregates.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub name: String,
    pub count: usize,
    pub failures: usize,
    pub p95_ms: f64,
    pub limit_ms: u64,
}

impl Check {
    /// What a request named `name` must meet: reads 200 ms, writes 500 ms,
    /// the heatmap of every resource 500 ms.
    pub fn limit_of(name: &str) -> u64 {
        if name == HEATMAP_ALL {
            HEATMAP_ALL_P95_MS
        } else if name.contains("write:") {
            WRITE_P95_MS
        } else {
            READ_P95_MS
        }
    }

    pub fn passed(&self) -> bool {
        #[allow(clippy::cast_precision_loss)] // Counts far below 2^52.
        let errors = if self.count == 0 {
            0.0
        } else {
            self.failures as f64 / self.count as f64
        };
        self.count > 0 && self.p95_ms <= self.limit_ms as f64 && errors <= ERROR_SHARE
    }
}

/// The report of a run, in Markdown: a line per check, the verdict last.
pub fn report(title: &str, checks: &[Check]) -> String {
    let mut out = format!(
        "## {title}\n\n| Check | Requests | Unexpected | p95 | Target | |\n| --- | ---: | ---: | ---: | ---: | --- |\n"
    );
    for check in checks {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {:.0} ms | {} ms | {} |",
            check.name,
            check.count,
            check.failures,
            check.p95_ms,
            check.limit_ms,
            if check.passed() { "pass" } else { "**FAIL**" }
        );
    }
    let failed = checks.iter().filter(|c| !c.passed()).count();
    if failed == 0 {
        out.push_str("\nAll targets of §19 met.\n");
    } else {
        let _ = writeln!(out, "\n**{failed} target(s) of §19 missed.**");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_think_time_is_read_in_seconds() {
        assert_eq!(think_time("5-15"), Ok(THINK_TIME));
        assert_eq!(
            think_time("0.5-1.5"),
            Ok((Duration::from_millis(500), Duration::from_millis(1_500)))
        );
        assert_eq!(
            think_time("5 - 25"),
            Ok((Duration::from_secs(5), Duration::from_secs(25)))
        );
        assert_eq!(
            think_time("2-2"),
            Ok((Duration::from_secs(2), Duration::from_secs(2)))
        );
        for wrong in ["", "1", "a-b", "3-1", "-1-2", "1-inf"] {
            assert!(think_time(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn the_percentile_is_the_upper_bound_of_its_bucket() {
        // 100 requests: 90 at 10 ms, 5 at 50 ms, 5 at 300 ms.
        let buckets = [(300_000, 5), (10_000, 90), (50_000, 5)];
        assert_eq!(percentile_us(&buckets, 320_000, 95), 300_000);
        assert_eq!(percentile_us(&buckets, 320_000, 90), 50_000);
        assert_eq!(percentile_us(&buckets, 320_000, 100), 320_000);
        assert_eq!(percentile_us(&[], 0, 95), 0);
        assert_eq!(percentile_us(&[(7_000, 1)], 7_400, 95), 7_400);
    }

    #[test]
    fn a_segment_stays_within_the_tickets_dates() {
        let day = |d: u8| time::Date::from_calendar_date(2027, time::Month::January, d).unwrap();
        let today = day(11);
        // Dated: inside the dates, cut at the due date.
        assert_eq!(
            segment_days(Some(day(3)), Some(day(20)), today, 0),
            Some((day(3), day(7)))
        );
        assert_eq!(
            segment_days(Some(day(3)), Some(day(20)), today, 17),
            Some((day(20), day(20)))
        );
        assert_eq!(
            segment_days(Some(day(3)), Some(day(20)), today, 18),
            Some((day(3), day(7)))
        );
        assert_eq!(
            segment_days(Some(day(5)), Some(day(5)), today, 9),
            Some((day(5), day(5)))
        );
        // Undated: from a week after today.
        assert_eq!(segment_days(None, None, today, 0), Some((day(18), day(22))));
        // Half dated, or inverted: none.
        assert_eq!(segment_days(Some(day(3)), None, today, 0), None);
        assert_eq!(segment_days(None, Some(day(3)), today, 0), None);
        assert_eq!(segment_days(Some(day(9)), Some(day(3)), today, 0), None);
    }

    #[test]
    fn only_json_or_no_content_comes_from_the_api() {
        assert!(from_the_api(200, Some("application/json")));
        assert!(from_the_api(200, Some("application/json; charset=utf-8")));
        assert!(from_the_api(409, Some("application/problem+json")));
        assert!(from_the_api(204, None));
        assert!(!from_the_api(200, Some("text/html")));
        assert!(!from_the_api(200, None));
        assert!(!from_the_api(405, Some("text/html; charset=utf-8")));
    }

    #[test]
    fn reads_and_writes_have_their_targets_and_errors_count() {
        assert_eq!(Check::limit_of("read: search"), 200);
        assert_eq!(Check::limit_of("write: assignment (load check)"), 500);
        assert_eq!(Check::limit_of("read: heatmap (team, 3 months)"), 200);
        assert_eq!(Check::limit_of(HEATMAP_ALL), 500);
        let check = |p95_ms, failures| Check {
            name: "read: ticket".to_owned(),
            count: 1_000,
            failures,
            p95_ms,
            limit_ms: 200,
        };
        assert!(check(199.0, 10).passed());
        assert!(!check(201.0, 0).passed());
        assert!(!check(120.0, 11).passed());
        let none = Check {
            count: 0,
            ..check(0.0, 0)
        };
        assert!(!none.passed(), "a request never sent proves nothing");
    }

    #[test]
    fn the_report_lists_every_check_and_the_verdict() {
        let checks = [
            Check {
                name: "read: ticket".to_owned(),
                count: 10,
                failures: 0,
                p95_ms: 42.4,
                limit_ms: 200,
            },
            Check {
                name: "aggregates after a change".to_owned(),
                count: 3,
                failures: 0,
                p95_ms: 6_100.0,
                limit_ms: 5_000,
            },
        ];
        let text = report("Load test", &checks);
        assert!(
            text.contains("| read: ticket | 10 | 0 | 42 ms | 200 ms | pass |"),
            "{text}"
        );
        assert!(
            text.contains("| aggregates after a change | 3 | 0 | 6100 ms | 5000 ms | **FAIL** |"),
            "{text}"
        );
        assert!(text.ends_with("**1 target(s) of §19 missed.**\n"), "{text}");
        assert!(report("x", &checks[..1]).ends_with("All targets of §19 met.\n"));
    }

    #[test]
    fn a_plan_is_the_tenant_asked_or_the_first() {
        let manifest: Manifest = serde_json::from_value(serde_json::json!({
            "seed": 1, "scale": "ci", "today": "2027-01-11",
            "tenants": [
                {"slug": "load", "id": "0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7b01", "users": [
                    {"email": "a@x.test", "account": "0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7b02", "token": "t", "portfolio": 1}],
                 "portfolios": [], "projects": [
                    {"key": "L0001", "id": "0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7b03", "tickets": 3, "portfolio": 0,
                     "board": "0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7b04"},
                    {"key": "L0002", "id": "0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7b05", "tickets": 3, "portfolio": 1,
                     "board": "0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7b06"}],
                 "resources": [], "teams": [], "tickets": 6, "comments": 0, "time_entries": 0,
                 "assignments": 0, "series": 0},
                {"slug": "empty", "id": "0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7b07", "users": [], "portfolios": [],
                 "projects": [], "resources": [], "teams": [], "tickets": 0, "comments": 0, "time_entries": 0,
                 "assignments": 0, "series": 0}
            ]
        }))
        .unwrap();
        let plan = Plan::of(&manifest, None).unwrap();
        assert_eq!(plan.tenant.slug, "load");
        assert_eq!(plan.today.to_string(), "2027-01-11");
        assert_eq!(plan.projects_of(1), [1]);
        assert_eq!(plan.projects_of(5), [0, 1]);
        assert!(Plan::of(&manifest, Some("empty")).is_err());
        assert!(Plan::of(&manifest, Some("nope")).is_err());
    }
}
