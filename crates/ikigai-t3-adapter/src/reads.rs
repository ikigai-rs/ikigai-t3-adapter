//! What one request of T3's reads from gonk, and what it may cost.
//!
//! A GraphQL query can name one field a thousand times under other names, and each could be a read
//! of gonk or a copy of a long text. So a request makes each read once and shares it, makes few of
//! them, and stops when its answer grows too large. Nothing outlives the request.

use std::collections::HashMap;
use std::future::Future;
use std::hash::Hash;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use async_graphql::extensions::{
    Extension, ExtensionContext, ExtensionFactory, NextResolve, ResolveInfo,
};
use async_graphql::{ServerError, ServerResult, Value};
use tokio::sync::{OnceCell, Semaphore};
use tokio::time::Instant;

use crate::gonk::{may_have_been_written, Gonk, GonkError, State, Team, Unwritten};
use crate::items::{Ask, CommentPage, Item, Page};
use crate::quic::MAX_ANSWER;
use crate::text::{brief, cut, log};

/// The most reads of gonk at once. Each holds a thread until it ends, even when nobody waits for it
/// any more. `quic` counts its connections by the same number. gonk itself answers 16 at once on a
/// connection.
pub const MAX_READS: usize = 4;

/// The most reads of gonk for one request. T3's longest is a search for a number: the ledgers, the
/// item with that number, and the items with that text.
pub const MAX_READS_PER_REQUEST: usize = 3;

/// How long T3 waits for gonk, for all the reads of one request together and a place among the
/// [`MAX_READS`] included. It is longer than `quic::READ_LIMIT`, so that a read that ran out of
/// time gives its own reason, and much shorter than the 300 seconds T3 waits.
pub const PATIENCE: Duration = Duration::from_secs(15);

/// The most bytes one answer is. The largest item gonk can answer with fits twice.
///
/// It is held to twice: [`Asked::charge`] counts the text while the answer is made, so that little is
/// made in vain, and the door counts the bytes it writes, because JSON writes some letters as six.
pub const MAX_REPLY: usize = 2 * MAX_ANSWER;

/// What a field costs beyond its own text: its name and its place in memory.
pub const FIELD: usize = 64;

/// The most entries one page lists, which is also the most T3 asks for.
pub const MAX_PAGE: usize = 250;

/// gonk, and how it may be used. One for the whole program.
pub struct Reads {
    pub gonk: Arc<dyn Gonk>,
    places: Arc<Semaphore>,
    patience: Duration,
    /// What was last said about each ledger or item, so that it is not said again at every request.
    said: Mutex<HashMap<(About, String), String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum About {
    /// Items gonk cannot read.
    Unreadable,
    /// The labels of a ledger.
    Labels,
    /// The labels of one item.
    ItemLabels,
    /// The ledgers T3 is given.
    Ledgers,
}

impl Reads {
    pub fn new(gonk: Arc<dyn Gonk>, patience: Duration) -> Reads {
        Reads {
            gonk,
            places: Arc::new(Semaphore::new(MAX_READS)),
            patience,
            said: Mutex::default(),
        }
    }

    /// Logs `line` unless it was the last one about this `name`. `None` is that there is nothing to
    /// say any more.
    pub fn say(&self, about: About, name: &str, line: Option<String>) {
        let key = (about, name.to_string());
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        match line {
            None => drop(said.remove(&key)),
            Some(line) if said.get(&key) == Some(&line) => {}
            Some(line) => {
                log(&line);
                said.insert(key, line);
            }
        }
    }
}

/// One request: what it has read, and what it has cost.
pub struct Asked {
    began: Instant,
    /// The name T3 gave its operation, for the log.
    operation: Option<String>,
    reads: AtomicUsize,
    teams: OnceCell<Result<Arc<Vec<Team>>, GonkError>>,
    pages: Memo<Ask, Arc<Page>>,
    items: Memo<(String, String), Option<Arc<Item>>>,
    labels: Memo<String, Arc<Vec<String>>>,
    reply: AtomicUsize,
    /// Whether a comment was asked for. One request writes one at most.
    commented: AtomicBool,
    /// The first error, which is the whole answer.
    failed: OnceLock<String>,
}

impl Asked {
    /// A request of the operation T3 named.
    pub fn now(operation: Option<String>) -> Asked {
        Asked {
            began: Instant::now(),
            operation,
            reads: AtomicUsize::new(0),
            teams: OnceCell::new(),
            pages: Memo::default(),
            items: Memo::default(),
            labels: Memo::default(),
            reply: AtomicUsize::new(0),
            commented: AtomicBool::new(false),
            failed: OnceLock::new(),
        }
    }

    /// Every ledger T3 is shown, by its code.
    pub async fn teams(&self, reads: &Reads) -> Result<Arc<Vec<Team>>, GonkError> {
        let read = || async {
            let mut teams = self.read(reads, None, |gonk| gonk.teams()).await?;
            teams.sort_by(|a, b| a.code.cmp(&b.code));
            Ok(Arc::new(teams))
        };
        self.teams.get_or_init(read).await.clone()
    }

    pub async fn page(&self, reads: &Reads, ask: Ask) -> Result<Arc<Page>, GonkError> {
        let read = |ask: Ask| async move {
            let ledger = ask.ledger.clone();
            let page = self.read(reads, Some(&ledger), move |gonk| gonk.page(&ask));
            let page = page.await?;
            reads.say(About::Unreadable, &ledger, unreadable(&ledger, &page));
            Ok(Arc::new(page))
        };
        self.pages.get(ask, read).await
    }

    /// The item with this number, or with this last part of its IRI.
    pub async fn item(
        &self,
        reads: &Reads,
        ledger: &str,
        id: String,
    ) -> Result<Option<Arc<Item>>, GonkError> {
        let read = |(ledger, id): (String, String)| async move {
            let of = ledger.clone();
            let item = self.read(reads, Some(&of), move |gonk| gonk.item(&ledger, &id));
            Ok(item.await?.map(Arc::new))
        };
        self.items.get((ledger.to_string(), id), read).await
    }

    /// At most `limit` comments of the item `item` older than the comment `before`, all IRIs.
    pub async fn comments(
        &self,
        reads: &Reads,
        ledger: &str,
        item: &str,
        before: &str,
        limit: usize,
    ) -> Result<CommentPage, GonkError> {
        let (of, item, before) = (ledger.to_owned(), item.to_owned(), before.to_owned());
        self.read(reads, Some(ledger), move |gonk| {
            gonk.comments(&of, &item, &before, limit)
        })
        .await
    }

    /// One read per ledger, shared even when two fields ask for different page sizes.
    /// One extra name tells T3 when its largest page leaves labels out.
    pub async fn labels(&self, reads: &Reads, ledger: &str) -> Result<Arc<Vec<String>>, GonkError> {
        let read = |ledger: String| async move {
            let name = ledger.clone();
            let names = self
                .read(reads, Some(&ledger), move |gonk| {
                    gonk.labels(&name, MAX_PAGE + 1)
                })
                .await?;
            let line = (names.len() > MAX_PAGE).then(|| {
                format!("T3 reads at most {MAX_PAGE} labels of `{ledger}`, which has more.")
            });
            reads.say(About::Labels, &ledger, line);
            Ok(Arc::new(names))
        };
        self.labels.get(ledger.to_string(), read).await
    }

    /// Whether this request has asked for a comment already.
    pub fn has_commented(&self) -> bool {
        self.commented.load(Ordering::SeqCst)
    }

    /// Writes a comment, once. It shares the places of the reads and the request's time, and is
    /// never made again: not when it fails, and not when the request asks for a second.
    ///
    /// When the time runs out, whether it was sent is known: the write starts only if nobody has
    /// stopped waiting for it, and once it has started it is not called unsent.
    pub async fn comment(
        &self,
        reads: &Reads,
        ledger: &str,
        item: &str,
        text: &str,
    ) -> Result<(), Unwritten> {
        if self.commented.swap(true, Ordering::SeqCst) {
            return Err(Unwritten::Refused(GonkError::new(ONE_COMMENT)));
        }
        let begun = Arc::new(Mutex::new(Begun::Waiting));
        let writing = {
            let begun = Arc::clone(&begun);
            let (ledger, item, text) = (ledger.to_string(), item.to_string(), text.to_string());
            async move {
                let place = Arc::clone(&reads.places).acquire_owned().await;
                let gonk = Arc::clone(&reads.gonk);
                tokio::task::spawn_blocking(move || {
                    let _place = place;
                    {
                        let mut begun = begun.lock().unwrap_or_else(PoisonError::into_inner);
                        if *begun == Begun::GaveUp {
                            return Err(Unwritten::NotSent(GonkError::new(
                                "This adapter stopped waiting for a place to write the comment.",
                            )));
                        }
                        *begun = Begun::Started;
                    }
                    gonk.comment(&ledger, &item, &text)
                })
                .await
            }
        };
        let answer = match tokio::time::timeout_at(self.began + reads.patience, writing).await {
            Ok(Ok(answer)) => answer,
            // The thread ended without an answer: whether it sent the comment is not known.
            Ok(Err(_)) => Err(Unwritten::Unknown(GonkError::new(may_have_been_written(
                "Writing to gonk failed",
            )))),
            Err(_) => {
                let mut begun = begun.lock().unwrap_or_else(PoisonError::into_inner);
                let waited = reads.patience.as_secs();
                if *begun == Begun::Started {
                    Err(Unwritten::Unknown(GonkError::new(may_have_been_written(
                        &format!("gonk did not answer within {waited} seconds"),
                    ))))
                } else {
                    *begun = Begun::GaveUp;
                    Err(Unwritten::NotSent(GonkError::new(format!(
                        "gonk had no place for the comment within {waited} seconds. Try again in a \
                         moment."
                    ))))
                }
            }
        };
        if let Err(why) = &answer {
            if let Some(words) = &why.error().gonk {
                // gonk's reason may quote the comment, which is never logged.
                let words = if !text.trim().is_empty() && words.contains(text.trim()) {
                    "(gonk's reason quotes the comment, so it is not written here)"
                } else {
                    words
                };
                log(&format!(
                    "{} could not comment in the ledger `{ledger}`, because gonk said: {}",
                    operation(self.operation.as_deref()),
                    cut(words, LOGGED)
                ));
            }
        }
        answer
    }

    pub async fn set_state(
        &self,
        reads: &Reads,
        ledger: &str,
        item: &str,
        state: State,
        viewer: &str,
    ) -> Result<(), Unwritten> {
        if self.commented.swap(true, Ordering::SeqCst) {
            return Err(Unwritten::Refused(GonkError::new(
                "One request writes at most once, so nothing more was written.",
            )));
        }
        if self.reads.fetch_add(1, Ordering::Relaxed) >= MAX_READS_PER_REQUEST {
            return Err(Unwritten::NotSent(GonkError::new(format!(
                "This query needs more than {MAX_READS_PER_REQUEST} reads of gonk, the most this adapter makes for one."
            ))));
        }
        let begun = Arc::new(Mutex::new(Begun::Waiting));
        let writing = {
            let begun = Arc::clone(&begun);
            let (ledger, item, viewer) = (ledger.to_owned(), item.to_owned(), viewer.to_owned());
            async move {
                let place = Arc::clone(&reads.places).acquire_owned().await;
                let gonk = Arc::clone(&reads.gonk);
                tokio::task::spawn_blocking(move || {
                    let _place = place;
                    {
                        let mut begun = begun.lock().unwrap_or_else(PoisonError::into_inner);
                        if *begun == Begun::GaveUp {
                            return Err(Unwritten::NotSent(GonkError::new(
                                "The adapter stopped waiting for a place to change the state.",
                            )));
                        }
                        *begun = Begun::Started;
                    }
                    gonk.set_state(&ledger, &item, state, &viewer)
                })
                .await
            }
        };
        let answer = match tokio::time::timeout_at(self.began + reads.patience, writing).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => Err(Unwritten::Unknown(GonkError::new(
                "The state change may have been written. Load the issue again before trying again.",
            ))),
            Err(_) => {
                let mut begun = begun.lock().unwrap_or_else(PoisonError::into_inner);
                if *begun == Begun::Started {
                    Err(Unwritten::Unknown(GonkError::new("The state change may have been written. Load the issue again before trying again.")))
                } else {
                    *begun = Begun::GaveUp;
                    Err(Unwritten::NotSent(GonkError::new(
                        "gonk had no place for the state change in time. Try again in a moment.",
                    )))
                }
            }
        };
        if let Err(why) = &answer {
            if let Some(words) = &why.error().gonk {
                log(&format!(
                    "{} could not change the state in the ledger `{ledger}`, because gonk said: {}",
                    operation(self.operation.as_deref()),
                    cut(words, LOGGED)
                ));
            }
        }
        answer
    }

    /// The only way to gonk: counted, timed, and on a thread that may block. `ledger` is the one
    /// read, and `None` the list of ledgers.
    ///
    /// A read gonk refused is not made again: one that ran past gonk's budget would cost it the
    /// same. gonk's own words go to the log, and T3 is given the sentence.
    async fn read<T: Send + 'static>(
        &self,
        reads: &Reads,
        ledger: Option<&str>,
        read: impl FnOnce(&dyn Gonk) -> Result<T, GonkError> + Send + 'static,
    ) -> Result<T, GonkError> {
        let answer = self.read_once(reads, read).await;
        if let Err(GonkError {
            gonk: Some(words), ..
        }) = &answer
        {
            log(&refused(self.operation.as_deref(), ledger, words));
        }
        answer
    }

    async fn read_once<T: Send + 'static>(
        &self,
        reads: &Reads,
        read: impl FnOnce(&dyn Gonk) -> Result<T, GonkError> + Send + 'static,
    ) -> Result<T, GonkError> {
        if self.reads.fetch_add(1, Ordering::Relaxed) >= MAX_READS_PER_REQUEST {
            return Err(GonkError::new(format!(
                "This query needs more than {MAX_READS_PER_REQUEST} reads of gonk, the most this \
                 adapter makes for one."
            )));
        }
        let reading = async {
            let place = Arc::clone(&reads.places).acquire_owned().await;
            let gonk = Arc::clone(&reads.gonk);
            tokio::task::spawn_blocking(move || {
                // The place is given back when the read ends, not when T3 stops waiting.
                let _place = place;
                read(&*gonk)
            })
            .await
        };
        match tokio::time::timeout_at(self.began + reads.patience, reading).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => Err(GonkError::new("Reading from gonk failed.".to_string())),
            Err(_) => Err(GonkError::new(format!(
                "gonk did not answer within {} seconds. Try again in a moment.",
                reads.patience.as_secs()
            ))),
        }
    }

    /// Counts `length` bytes of the answer before it is JSON, and refuses the one that is too many.
    pub fn charge(&self, length: usize) -> Result<(), String> {
        if self.reply.fetch_add(length, Ordering::Relaxed) + length > MAX_REPLY {
            return Err(too_large());
        }
        Ok(())
    }
}

pub fn too_large() -> String {
    format!(
        "The answer comes to more than {} KiB, the most this adapter sends.",
        MAX_REPLY / 1024
    )
}

/// The most characters of gonk's own error that go into the log.
const LOGGED: usize = 2000;

/// Refuses a second comment in one request. T3 sends one.
pub const ONE_COMMENT: &str =
    "One request writes one comment at most, so the second in this request was not sent.";

/// Where a comment's write has got to, for a request that stops waiting for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Begun {
    Waiting,
    Started,
    GaveUp,
}

/// T3's operation, in a line of the log.
fn operation(operation: Option<&str>) -> String {
    match operation {
        Some(name) => format!("T3's `{}`", cut(name, 100)),
        None => "A query of T3's".to_string(),
    }
}

/// The line that keeps gonk's own words for a read it refused.
fn refused(operation: Option<&str>, ledger: Option<&str>, words: &str) -> String {
    let operation = self::operation(operation);
    let of = match ledger {
        Some(ledger) => format!("the ledger `{ledger}`"),
        None => "the list of ledgers".to_string(),
    };
    format!(
        "{operation} could not read {of}, because gonk said: {}",
        cut(words, LOGGED)
    )
}

/// Items gonk cannot read hide nothing else: the rest is shown, and the log names them.
fn unreadable(ledger: &str, page: &Page) -> Option<String> {
    const NAMED: usize = 5;
    let count = page.unreadable.len();
    let named: Vec<String> = page
        .unreadable
        .iter()
        .take(NAMED)
        .map(|i| brief(i))
        .collect();
    let more = count.saturating_sub(NAMED);
    let rest = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    (count > 0).then(|| {
        format!(
            "gonk cannot read {} of `{ledger}`, so T3 is not shown {}: {}{rest}.",
            if count == 1 { "an item" } else { "some items" },
            if count == 1 { "it" } else { "them" },
            named.join(", ")
        )
    })
}

/// Reads made once and shared by every field that needs them.
struct Memo<K, T>(Mutex<HashMap<K, Shared<T>>>);

type Shared<T> = Arc<OnceCell<Result<T, GonkError>>>;

impl<K, T> Default for Memo<K, T> {
    fn default() -> Self {
        Memo(Mutex::default())
    }
}

impl<K: Clone + Eq + Hash, T: Clone> Memo<K, T> {
    async fn get<F: Future<Output = Result<T, GonkError>>>(
        &self,
        key: K,
        read: impl FnOnce(K) -> F,
    ) -> Result<T, GonkError> {
        let cell = {
            let mut cells = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(cells.entry(key.clone()).or_default())
        };
        cell.get_or_init(|| read(key)).await.clone()
    }
}

/// Charges every field of an answer to its request, as the library resolves it, and stops at the
/// first error.
///
/// The library would go on with the other fields and add an error for each that fails. The door
/// sends no data beside an error, so all of that would be work for nothing.
pub struct Charge;

impl ExtensionFactory for Charge {
    fn create(&self) -> Arc<dyn Extension> {
        Arc::new(Charge)
    }
}

#[async_graphql::async_trait::async_trait]
impl Extension for Charge {
    async fn resolve(
        &self,
        ctx: &ExtensionContext<'_>,
        info: ResolveInfo<'_>,
        next: NextResolve<'_>,
    ) -> ServerResult<Option<Value>> {
        let asked = ctx.data_unchecked::<Asked>();
        let position = info.field.name.pos;
        let failed = |why: String| {
            let first = asked.failed.get_or_init(|| why).clone();
            ServerError::new(first, Some(position))
        };
        if let Some(why) = asked.failed.get() {
            return Err(failed(why.clone()));
        }
        // Before the field, so that one past the limit makes nothing at all.
        asked.charge(FIELD).map_err(failed)?;
        let value = next.run(ctx, info).await.map_err(|e| failed(e.message))?;
        if let Some(Value::String(text)) = &value {
            asked.charge(text.len()).map_err(failed)?;
        }
        Ok(value)
    }
}

#[cfg(test)]
mod state_tests {
    use super::*;
    use crate::gonk::{Comments, GonkState, Items};

    struct Never;
    impl Items for Never {
        fn labels(&self, _: &str, _: usize) -> Result<Vec<String>, GonkError> {
            unreachable!()
        }

        fn page(&self, _: &Ask) -> Result<Page, GonkError> {
            unreachable!()
        }
        fn item(&self, _: &str, _: &str) -> Result<Option<Item>, GonkError> {
            unreachable!()
        }
        fn comments(&self, _: &str, _: &str, _: &str, _: usize) -> Result<CommentPage, GonkError> {
            unreachable!()
        }
    }
    impl Comments for Never {
        fn comment(&self, _: &str, _: &str, _: &str) -> Result<(), Unwritten> {
            unreachable!()
        }
    }
    impl GonkState for Never {
        fn set_state(&self, _: &str, _: &str, _: State, _: &str) -> Result<(), Unwritten> {
            panic!("a timed-out write must not start")
        }
    }
    impl Gonk for Never {
        fn teams(&self) -> Result<Vec<Team>, GonkError> {
            unreachable!()
        }
    }

    #[test]
    fn a_state_write_waiting_for_a_place_is_not_sent() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let reads = Reads::new(Arc::new(Never), Duration::from_millis(20));
            let _all = Arc::clone(&reads.places)
                .acquire_many_owned(MAX_READS as u32)
                .await
                .unwrap();
            let asked = Asked::now(Some("T3IssueUpdate".to_string()));
            let answer = asked
                .set_state(&reads, "my-app", "item", State::Done, "robin")
                .await;
            assert_eq!(
                answer,
                Err(Unwritten::NotSent(GonkError::new(
                    "gonk had no place for the state change in time. Try again in a moment."
                )))
            );
        });
    }
}
