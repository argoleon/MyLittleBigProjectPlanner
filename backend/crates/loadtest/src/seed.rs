//! The volume dataset generator (L17-US01-T01): tenants with their members
//! and API tokens, portfolios, programs and projects, tickets with their
//! comments and time entries, boards, resources and teams, assignments and
//! recurring series, written straight into PostgreSQL through `infra`,
//! each tenant under its row-level security context.
//!
//! Deterministic: the same seed and day give the same keys, names, texts,
//! dates and counts (ids and tokens are drawn anew). Projects are written
//! in parallel, each in its own transaction with its own generator; the
//! first one alone, so that the words of the full-text index exist before
//! the others insert them at the same time.

use std::collections::BTreeMap;
use std::sync::Arc;

use domain::account::{AccountType, TenantRole};
use domain::api_tokens::{NewToken, Scope};
use domain::assignments::Mode;
use domain::audit::Origin;
use domain::comments::Visibility;
use domain::hierarchy::{Health, NodeType};
use domain::resources::Kind;
use domain::rich_text::{Block, Doc, Inline};
use domain::workflows::Category;
use infra::assignments::{AssignmentInput, StoredSegment};
use infra::boards::{BoardInput, ColumnInput, QuickFilter};
use infra::grants::{Grantee, NewGrant};
use infra::id::new_id;
use infra::issues::NewIssue;
use infra::nodes::{NewNode, NodeFields};
use infra::resources::ResourceInput;
use sqlx::PgPool;
use sqlx::postgres::PgConnection;
use time::{Date, Duration};
use uuid::Uuid;

use crate::manifest::{Manifest, NodeData, ProjectData, TenantData, User};
use crate::rng::Rng;

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// The password of every generated member: test data only.
pub const PASSWORD: &str = "load test password";

/// What to generate in one tenant.
#[derive(Debug, Clone)]
pub struct TenantPlan {
    pub slug: String,
    /// The first letter of the keys of its nodes and of its members' emails,
    /// one per scale, so that the datasets of two scales live side by side
    /// in a tenant (the local stack has one).
    pub prefix: char,
    pub members: u32,
    pub portfolios: u32,
    pub programs_per_portfolio: u32,
    pub projects_per_program: u32,
    pub tickets_per_project: u32,
    pub resources: u32,
    pub teams: u32,
    /// Share of the tickets with dates that get an assignment.
    pub assignment_percent: u64,
    pub series: u32,
}

impl TenantPlan {
    pub const fn projects(&self) -> u32 {
        self.portfolios * self.programs_per_portfolio * self.projects_per_program
    }
}

/// A dataset: its tenants, the first one the large one the load test uses.
#[derive(Debug, Clone)]
pub struct Scale {
    pub name: String,
    pub tenants: Vec<TenantPlan>,
}

impl Scale {
    /// Three years of a large organization (§19): 2,000 projects and
    /// 300,000 tickets, 1,000 members, 500 resources; and two small tenants
    /// beside it.
    pub fn full(slug: &str) -> Self {
        Self {
            name: "full".to_owned(),
            tenants: vec![
                TenantPlan {
                    slug: slug.to_owned(),
                    prefix: 'F',
                    members: 1_000,
                    portfolios: 10,
                    programs_per_portfolio: 10,
                    projects_per_program: 20,
                    tickets_per_project: 150,
                    resources: 500,
                    teams: 25,
                    assignment_percent: 20,
                    series: 40,
                },
                small("load-b", 'F'),
                small("load-c", 'F'),
            ],
        }
    }

    /// What the CI's load test runs on: the same shapes, a few hundred
    /// tickets.
    pub fn ci(slug: &str) -> Self {
        Self {
            name: "ci".to_owned(),
            tenants: vec![
                TenantPlan {
                    slug: slug.to_owned(),
                    prefix: 'C',
                    members: 30,
                    portfolios: 2,
                    programs_per_portfolio: 2,
                    projects_per_program: 3,
                    tickets_per_project: 40,
                    resources: 24,
                    teams: 2,
                    assignment_percent: 25,
                    series: 2,
                },
                TenantPlan {
                    members: 4,
                    portfolios: 1,
                    programs_per_portfolio: 1,
                    projects_per_program: 2,
                    tickets_per_project: 15,
                    resources: 3,
                    teams: 1,
                    series: 1,
                    ..small("load-b", 'C')
                },
            ],
        }
    }

    pub fn named(name: &str, slug: &str) -> Option<Self> {
        match name {
            "full" => Some(Self::full(slug)),
            "ci" => Some(Self::ci(slug)),
            _ => None,
        }
    }
}

fn small(slug: &str, prefix: char) -> TenantPlan {
    TenantPlan {
        slug: slug.to_owned(),
        prefix,
        members: 50,
        portfolios: 2,
        programs_per_portfolio: 2,
        projects_per_program: 5,
        tickets_per_project: 100,
        resources: 30,
        teams: 3,
        assignment_percent: 20,
        series: 2,
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub seed: u64,
    /// The day dates are drawn around: past work up to it, plans after it.
    pub today: Date,
    /// Projects written at the same time.
    pub parallel: usize,
}

/// Writes `scale` and says what it wrote.
pub async fn generate(
    owner: &PgPool,
    app: &PgPool,
    scale: &Scale,
    options: &Options,
) -> Result<Manifest, Error> {
    let password = infra::credentials::hash_password(PASSWORD).map_err(|e| format!("hash: {e:?}"))?;
    let mut tenants = Vec::new();
    for (index, plan) in scale.tenants.iter().enumerate() {
        let index = u64::try_from(index)?;
        tenants.push(tenant(owner, app, plan, options, index, &password).await?);
    }
    Ok(Manifest {
        seed: options.seed,
        scale: scale.name.clone(),
        today: options.today.to_string(),
        tenants,
    })
}

/// What a tenant's projects are written with: the same for all of them.
#[derive(Debug)]
struct Shared {
    tenant: Uuid,
    plan: TenantPlan,
    seed: u64,
    tenant_index: u64,
    today: Date,
    /// Accounts of the members, by index.
    members: Vec<Uuid>,
    /// Resource linked to each member, if any.
    resource_of: Vec<Option<Uuid>>,
    types: Types,
}

/// The item ids of the default configuration.
#[derive(Debug, Clone)]
struct Types {
    epic: Uuid,
    /// Story, task, bug.
    work: [Uuid; 3],
    subtask: Uuid,
    /// To do, in progress, in review, done, cancelled.
    statuses: [Uuid; 5],
    status_refs: Vec<(String, String)>,
}

/// A ticket with dates, which an assignment may load.
#[derive(Debug, Clone, Copy)]
struct Dated {
    issue: Uuid,
    start: Date,
    due: Date,
}

#[derive(Debug, Default)]
struct Written {
    tickets: u64,
    comments: u64,
    time_entries: u64,
    dated: Vec<Dated>,
}

async fn tenant(
    owner: &PgPool,
    app: &PgPool,
    plan: &TenantPlan,
    options: &Options,
    tenant_index: u64,
    password: &str,
) -> Result<TenantData, Error> {
    let tenant = ensure_tenant(owner, &plan.slug).await?;
    let mut tx = infra::db::begin_tenant_tx(app, tenant).await?;
    if sqlx::query_scalar!(
        "SELECT EXISTS (SELECT 1 FROM node WHERE key = $1)",
        format!("{}PF01", plan.prefix)
    )
    .fetch_one(&mut *tx)
    .await?
    .unwrap_or(false)
    {
        return Err(format!(
            "tenant {} already holds a generated dataset of this scale",
            plan.slug
        )
        .into());
    }
    let (members, users) = members(&mut tx, plan, options, password).await?;
    let admin = members[0];
    let (portfolios, projects) = hierarchy(&mut tx, plan, admin).await?;
    grant(&mut tx, plan, &members, &portfolios, admin).await?;
    let (resources, resource_of, teams) = resources(&mut tx, plan, &members).await?;
    let content = infra::tickets::Content::of(&mut tx, projects[0].id)
        .await
        .map_err(|e| format!("configuration: {e:?}"))?;
    let types = types(&content)?;
    tx.commit().await?;

    let shared = Arc::new(Shared {
        tenant,
        plan: plan.clone(),
        seed: options.seed,
        tenant_index,
        today: options.today,
        members,
        resource_of,
        types,
    });
    let (written, boards) = write_projects(app, &shared, &projects, options.parallel).await?;
    let assignments = assign(app, &shared, &written.dated, &resources, options.parallel).await?;
    let series = series(app, &shared, &projects, &resources).await?;
    let mut tx = infra::db::begin_tenant_tx(app, tenant).await?;
    infra::load_aggregates::recompute(&mut tx).await?;
    infra::aggregates::recompute(&mut tx).await?;
    tx.commit().await?;

    Ok(TenantData {
        slug: plan.slug.clone(),
        id: tenant,
        users,
        portfolios,
        projects: projects
            .iter()
            .zip(boards)
            .map(|(project, board)| ProjectData {
                board,
                ..project.clone()
            })
            .collect(),
        resources,
        teams,
        tickets: written.tickets,
        comments: written.comments,
        time_entries: written.time_entries,
        assignments,
        series,
    })
}

/// A tenant quota well above what a thousand members send: without one,
/// the tokens of a tenant share 6,000 requests a minute (L15-US06).
pub const API_QUOTA_PER_MINUTE: i32 = 1_000_000;

/// The tenant `slug`, created if it does not exist, its API quota lifted
/// and overloads blocking (with 10 % tolerance).
async fn ensure_tenant(owner: &PgPool, slug: &str) -> Result<Uuid, Error> {
    sqlx::query!(
        "INSERT INTO tenant (id, slug, name) VALUES ($1, $2, $3) ON CONFLICT (slug) DO NOTHING",
        new_id(),
        slug,
        format!("Load {slug}")
    )
    .execute(owner)
    .await?;
    let id = sqlx::query_scalar!(
        r#"UPDATE tenant SET api_rate_limit_per_minute = $2, overload_mode = 'blocking',
                  overload_tolerance_percent = 10
           WHERE slug = $1 RETURNING id"#,
        slug,
        API_QUOTA_PER_MINUTE
    )
    .fetch_one(owner)
    .await?;
    Ok(id)
}

const FIRST_NAMES: [&str; 24] = [
    "Camille", "Nathan", "Léa", "Hugo", "Chloé", "Louis", "Emma", "Jules", "Inès", "Gabriel", "Manon",
    "Arthur", "Sarah", "Lucas", "Jade", "Adam", "Zoé", "Raphaël", "Alice", "Noah", "Lina", "Paul", "Eva",
    "Tom",
];
const LAST_NAMES: [&str; 20] = [
    "Martin", "Bernard", "Petit", "Robert", "Richard", "Durand", "Dubois", "Moreau", "Laurent", "Simon",
    "Michel", "Lefèvre", "Leroy", "Roux", "David", "Bertrand", "Morel", "Fournier", "Girard", "Bonnet",
];

fn person_name(index: u32) -> String {
    let first = FIRST_NAMES[index as usize % FIRST_NAMES.len()];
    let last = LAST_NAMES[(index as usize / FIRST_NAMES.len()) % LAST_NAMES.len()];
    format!("{first} {last} {index}")
}

/// The members, the first a tenant admin, each with a personal API token.
async fn members(
    conn: &mut PgConnection,
    plan: &TenantPlan,
    options: &Options,
    password: &str,
) -> Result<(Vec<Uuid>, Vec<User>), Error> {
    let mut accounts = Vec::new();
    let mut users = Vec::new();
    let expires_on = domain::dates::Date::parse(&(options.today + Duration::days(90)).to_string())
        .ok_or("token expiry")?;
    for index in 0..plan.members {
        let email = format!(
            "{}{index:04}@{}.load.test",
            plan.prefix.to_ascii_lowercase(),
            plan.slug
        );
        let name = person_name(index);
        let added = infra::accounts::add_member(
            conn,
            &infra::accounts::NewMember {
                email: &email,
                display_name: &name,
                password_hash: Some(password),
                account_type: AccountType::Internal,
                tenant_role: if index == 0 {
                    TenantRole::TenantAdmin
                } else {
                    TenantRole::Member
                },
                local_account: true,
            },
        )
        .await?;
        let token = NewToken {
            name: "Load test".to_owned(),
            scopes: vec![
                Scope::TicketsWrite,
                Scope::ProjectsRead,
                Scope::WorkloadWrite,
                Scope::TimeWrite,
            ],
            expires_on,
        };
        let (_, value) =
            infra::api_tokens::create(conn, infra::api_tokens::Owner::Account(added.account_id), &token)
                .await?;
        accounts.push(added.account_id);
        users.push(User {
            email,
            account: added.account_id,
            token: value,
            portfolio: (index % plan.portfolios) as usize,
        });
    }
    Ok((accounts, users))
}

/// Portfolios `FPF01`…, their programs `FPG0101`… and projects `F0001`…
/// (with the plan's prefix, here `F`).
async fn hierarchy(
    conn: &mut PgConnection,
    plan: &TenantPlan,
    admin: Uuid,
) -> Result<(Vec<NodeData>, Vec<ProjectData>), Error> {
    let mut portfolios = Vec::new();
    let mut projects = Vec::new();
    for p in 1..=plan.portfolios {
        let portfolio = node(
            conn,
            NodeType::Portfolio,
            &format!("{}PF{p:02}", plan.prefix),
            &format!("Portfolio {p}"),
            None,
            admin,
        )
        .await?;
        portfolios.push(NodeData {
            key: format!("{}PF{p:02}", plan.prefix),
            id: portfolio,
        });
        for g in 1..=plan.programs_per_portfolio {
            let key = format!("{}PG{p:02}{g:02}", plan.prefix);
            let program = node(
                conn,
                NodeType::Program,
                &key,
                &format!("Program {p}.{g}"),
                Some(portfolio),
                admin,
            )
            .await?;
            for _ in 0..plan.projects_per_program {
                let number = projects.len() + 1;
                let key = format!("{}{number:04}", plan.prefix);
                let id = node(
                    conn,
                    NodeType::Project,
                    &key,
                    &format!("Project {number}"),
                    Some(program),
                    admin,
                )
                .await?;
                projects.push(ProjectData {
                    key,
                    id,
                    tickets: plan.tickets_per_project,
                    portfolio: (p - 1) as usize,
                    board: Uuid::nil(),
                });
            }
        }
    }
    Ok((portfolios, projects))
}

async fn node(
    conn: &mut PgConnection,
    node_type: NodeType,
    key: &str,
    name: &str,
    parent: Option<Uuid>,
    admin: Uuid,
) -> Result<Uuid, Error> {
    let new = NewNode {
        id: new_id(),
        node_type,
        key,
        fields: NodeFields {
            name,
            key: None,
            description: "",
            objectives: "",
            start_date: None,
            end_date: None,
            health: Health::default(),
            owners: &[],
        },
        parent,
        created_by: admin,
    };
    match infra::nodes::insert(conn, &new).await? {
        Ok(node) => Ok(node.id),
        Err(conflict) => Err(format!("node {key}: {conflict:?}").into()),
    }
}

/// Every member but the admin is project manager of one portfolio, and so
/// of its programs and projects.
async fn grant(
    conn: &mut PgConnection,
    plan: &TenantPlan,
    members: &[Uuid],
    portfolios: &[NodeData],
    admin: Uuid,
) -> Result<(), Error> {
    let role = sqlx::query_scalar!("SELECT id FROM role WHERE label ->> 'en' = 'Project manager'")
        .fetch_one(&mut *conn)
        .await?;
    for (index, member) in members.iter().enumerate().skip(1) {
        let portfolio = &portfolios[index % plan.portfolios as usize];
        let new = NewGrant {
            id: new_id(),
            node: portfolio.id,
            role,
            grantee: Grantee::Member(*member),
            created_by: admin,
        };
        if let Err(conflict) = infra::grants::insert(conn, &new).await? {
            return Err(format!("grant: {conflict:?}").into());
        }
    }
    Ok(())
}

/// The resources: four out of five members' own, the others generic; and
/// the teams, each holding its share of them.
async fn resources(
    conn: &mut PgConnection,
    plan: &TenantPlan,
    members: &[Uuid],
) -> Result<(Vec<Uuid>, Vec<Option<Uuid>>, Vec<Uuid>), Error> {
    let mut resources = Vec::new();
    let mut resource_of = vec![None; members.len()];
    for index in 0..plan.resources {
        let linked = index % 5 != 4 && (index as usize) < members.len();
        let name = format!("Contractor {index}");
        let input = ResourceInput {
            kind: if linked { Kind::Person } else { Kind::Generic },
            display_name: Some(&name),
            job_title: Some(["Developer", "Analyst", "Designer", "Tester", "Architect"][index as usize % 5]),
            account_id: linked.then(|| members[index as usize]),
            active: true,
            calendar_id: None,
        };
        let id = new_id();
        if let Err(conflict) = infra::resources::insert(conn, id, &input).await? {
            return Err(format!("resource {index}: {conflict:?}").into());
        }
        if linked {
            resource_of[index as usize] = Some(id);
        }
        resources.push(id);
    }
    let mut teams = Vec::new();
    for t in 0..plan.teams {
        let input = domain::teams::TeamInput {
            name_translations: BTreeMap::from([
                ("en".to_owned(), format!("Team {}{}", plan.prefix, t + 1)),
                ("fr".to_owned(), format!("Équipe {}{}", plan.prefix, t + 1)),
            ]),
            description: None,
        };
        let id = new_id();
        if let Err(conflict) = infra::teams::insert(conn, id, &input).await? {
            return Err(format!("team {t}: {conflict:?}").into());
        }
        for resource in resources.iter().skip(t as usize).step_by(plan.teams as usize) {
            infra::teams::add_member(conn, id, *resource).await?;
        }
        teams.push(id);
    }
    Ok((resources, resource_of, teams))
}

fn types(content: &infra::tickets::Content) -> Result<Types, Error> {
    let type_of = |key: &str| {
        content
            .types
            .iter()
            .find(|t| t.key == key)
            .map(|t| t.item_id)
            .ok_or_else(|| format!("no type {key} in the default configuration"))
    };
    let status_of = |key: &str| {
        content
            .workflows
            .statuses
            .iter()
            .find(|s| s.key == key)
            .map(|s| s.item_id)
            .ok_or_else(|| format!("no status {key} in the default configuration"))
    };
    Ok(Types {
        epic: type_of("epic")?,
        work: [type_of("story")?, type_of("task")?, type_of("bug")?],
        subtask: type_of("subtask")?,
        statuses: [
            status_of("todo")?,
            status_of("in_progress")?,
            status_of("in_review")?,
            status_of("done")?,
            status_of("cancelled")?,
        ],
        status_refs: content
            .workflows
            .statuses
            .iter()
            .map(|s| (s.key.clone(), s.category.clone()))
            .collect(),
    })
}

/// Every project, `parallel` at a time after the first: its tickets,
/// comments, time entries and board. Their boards, in order.
async fn write_projects(
    app: &PgPool,
    shared: &Arc<Shared>,
    projects: &[ProjectData],
    parallel: usize,
) -> Result<(Written, Vec<Uuid>), Error> {
    let mut boards = vec![Uuid::nil(); projects.len()];
    let mut total = Written::default();
    let Some((first, rest)) = projects.split_first() else {
        return Ok((total, boards));
    };
    let (written, board) = project_with_retries(app, shared, first, 0).await?;
    boards[0] = board;
    total.add(written);
    let parallel = parallel.max(1);
    let rest: Vec<(usize, ProjectData)> = rest
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, p)| (i + 1, p))
        .collect();
    let mut tasks = tokio::task::JoinSet::new();
    for lane in 0..parallel {
        let mine: Vec<(usize, ProjectData)> = rest.iter().skip(lane).step_by(parallel).cloned().collect();
        let (app, shared) = (app.clone(), Arc::clone(shared));
        tasks.spawn(async move {
            let mut results = Vec::new();
            for (index, project) in mine {
                let (written, board) = project_with_retries(&app, &shared, &project, index).await?;
                results.push((index, written, board));
            }
            Ok::<_, Error>(results)
        });
    }
    while let Some(lane) = tasks.join_next().await {
        for (index, written, board) in lane?? {
            boards[index] = board;
            total.add(written);
        }
    }
    total.dated.sort_by_key(|d| d.issue);
    Ok((total, boards))
}

impl Written {
    fn add(&mut self, other: Self) {
        self.tickets += other.tickets;
        self.comments += other.comments;
        self.time_entries += other.time_entries;
        self.dated.extend(other.dated);
    }
}

/// A project, written again from the start when PostgreSQL broke a
/// deadlock with another one (its generator starts over too).
async fn project_with_retries(
    app: &PgPool,
    shared: &Shared,
    project: &ProjectData,
    index: usize,
) -> Result<(Written, Uuid), Error> {
    let mut attempt = 0;
    loop {
        let mut tx = infra::db::begin_tenant_tx(app, shared.tenant).await?;
        match write_project(&mut tx, shared, project, index).await {
            Ok(done) => {
                tx.commit().await?;
                return Ok(done);
            }
            Err(error) if attempt < 3 && is_deadlock(&error) => {
                attempt += 1;
                drop(tx);
            }
            Err(error) => return Err(error),
        }
    }
}

fn is_deadlock(error: &Error) -> bool {
    error
        .downcast_ref::<sqlx::Error>()
        .and_then(sqlx::Error::as_database_error)
        .and_then(sqlx::error::DatabaseError::code)
        .is_some_and(|code| code == "40P01" || code == "40001")
}

const VERBS: [&str; 12] = [
    "Migrate", "Document", "Review", "Automate", "Secure", "Monitor", "Refactor", "Test", "Deploy", "Design",
    "Measure", "Simplify",
];
const OBJECTS: [&str; 16] = [
    "the login page",
    "the invoice export",
    "the directory sync",
    "the mail relay",
    "the payment gateway",
    "the search index",
    "the backup policy",
    "the onboarding flow",
    "the mobile layout",
    "the audit trail",
    "the pricing rules",
    "the release notes",
    "the access reviews",
    "the storage quota",
    "the reporting views",
    "the session timeout",
];
const DETAILS: [&str; 10] = [
    "for the next release",
    "on staging",
    "before the audit",
    "with the vendor",
    "after the migration",
    "for partners",
    "in production",
    "for accessibility",
    "for the new office",
    "under load",
];
const COMMENTS: [&str; 8] = [
    "Checked on staging, works as expected.",
    "Waiting for the vendor's answer before going further.",
    "Split into smaller tasks; see the sub-tasks.",
    "Deployed, monitoring the error rate for a day.",
    "Reviewed with the team: approach approved.",
    "Blocked by the directory migration.",
    "Estimate revised after the first spike.",
    "Customer confirmed the fix.",
];

fn plain(paragraphs: &[&str]) -> (serde_json::Value, String) {
    let doc = Doc(paragraphs
        .iter()
        .map(|text| {
            Block::Paragraph(vec![Inline::Text {
                text: (*text).to_owned(),
                marks: vec![],
            }])
        })
        .collect());
    (infra::rich_text::to_json(&doc), doc.to_html())
}

fn day(today: Date, offset: i64) -> Date {
    today + Duration::days(offset)
}

/// One project: its tickets, comments and time entries, and its board.
async fn write_project(
    conn: &mut PgConnection,
    shared: &Shared,
    project: &ProjectData,
    index: usize,
) -> Result<(Written, Uuid), Error> {
    let plan = &shared.plan;
    let types = &shared.types;
    let mut rng = Rng::derived(shared.seed, &[shared.tenant_index, 1, index as u64]);
    // The members who work on it: project managers of its portfolio.
    let team: Vec<usize> = (1..shared.members.len())
        .filter(|m| m % plan.portfolios as usize == project.portfolio)
        .collect();
    let team = if team.is_empty() { vec![0] } else { team };
    let mut written = Written::default();
    let mut epics = Vec::new();
    let mut parents = Vec::new();
    let epic_count = (plan.tickets_per_project / 20).max(1);
    for number in 1..=plan.tickets_per_project {
        let (type_id, parent) = if number <= epic_count {
            (types.epic, None)
        } else if rng.chance(15) && !parents.is_empty() {
            (types.subtask, rng.pick(&parents).copied())
        } else {
            let work = types.work[rng.weighted(&[50, 30, 20])];
            (
                work,
                if rng.chance(50) {
                    rng.pick(&epics).copied()
                } else {
                    None
                },
            )
        };
        let status = rng.weighted(&[30, 20, 10, 35, 5]);
        let priority = ["highest", "high", "medium", "low", "lowest"][rng.weighted(&[5, 20, 50, 20, 5])];
        let dates = rng.chance(80).then(|| {
            let start = day(shared.today, rng.between(-900, 150));
            (start, start + Duration::days(rng.between(3, 45)))
        });
        let summary = format!(
            "{} {} {} #{number}",
            rng.pick(&VERBS).unwrap_or(&"Review"),
            rng.pick(&OBJECTS).unwrap_or(&"the login page"),
            rng.pick(&DETAILS).unwrap_or(&"on staging"),
        );
        let description = rng.chance(50).then(|| {
            plain(&[
                "Context and expected outcome are described here.",
                "Acceptance: reviewed by the team.",
            ])
            .0
        });
        let member = |rng: &mut Rng| shared.members[*rng.pick(&team).unwrap_or(&0)];
        let reporter = member(&mut rng);
        let assignee = rng.chance(70).then(|| member(&mut rng));
        let id = new_id();
        infra::issues::create(
            conn,
            &NewIssue {
                id,
                project_id: project.id,
                project_key: &project.key,
                type_id,
                status_id: types.statuses[status],
                parent_id: parent,
                summary: &summary,
                description: description.as_ref(),
                priority,
                reporter_id: Some(reporter),
                assignee_id: assignee,
                start_date: dates.map(|d| d.0),
                due_date: dates.map(|d| d.1),
                fields: &serde_json::json!({}),
            },
        )
        .await?;
        written.tickets += 1;
        if type_id == types.epic {
            epics.push(id);
        } else if type_id != types.subtask {
            parents.push(id);
        }

        for _ in 0..rng.weighted(&[40, 30, 15, 10, 5]) {
            let text = rng.pick(&COMMENTS).unwrap_or(&COMMENTS[0]);
            let (content, html) = plain(&[text]);
            let written_comment = infra::comments::Written {
                visibility: if rng.chance(10) {
                    Visibility::Public
                } else {
                    Visibility::Internal
                },
                content: &content,
                content_html: &html,
                mentions: &[],
            };
            let author = member(&mut rng);
            infra::comments::insert(
                conn,
                new_id(),
                id,
                author,
                infra::comments::Source::Member,
                &written_comment,
            )
            .await?;
            written.comments += 1;
        }

        if let Some((start, due)) = dates {
            if type_id != types.epic {
                written.dated.push(Dated {
                    issue: id,
                    start,
                    due,
                });
            }
            // Time spent on started work, up to today.
            let last = due.min(shared.today);
            if status != 0 && start <= last {
                let span = (last - start).whole_days();
                for _ in 0..rng.weighted(&[30, 40, 20, 10]) {
                    let worker = *rng.pick(&team).unwrap_or(&0);
                    let minutes = i32::try_from(rng.between(2, 32) * 15)?;
                    infra::time_entries::insert(
                        conn,
                        new_id(),
                        id,
                        shared.members[worker],
                        shared.resource_of[worker],
                        Origin::Import,
                        &infra::time_entries::Written {
                            work_date: start + Duration::days(rng.between(0, span)),
                            minutes,
                            comment: None,
                            billable: rng.chance(30),
                        },
                    )
                    .await?;
                    written.time_entries += 1;
                }
            }
        }
    }
    history_and_links(conn, shared, project).await?;
    let board = board(conn, shared, project).await?;
    Ok((written, board))
}

/// What the searches through the history and the links read (P03): the way of
/// each ticket to its status, a former priority for a third of them, and a
/// link from every third ticket to the next one. The changes are older than
/// the current month: they go to the partitions there are, without keeping
/// the worker from creating the next ones.
async fn history_and_links(
    conn: &mut PgConnection,
    shared: &Shared,
    project: &ProjectData,
) -> Result<(), Error> {
    sqlx::query(
        r#"
        INSERT INTO audit_log (id, tenant_id, entity_type, entity_id, change_id, action, field, old_value,
                               new_value, actor_id, origin, created_at)
        SELECT uuidv7(), app_current_tenant(), 'issue', i.id, uuidv7(), 'updated', 'status',
               jsonb_build_object('id', ($2::uuid[])[step], 'label', jsonb_build_object('en', 'Former status')),
               jsonb_build_object('id', ($2::uuid[])[step + 1], 'label', jsonb_build_object('en', 'Next status')),
               i.reporter_id, 'import', now() - make_interval(days => 40 + (i.key_number * 7 + step * 31) % 300)
        FROM issue i, generate_series(1, 4) step
        WHERE i.project_id = $1 AND step < array_position($2::uuid[], i.status_id)
        UNION ALL
        SELECT uuidv7(), app_current_tenant(), 'issue', i.id, uuidv7(), 'updated', 'priority',
               '"low"', to_jsonb(i.priority), i.reporter_id, 'import',
               now() - make_interval(days => 40 + i.key_number % 300)
        FROM issue i
        WHERE i.project_id = $1 AND i.key_number % 3 = 0
        "#,
    )
    .bind(project.id)
    .bind(&shared.types.statuses[..])
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        r#"
        INSERT INTO issue_link (id, tenant_id, source_id, target_id, link_type)
        SELECT uuidv7(), app_current_tenant(), a.id, b.id, 'relates_to'
        FROM issue a JOIN issue b ON b.project_id = a.project_id AND b.key_number = a.key_number + 1
        WHERE a.project_id = $1 AND a.key_number % 3 = 0
        "#,
    )
    .bind(project.id)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A Kanban board of the project, with the application's default columns.
async fn board(conn: &mut PgConnection, shared: &Shared, project: &ProjectData) -> Result<Uuid, Error> {
    let refs: Vec<domain::boards::StatusRef> = shared
        .types
        .status_refs
        .iter()
        .filter_map(|(key, category)| {
            Category::parse(category).map(|category| domain::boards::StatusRef {
                key: key.clone(),
                category,
            })
        })
        .collect();
    let columns = domain::boards::default_columns(&refs, "en");
    let column_inputs: Vec<ColumnInput<'_>> = columns
        .iter()
        .map(|c| ColumnInput {
            name: &c.name,
            statuses: &c.statuses,
            wip_limit: c.wip_limit,
        })
        .collect();
    let quick: Vec<QuickFilter> = domain::boards::default_quick_filters("en")
        .into_iter()
        .map(|q| QuickFilter {
            label: q.label,
            query: q.query,
        })
        .collect();
    let name = format!("{} board", project.key);
    let filter = format!("project = {}", project.key);
    let input = BoardInput {
        name: &name,
        kind: "kanban",
        filter: &filter,
        estimation: "points",
        swimlanes: "none",
        quick_filters: &quick,
        columns: &column_inputs,
    };
    let id = new_id();
    match infra::boards::insert(conn, id, project.id, shared.members[0], &input).await? {
        Ok(_) => Ok(id),
        Err(conflict) => Err(format!("board {}: {conflict:?}", project.key).into()),
    }
}

/// Assignments on a share of the dated tickets: one resource each, an hour
/// or two a day or a share of its days over the ticket's dates. Each lane
/// writes the assignments of its own resources, so that two transactions
/// never update the same days of a resource. Their count.
async fn assign(
    app: &PgPool,
    shared: &Arc<Shared>,
    dated: &[Dated],
    resources: &[Uuid],
    parallel: usize,
) -> Result<u64, Error> {
    if resources.is_empty() {
        return Ok(0);
    }
    let mut rng = Rng::derived(shared.seed, &[shared.tenant_index, 2]);
    let parallel = parallel.max(1);
    let mut lanes: Vec<Vec<(Dated, usize, Mode, u32)>> = vec![Vec::new(); parallel];
    for ticket in dated {
        if !rng.chance(shared.plan.assignment_percent) {
            continue;
        }
        let resource = usize::try_from(rng.below(resources.len() as u64))?;
        let (mode, value) = if rng.chance(80) {
            (Mode::HoursPerDay, u32::try_from(rng.between(2, 4) * 30)?)
        } else {
            (Mode::Percentage, u32::try_from(rng.between(1, 4) * 10)?)
        };
        lanes[resource % parallel].push((*ticket, resource, mode, value));
    }
    // The monthly partitions of the daily loads, all at once: created by
    // the lanes, they would wait for each other's locks.
    if let (Some(first), Some(last)) = (
        dated.iter().map(|d| d.start).min(),
        dated.iter().map(|d| d.due).max(),
    ) {
        let mut tx = infra::db::begin_tenant_tx(app, shared.tenant).await?;
        sqlx::query_scalar!("SELECT app_ensure_load_partitions($1, $2)", first, last)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
    }
    let mut tasks = tokio::task::JoinSet::new();
    for lane in lanes {
        let (app, shared, resources) = (app.clone(), Arc::clone(shared), resources.to_vec());
        tasks.spawn(async move {
            let mut count = 0u64;
            for batch in lane.chunks(200) {
                let mut attempt = 0;
                loop {
                    match assign_batch(&app, &shared, &resources, batch).await {
                        Ok(written) => {
                            count += written;
                            break;
                        }
                        Err(error) if attempt < 3 && is_deadlock(&error) => attempt += 1,
                        Err(error) => return Err(error),
                    }
                }
            }
            Ok::<_, Error>(count)
        });
    }
    let mut total = 0;
    while let Some(count) = tasks.join_next().await {
        total += count??;
    }
    Ok(total)
}

/// One transaction of assignments; how many were written.
async fn assign_batch(
    app: &PgPool,
    shared: &Shared,
    resources: &[Uuid],
    batch: &[(Dated, usize, Mode, u32)],
) -> Result<u64, Error> {
    let mut tx = infra::db::begin_tenant_tx(app, shared.tenant).await?;
    let mut count = 0;
    for (ticket, resource, mode, value) in batch {
        let input = AssignmentInput {
            provisional: false,
            segments: vec![StoredSegment {
                start: ticket.start,
                end: ticket.due,
                mode: *mode,
                value: *value,
            }],
        };
        let inserted = infra::assignments::insert(
            &mut tx,
            new_id(),
            ticket.issue,
            resources[*resource],
            &input,
            Some(shared.members[0]),
        )
        .await?;
        if inserted.is_ok() {
            count += 1;
        }
    }
    tx.commit().await?;
    Ok(count)
}

/// A few weekly recurring tasks, each with a resource, their occurrences
/// written as the worker would. Their count.
async fn series(
    app: &PgPool,
    shared: &Shared,
    projects: &[ProjectData],
    resources: &[Uuid],
) -> Result<u64, Error> {
    let mut rng = Rng::derived(shared.seed, &[shared.tenant_index, 3]);
    let task = shared.types.work[1];
    let mut count = 0;
    for number in 0..shared.plan.series {
        let (Some(project), Some(resource)) = (rng.pick(projects), rng.pick(resources)) else {
            break;
        };
        let mut tx = infra::db::begin_tenant_tx(app, shared.tenant).await?;
        let id = new_id();
        let summary = format!("Weekly check {}", number + 1);
        infra::recurring_series::insert(
            &mut tx,
            &infra::recurring_series::NewSeries {
                id,
                project_id: project.id,
                summary: &summary,
                type_id: task,
                priority: "medium",
                rrule: "FREQ=WEEKLY",
                starts_on: day(shared.today, rng.between(-60, 0)),
                time_zone: "Europe/Paris",
                exception_dates: &[],
                duration_minutes: 60,
                non_working_day: "next",
                created_by: shared.members[0],
                resources: &[*resource],
            },
        )
        .await?;
        infra::occurrences::materialize(&mut tx, Some(id)).await?;
        tx.commit().await?;
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_full_scale_is_three_years_of_a_large_organization() {
        let full = Scale::full("default");
        let large = &full.tenants[0];
        assert_eq!(large.slug, "default");
        assert_eq!(large.projects(), 2_000);
        assert_eq!(large.projects() * large.tickets_per_project, 300_000);
        assert_eq!((large.members, large.resources), (1_000, 500));
        assert_eq!(full.tenants.len(), 3);
        let ci = Scale::named("ci", "load").unwrap();
        assert!(ci.tenants[0].projects() * ci.tenants[0].tickets_per_project < 1_000);
        assert!(Scale::named("huge", "load").is_none());
    }

    #[test]
    fn members_have_varied_names() {
        assert_eq!(person_name(0), "Camille Martin 0");
        assert_eq!(person_name(25), "Nathan Bernard 25");
    }

    #[test]
    fn plain_text_becomes_paragraphs() {
        let (json, html) = plain(&["One.", "Two."]);
        assert_eq!(json["content"].as_array().unwrap().len(), 2);
        assert_eq!(html, "<p>One.</p><p>Two.</p>");
    }
}
