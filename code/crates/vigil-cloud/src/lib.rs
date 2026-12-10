//! Vigil Cloud: the multi-tenant service behind the dashboard.
//!
//! - Organisation: tenant → site (care home) → unit (wing) → apartment, with
//!   residents (pseudonymous), members (admin, nurse, family) and devices.
//! - Devices: built with a factory identity and a claim code
//!   ([`factory`]); an admin claims one by serial and code; it then
//!   bootstraps a credential and its site's gateway sends the product's
//!   outputs up ([`device`]): care events, breathing estimates, robot modes,
//!   heartbeats. Maps come from the robot's mapping run or a floor-plan
//!   import and go live once staff confirm their zones.
//! - Alarms: the room node runs the one alarm lifecycle and reports each
//!   episode's record; staff acknowledge, arrive and resolve through the
//!   API, which signs each action as a command for that node and relays it
//!   through the site's gateway ([`episodes`]).
//! - Isolation: every tenant table is under Postgres row-level security;
//!   each request runs in a transaction bound to one tenant ([`db`]).
//! - The Demo tenant is a care home whose devices are the simulator's:
//!   [`demo`] onboards it through the API and replays the simulated night
//!   through the device protocol, like real devices; [`export`] writes its
//!   API responses for the static website with these same handlers.

pub mod api;
pub mod auth;
pub mod clock;
pub mod commissioning;
pub mod db;
pub mod demo;
pub mod device;
pub mod episodes;
pub mod error;
pub mod exits;
pub mod export;
pub mod factory;
pub mod ids;
pub mod insights;
pub mod invites;
pub mod live;
pub mod pgtemp;
pub mod places;
pub mod places_audit;
pub mod replies;
pub mod sensors;
pub mod stepdowns;
pub mod transport;
pub mod views;
pub mod zones;

use std::sync::Arc;

/// Everything a request handler needs.
#[derive(Clone)]
pub struct AppState {
    pub pool: sqlx::PgPool,
    pub clock: Arc<dyn clock::Clock>,
    pub ids: Arc<ids::Ids>,
    /// The command key staff actions are signed with; without it they answer 503.
    pub signer: Option<Arc<episodes::CommandSigner>>,
}

impl AppState {
    pub fn new(pool: sqlx::PgPool, clock: Arc<dyn clock::Clock>, ids: ids::Ids) -> Self {
        AppState { pool, clock, ids: Arc::new(ids), signer: None }
    }

    pub fn with_signer(mut self, signer: episodes::CommandSigner) -> Self {
        self.signer = Some(Arc::new(signer));
        self
    }
}
