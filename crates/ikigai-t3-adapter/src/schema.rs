//! The part of Linear's schema that T3's 12 operations use, and no more.
//!
//! Type, field and argument names, and which fields may be null, are Linear's, because T3 decodes
//! every answer against them. A ledger is a team and an item is an issue. What gonk does not have
//! is empty, and what gonk cannot be asked for is refused with a sentence.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use async_graphql::{
    scalar, Context, EmptySubscription, Enum, Error, InputObject, MaybeUndefined, Object, Request,
    Response, Result, Schema, SimpleObject, Value, ID,
};
use serde::{Deserialize, Serialize};

use crate::cursor;
use crate::drift::Validation;
use crate::filter::{self, Wanted};
use crate::gonk::{Gonk, GonkError, State, Team as GonkTeam, NOT_SENT};
use crate::items::{Item, Sort, Status, MAX_NUMBER};
use crate::reads::ONE_COMMENT;
use crate::reads::{About, Asked, Charge, Reads, FIELD, MAX_PAGE, PATIENCE};
use crate::text::brief;

/// Answers a mutation this adapter does not support.
pub const UNSUPPORTED_CHANGE: &str =
    "Through T3, a gonk ledger takes comments and supported state changes only. Make this change \
     on gonk's own page.";

/// Answers a comment with no text in it.
pub const EMPTY_COMMENT: &str =
    "A comment cannot be empty or only spaces, so nothing was written. Write some text first.";

/// Answers a comment that names no issue.
const NO_ISSUE: &str = "A comment needs the `issueId` of its issue, so nothing was written.";

/// Answers a page that cannot be found again.
const NO_CURSOR: &str = "This list cannot be continued: the cursor is not one this adapter gave \
                         for it. Load the list again.";

/// Every label's color. A gonk label has none, and T3 needs one.
const COLOR: &str = "#6b7280";

pub type AdapterSchema = Schema<Query, Mutation, EmptySubscription>;

/// What T3 is shown that gonk does not say.
#[derive(Debug, Clone)]
pub struct Site {
    /// The name of the signed-in person.
    pub viewer: String,
    /// Where gonk's own pages are, with no slash at the end.
    pub page: String,
    /// The IRI gonk gives this program's certificate, which T3 shows as the viewer.
    pub principal: String,
}

/// Answers one request. A sentence is in the answer once, however many fields it is the answer to.
pub async fn answer(schema: &AdapterSchema, request: Request) -> Response {
    let operation = request.operation_name.clone();
    let mut answer = schema.execute(request.data(Asked::now(operation))).await;
    let mut said = HashSet::new();
    answer.errors.retain(|e| said.insert(e.message.clone()));
    answer
}

/// The schema over a gonk.
pub fn schema(gonk: Arc<dyn Gonk>, site: Site) -> AdapterSchema {
    schema_with_patience(gonk, site, PATIENCE)
}

/// [`schema`] with another [`PATIENCE`], for a test that cannot wait that long.
pub fn schema_with_patience(gonk: Arc<dyn Gonk>, site: Site, patience: Duration) -> AdapterSchema {
    Schema::build(Query, Mutation, EmptySubscription)
        .data(Reads::new(gonk, patience))
        .data(site)
        .extension(Charge)
        .extension(Validation)
        .disable_introspection()
        .finish()
}

fn unsupported_change<T>() -> Result<T> {
    Err(Error::new(UNSUPPORTED_CHANGE))
}

fn said(why: GonkError) -> Error {
    Error::new(why.said)
}

/// The page size T3 asks for, if Linear would accept it.
fn page_size(first: i32) -> Result<usize> {
    usize::try_from(first)
        .ok()
        .filter(|n| (1..=MAX_PAGE).contains(n))
        .ok_or_else(|| Error::new(format!("`first` must be from 1 to {MAX_PAGE}.")))
}

/// An argument as it arrived, with its variables filled in.
fn sent(ctx: &Context<'_>, argument: &str) -> Result<Value> {
    let arguments = ctx.field().arguments()?;
    let found = arguments.into_iter().find(|(name, _)| name == argument);
    Ok(found.map_or(Value::Null, |(_, value)| value))
}

/// Where a page starts, or for comments where it ends.
fn start(list: &str, after: Option<&str>) -> Result<usize> {
    match after {
        None => Ok(0),
        Some(after) => cursor::read(list, after).ok_or_else(|| Error::new(NO_CURSOR)),
    }
}

/// How a page ends, when the next one would start at `next` of `total`.
fn page_info(list: &str, next: usize, total: usize) -> Result<PageInfo> {
    if next >= total {
        return Ok(PageInfo::LAST);
    }
    PageInfo::next_at(list, next)
}

/// The issue T3 names, by a key such as `MYAPP-12` or by the id this adapter gave it. A ledger T3 is
/// not shown and an item that is not there are one answer, which T3 knows by the words "not found".
async fn find(ctx: &Context<'_>, id: &str) -> Result<Issue> {
    if let Some(issue) = look(ctx, id).await? {
        return Ok(issue);
    }
    Err(Error::new(format!(
        "The issue `{}` was not found in the ledgers T3 is shown.",
        brief(id)
    )))
}

async fn look(ctx: &Context<'_>, id: &str) -> Result<Option<Issue>> {
    let Some(name) = Name::read(id) else {
        return Ok(None);
    };
    let (reads, asked) = (ctx.data::<Reads>()?, ctx.data::<Asked>()?);
    let teams = asked.teams(reads).await.map_err(said)?;
    let team = teams.iter().find(|team| match &name {
        Name::Key(code, _) => team.code.eq_ignore_ascii_case(code),
        Name::Iri(ledger, _) => team.ledger == *ledger,
    });
    let Some(team) = team else {
        return Ok(None);
    };
    let last = match &name {
        Name::Key(_, number) => number.to_string(),
        Name::Iri(_, last) => last.to_string(),
    };
    let item = asked.item(reads, &team.ledger, last).await.map_err(said)?;
    // gonk finds an item by other names too, and only these two are an issue's.
    let asked_for = item.filter(|item| match name {
        Name::Key(_, number) => item.number == number,
        Name::Iri(..) => item.iri == id,
    });
    Ok(asked_for.map(|item| Issue::of(team.clone(), item)))
}

/// What T3 calls an issue.
enum Name<'a> {
    Key(&'a str, u64),
    /// The ledger and the last part of `urn:iki:ledger:{ledger}:item:{id}`.
    Iri(&'a str, &'a str),
}

impl Name<'_> {
    fn read(id: &str) -> Option<Name<'_>> {
        if let Some(rest) = id.strip_prefix("urn:iki:ledger:") {
            let (ledger, last) = rest.split_once(":item:")?;
            let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
            return (!last.is_empty() && last.chars().all(plain))
                .then_some(Name::Iri(ledger, last));
        }
        let (code, digits) = id.split_once('-')?;
        let number = digits.parse().ok()?;
        // `+12` and `012` are numbers to Rust, and no key.
        let is_key = (1..=MAX_NUMBER).contains(&number) && number.to_string() == digits;
        is_key.then_some(Name::Key(code, number))
    }
}

pub struct Query;

#[Object]
impl Query {
    async fn viewer(&self, ctx: &Context<'_>) -> Result<User> {
        Ok(User::named(&ctx.data::<Site>()?.viewer))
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
        let first = page_size(first)?;
        let code = match filter {
            None => None,
            Some(filter) => {
                filter::no_null(&sent(ctx, "filter")?).map_err(Error::new)?;
                let code = filter::code(filter);
                Some(code.ok_or_else(|| {
                    Error::new("Teams are filtered by `key.eq` and nothing else.")
                })?)
            }
        };
        let reads = ctx.data::<Reads>()?;
        let teams = ctx.data::<Asked>()?.teams(reads).await.map_err(said)?;
        let wanted = |team: &&GonkTeam| {
            let is = |code: &String| team.code.eq_ignore_ascii_case(code);
            code.as_ref().is_none_or(is)
        };
        let mut teams: Vec<GonkTeam> = teams.iter().filter(wanted).cloned().collect();
        // A question about one ledger says nothing about the rest.
        if code.is_none() {
            let left_out: Vec<&str> = teams.iter().skip(first).map(|t| &*t.ledger).collect();
            let line = format!(
                "T3 reads at most {first} ledgers, so these are not shown: {}.",
                left_out.join(", ")
            );
            reads.say(About::Ledgers, "", (!left_out.is_empty()).then_some(line));
        }
        teams.truncate(first);
        Ok(TeamConnection {
            nodes: teams.into_iter().map(Team).collect(),
        })
    }

    async fn issues(
        &self,
        ctx: &Context<'_>,
        first: i32,
        after: Option<String>,
        filter: IssueFilter,
        order_by: PaginationOrderBy,
    ) -> Result<IssueConnection> {
        let first = page_size(first)?;
        let sort = match order_by {
            PaginationOrderBy::CreatedAt => Sort::Created,
            PaginationOrderBy::UpdatedAt => Sort::Modified,
        };
        let wanted = Wanted::read(filter, &sent(ctx, "filter")?).map_err(Error::new)?;
        let (reads, asked) = (ctx.data::<Reads>()?, ctx.data::<Asked>()?);
        let teams = asked.teams(reads).await.map_err(said)?;
        let is = |team: &&GonkTeam| team.code.eq_ignore_ascii_case(&wanted.code);
        let team = teams.iter().find(is).ok_or_else(|| {
            Error::new(format!(
                "T3 is shown no ledger with the code `{}`. It is shown those that have a code \
                 and that gonk lets this adapter read.",
                brief(&wanted.code)
            ))
        })?;
        let list = wanted.describe(&team.ledger, sort);
        let offset = start(&list, after.as_deref())?;
        if wanted.nothing {
            return Ok(IssueConnection {
                nodes: Vec::new(),
                page_info: PageInfo::LAST,
            });
        }

        // The item searched for by its number leads the first page. gonk may also list it for its
        // text, on any page, so it is left out of those.
        let lead = match wanted.number().filter(|_| after.is_none()) {
            None => None,
            Some(number) => {
                let item = asked.item(reads, &team.ledger, number.to_string()).await;
                item.map_err(said)?.filter(|item| wanted.admits(item))
            }
        };
        let room = first - usize::from(lead.is_some());
        let mut ask = wanted.ask(&team.ledger, sort, room.max(1));
        ask.offset = offset;
        let page = asked.page(reads, ask).await.map_err(said)?;
        let listed = page.items.iter().take(room);
        let others = listed.filter(|item| Some(item.number) != wanted.number());
        let nodes = lead.iter().chain(others);
        Ok(IssueConnection {
            nodes: nodes
                .map(|item| Issue::of(team.clone(), item.clone()))
                .collect(),
            page_info: page_info(&list, offset + room, page.total)?,
        })
    }

    async fn issue(&self, ctx: &Context<'_>, id: String) -> Result<Issue> {
        find(ctx, &id).await
    }

    async fn comment(&self, ctx: &Context<'_>, id: String) -> Result<Comment> {
        // A comment's id starts with its issue's, because gonk has no way from the one to the other.
        if let Some((issue, comment)) = id.split_once('#') {
            if let Some(issue) = look(ctx, issue).await? {
                let found = issue
                    .item
                    .comments
                    .iter()
                    .find(|c| c.id == comment)
                    .cloned();
                if let Some(comment) = found {
                    return Ok(Comment { issue, comment });
                }
            }
        }
        Err(Error::new(format!(
            "The comment `{}` was not found in the ledgers T3 is shown.",
            brief(&id)
        )))
    }

    /// Labels that belong to no team, of which gonk has none.
    async fn issue_labels(
        &self,
        ctx: &Context<'_>,
        first: i32,
        filter: IssueLabelFilter,
    ) -> Result<IssueLabelConnection> {
        page_size(first)?;
        filter::no_null(&sent(ctx, "filter")?).map_err(Error::new)?;
        let no_team = filter.team.and_then(|team| team.is_null) == Some(true);
        if !no_team || filter.name.is_some() {
            return Err(Error::new(
                "The only labels listed outside a team are those with `team.null` true.",
            ));
        }
        Ok(IssueLabelConnection {
            nodes: Vec::new(),
            page_info: PageInfo::LAST,
        })
    }
}

pub struct Mutation;

#[Object]
impl Mutation {
    async fn issue_create(&self, input: IssueCreateInput) -> Result<IssuePayload> {
        let _ = input;
        unsupported_change()
    }

    async fn issue_update(
        &self,
        ctx: &Context<'_>,
        id: String,
        input: IssueUpdateInput,
    ) -> Result<IssuePayload> {
        if !input.title.is_undefined()
            || !input.description.is_undefined()
            || !input.label_ids.is_undefined()
        {
            return unsupported_change();
        }
        // `stateId: null` is a field too, and asks for nothing gonk has.
        let state_id = match &input.state_id {
            MaybeUndefined::Undefined => None,
            MaybeUndefined::Null => return unsupported_change(),
            MaybeUndefined::Value(state) => Some(state.as_str()),
        };
        let viewer = &ctx.data::<Site>()?.viewer;
        let state = match (&input.assignee_id, state_id) {
            (MaybeUndefined::Undefined, Some("gonk-deferred")) => {
                return Err(Error::new(
                    "Defer this item in gonk, so nothing was written.",
                ))
            }
            (MaybeUndefined::Undefined, Some("gonk-open")) => State::Open,
            (MaybeUndefined::Undefined, Some("gonk-claimed")) => State::Claimed,
            (MaybeUndefined::Undefined, Some("gonk-done")) => State::Done,
            (MaybeUndefined::Undefined, Some("gonk-duplicate")) => State::Duplicate,
            (MaybeUndefined::Undefined, Some("gonk-dropped")) => State::Wontfix,
            (MaybeUndefined::Null, None) => State::Unassigned,
            (MaybeUndefined::Value(person), None) if *person == User::named(viewer).id.0 => {
                State::Claimed
            }
            (MaybeUndefined::Value(_), None) => {
                return Err(Error::new(format!(
                    "Only {} can be assigned, which claims the item on gonk, so nothing was \
                     written.",
                    brief(viewer)
                )))
            }
            _ => return unsupported_change(),
        };
        let issue = look(ctx, &id)
            .await
            .map_err(|e| {
                Error::new(format!(
                    "{} The state change was not sent, so nothing was written.",
                    e.message
                ))
            })?
            .ok_or_else(|| {
                Error::new(format!(
                "The issue `{}` was not found in the ledgers T3 is shown, so nothing was written.",
                brief(&id)
            ))
            })?;
        let asked = ctx.data::<Asked>()?;
        let reads = ctx.data::<Reads>()?;
        match asked
            .set_state(
                reads,
                &issue.team.ledger,
                &issue.item.iri,
                state,
                &ctx.data::<Site>()?.viewer,
            )
            .await
        {
            Ok(()) => Ok(IssuePayload {
                success: true,
                issue: None,
            }),
            Err(crate::gonk::Unwritten::NotSent(e)) => Err(Error::new(format!(
                "{} The state change was not sent, so nothing was written.",
                e.said
            ))),
            Err(e) => Err(Error::new(e.error().said.clone())),
        }
    }

    /// The text is sent as it came, and only to an issue T3 is shown.
    async fn comment_create(
        &self,
        ctx: &Context<'_>,
        input: CommentCreateInput,
    ) -> Result<CommentPayload> {
        let asked = ctx.data::<Asked>()?;
        if asked.has_commented() {
            return Err(Error::new(ONE_COMMENT));
        }
        let id = input.issue_id.ok_or_else(|| Error::new(NO_ISSUE))?;
        let text = input.body.unwrap_or_default();
        if text.trim().is_empty() {
            return Err(Error::new(EMPTY_COMMENT));
        }
        let not_sent = |e: Error| Error::new(format!("{} {NOT_SENT}", e.message));
        let Some(issue) = look(ctx, &id).await.map_err(not_sent)? else {
            return Err(Error::new(format!(
                "The issue `{}` was not found in the ledgers T3 is shown, so nothing was written.",
                brief(&id)
            )));
        };
        let reads = ctx.data::<Reads>()?;
        let (ledger, item) = (&issue.team.ledger, &issue.item.iri);
        match asked.comment(reads, ledger, item, &text).await {
            Ok(()) => Ok(CommentPayload { success: true }),
            Err(why) => Err(Error::new(why.said())),
        }
    }

    async fn reaction_create(&self, input: ReactionCreateInput) -> Result<ReactionPayload> {
        let _ = input;
        unsupported_change()
    }

    async fn reaction_delete(&self, id: String) -> Result<DeletePayload> {
        let _ = id;
        unsupported_change()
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

    /// A person or a certificate as gonk recorded it, under a name a person can read. This
    /// program's own certificate is the viewer, and another is `client` and the first 12
    /// characters of its fingerprint, which `ikigai-gonk client list` shows. The `id` keeps the
    /// whole IRI, so two certificates are never one person.
    pub fn shown(recorded: &str, site: &Site) -> User {
        let shown = if recorded == site.principal {
            site.viewer.clone()
        } else {
            crate::gonk::certificate_name(recorded)
        };
        User {
            display_name: shown.clone(),
            name: shown,
            ..User::named(recorded)
        }
    }
}

#[derive(SimpleObject)]
pub struct Organization {
    pub url_key: String,
}

pub struct Team(GonkTeam);

#[Object]
impl Team {
    async fn id(&self) -> ID {
        ID(self.0.ledger.clone())
    }

    async fn key(&self) -> &str {
        &self.0.code
    }

    async fn name(&self) -> &str {
        &self.0.ledger
    }

    async fn states(&self, first: i32) -> Result<WorkflowStateConnection> {
        let first = page_size(first)?;
        let all = WorkflowState::ALL.len();
        Ok(WorkflowStateConnection {
            nodes: WorkflowState::ALL.into_iter().take(first).collect(),
            page_info: PageInfo::cut_at(first, all),
        })
    }

    async fn labels(&self, ctx: &Context<'_>, first: i32) -> Result<IssueLabelConnection> {
        let first = page_size(first)?;
        let asked = ctx.data::<Asked>()?;
        let labels = asked.labels(ctx.data::<Reads>()?, &self.0.ledger).await;
        let labels = labels.map_err(said)?;
        IssueLabelConnection::of(asked, &labels, first)
    }

    /// The viewer, and nobody else: the only person this program claims an item for.
    async fn members(&self, ctx: &Context<'_>, first: i32) -> Result<UserConnection> {
        let first = page_size(first)?;
        let viewer = User::named(&ctx.data::<Site>()?.viewer);
        Ok(UserConnection {
            nodes: std::iter::once(viewer).take(first).collect(),
            page_info: PageInfo::LAST,
        })
    }

    async fn templates(&self) -> TemplateConnection {
        TemplateConnection { nodes: Vec::new() }
    }
}

#[derive(SimpleObject)]
pub struct TeamConnection {
    pub nodes: Vec<Team>,
}

/// An item. What is asked of it is copied from it, and nothing else.
#[derive(Clone)]
pub struct Issue {
    team: GonkTeam,
    item: Arc<Item>,
}

impl Issue {
    fn of(team: GonkTeam, item: Arc<Item>) -> Issue {
        Issue { team, item }
    }

    fn page(&self, ctx: &Context<'_>) -> Result<String> {
        let page = &ctx.data::<Site>()?.page;
        Ok(format!(
            "{page}/l/{}/item/{}",
            self.team.ledger, self.item.number
        ))
    }

    /// A list comes without its items' text, and reading each of them would be a read for each.
    fn has(&self, part: &str, field: &str) -> Result<()> {
        if self.item.omits(part) {
            return Err(Error::new(format!(
                "A list of issues has no `{field}`. Ask for one issue at a time."
            )));
        }
        Ok(())
    }
}

#[Object]
impl Issue {
    async fn id(&self) -> ID {
        ID(self.item.iri.clone())
    }

    async fn identifier(&self) -> String {
        format!("{}-{}", self.team.code, self.item.number)
    }

    async fn number(&self) -> f64 {
        self.item.number as f64
    }

    async fn title(&self) -> &str {
        &self.item.title
    }

    async fn description(&self) -> Result<Option<&str>> {
        self.has("body", "description")?;
        Ok(Some(&self.item.body))
    }

    async fn url(&self, ctx: &Context<'_>) -> Result<String> {
        self.page(ctx)
    }

    async fn created_at(&self) -> DateTime {
        DateTime(self.item.created.clone())
    }

    async fn updated_at(&self) -> DateTime {
        DateTime(self.item.modified.clone())
    }

    async fn completed_at(&self) -> Option<DateTime> {
        (self.item.status == Status::Closed && self.item.closed_reason.as_deref() == Some("done"))
            .then(|| self.item.closed_at.clone().map(DateTime))
            .flatten()
    }

    async fn canceled_at(&self) -> Option<DateTime> {
        (self.item.status == Status::Closed && self.item.closed_reason.as_deref() != Some("done"))
            .then(|| self.item.closed_at.clone().map(DateTime))
            .flatten()
    }

    async fn state(&self) -> WorkflowState {
        WorkflowState::of(&self.item)
    }

    async fn team(&self) -> Team {
        Team(self.team.clone())
    }

    async fn creator(&self, ctx: &Context<'_>) -> Result<Option<User>> {
        let site = ctx.data::<Site>()?;
        Ok(self.item.author.as_deref().map(|a| User::shown(a, site)))
    }

    async fn bot_actor(&self) -> Option<ActorBot> {
        None
    }

    /// Whoever has claimed the item.
    async fn assignee(&self, ctx: &Context<'_>) -> Result<Option<User>> {
        let claim = self.item.claim.as_ref();
        let site = ctx.data::<Site>()?;
        Ok(claim.map(|claim| User::shown(&claim.holder, site)))
    }

    async fn reactions(&self) -> Vec<Reaction> {
        Vec::new()
    }

    /// Without `first`, every one of them.
    async fn labels(&self, ctx: &Context<'_>, first: Option<i32>) -> Result<IssueLabelConnection> {
        let labels = &self.item.labels;
        // T3 asks for both in one query, and only the one with a `first` can leave any out.
        let first = match first {
            None => labels.len(),
            Some(first) => {
                let first = page_size(first)?;
                let line = format!(
                    "T3 reads at most {first} labels of {}-{}, which has {}.",
                    self.team.code,
                    self.item.number,
                    labels.len()
                );
                let line = (labels.len() > first).then_some(line);
                let reads = ctx.data::<Reads>()?;
                reads.say(About::ItemLabels, &self.item.iri, line);
                first
            }
        };
        IssueLabelConnection::of(ctx.data::<Asked>()?, labels, first)
    }

    /// The first page is the newest comments, and each next page the ones just before those. Inside
    /// a page the oldest is first. T3 puts each page in front of what it has, in the order it came.
    async fn comments(
        &self,
        ctx: &Context<'_>,
        first: i32,
        after: Option<String>,
        order_by: PaginationOrderBy,
    ) -> Result<CommentConnection> {
        let first = page_size(first)?;
        self.has("comments", "comments")?;
        if order_by != PaginationOrderBy::CreatedAt {
            return Err(Error::new(
                "Comments are listed by `createdAt` and nothing else.",
            ));
        }
        if self.item.comments_total.is_some() {
            return self.comment_page(ctx, first, after).await;
        }
        // A comment is only ever added at the end, so the number of older ones stays right when more
        // arrive between two pages.
        let list = format!("the comments of {}, newest page first", self.item.iri);
        let total = self.item.comments.len();
        let end = match after {
            None => total,
            Some(after) => start(&list, Some(&after))?.min(total),
        };
        let older = end.saturating_sub(first);
        let listed = older..end;
        let length = listed.len() * (FIELD + size_of::<Comment>());
        ctx.data::<Asked>()?.charge(length).map_err(Error::new)?;
        Ok(CommentConnection {
            nodes: self.item.comments[listed]
                .iter()
                .map(|comment| Comment {
                    issue: self.clone(),
                    comment: comment.clone(),
                })
                .collect(),
            page_info: if older == 0 {
                PageInfo::LAST
            } else {
                PageInfo::next_at(&list, older)?
            },
        })
    }

    async fn attachments(&self, first: i32) -> Result<AttachmentConnection> {
        page_size(first)?;
        Ok(AttachmentConnection { nodes: Vec::new() })
    }

    async fn history(
        &self,
        first: i32,
        order_by: PaginationOrderBy,
    ) -> Result<IssueHistoryConnection> {
        // An empty list is in every order.
        let _ = order_by;
        page_size(first)?;
        Ok(IssueHistoryConnection { nodes: Vec::new() })
    }
}

impl Issue {
    /// A page of comments from a gonk with comment pages, which gave the newest with the item.
    /// The cursor names the comment a page ends before, so a comment written between two pages
    /// moves none. Pages the item holds are read from it; an older one is one read of gonk.
    async fn comment_page(
        &self,
        ctx: &Context<'_>,
        first: usize,
        after: Option<String>,
    ) -> Result<CommentConnection> {
        let list = format!(
            "the comments of {}, newest page first, by name",
            self.item.iri
        );
        let held = &self.item.comments;
        let before = match &after {
            None => None,
            Some(after) => {
                Some(cursor::read_name(&list, after).ok_or_else(|| Error::new(NO_CURSOR))?)
            }
        };
        // Where the page ends among the comments the item holds, when they fill it or are the
        // oldest. Otherwise the page is gonk's.
        let end = match &before {
            None => Some(held.len()),
            Some(before) => held
                .iter()
                .position(|c| &c.id == before)
                .filter(|at| *at >= first || self.item.older.is_none()),
        };
        let (listed, next) = match end {
            Some(end) => {
                let older = end.saturating_sub(first);
                let listed = held[older..end].to_vec();
                // The oldest listed is the `before` of the next page, which may be gonk's.
                let more = older > 0 || self.item.older.is_some();
                let next = listed.first().filter(|_| more).map(|c| c.id.clone());
                (listed, next)
            }
            None => {
                let before = before.unwrap_or_default();
                let reads = ctx.data::<Reads>()?;
                let asked = ctx.data::<Asked>()?;
                let page = asked
                    .comments(reads, &self.team.ledger, &self.item.iri, &before, first)
                    .await
                    .map_err(said)?;
                (page.comments, page.next)
            }
        };
        let length = listed.len() * (FIELD + size_of::<Comment>());
        ctx.data::<Asked>()?.charge(length).map_err(Error::new)?;
        let page_info = match next {
            None => PageInfo::LAST,
            Some(next) => PageInfo {
                has_next_page: true,
                end_cursor: Some(
                    cursor::write_name(&list, &next).ok_or_else(|| Error::new(NO_CURSOR))?,
                ),
            },
        };
        Ok(CommentConnection {
            nodes: listed
                .into_iter()
                .map(|comment| Comment {
                    issue: self.clone(),
                    comment,
                })
                .collect(),
            page_info,
        })
    }
}

#[derive(SimpleObject)]
pub struct IssueConnection {
    pub nodes: Vec<Issue>,
    pub page_info: PageInfo,
}

/// One comment of an item.
pub struct Comment {
    issue: Issue,
    comment: crate::items::Comment,
}

impl Comment {
    fn comment(&self) -> &crate::items::Comment {
        &self.comment
    }
}

#[Object]
impl Comment {
    async fn id(&self) -> ID {
        ID(format!("{}#{}", self.issue.item.iri, self.comment().id))
    }

    async fn body(&self) -> &str {
        &self.comment().text
    }

    async fn created_at(&self) -> DateTime {
        DateTime(self.comment().time.clone())
    }

    async fn url(&self, ctx: &Context<'_>) -> Result<String> {
        Ok(format!("{}#{}", self.issue.page(ctx)?, self.comment().id))
    }

    async fn user(&self, ctx: &Context<'_>) -> Result<Option<User>> {
        let site = ctx.data::<Site>()?;
        Ok(self
            .comment()
            .author
            .as_deref()
            .map(|a| User::shown(a, site)))
    }

    async fn bot_actor(&self) -> Option<ActorBot> {
        None
    }

    async fn reactions(&self) -> Vec<Reaction> {
        Vec::new()
    }

    async fn issue(&self) -> Option<Issue> {
        Some(self.issue.clone())
    }
}

#[derive(SimpleObject)]
pub struct CommentConnection {
    pub nodes: Vec<Comment>,
    pub page_info: PageInfo,
}

/// One of five states that every ledger has. gonk's own are open and closed, and T3 sorts and
/// filters by the `type` Linear gives a state.
#[derive(SimpleObject)]
pub struct WorkflowState {
    pub id: &'static str,
    pub name: &'static str,
    #[graphql(name = "type")]
    pub kind: &'static str,
    pub position: f64,
}

impl WorkflowState {
    const DEFERRED: WorkflowState =
        WorkflowState::new(-1.0, "gonk-deferred", "Deferred", "backlog");
    const OPEN: WorkflowState = WorkflowState::new(0.0, "gonk-open", "Open", "unstarted");
    const CLAIMED: WorkflowState = WorkflowState::new(1.0, "gonk-claimed", "Claimed", "started");
    const DONE: WorkflowState = WorkflowState::new(2.0, "gonk-done", "Done", "completed");
    const DROPPED: WorkflowState =
        WorkflowState::new(3.0, "gonk-dropped", "Closed without work", "canceled");
    const DUPLICATE: WorkflowState =
        WorkflowState::new(4.0, "gonk-duplicate", "Duplicate", "duplicate");
    const ALL: [WorkflowState; 6] = [
        WorkflowState::DEFERRED,
        WorkflowState::OPEN,
        WorkflowState::CLAIMED,
        WorkflowState::DONE,
        WorkflowState::DROPPED,
        WorkflowState::DUPLICATE,
    ];

    const fn new(
        position: f64,
        id: &'static str,
        name: &'static str,
        kind: &'static str,
    ) -> WorkflowState {
        WorkflowState {
            id,
            name,
            kind,
            position,
        }
    }

    fn of(item: &Item) -> WorkflowState {
        match (item.status, item.closed_reason.as_deref()) {
            (Status::Open, _) if item.claim.is_some() => WorkflowState::CLAIMED,
            (Status::Open, _) if item.deferred => WorkflowState::DEFERRED,
            (Status::Open, _) => WorkflowState::OPEN,
            (Status::Closed, Some("done")) => WorkflowState::DONE,
            (Status::Closed, Some("duplicate")) => WorkflowState::DUPLICATE,
            // Closed for a reason of the ledger's own, or for none, is not known to be done.
            (Status::Closed, _) => WorkflowState::DROPPED,
        }
    }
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
    pub color: &'static str,
    pub description: Option<String>,
}

impl IssueLabel {
    fn named(name: &str) -> IssueLabel {
        IssueLabel {
            id: ID(format!("label:{name}")),
            name: name.to_string(),
            color: COLOR,
            description: None,
        }
    }
}

#[derive(SimpleObject)]
pub struct IssueLabelConnection {
    pub nodes: Vec<IssueLabel>,
    pub page_info: PageInfo,
}

impl IssueLabelConnection {
    /// The first of these labels. They are copied here, so they are counted here as well as when
    /// the library resolves them: a query may ask for them and read none.
    fn of(asked: &Asked, names: &[String], first: usize) -> Result<IssueLabelConnection> {
        let listed = &names[..first.min(names.len())];
        let length = listed
            .iter()
            .map(|name| size_of::<IssueLabel>() + 2 * name.len());
        asked.charge(length.sum()).map_err(Error::new)?;
        Ok(IssueLabelConnection {
            nodes: listed.iter().map(|name| IssueLabel::named(name)).collect(),
            page_info: PageInfo::cut_at(first, names.len()),
        })
    }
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

impl PageInfo {
    const LAST: PageInfo = PageInfo {
        has_next_page: false,
        end_cursor: None,
    };

    /// There is another page, which `at` finds again.
    fn next_at(list: &str, at: usize) -> Result<PageInfo> {
        let cursor = cursor::write(list, at).ok_or_else(|| Error::new(NO_CURSOR))?;
        Ok(PageInfo {
            has_next_page: true,
            end_cursor: Some(cursor),
        })
    }

    /// The end of a list T3 reads one page of. It shows that there is more, and the list takes no
    /// cursor, so there is none to give.
    fn cut_at(first: usize, total: usize) -> PageInfo {
        PageInfo {
            has_next_page: total > first,
            end_cursor: None,
        }
    }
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
    pub title: MaybeUndefined<String>,
    pub description: MaybeUndefined<String>,
    pub label_ids: MaybeUndefined<Vec<String>>,
    pub assignee_id: MaybeUndefined<String>,
    pub state_id: MaybeUndefined<String>,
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
