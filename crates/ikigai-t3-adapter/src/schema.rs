//! The part of Linear's schema that T3's 12 operations use, and no more.
//!
//! Type, field and argument names, and which fields may be null, are Linear's, because T3 decodes
//! every answer against them. Only `T3Viewer` is answered so far. The other queries say they are
//! not built, and the mutations say the ledger is read-only.

use std::sync::Arc;
use std::time::Duration;

use async_graphql::{
    scalar, ComplexObject, Context, EmptySubscription, Enum, Error, InputObject, Object, Request,
    Response, Result, Schema, SimpleObject, ID,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{OnceCell, Semaphore};

use crate::gonk::{Gonk, GonkError, Team as GonkTeam};
use crate::text::log;

/// Answers a query whose reads are the next steps of this program.
pub const NOT_BUILT: &str =
    "This version of ikigai-t3-adapter lists ledgers only. It cannot show their items yet.";

/// Answers every mutation.
pub const READ_ONLY: &str =
    "gonk ledgers are read-only through T3. Make this change on gonk's own page.";

/// The most ledgers one answer lists, which is also the most T3 asks for.
const MAX_TEAMS: usize = 250;

/// The most reads of gonk at once. Each holds a thread until it ends, even when nobody waits for it
/// any more. `quic` counts its connections by the same number. gonk itself answers 16 at once on a connection.
pub const MAX_READS: usize = 4;

/// How long T3 waits for gonk, a place among the [`MAX_READS`] included. It is longer than
/// `quic::READ_LIMIT`, so that a read that ran out of time gives its own reason, and much shorter
/// than the 300 seconds T3 waits.
pub const PATIENCE: Duration = Duration::from_secs(15);

pub type AdapterSchema = Schema<Query, Mutation, EmptySubscription>;

/// What the resolvers read.
struct Reads {
    gonk: Arc<dyn Gonk>,
    places: Arc<Semaphore>,
    patience: Duration,
    viewer: String,
}

impl Reads {
    /// Lists the ledgers, on a thread that may block.
    async fn teams(&self) -> Result<Vec<GonkTeam>, GonkError> {
        let read = async {
            let place = Arc::clone(&self.places).acquire_owned().await;
            let gonk = Arc::clone(&self.gonk);
            tokio::task::spawn_blocking(move || {
                // The place is given back when the read ends, not when T3 stops waiting.
                let _place = place;
                gonk.teams()
            })
            .await
        };
        match tokio::time::timeout(self.patience, read).await {
            Ok(Ok(teams)) => teams,
            Ok(Err(_)) => Err(GonkError(
                "Reading the ledgers from gonk failed.".to_string(),
            )),
            Err(_) => Err(GonkError(format!(
                "gonk did not list its ledgers within {} seconds. Try again in a moment.",
                self.patience.as_secs()
            ))),
        }
    }
}

/// What one request has read. A request may name `teams` many times, and gonk is asked once.
#[derive(Default)]
struct Once {
    teams: OnceCell<Result<Vec<GonkTeam>, GonkError>>,
}

/// Answers one request.
pub async fn answer(schema: &AdapterSchema, request: Request) -> Response {
    schema.execute(request.data(Once::default())).await
}

/// The schema over a gonk. `viewer` is the name T3 shows for the signed-in person.
pub fn schema(gonk: Arc<dyn Gonk>, viewer: String) -> AdapterSchema {
    schema_with_patience(gonk, viewer, PATIENCE)
}

/// [`schema`] with another [`PATIENCE`], for a test that cannot wait that long.
pub fn schema_with_patience(
    gonk: Arc<dyn Gonk>,
    viewer: String,
    patience: Duration,
) -> AdapterSchema {
    Schema::build(Query, Mutation, EmptySubscription)
        .data(Reads {
            gonk,
            places: Arc::new(Semaphore::new(MAX_READS)),
            patience,
            viewer,
        })
        .disable_introspection()
        .finish()
}

fn not_built<T>() -> Result<T> {
    Err(Error::new(NOT_BUILT))
}

fn read_only<T>() -> Result<T> {
    Err(Error::new(READ_ONLY))
}

pub struct Query;

#[Object]
impl Query {
    async fn viewer(&self, ctx: &Context<'_>) -> Result<User> {
        Ok(User::named(&ctx.data::<Reads>()?.viewer))
    }

    async fn organization(&self) -> Organization {
        Organization {
            url_key: "gonk".to_string(),
        }
    }

    async fn teams(
        &self,
        ctx: &Context<'_>,
        first: i32,
        filter: Option<TeamFilter>,
    ) -> Result<TeamConnection> {
        if filter.is_some() {
            return not_built();
        }
        let first = usize::try_from(first)
            .ok()
            .filter(|n| (1..=MAX_TEAMS).contains(n))
            .ok_or_else(|| Error::new(format!("`first` must be from 1 to {MAX_TEAMS}.")))?;
        let reads = ctx.data::<Reads>()?;
        let once = ctx.data::<Once>()?;
        let read = once.teams.get_or_init(|| reads.teams()).await;
        let mut teams = read.clone().map_err(|e| Error::new(e.0))?;
        teams.sort_by(|a, b| a.code.cmp(&b.code));
        if teams.len() > first {
            let left_out: Vec<&str> = teams[first..].iter().map(|t| t.ledger.as_str()).collect();
            log(&format!(
                "T3 reads at most {first} ledgers, so these are not shown: {}.",
                left_out.join(", ")
            ));
            teams.truncate(first);
        }
        Ok(TeamConnection {
            nodes: teams.into_iter().map(Team::from).collect(),
        })
    }

    async fn issues(
        &self,
        first: i32,
        after: Option<String>,
        filter: IssueFilter,
        order_by: PaginationOrderBy,
    ) -> Result<IssueConnection> {
        let _ = (first, after, filter, order_by);
        not_built()
    }

    async fn issue(&self, id: String) -> Result<Issue> {
        let _ = id;
        not_built()
    }

    async fn comment(&self, id: String) -> Result<Comment> {
        let _ = id;
        not_built()
    }

    async fn issue_labels(
        &self,
        first: i32,
        filter: IssueLabelFilter,
    ) -> Result<IssueLabelConnection> {
        let _ = (first, filter);
        not_built()
    }
}

pub struct Mutation;

#[Object]
impl Mutation {
    async fn issue_create(&self, input: IssueCreateInput) -> Result<IssuePayload> {
        let _ = input;
        read_only()
    }

    async fn issue_update(&self, id: String, input: IssueUpdateInput) -> Result<IssuePayload> {
        let _ = (id, input);
        read_only()
    }

    async fn comment_create(&self, input: CommentCreateInput) -> Result<CommentPayload> {
        let _ = input;
        read_only()
    }

    async fn reaction_create(&self, input: ReactionCreateInput) -> Result<ReactionPayload> {
        let _ = input;
        read_only()
    }

    async fn reaction_delete(&self, id: String) -> Result<DeletePayload> {
        let _ = id;
        read_only()
    }
}

// What T3 reads.

#[derive(SimpleObject)]
pub struct User {
    pub id: ID,
    pub name: String,
    pub display_name: String,
    pub email: String,
    pub avatar_url: Option<String>,
}

impl User {
    /// A person as gonk knows one: by name only. T3 needs an email address and gets an empty one.
    pub fn named(name: &str) -> User {
        User {
            id: ID(format!("author:{name}")),
            name: name.to_string(),
            display_name: name.to_string(),
            email: String::new(),
            avatar_url: None,
        }
    }
}

#[derive(SimpleObject)]
pub struct Organization {
    pub url_key: String,
}

#[derive(SimpleObject)]
#[graphql(complex)]
pub struct Team {
    pub id: ID,
    pub key: String,
    pub name: String,
}

impl From<GonkTeam> for Team {
    fn from(team: GonkTeam) -> Team {
        Team {
            id: ID(team.ledger.clone()),
            key: team.code,
            name: team.ledger,
        }
    }
}

#[ComplexObject]
impl Team {
    async fn states(&self, first: i32) -> Result<WorkflowStateConnection> {
        let _ = first;
        not_built()
    }

    async fn labels(&self, first: i32) -> Result<IssueLabelConnection> {
        let _ = first;
        not_built()
    }

    async fn members(&self, first: i32) -> Result<UserConnection> {
        let _ = first;
        not_built()
    }

    async fn templates(&self) -> Result<TemplateConnection> {
        not_built()
    }
}

#[derive(SimpleObject)]
pub struct TeamConnection {
    pub nodes: Vec<Team>,
}

#[derive(SimpleObject)]
#[graphql(complex)]
pub struct Issue {
    pub id: ID,
    pub identifier: String,
    pub number: f64,
    pub title: String,
    pub description: Option<String>,
    pub url: String,
    pub created_at: DateTime,
    pub updated_at: DateTime,
    pub completed_at: Option<DateTime>,
    pub canceled_at: Option<DateTime>,
    pub state: WorkflowState,
    pub team: Team,
    pub creator: Option<User>,
    pub bot_actor: Option<ActorBot>,
    pub assignee: Option<User>,
    pub reactions: Vec<Reaction>,
}

#[ComplexObject]
impl Issue {
    async fn labels(&self, first: Option<i32>) -> Result<IssueLabelConnection> {
        let _ = first;
        not_built()
    }

    async fn comments(
        &self,
        first: i32,
        after: Option<String>,
        order_by: PaginationOrderBy,
    ) -> Result<CommentConnection> {
        let _ = (first, after, order_by);
        not_built()
    }

    async fn attachments(&self, first: i32) -> Result<AttachmentConnection> {
        let _ = first;
        not_built()
    }

    async fn history(
        &self,
        first: i32,
        order_by: PaginationOrderBy,
    ) -> Result<IssueHistoryConnection> {
        let _ = (first, order_by);
        not_built()
    }
}

#[derive(SimpleObject)]
pub struct IssueConnection {
    pub nodes: Vec<Issue>,
    pub page_info: PageInfo,
}

#[derive(SimpleObject)]
pub struct Comment {
    pub id: ID,
    pub body: String,
    pub created_at: DateTime,
    pub url: String,
    pub user: Option<User>,
    pub bot_actor: Option<ActorBot>,
    pub reactions: Vec<Reaction>,
    pub issue: Option<Issue>,
}

#[derive(SimpleObject)]
pub struct CommentConnection {
    pub nodes: Vec<Comment>,
    pub page_info: PageInfo,
}

#[derive(SimpleObject)]
pub struct WorkflowState {
    pub id: ID,
    pub name: String,
    #[graphql(name = "type")]
    pub kind: String,
    pub position: f64,
}

#[derive(SimpleObject)]
pub struct WorkflowStateConnection {
    pub nodes: Vec<WorkflowState>,
    pub page_info: PageInfo,
}

#[derive(SimpleObject)]
pub struct IssueLabel {
    pub id: ID,
    pub name: String,
    pub color: String,
    pub description: Option<String>,
}

#[derive(SimpleObject)]
pub struct IssueLabelConnection {
    pub nodes: Vec<IssueLabel>,
    pub page_info: PageInfo,
}

#[derive(SimpleObject)]
pub struct UserConnection {
    pub nodes: Vec<User>,
    pub page_info: PageInfo,
}

#[derive(SimpleObject)]
pub struct ActorBot {
    pub name: Option<String>,
    pub user_display_name: Option<String>,
    pub avatar_url: Option<String>,
}

#[derive(SimpleObject)]
pub struct Reaction {
    pub id: ID,
    pub emoji: String,
    pub user: Option<User>,
}

#[derive(SimpleObject)]
pub struct Attachment {
    pub url: String,
    pub title: String,
    pub source_type: Option<String>,
    pub metadata: JsonObject,
}

#[derive(SimpleObject)]
pub struct AttachmentConnection {
    pub nodes: Vec<Attachment>,
}

#[derive(SimpleObject)]
pub struct IssueHistory {
    pub id: ID,
    pub created_at: DateTime,
    pub actor: Option<User>,
    pub bot_actor: Option<ActorBot>,
    pub from_state: Option<WorkflowState>,
    pub to_state: Option<WorkflowState>,
    pub from_assignee: Option<User>,
    pub to_assignee: Option<User>,
    pub added_labels: Option<Vec<IssueLabel>>,
    pub removed_labels: Option<Vec<IssueLabel>>,
    pub from_title: Option<String>,
    pub to_title: Option<String>,
}

#[derive(SimpleObject)]
pub struct IssueHistoryConnection {
    pub nodes: Vec<IssueHistory>,
}

#[derive(SimpleObject)]
pub struct Template {
    pub id: ID,
    pub name: String,
    pub description: Option<String>,
    pub content: Option<String>,
    #[graphql(name = "type")]
    pub kind: String,
    pub has_form_fields: bool,
    pub template_data: Json,
}

#[derive(SimpleObject)]
pub struct TemplateConnection {
    pub nodes: Vec<Template>,
}

#[derive(SimpleObject)]
pub struct PageInfo {
    pub has_next_page: bool,
    pub end_cursor: Option<String>,
}

/// A time in ISO 8601, as gonk wrote it.
#[derive(Serialize, Deserialize)]
pub struct DateTime(pub String);
scalar!(DateTime);

#[derive(Serialize, Deserialize)]
pub struct Json(pub serde_json::Value);
scalar!(Json, "JSON");

#[derive(Serialize, Deserialize)]
pub struct JsonObject(pub serde_json::Map<String, serde_json::Value>);
scalar!(JsonObject, "JSONObject");

#[derive(SimpleObject)]
pub struct IssuePayload {
    pub success: bool,
    pub issue: Option<Issue>,
}

#[derive(SimpleObject)]
pub struct CommentPayload {
    pub success: bool,
}

#[derive(SimpleObject)]
pub struct ReactionPayload {
    pub success: bool,
}

#[derive(SimpleObject)]
pub struct DeletePayload {
    pub success: bool,
}

// What T3 sends. A field that is not here fails validation by name, so no filter is ever dropped
// without a word.

#[derive(Enum, Clone, Copy, PartialEq, Eq)]
#[graphql(rename_items = "camelCase")]
pub enum PaginationOrderBy {
    CreatedAt,
    UpdatedAt,
}

#[derive(InputObject)]
pub struct StringComparator {
    pub eq: Option<String>,
    #[graphql(name = "in")]
    pub one_of: Option<Vec<String>>,
    #[graphql(name = "nin")]
    pub none_of: Option<Vec<String>>,
    pub contains_ignore_case: Option<String>,
}

#[derive(InputObject)]
pub struct NullableStringComparator {
    pub contains_ignore_case: Option<String>,
}

#[derive(InputObject)]
pub struct NumberComparator {
    pub eq: Option<f64>,
}

#[derive(InputObject)]
pub struct TeamFilter {
    pub key: Option<StringComparator>,
}

#[derive(InputObject)]
pub struct NullableTeamFilter {
    #[graphql(name = "null")]
    pub is_null: Option<bool>,
}

#[derive(InputObject)]
pub struct WorkflowStateFilter {
    #[graphql(name = "type")]
    pub kind: Option<StringComparator>,
}

#[derive(InputObject)]
pub struct UserFilter {
    pub display_name: Option<StringComparator>,
}

#[derive(InputObject)]
pub struct NullableUserFilter {
    pub display_name: Option<StringComparator>,
}

#[derive(InputObject)]
pub struct UserCollectionFilter {
    pub some: Option<UserFilter>,
}

#[derive(InputObject)]
pub struct IssueLabelFilter {
    pub name: Option<StringComparator>,
    pub team: Option<NullableTeamFilter>,
}

#[derive(InputObject)]
pub struct IssueLabelCollectionFilter {
    pub some: Option<IssueLabelFilter>,
}

#[derive(InputObject)]
pub struct IssueFilter {
    pub team: Option<TeamFilter>,
    pub state: Option<WorkflowStateFilter>,
    pub assignee: Option<NullableUserFilter>,
    pub creator: Option<NullableUserFilter>,
    pub subscribers: Option<UserCollectionFilter>,
    pub labels: Option<IssueLabelCollectionFilter>,
    pub title: Option<StringComparator>,
    pub description: Option<NullableStringComparator>,
    pub number: Option<NumberComparator>,
    pub and: Option<Vec<IssueFilter>>,
    pub or: Option<Vec<IssueFilter>>,
}

#[derive(InputObject)]
pub struct IssueCreateInput {
    pub team_id: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub label_ids: Option<Vec<String>>,
    pub assignee_id: Option<String>,
}

#[derive(InputObject)]
pub struct IssueUpdateInput {
    pub title: Option<String>,
    pub description: Option<String>,
    pub label_ids: Option<Vec<String>>,
    pub assignee_id: Option<String>,
    pub state_id: Option<String>,
}

#[derive(InputObject)]
pub struct CommentCreateInput {
    pub issue_id: Option<String>,
    pub body: Option<String>,
}

#[derive(InputObject)]
pub struct ReactionCreateInput {
    pub issue_id: Option<String>,
    pub comment_id: Option<String>,
    pub emoji: String,
}
