//! The requests kurita sends about its own record, the Remediation of 0008, and the Event of a
//! proposal: the list a term starts from, a Remediation's create and delete, and an Event's create
//! (0006 point 11, 0008 points 3, 7 and 8). Thin adapters: every choice is the record's
//! ([`crate::remediation`]); they keep nothing between calls, count nothing and log nothing, and
//! each answer is a closed value for the loop to count. Nothing runs them yet: the binary does
//! not call this module.
//!
//! The contract:
//!
//! - **Four requests, and no other.** `list`, `create` and `delete` on `remediations` of
//!   `kurita.fedeam.com`, and `create` on core `events`: the rules of 0006 point 11 and 0008
//!   point 7. No `get`, `watch`, `update` or `patch` of a Remediation, no `deletecollection`, no
//!   `remediations/status`, and no read of an Event. Every path is built from [`API_VERSION`],
//!   [`PLURAL`], checked names ([`Namespace`], [`ObjectName`](crate::decision::ObjectName)) and
//!   constants.
//! - **Each request sent once,** never retried, and bounded: a write by [`WRITE_BOUND`], a page
//!   of the list by [`PAGE_TIMEOUT`]. The type holds the first: [`RecordClient::new`] takes a
//!   [`LiveClient`], which only [`crate::live_reads::client`] builds, without kube's retry layer.
//! - **A byte cap on every body read, and only three are read:** a page's `200` up to
//!   [`MAX_PAGE_BYTES`], a create's `201` up to [`MAX_OBJECT_BYTES`], and a `409` of a create, up
//!   to [`MAX_STATUS_BYTES`], for one comparison of its `reason` with `AlreadyExists`. The body of
//!   any other answer is never read. Of what is read, only the fields the ledger reads are kept,
//!   and only the created object's reach a returned value.
//! - **A list is never restarted and a page never retried:** a page that fails makes the whole
//!   list incomplete ([`ListReader::incomplete`]).
//!
//! **What the loop calls, in order.** At the start of a term, holding the Lease:
//! [`RecordClient::list`] with a new [`ListReader`], which gives the ledger. For each Incident:
//! `Ledger::reserve`, `Slot::decide`, then `Term::holds`, [`RecordClient::create`] and
//! `Create::commit` with [`CreateAnswer::result`]; only on [`CreateAnswer::Created`], the Event
//! built from `Create::body`, then `Term::holds` and [`RecordClient::create_event`]. For the
//! sweep, for each [`Deletion`]: `Term::holds`, [`RecordClient::delete`], and `Ledger::deleted`
//! only on [`DeleteResult::Deleted`]. The adapters take no `Term`: the loop asks it right before
//! each write, as the election's reference page says.

mod project;

#[cfg(test)]
mod tests;

use std::fmt;
use std::time::Duration;

use http::header::CONTENT_TYPE;
use kube::Client;
use kube::client::Body;
use kube::core::Request;
use kube::core::params::{DeleteParams, ListParams, Preconditions};
use kube::core::response::reason::ALREADY_EXISTS;
use serde::de::{self, DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use tokio::time::timeout;

use crate::cli::{MAX_NAMESPACES, Namespaces};
use crate::decision::Namespace;
use crate::leader::WRITE_BOUND;
use crate::live_reads::api::{Equals, KeyName, ListMeta, read_capped};
use crate::live_reads::{LiveClient, MAX_OBJECT_BYTES, MAX_PAGE_BYTES, REQUEST_TIMEOUT};
use crate::metrics::EventOutcome;
use crate::remediation::{
    API_VERSION, Create, CreateResult, Deletion, KIND, Ledger, ListReader, MAX_LISTED, NoLedger,
    Unledgered,
};
use project::{Fields, Object};

/// The record's plural, the resource of its paths and of the Role's rules (0008 point 7). With
/// [`API_VERSION`], the group and version the schema's tests pin, it is the one place a path of
/// the record comes from.
pub const PLURAL: &str = "remediations";

/// The largest Remediation the API server can hold: about 1.5 MiB, etcd's default limit on one
/// request (`--max-request-bytes`, 1,572,864 bytes), as the reference page bounds an object.
pub const MAX_RECORD_BYTES: usize = 1_572_864;

/// The items asked of one page (`limit`): the most records of [`MAX_RECORD_BYTES`] whole that fit
/// in one page's cap, [`MAX_PAGE_BYTES`], with room for the list's own fields.
pub const PAGE_LIMIT: usize = 5;

const _: () = assert!(PAGE_LIMIT * MAX_RECORD_BYTES + (1 << 16) <= MAX_PAGE_BYTES);
const _: () = assert!((PAGE_LIMIT + 1) * MAX_RECORD_BYTES > MAX_PAGE_BYTES);

/// How long one page may take: the live reads' [`REQUEST_TIMEOUT`].
pub const PAGE_TIMEOUT: Duration = REQUEST_TIMEOUT;

/// The records one list is read to the end for: 0008 point 8's longest worked example, a list of
/// 20,000, which `sweep_too_long` brings under `MAX_LISTED` in 36 passes. The list counts the
/// items it hands on: once the page it reads takes it past this bound, it stops after that page,
/// with no further request, and is incomplete: no ledger, and no sweep from it but by age.
pub const MAX_LIST_RECORDS: usize = 20_000;

/// The pages of one list, every namespace of it together: [`MAX_LIST_RECORDS`] in full pages,
/// and one page more per namespace for the last one of each, 4,032. The backstop against short
/// pages: at the bound the list stops, with no further request, and is incomplete.
pub const MAX_LIST_PAGES: usize = MAX_LIST_RECORDS / PAGE_LIMIT + MAX_NAMESPACES;

const _: () = assert!(MAX_LIST_RECORDS > MAX_LISTED);

/// The body of a `409` read to tell `AlreadyExists` apart: a Status, a few hundred bytes.
pub const MAX_STATUS_BYTES: usize = 4 << 10;

/// The API server, through the client of a [`LiveClient`]: one built by
/// [`crate::live_reads::client`] with kube's retry layer off (`Config::default_retry = false`), so
/// that one call is one request. The type holds it: a `kube::Client` built elsewhere cannot become
/// a [`RecordClient`].
pub struct RecordClient {
    client: Client,
}

impl fmt::Debug for RecordClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecordClient")
    }
}

/// How a list ended.
#[derive(Debug)]
pub enum ListEnd {
    /// Read to its end: what [`ListReader::complete`] gives.
    Complete(Result<Ledger, Unledgered>),
    /// Cut short, by a page that failed, by [`MAX_LIST_RECORDS`] or by [`MAX_LIST_PAGES`], or
    /// never begun, in a listed scope with no namespace: what [`ListReader::incomplete`] gives.
    Incomplete(NoLedger),
}

/// The answer to a Remediation's create, for [`Create::commit`] through [`CreateAnswer::result`].
#[derive(Clone, PartialEq, Debug)]
pub enum CreateAnswer {
    /// `201` with a body within [`MAX_OBJECT_BYTES`] that is one JSON object: of it, only the
    /// fields the ledger reads, each when it is a string (`metadata.creationTimestamp`, `uid`
    /// and `resourceVersion` among them).
    Created(Value),
    /// `409` whose Status has `reason: AlreadyExists`: the name is claimed by another writer.
    AlreadyExists,
    /// Anything else: any other status, a `409` with another reason or none, a timeout, a reset,
    /// a `201` over the cap or that is not one object.
    Unknown,
}

impl CreateAnswer {
    /// The ledger's result.
    pub fn result(&self) -> CreateResult<'_> {
        match self {
            CreateAnswer::Created(object) => CreateResult::Created(object),
            CreateAnswer::AlreadyExists => CreateResult::AlreadyExists,
            CreateAnswer::Unknown => CreateResult::Unknown,
        }
    }
}

/// The answer to a Remediation's delete.
///
/// The loop passes only [`Deleted`](DeleteResult::Deleted) to `Ledger::deleted`: during a term
/// the ledger counts the list and kurita's own creates and deletes, and records others create or
/// delete count from the next term's list (0008 point 8). [`NotFound`](DeleteResult::NotFound)
/// is someone else's delete, and [`PreconditionFailed`](DeleteResult::PreconditionFailed) an
/// object that is there but is not the one listed; a timeout or any other answer is not known.
/// Each of those keeps the record counted until the next term's list, which counts more, not
/// less: it never widens the budget.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeleteResult {
    /// `200` (deleted, or deletion started) or `202` (accepted): the API server's answers to a
    /// delete it carries out.
    Deleted,
    /// `404`: no object of that name.
    NotFound,
    /// `409`: an object of that name whose UID or `resourceVersion` is not the precondition's.
    PreconditionFailed,
    /// No answer within [`WRITE_BOUND`].
    Timeout,
    /// Any other status, or none (the request failed, a reset among them): the status code only.
    Other(Option<u16>),
}

impl RecordClient {
    /// The requests, through `client`, which only [`crate::live_reads::client`] builds.
    pub fn new(client: &LiveClient) -> RecordClient {
        RecordClient {
            client: client.kube().clone(),
        }
    }

    /// The requests, through the fake API server of this module's tests. Not in a build without
    /// tests.
    #[cfg(test)]
    pub(crate) fn from_client(client: Client) -> RecordClient {
        RecordClient { client }
    }

    /// Lists the Remediations, page by page, into `reader`: in [`Namespaces::All`] one list
    /// across namespaces, in [`Namespaces::Listed`] one per namespace, in the order given, all
    /// into the same reader. Each page asks for [`PAGE_LIMIT`] items, carries the last page's
    /// `continue`, and no `resourceVersion`, so each namespace's list is one consistent read.
    /// Each item, reduced to the fields the ledger reads, goes to [`ListReader::read`] and then
    /// to `also` (the sweep by age, page by page), and is dropped.
    ///
    /// A page that fails, takes longer than [`PAGE_TIMEOUT`], is over [`MAX_PAGE_BYTES`], is not
    /// the list asked for, holds more than [`PAGE_LIMIT`] items or, in a listed namespace, an item
    /// of another, or whose `continue` is refused (`410`, or any other status), ends the list
    /// incomplete, with no further request; so does a page that takes the items handed on past
    /// [`MAX_LIST_RECORDS`], after it is read, and [`MAX_LIST_PAGES`]. The items of the pages
    /// before, and of the failed page before it failed, have reached `reader` and `also`.
    ///
    /// A listed scope with no namespace ends incomplete, with no request: nothing read gives no
    /// ledger. Only [`RunConfig`](crate::cli::RunConfig) checks that a list names at least one,
    /// and [`Namespaces`] can be built without it.
    pub async fn list(
        &self,
        scope: &Namespaces,
        mut reader: ListReader,
        mut also: impl FnMut(&Value),
    ) -> ListEnd {
        let namespaces: Vec<Option<&Namespace>> = match scope {
            Namespaces::All => vec![None],
            Namespaces::Listed(listed) if listed.is_empty() => {
                return ListEnd::Incomplete(reader.incomplete());
            }
            Namespaces::Listed(listed) => listed.iter().map(Some).collect(),
        };
        let (mut pages, mut handed) = (0, 0);
        for namespace in namespaces {
            let mut token: Option<String> = None;
            loop {
                if pages == MAX_LIST_PAGES {
                    return ListEnd::Incomplete(reader.incomplete());
                }
                pages += 1;
                let mut item = |value: &Value| {
                    handed += 1;
                    reader.read(value);
                    also(value);
                };
                let Some(next) = self.page(namespace, token.as_deref(), &mut item).await else {
                    return ListEnd::Incomplete(reader.incomplete());
                };
                if handed > MAX_LIST_RECORDS {
                    return ListEnd::Incomplete(reader.incomplete());
                }
                match next {
                    Some(next) => token = Some(next),
                    None => break,
                }
            }
        }
        ListEnd::Complete(reader.complete())
    }

    /// One page: the next `continue` token, or `None` inside when it was the last; `None` when
    /// the page failed.
    async fn page(
        &self,
        namespace: Option<&Namespace>,
        token: Option<&str>,
        item: &mut dyn FnMut(&Value),
    ) -> Option<Option<String>> {
        let path = match namespace {
            Some(namespace) => format!("/apis/{API_VERSION}/namespaces/{namespace}/{PLURAL}"),
            None => format!("/apis/{API_VERSION}/{PLURAL}"),
        };
        let mut params = ListParams::default().limit(PAGE_LIMIT as u32);
        if let Some(token) = token {
            params = params.continue_token(token);
        }
        let request = Request::new(path).list(&params).ok()?;
        let bytes = timeout(PAGE_TIMEOUT, async {
            let response = self.client.send(request.map(Body::from)).await.ok()?;
            if response.status() != http::StatusCode::OK {
                // The body of any other status, a refused `continue` among them, is not read.
                return None;
            }
            read_capped(response.into_body(), MAX_PAGE_BYTES).await
        })
        .await
        .ok()
        .flatten()?;
        let mut page = Page {
            namespace: namespace.map(Namespace::as_str),
            item,
        };
        let mut deserializer = serde_json::Deserializer::from_slice(&bytes);
        let next = (&mut page).deserialize(&mut deserializer).ok()?;
        deserializer.end().ok()?;
        Some(next)
    }

    /// Sends `create`'s body, once, as a `POST` in the record's namespace with strict field
    /// validation, within [`WRITE_BOUND`]. Ask `Term::holds` right before, and pass the answer's
    /// [`CreateAnswer::result`] to [`Create::commit`].
    pub async fn create(&self, create: &Create<'_>) -> CreateAnswer {
        let body = create.body();
        let namespace = body
            .pointer("/metadata/namespace")
            .and_then(Value::as_str)
            .and_then(Namespace::new);
        let (Some(namespace), Ok(bytes)) = (namespace, serde_json::to_vec(body)) else {
            // Not a body the record makes: nothing is sent.
            return CreateAnswer::Unknown;
        };
        let path = format!("/apis/{API_VERSION}/namespaces/{namespace}/{PLURAL}");
        let Some(request) = post(&path, bytes) else {
            return CreateAnswer::Unknown;
        };
        timeout(WRITE_BOUND, async {
            let Ok(response) = self.client.send(request).await else {
                return CreateAnswer::Unknown;
            };
            match response.status().as_u16() {
                201 => read_capped(response.into_body(), MAX_OBJECT_BYTES)
                    .await
                    .and_then(|bytes| Fields::parse(&bytes))
                    .map_or(CreateAnswer::Unknown, |fields| {
                        CreateAnswer::Created(fields.into_value())
                    }),
                409 if already_exists(response.into_body()).await => CreateAnswer::AlreadyExists,
                _ => CreateAnswer::Unknown,
            }
        })
        .await
        .unwrap_or(CreateAnswer::Unknown)
    }

    /// Sends one `DELETE` of `deletion`'s record with both its preconditions, its UID and its
    /// `resourceVersion`, and nothing else, within [`WRITE_BOUND`]. No body of the answer is
    /// read. Ask `Term::holds` right before; see [`DeleteResult`] for what reaches
    /// `Ledger::deleted`.
    pub async fn delete(&self, deletion: &Deletion) -> DeleteResult {
        let path = format!(
            "/apis/{API_VERSION}/namespaces/{}/{PLURAL}",
            deletion.namespace
        );
        let params = DeleteParams {
            preconditions: Some(Preconditions {
                resource_version: Some(deletion.resource_version.as_str().to_owned()),
                uid: Some(deletion.uid.to_string()),
            }),
            ..DeleteParams::default()
        };
        let Ok(request) = Request::new(path).delete(deletion.name.as_str(), &params) else {
            return DeleteResult::Other(None);
        };
        timeout(WRITE_BOUND, async {
            let Ok(response) = self.client.send(request.map(Body::from)).await else {
                return DeleteResult::Other(None);
            };
            match response.status().as_u16() {
                200 | 202 => DeleteResult::Deleted,
                404 => DeleteResult::NotFound,
                409 => DeleteResult::PreconditionFailed,
                code => DeleteResult::Other(Some(code)),
            }
        })
        .await
        .unwrap_or(DeleteResult::Timeout)
    }

    /// Sends one `POST` of a core `v1` Event in `namespace`, with strict field validation, within
    /// [`WRITE_BOUND`]: [`EventOutcome::Created`] on `201`, [`EventOutcome::Exists`] on a `409`
    /// whose Status has `reason: AlreadyExists` (read as a create's is), and
    /// [`EventOutcome::Failed`] on anything else. The body of a `201` is not read.
    ///
    /// `event` is the Event built from the record body kurita sent in its own create
    /// ([`Create::body`]), after that create answered [`CreateAnswer::Created`]; never one built
    /// from a Remediation read back from the API server, whose server-set fields the Event's
    /// builder refuses by design. So nothing of the created object is needed here beyond what the
    /// ledger takes. Ask `Term::holds` right before.
    pub async fn create_event(&self, namespace: &Namespace, event: &Value) -> EventOutcome {
        let Ok(bytes) = serde_json::to_vec(event) else {
            return EventOutcome::Failed;
        };
        let Some(request) = post(&format!("/api/v1/namespaces/{namespace}/events"), bytes) else {
            return EventOutcome::Failed;
        };
        timeout(WRITE_BOUND, async {
            let Ok(response) = self.client.send(request).await else {
                return EventOutcome::Failed;
            };
            match response.status().as_u16() {
                201 => EventOutcome::Created,
                409 if already_exists(response.into_body()).await => EventOutcome::Exists,
                _ => EventOutcome::Failed,
            }
        })
        .await
        .unwrap_or(EventOutcome::Failed)
    }
}

/// A `POST` of a JSON body to `path`, with strict field validation.
fn post(path: &str, body: Vec<u8>) -> Option<http::Request<Body>> {
    http::Request::post(format!("{path}?fieldValidation=Strict"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .ok()
}

/// Whether a `409`'s body is a Status whose `reason` is `AlreadyExists`: read up to
/// [`MAX_STATUS_BYTES`], one JSON object whose last `reason` is that string. Nothing else of it is
/// kept; a body over the cap, not JSON, or with no such `reason` is not.
async fn already_exists(body: Body) -> bool {
    let Some(bytes) = read_capped(body, MAX_STATUS_BYTES).await else {
        return false;
    };
    let mut deserializer = serde_json::Deserializer::from_slice(&bytes);
    let Ok(reason) = Reason.deserialize(&mut deserializer) else {
        return false;
    };
    deserializer.end().is_ok() && reason
}

/// A Status's `reason`, compared with `AlreadyExists` where it is parsed; the last one wins, as
/// in a JSON value.
struct Reason;

impl<'de> DeserializeSeed<'de> for Reason {
    type Value = bool;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<bool, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Reason {
    type Value = bool;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a Status")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<bool, A::Error> {
        let mut already_exists = false;
        while let Some(key) = map.next_key_seed(Equals {
            text: "reason",
            suffix: "",
        })? {
            if key {
                already_exists = map.next_value_seed(Equals {
                    text: ALREADY_EXISTS,
                    suffix: "",
                })?;
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(already_exists)
    }
}

/// One page of the list, read in place: `kind` and `apiVersion` checked, each item reduced to the
/// ledger's fields and handed on, `metadata.continue` returned, everything else skipped.
struct Page<'f> {
    /// The namespace asked for, in the namespaced scope.
    namespace: Option<&'f str>,
    item: &'f mut dyn FnMut(&Value),
}

impl<'de> DeserializeSeed<'de> for &mut Page<'_> {
    /// The continue token, when the server has more.
    type Value = Option<String>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for &mut Page<'_> {
    type Value = Option<String>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a list of Remediations")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let (mut kind, mut api_version, mut items, mut token) = (false, false, false, None);
        while let Some(key) = map.next_key::<KeyName>()? {
            match key {
                KeyName::Kind => {
                    kind = map.next_value_seed(Equals {
                        text: KIND,
                        suffix: "List",
                    })?;
                }
                KeyName::ApiVersion => {
                    api_version = map.next_value_seed(Equals {
                        text: API_VERSION,
                        suffix: "",
                    })?;
                }
                KeyName::Items if !items => {
                    map.next_value_seed(Items {
                        namespace: self.namespace,
                        item: &mut *self.item,
                    })?;
                    items = true;
                }
                KeyName::Items => return Err(de::Error::custom("items twice")),
                KeyName::Metadata => token = map.next_value_seed(ListMeta)?,
                KeyName::Other => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        if !(kind && api_version) {
            return Err(de::Error::custom("not the list asked for"));
        }
        Ok(token)
    }
}

/// A page's `items`: at most [`PAGE_LIMIT`], each reduced to the ledger's fields, in a listed
/// namespace checked to be in it, handed on and dropped.
struct Items<'f> {
    namespace: Option<&'f str>,
    item: &'f mut dyn FnMut(&Value),
}

impl<'de> DeserializeSeed<'de> for Items<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        // `items` is `null` in an empty list.
        deserializer.deserialize_option(self)
    }
}

impl<'de> Visitor<'de> for Items<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the items")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        let mut count = 0;
        while let Some(fields) = seq.next_element_seed(Object)? {
            count += 1;
            // The server returns at most `limit` items, and in a namespace's list only that
            // namespace's: anything else is not the answer asked for.
            let elsewhere = self
                .namespace
                .is_some_and(|namespace| fields.namespace() != Some(namespace));
            if count > PAGE_LIMIT || elsewhere {
                return Err(de::Error::custom("item"));
            }
            (self.item)(&fields.into_value());
        }
        Ok(())
    }

    fn visit_none<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_seq(self)
    }
}
