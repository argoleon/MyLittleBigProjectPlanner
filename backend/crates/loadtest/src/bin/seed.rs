//! Writes the volume dataset of the load tests (L17-US01-T01) and its
//! manifest, read by `load`.
//!
//! ```text
//! seed --scale full|ci [--seed 42] [--today YYYY-MM-DD] [--tenant default]
//!      [--parallel 8] --out manifest.json
//! ```
//!
//! `LOADTEST_OWNER_URL`: the owner role (creates tenants and sets their
//! quota); `LOADTEST_APP_URL`: the application role, row-level security
//! enforced, which writes everything else. Each may instead name a file
//! holding it, `LOADTEST_OWNER_URL_FILE` and `LOADTEST_APP_URL_FILE` (the
//! stack's secrets).

use std::process::ExitCode;
use std::time::Instant;

use loadtest::seed::{Options, Scale, generate};
use sqlx::postgres::PgPoolOptions;

const USAGE: &str =
    "usage: seed --scale full|ci [--seed N] [--today YYYY-MM-DD] [--tenant SLUG] [--parallel N] --out FILE";

struct Args {
    scale: Scale,
    options: Options,
    out: String,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut scale = None;
    let mut seed = 42;
    let mut today = time::OffsetDateTime::now_utc().date();
    let mut tenant = "load".to_owned();
    let mut parallel = 8;
    let mut out = None;
    let mut rest = args.iter();
    while let Some(flag) = rest.next() {
        let value = rest.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--scale" => scale = Some(value.clone()),
            "--seed" => seed = value.parse().map_err(|_| "--seed is a number")?,
            "--today" => {
                today = time::Date::parse(value, time::macros::format_description!("[year]-[month]-[day]"))
                    .map_err(|_| "--today is a date such as 2027-01-11")?;
            }
            "--tenant" => tenant.clone_from(value),
            "--parallel" => parallel = value.parse().map_err(|_| "--parallel is a number")?,
            "--out" => out = Some(value.clone()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let name = scale.ok_or("--scale is required")?;
    Ok(Args {
        scale: Scale::named(&name, &tenant).ok_or_else(|| format!("no scale {name}: full or ci"))?,
        options: Options {
            seed,
            today,
            parallel,
        },
        out: out.ok_or("--out is required")?,
    })
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse(&args) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("{error}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(&args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("seed failed: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The setting `name`, or the trimmed content of the file `{name}_FILE`
/// names; `lookup` reads a variable.
fn setting(name: &str, lookup: impl Fn(&str) -> Option<String>) -> Result<String, String> {
    if let Some(value) = lookup(name) {
        return Ok(value);
    }
    let file =
        lookup(&format!("{name}_FILE")).ok_or_else(|| format!("{name} (or {name}_FILE) is not set"))?;
    std::fs::read_to_string(&file)
        .map(|text| text.trim().to_owned())
        .map_err(|e| format!("{name}_FILE: {file}: {e}"))
}

async fn run(args: &Args) -> Result<(), loadtest::seed::Error> {
    let url = |name: &str| setting(name, |var| std::env::var(var).ok());
    let connections = u32::try_from(args.options.parallel)? + 2;
    let owner = PgPoolOptions::new()
        .max_connections(2)
        .connect(&url("LOADTEST_OWNER_URL")?)
        .await?;
    let app = PgPoolOptions::new()
        .max_connections(connections)
        .connect(&url("LOADTEST_APP_URL")?)
        .await?;
    let started = Instant::now();
    let manifest = generate(&owner, &app, &args.scale, &args.options).await?;
    std::fs::write(&args.out, serde_json::to_vec_pretty(&manifest)?)?;
    for tenant in &manifest.tenants {
        println!(
            "{}: {} members, {} projects, {} tickets, {} comments, {} time entries, {} resources, {} teams, {} assignments, {} series",
            tenant.slug,
            tenant.users.len(),
            tenant.projects.len(),
            tenant.tickets,
            tenant.comments,
            tenant.time_entries,
            tenant.resources.len(),
            tenant.teams.len(),
            tenant.assignments,
            tenant.series
        );
    }
    println!(
        "written in {:.0} s; manifest: {}",
        started.elapsed().as_secs_f64(),
        args.out
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn a_setting_is_read_from_its_variable_or_its_file() {
        let file = std::env::temp_dir().join(format!("loadtest-setting-{}", std::process::id()));
        std::fs::write(&file, "postgres://from-file\n").unwrap();
        let path = file.to_string_lossy().into_owned();
        let vars = |pairs: Vec<(&'static str, String)>| {
            move |name: &str| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| v.clone())
        };
        assert_eq!(
            setting("URL", vars(vec![("URL", "direct".to_owned())])).unwrap(),
            "direct"
        );
        assert_eq!(
            setting("URL", vars(vec![("URL_FILE", path.clone())])).unwrap(),
            "postgres://from-file"
        );
        assert!(
            setting("URL", vars(vec![]))
                .unwrap_err()
                .contains("URL (or URL_FILE) is not set")
        );
        std::fs::remove_file(&file).unwrap();
        assert!(setting("URL", vars(vec![("URL_FILE", path)])).is_err());
    }

    #[test]
    fn arguments_choose_the_scale_seed_day_and_tenant() {
        let parsed = parse(&args(
            "--scale ci --seed 7 --today 2027-01-11 --tenant default --parallel 2 --out m.json",
        ))
        .unwrap();
        assert_eq!(parsed.scale.name, "ci");
        assert_eq!(parsed.scale.tenants[0].slug, "default");
        assert_eq!((parsed.options.seed, parsed.options.parallel), (7, 2));
        assert_eq!(parsed.options.today.to_string(), "2027-01-11");
        assert_eq!(parsed.out, "m.json");
        for wrong in [
            "--scale huge --out m",
            "--scale ci",
            "--scale ci --seed x --out m",
            "--scale ci --out",
            "--x 1",
        ] {
            assert!(parse(&args(wrong)).is_err(), "{wrong}");
        }
    }
}
