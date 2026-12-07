//! The pure state machine of the source: one [`Stream`] per list and watch, the queue they share,
//! and the events waiting for the loop. No I/O, no clock (every instant is a parameter), no kube
//! type: the adapter in `client.rs` sends what [`Machine::start`] asks for and feeds back what
//! the server answered.

use std::collections::VecDeque;

use serde::de::{self, DeserializeSeed, Deserializer, IgnoredAny, MapAccess, Visitor};
use serde_json::Value;
use tokio::time::Instant;

use super::scan::{Field, LineEnd, Lines, Page, PageEnd, nesting};
use super::{
    Event, HEAD_TIMEOUT, Ignore, LIST_KIND, MAX_DEPTH, MAX_FIELD_BYTES, MAX_LINE_BYTES,
    MAX_PAGE_BYTES, MAX_PAGES, MAX_RESOURCE_VERSION_BYTES, OVERFLOW_RELIST_BOUND,
    OVERFLOW_RELIST_INTERVAL, PAGE_SIZE, PAGE_TIMEOUT, QUEUE_CAPACITY, RENEWAL_AFTER, RESTART_WAIT,
    RETRY_INTERVAL, State, WATCH_LIFETIME,
};
use crate::decision::Namespace;
use crate::incidents::{API_VERSION, Parsed, parse};
use crate::live_reads::MAX_VALUE_BYTES;
use crate::live_reads::api::{Budget, Budgeted, Equals, Token};

/// A request the adapter is to send now, once.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Ask {
    /// The stream's count of requests: the adapter holds the answer of this one only.
    pub(crate) serial: u64,
    pub(crate) request: Request,
}

/// What one stream sends: the list, page by page, or the watch.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Request {
    List { token: Option<String> },
    Watch { resource_version: String },
}

/// What a stream sends after it waits.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Then {
    /// A list from its first page.
    List,
    /// The list's next page.
    Page(String),
    /// A watch from the last `resourceVersion`; `restart` after one that failed.
    Watch { restart: bool },
}

/// Where one stream is.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Phase {
    /// Nothing in flight: `then` is sent at `at`, or at once.
    Waiting { at: Option<Instant>, then: Then },
    /// A request sent at `sent`, its answer not yet in. A list page's answer and body are due by
    /// the one deadline; a watch's answer by its own.
    Asked {
        deadline: Instant,
        request: Request,
        sent: Instant,
    },
    /// A page of the list being read.
    Paging {
        deadline: Instant,
        read: usize,
        items: usize,
        list: ListFields,
    },
    /// A watch being read: when its request was sent, and whether a line of it was an event.
    Watching { sent: Instant, delivered: bool },
}

/// What a page said of itself.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
struct ListFields {
    kind: bool,
    api_version: bool,
    token: Option<String>,
    resource_version: Option<String>,
}

/// The state of one stream, as [`State`] and before its first list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum StreamState {
    Starting,
    Is(State),
}

/// One list and watch: of every namespace, or of one listed namespace.
#[derive(Debug)]
pub(crate) struct Stream {
    namespace: Option<Namespace>,
    phase: Phase,
    serial: u64,
    state: StreamState,
    /// Lists begun from their first page: every one after the first is a relist, but the one
    /// after a wait for `404` or `403`.
    lists: u64,
    /// The stream waits for its list after `404` or `403`.
    refusal: bool,
    /// The pages asked in the list being read, its first included.
    pages: usize,
    /// The oldest drop from a full queue after which the stream has not yet started a list from
    /// its first page.
    owes: Option<Instant>,
    /// The last `resourceVersion` read: the list's, an object's or a bookmark's.
    resource_version: Option<String>,
    /// The watch in flight, or the one to send, restarts one that failed.
    restarting: bool,
    lines: Lines,
    page: Page,
}

/// The Incidents accepted and not yet handed over, oldest first, one per namespace and name.
#[derive(Debug, Default)]
pub(crate) struct Queue {
    entries: VecDeque<Parsed>,
}

impl Queue {
    /// Takes `parsed`: in place of the waiting value of its name, which keeps its turn; else at
    /// the back; else, full, it is dropped, and `false` returned.
    pub(crate) fn offer(&mut self, parsed: Parsed) -> bool {
        let same = |waiting: &Parsed| {
            waiting.identity.namespace() == parsed.identity.namespace()
                && waiting.identity.name() == parsed.identity.name()
        };
        if let Some(waiting) = self.entries.iter_mut().find(|w| same(w)) {
            *waiting = parsed;
            return true;
        }
        if self.entries.len() == QUEUE_CAPACITY {
            return false;
        }
        self.entries.push_back(parsed);
        true
    }

    pub(crate) fn pop(&mut self) -> Option<Parsed> {
        self.entries.pop_front()
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// What the streams hand out: the events for the loop, in order, and the queue.
#[derive(Debug, Default)]
struct Out {
    notices: VecDeque<Event>,
    queue: Queue,
    /// An Incident was dropped from a full queue since the streams were last told.
    dropped: bool,
}

impl Out {
    fn incident(&mut self, value: &Value) {
        match parse(value) {
            Ok(parsed) => {
                if !self.queue.offer(parsed) {
                    self.dropped = true;
                    self.notices.push_back(Event::Overflow);
                }
            }
            Err(ignored) => self.notices.push_back(Event::Ignored {
                reason: Ignore::Parse(ignored.reason),
                at: ignored.at,
            }),
        }
    }

    fn too_large(&mut self) {
        self.notices.push_back(Event::Ignored {
            reason: Ignore::TooLarge,
            at: None,
        });
    }
}

/// A JSON value under the live reads' heap budget: `Err(true)` when over the budget, `Err(false)`
/// when not one JSON value.
pub(crate) fn value(bytes: &[u8]) -> Result<Value, bool> {
    let mut budget = Budget::new(MAX_VALUE_BYTES);
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    let built = Budgeted(&mut budget)
        .deserialize(&mut deserializer)
        .and_then(|value| deserializer.end().map(|()| value));
    // The budget's own error is the only data error a value of any shape can give.
    built.map_err(|error| error.is_data())
}

/// Bytes whose brackets balance and nest deeper than `cap`: a size, not bytes that are not JSON.
fn too_deep(bytes: &[u8], cap: usize) -> bool {
    nesting(bytes).is_some_and(|depth| depth > cap)
}

/// A `resourceVersion` the source sends back: decimal digits, at most
/// [`MAX_RESOURCE_VERSION_BYTES`] of them. It is cluster text that reaches the request's URL.
pub(crate) fn resource_version(text: &str) -> Option<String> {
    let digits = !text.is_empty()
        && text.len() <= MAX_RESOURCE_VERSION_BYTES
        && text.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| text.to_owned())
}

/// An object's `metadata.resourceVersion`, when it is one the source sends back.
fn object_version(object: &Value) -> Option<String> {
    object
        .pointer("/metadata/resourceVersion")
        .and_then(Value::as_str)
        .and_then(resource_version)
}

impl Stream {
    fn new(namespace: Option<Namespace>) -> Stream {
        Stream {
            namespace,
            phase: Phase::Waiting {
                at: None,
                then: Then::List,
            },
            serial: 0,
            state: StreamState::Starting,
            lists: 0,
            refusal: false,
            pages: 0,
            owes: None,
            resource_version: None,
            restarting: false,
            lines: Lines::new(MAX_LINE_BYTES),
            page: Page::new(MAX_LINE_BYTES, MAX_FIELD_BYTES),
        }
    }

    fn wait(&mut self, at: Option<Instant>, then: Then) {
        self.phase = Phase::Waiting { at, then };
    }

    fn start(&mut self, now: Instant, out: &mut Out) -> Option<Ask> {
        let Phase::Waiting { at, then } = &self.phase else {
            return None;
        };
        if at.is_some_and(|at| now < at) {
            return None;
        }
        let request = match (then.clone(), self.resource_version.clone()) {
            (Then::Watch { restart }, Some(resource_version)) => {
                if restart {
                    out.notices.push_back(Event::Restarted);
                }
                Request::Watch { resource_version }
            }
            (Then::Page(token), _) => {
                self.pages += 1;
                Request::List { token: Some(token) }
            }
            (Then::List | Then::Watch { .. }, _) => {
                if self.lists > 0 && !self.refusal {
                    out.notices.push_back(Event::Relisted);
                }
                self.lists += 1;
                self.pages = 1;
                self.owes = None;
                Request::List { token: None }
            }
        };
        // Whatever the last request left in either buffer is dropped: a stream holds one
        // piece at a time.
        self.lines.reset();
        self.page.reset();
        let deadline = match request {
            Request::List { .. } => now + PAGE_TIMEOUT,
            Request::Watch { .. } => now + HEAD_TIMEOUT,
        };
        self.refusal = false;
        self.serial += 1;
        self.phase = Phase::Asked {
            deadline,
            request: request.clone(),
            sent: now,
        };
        Some(Ask {
            serial: self.serial,
            request,
        })
    }

    /// The resource is gone (404), or kurita may not read it (403): the same wait, then a list.
    fn refused(&mut self, state: State, now: Instant) {
        self.refusal = matches!(state, State::NotInstalled | State::Forbidden);
        self.state = StreamState::Is(state);
        self.restarting = false;
        self.wait(Some(now + RETRY_INTERVAL), Then::List);
    }

    /// The list failed: wait, then a list from its first page.
    fn list_failed(&mut self, now: Instant) {
        self.refused(State::Failing, now);
    }

    /// The `resourceVersion` is gone (410): a new list.
    fn gone(&mut self, now: Instant) {
        self.restarting = false;
        self.wait(Some(now + RESTART_WAIT), Then::List);
    }

    /// The watch failed: a restart from the last `resourceVersion`, or, when the watch was itself
    /// a restart and failed before any event, a list after the retry interval.
    fn watch_failed(&mut self, now: Instant) {
        let delivered = matches!(
            self.phase,
            Phase::Watching {
                delivered: true,
                ..
            }
        );
        if self.restarting && !delivered {
            self.list_failed(now);
        } else {
            self.restarting = true;
            self.wait(Some(now + RESTART_WAIT), Then::Watch { restart: true });
        }
    }

    fn answered(&mut self, status: u16, now: Instant) {
        let Phase::Asked {
            deadline,
            request,
            sent,
        } = &self.phase
        else {
            return;
        };
        let (deadline, request, sent) = (*deadline, request.clone(), *sent);
        match (status, request) {
            (404, _) => self.refused(State::NotInstalled, now),
            (403, _) => self.refused(State::Forbidden, now),
            (200, Request::List { .. }) => {
                self.phase = Phase::Paging {
                    deadline,
                    read: 0,
                    items: 0,
                    list: ListFields::default(),
                };
            }
            (200, Request::Watch { .. }) => {
                // The server's `timeoutSeconds` runs from the request, not from when its answer
                // was read.
                self.phase = Phase::Watching {
                    sent,
                    delivered: false,
                };
            }
            (410, Request::List { token: Some(_) }) | (410, Request::Watch { .. }) => {
                self.gone(now);
            }
            (_, Request::List { .. }) => self.list_failed(now),
            (_, Request::Watch { .. }) => self.watch_failed(now),
        }
    }

    fn read(&mut self, data: &[u8], now: Instant, out: &mut Out) -> usize {
        match self.phase {
            Phase::Paging { .. } => self.read_page(data, now, out),
            Phase::Watching { .. } => self.read_watch(data, now, out),
            _ => data.len(),
        }
    }

    fn read_page(&mut self, data: &[u8], now: Instant, out: &mut Out) -> usize {
        let Phase::Paging { read, .. } = &mut self.phase else {
            return data.len();
        };
        let Ok((taken, end)) = self.page.feed(data) else {
            self.list_failed(now);
            return data.len();
        };
        *read += taken;
        if *read > MAX_PAGE_BYTES {
            self.list_failed(now);
            return data.len();
        }
        let good = match end {
            PageEnd::Open | PageEnd::Closed => true,
            PageEnd::Item | PageEnd::ItemTooLarge => self.item(end, out),
            PageEnd::Field(field) => self.field(field),
        };
        if matches!(end, PageEnd::Item | PageEnd::Field(_)) {
            // The piece is read: dropped before the next.
            self.page.clear();
        }
        if !good {
            self.list_failed(now);
            return data.len();
        }
        taken
    }

    /// One item of a page: parsed, or ignored; `false` when the page is not the list asked for.
    fn item(&mut self, end: PageEnd, out: &mut Out) -> bool {
        let Phase::Paging { items, .. } = &mut self.phase else {
            return false;
        };
        *items += 1;
        if *items > PAGE_SIZE {
            // The server returns at most `limit` items.
            return false;
        }
        if end == PageEnd::ItemTooLarge || too_deep(self.page.piece(), MAX_DEPTH) {
            out.too_large();
            return true;
        }
        match value(self.page.piece()) {
            Ok(item) => {
                if !self.in_scope(&item) {
                    return false;
                }
                out.incident(&item);
                true
            }
            Err(true) => {
                out.too_large();
                true
            }
            Err(false) => false,
        }
    }

    /// In a namespace's list or watch, an object of another namespace is not the answer asked
    /// for. Across namespaces, the parse checks the namespace.
    fn in_scope(&self, object: &Value) -> bool {
        let namespace = object
            .pointer("/metadata/namespace")
            .and_then(Value::as_str);
        self.namespace
            .as_ref()
            .is_none_or(|own| namespace == Some(own.as_str()))
    }

    /// One of the list's own fields; `false` when it is not what a list of Incidents has.
    fn field(&mut self, field: Field) -> bool {
        let Phase::Paging { list, .. } = &mut self.phase else {
            return false;
        };
        let mut deserializer = serde_json::Deserializer::from_slice(self.page.piece());
        let read = match field {
            Field::Kind => Equals {
                text: LIST_KIND,
                suffix: "",
            }
            .deserialize(&mut deserializer)
            .map(|equal| list.kind = equal),
            Field::ApiVersion => Equals {
                text: API_VERSION,
                suffix: "",
            }
            .deserialize(&mut deserializer)
            .map(|equal| list.api_version = equal),
            Field::Metadata => Meta.deserialize(&mut deserializer).map(|(token, rv)| {
                list.token = token;
                list.resource_version = rv;
            }),
        };
        read.and_then(|()| deserializer.end()).is_ok()
    }

    fn read_watch(&mut self, data: &[u8], now: Instant, out: &mut Out) -> usize {
        if !matches!(self.phase, Phase::Watching { .. }) {
            return data.len();
        }
        let (taken, end) = self.lines.feed(data);
        match end {
            LineEnd::Open => {}
            LineEnd::TooLarge => {
                self.delivered();
                out.too_large();
            }
            LineEnd::Line if too_deep(self.lines.line(), MAX_DEPTH + 1) => {
                self.lines.clear();
                self.delivered();
                out.too_large();
            }
            LineEnd::Line => {
                let built = value(self.lines.line());
                self.lines.clear();
                match built {
                    Ok(event) => self.event(event, now, out),
                    Err(true) => {
                        self.delivered();
                        out.too_large();
                    }
                    Err(false) => self.watch_failed(now),
                }
            }
        }
        taken
    }

    fn delivered(&mut self) {
        if let Phase::Watching { delivered, .. } = &mut self.phase {
            *delivered = true;
        }
    }

    /// One watch event.
    fn event(&mut self, event: Value, now: Instant, out: &mut Out) {
        let Value::Object(mut event) = event else {
            return self.watch_failed(now);
        };
        let object = event.remove("object");
        let kind = event.get("type").and_then(Value::as_str);
        let Some(object) = object.filter(Value::is_object) else {
            return self.watch_failed(now);
        };
        match kind {
            Some("ADDED" | "MODIFIED") => {
                if !self.in_scope(&object) {
                    return self.watch_failed(now);
                }
                self.moved(&object);
                out.incident(&object);
            }
            // kurita acts on what it reads live, not on a deletion.
            Some("DELETED") => self.moved(&object),
            Some("BOOKMARK") => {
                if object_version(&object).is_none() {
                    return self.watch_failed(now);
                }
                self.moved(&object);
            }
            Some("ERROR") if object.get("code").and_then(Value::as_u64) == Some(410) => {
                self.gone(now);
            }
            _ => self.watch_failed(now),
        }
    }

    /// An event read: the watch works, and resumes after it.
    fn moved(&mut self, object: &Value) {
        self.delivered();
        if let Some(version) = object_version(object) {
            self.resource_version = Some(version);
        }
    }

    fn ended(&mut self, now: Instant) {
        match &self.phase {
            Phase::Paging { list, .. } => {
                let whole = self.page.closed() && list.kind && list.api_version;
                let list = list.clone();
                match (whole, list.token, list.resource_version) {
                    (false, _, _) => self.list_failed(now),
                    // A list longer than its cap fails: the page after the last is not asked.
                    (true, Some(_), _) if self.pages >= MAX_PAGES => self.list_failed(now),
                    (true, Some(next), _) => self.wait(None, Then::Page(next)),
                    // The first page's `resourceVersion` is the list's; a later page carries the
                    // same, and the last one read is kept.
                    (true, None, Some(version)) => {
                        self.resource_version = Some(version);
                        self.state = StreamState::Is(State::Ready);
                        self.restarting = false;
                        self.wait(None, Then::Watch { restart: false });
                    }
                    (true, None, None) => self.list_failed(now),
                }
            }
            Phase::Watching { sent, .. } => {
                if self.lines.partial() || now < *sent + RENEWAL_AFTER {
                    self.watch_failed(now);
                } else {
                    // The server's own end of the watch: the renewal, not a restart.
                    self.renew();
                }
            }
            _ => {}
        }
    }

    /// The next watch at once, from the last `resourceVersion`: not a restart. A partial line
    /// held is dropped.
    fn renew(&mut self) {
        self.restarting = false;
        self.lines.reset();
        self.wait(None, Then::Watch { restart: false });
    }

    fn broke(&mut self, now: Instant) {
        match &self.phase {
            Phase::Asked {
                request: Request::List { .. },
                ..
            }
            | Phase::Paging { .. } => self.list_failed(now),
            Phase::Asked { .. } | Phase::Watching { .. } => self.watch_failed(now),
            Phase::Waiting { .. } => {}
        }
    }

    fn deadline(&self) -> Option<Instant> {
        match &self.phase {
            Phase::Waiting { at, .. } => *at,
            Phase::Asked { deadline, .. } | Phase::Paging { deadline, .. } => Some(*deadline),
            Phase::Watching { sent, .. } => Some(*sent + WATCH_LIFETIME),
        }
    }

    fn expired(&mut self, now: Instant) {
        if self.deadline().is_none_or(|deadline| now < deadline) {
            return;
        }
        match self.phase {
            Phase::Waiting { .. } => {}
            // Open past its lifetime: dropped, and renewed as after the server's own end.
            Phase::Watching { .. } => self.renew(),
            Phase::Asked { .. } | Phase::Paging { .. } => self.broke(now),
        }
    }

    fn in_flight(&self) -> bool {
        !matches!(self.phase, Phase::Waiting { .. })
    }

    fn reading(&self) -> bool {
        matches!(self.phase, Phase::Paging { .. } | Phase::Watching { .. })
    }

    /// The stream owes a list after a drop, and does not already wait for one: a wait for its
    /// retry (`404`, `403`, a failed list) or after `410` keeps its course, since that list starts
    /// after the drop. A list being read does not count: its first page was asked before.
    fn forceable(&self) -> bool {
        self.owes.is_some()
            && !matches!(
                self.phase,
                Phase::Waiting {
                    then: Then::List,
                    ..
                }
            )
    }

    /// A list from its first page, at once, whatever the stream was doing.
    fn force_relist(&mut self) {
        self.restarting = false;
        self.wait(None, Then::List);
    }
}

/// A list's `metadata`: `continue`, checked as the live reads check it, and `resourceVersion`,
/// checked by [`resource_version`]; everything else skipped.
struct Meta;

impl<'de> DeserializeSeed<'de> for Meta {
    type Value = (Option<String>, Option<String>);

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Meta {
    type Value = (Option<String>, Option<String>);

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the list's metadata")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let (mut token, mut version) = (None, None);
        while let Some(key) = map.next_key::<MetaKey>()? {
            match key {
                MetaKey::Continue => token = map.next_value_seed(Token)?,
                MetaKey::ResourceVersion => version = Some(map.next_value_seed(Version)?),
                MetaKey::Other => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok((token, version))
    }
}

enum MetaKey {
    Continue,
    ResourceVersion,
    Other,
}

impl<'de> de::Deserialize<'de> for MetaKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl Visitor<'_> for V {
            type Value = MetaKey;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a key")
            }
            fn visit_str<E: de::Error>(self, key: &str) -> Result<MetaKey, E> {
                Ok(match key {
                    "continue" => MetaKey::Continue,
                    "resourceVersion" => MetaKey::ResourceVersion,
                    _ => MetaKey::Other,
                })
            }
        }
        deserializer.deserialize_str(V)
    }
}

/// A list's `resourceVersion`, checked before it is copied.
struct Version;

impl<'de> DeserializeSeed<'de> for Version {
    type Value = String;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<String, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl Visitor<'_> for Version {
    type Value = String;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a resourceVersion")
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<String, E> {
        resource_version(text).ok_or_else(|| E::custom("resourceVersion"))
    }
}

/// Every stream of the source, the queue they share and the events waiting, with the state the
/// loop was last told.
#[derive(Debug)]
pub(crate) struct Machine {
    streams: Vec<Stream>,
    out: Out,
    told: Option<State>,
    last_forced: Option<Instant>,
}

impl Machine {
    /// One stream across namespaces (`None`), or one per listed namespace.
    pub(crate) fn new(namespaces: Vec<Option<Namespace>>) -> Machine {
        Machine {
            streams: namespaces.into_iter().map(Stream::new).collect(),
            out: Out::default(),
            told: None,
            last_forced: None,
        }
    }

    pub(crate) fn namespace(&self, stream: usize) -> Option<&Namespace> {
        self.streams[stream].namespace.as_ref()
    }

    /// The request stream `stream` is to send now, if one is due: it counts as sent.
    pub(crate) fn start(&mut self, stream: usize, now: Instant) -> Option<Ask> {
        let ask = self.streams[stream].start(now, &mut self.out);
        self.after();
        ask
    }

    /// The status of the answer to the request in flight.
    pub(crate) fn answered(&mut self, stream: usize, status: u16, now: Instant) {
        self.streams[stream].answered(status, now);
        self.after();
    }

    /// Bytes of the answer's body: how many were taken. The rest are fed again, unless the
    /// stream stopped reading.
    pub(crate) fn read(&mut self, stream: usize, data: &[u8], now: Instant) -> usize {
        let taken = self.streams[stream].read(data, now, &mut self.out);
        if std::mem::take(&mut self.out.dropped) {
            // Every stream owes a list that starts after this instant.
            for stream in &mut self.streams {
                stream.owes.get_or_insert(now);
            }
        }
        self.after();
        taken
    }

    /// The body ended.
    pub(crate) fn ended(&mut self, stream: usize, now: Instant) {
        self.streams[stream].ended(now);
        self.after();
    }

    /// The request or its body broke: a reset, an error frame, or no answer.
    pub(crate) fn broke(&mut self, stream: usize, now: Instant) {
        self.streams[stream].broke(now);
        self.after();
    }

    /// The stream's next instant: its wait's end, its request's deadline, or the end of its
    /// watch's lifetime. `None` while a request is due now.
    pub(crate) fn deadline(&self, stream: usize) -> Option<Instant> {
        self.streams[stream].deadline()
    }

    /// The deadline passed (as [`Machine::deadline`] gave it): a timeout, or a watch's lifetime.
    pub(crate) fn expired(&mut self, stream: usize, now: Instant) {
        self.streams[stream].expired(now);
        self.after();
    }

    /// The serial of the stream's request in flight, if one is.
    pub(crate) fn in_flight(&self, stream: usize) -> Option<u64> {
        let stream = &self.streams[stream];
        stream.in_flight().then_some(stream.serial)
    }

    /// Whether the answer's body is being read.
    pub(crate) fn reading(&self, stream: usize) -> bool {
        self.streams[stream].reading()
    }

    /// When the streams that owe a list after a drop are made to list: once the queue is empty,
    /// or [`OVERFLOW_RELIST_BOUND`] after the oldest drop not yet settled, and never sooner than
    /// [`OVERFLOW_RELIST_INTERVAL`] after the last forced relist. `None` while no stream is to be
    /// made to list: the drops are settled, or every stream that owes one already waits for it.
    pub(crate) fn force_at(&self) -> Option<Instant> {
        if !self.streams.iter().any(Stream::forceable) {
            return None;
        }
        let oldest = self.streams.iter().filter_map(|stream| stream.owes).min()?;
        let bound = if self.out.queue.len() == 0 {
            oldest
        } else {
            oldest + OVERFLOW_RELIST_BOUND
        };
        Some(
            self.last_forced
                .map_or(bound, |last| bound.max(last + OVERFLOW_RELIST_INTERVAL)),
        )
    }

    /// At [`Machine::force_at`], every stream that owes a list and does not wait for one lists
    /// from its first page.
    pub(crate) fn tick(&mut self, now: Instant) {
        if self.force_at().is_none_or(|at| now < at) {
            return;
        }
        self.last_forced = Some(now);
        for stream in &mut self.streams {
            if stream.forceable() {
                stream.force_relist();
            }
        }
        self.after();
    }

    /// The next event that is not an Incident.
    pub(crate) fn notice(&mut self) -> Option<Event> {
        self.out.notices.pop_front()
    }

    /// The oldest Incident waiting.
    pub(crate) fn incident(&mut self) -> Option<Parsed> {
        self.out.queue.pop()
    }

    /// The bytes a stream holds now, in its line and page buffers together.
    #[cfg(test)]
    pub(crate) fn held(&self, stream: usize) -> usize {
        let stream = &self.streams[stream];
        stream.lines.held() + stream.page.held()
    }

    /// The streams that owe a list after a drop: none once the drops are settled.
    #[cfg(test)]
    pub(crate) fn owing(&self) -> usize {
        self.streams.iter().filter(|s| s.owes.is_some()).count()
    }

    #[cfg(test)]
    pub(crate) fn queued(&self) -> usize {
        self.out.queue.len()
    }

    /// The state of every stream together: not installed if one is, else forbidden if one is,
    /// else failing if one is, else ready once all are; `None` before that.
    fn state(&self) -> Option<State> {
        let states: Vec<StreamState> = self.streams.iter().map(|s| s.state).collect();
        [State::NotInstalled, State::Forbidden, State::Failing]
            .into_iter()
            .find(|bad| states.contains(&StreamState::Is(*bad)))
            .or_else(|| {
                let all = !states.is_empty();
                (all && states.iter().all(|s| *s == StreamState::Is(State::Ready)))
                    .then_some(State::Ready)
            })
    }

    /// Tells the loop when the state changed.
    fn after(&mut self) {
        let state = self.state();
        if state.is_some() && state != self.told {
            self.told = state;
            if let Some(state) = state {
                self.out.notices.push_back(Event::State(state));
            }
        }
    }
}
