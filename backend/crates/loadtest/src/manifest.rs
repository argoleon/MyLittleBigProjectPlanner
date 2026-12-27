//! What the generator wrote, for the load scenarios: the tenants, their
//! users and tokens, projects, boards, resources and teams.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub seed: u64,
    pub scale: String,
    /// The day the dates were drawn around (`YYYY-MM-DD`).
    pub today: String,
    pub tenants: Vec<TenantData>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TenantData {
    pub slug: String,
    pub id: Uuid,
    pub users: Vec<User>,
    pub portfolios: Vec<NodeData>,
    pub projects: Vec<ProjectData>,
    pub resources: Vec<Uuid>,
    pub teams: Vec<Uuid>,
    pub tickets: u64,
    pub comments: u64,
    pub time_entries: u64,
    pub assignments: u64,
    pub series: u64,
}

/// A member the load test acts as: their personal API token, and the
/// portfolio they are project manager of.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct User {
    pub email: String,
    pub account: Uuid,
    pub token: String,
    pub portfolio: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NodeData {
    pub key: String,
    pub id: Uuid,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectData {
    pub key: String,
    pub id: Uuid,
    /// Its tickets are `KEY-1` to `KEY-tickets`.
    pub tickets: u32,
    pub portfolio: usize,
    pub board: Uuid,
}
