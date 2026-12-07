//! The requests: one `get` or one paginated `list` on one of the six resources of 0006 §11, in the
//! incident's namespace, each with a timeout, under the deadline of the incident's reads. Each is
//! sent once (the caller's client has no retry layer); no `watch`, no write, and no other
//! resource: [`Resource`] is the whole list.
//!
//! A response is read only when its status is `200`, and only up to a byte cap; the body of any
//! other status is never read, so no text of the server reaches kurita. What comes back is a JSON
//! value, or a list's items one at a time, for the mapping to type, each built under a budget of
//! [`MAX_VALUE_BYTES`] of heap: a value that would take more is not built, and its read fails.
//!
//! The memory one request holds follows from these caps alone, whatever the server sends: the body
//! (at most its cap, and as much again while the buffer grows), the parser's scratch for escaped
//! strings (at most twice the body, three times while it grows), and the value. The arithmetic is
//! in `docs/reference/live-reads.md` (Memory); `tests/memory.rs` measures it.

use std::future::poll_fn;
use std::mem::size_of;
use std::pin::Pin;

use http_body::Body as _;
use kube::Client;
use kube::client::Body;
use kube::core::Request;
use kube::core::params::{GetParams, ListParams};
use serde::de::{self, DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use tokio::time::{Instant, timeout_at};

use super::{
    MAX_CONTINUE_BYTES, MAX_OBJECT_BYTES, MAX_PAGE_BYTES, MAX_PAGES, MAX_VALUE_BYTES, PAGE_SIZE,
    REQUEST_TIMEOUT,
};
use crate::decision::{Namespace, ObjectName};

/// The resources the live reads can request: the reads of 0006 §11, and nothing else.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Resource {
    /// `""` `pods`: `get`.
    Pods,
    /// `apps` `deployments`: `get`.
    Deployments,
    /// `apps` `replicasets`: `get` and `list`.
    ReplicaSets,
    /// `batch` `jobs`: `get`.
    Jobs,
    /// `""` `persistentvolumeclaims`: `get`.
    PersistentVolumeClaims,
    /// `autoscaling` `horizontalpodautoscalers`: `get`.
    HorizontalPodAutoscalers,
}

impl Resource {
    /// The `apiVersion` the object is requested in.
    pub(super) fn api_version(self) -> &'static str {
        match self {
            Resource::Pods | Resource::PersistentVolumeClaims => "v1",
            Resource::Deployments | Resource::ReplicaSets => "apps/v1",
            Resource::Jobs => "batch/v1",
            Resource::HorizontalPodAutoscalers => "autoscaling/v2",
        }
    }

    /// The object's `kind`.
    pub(super) fn kind(self) -> &'static str {
        match self {
            Resource::Pods => "Pod",
            Resource::Deployments => "Deployment",
            Resource::ReplicaSets => "ReplicaSet",
            Resource::Jobs => "Job",
            Resource::PersistentVolumeClaims => "PersistentVolumeClaim",
            Resource::HorizontalPodAutoscalers => "HorizontalPodAutoscaler",
        }
    }

    fn plural(self) -> &'static str {
        match self {
            Resource::Pods => "pods",
            Resource::Deployments => "deployments",
            Resource::ReplicaSets => "replicasets",
            Resource::Jobs => "jobs",
            Resource::PersistentVolumeClaims => "persistentvolumeclaims",
            Resource::HorizontalPodAutoscalers => "horizontalpodautoscalers",
        }
    }

    /// The collection's path in one namespace.
    fn path(self, namespace: &Namespace) -> String {
        let prefix = match self.api_version() {
            "v1" => "/api/v1".to_owned(),
            group => format!("/apis/{group}"),
        };
        format!(
            "{prefix}/namespaces/{}/{}",
            namespace.as_str(),
            self.plural()
        )
    }
}

/// The result of a `get`, before mapping.
#[derive(Debug)]
pub(super) enum Got {
    /// `200`, a JSON object of the kind and the name requested, in the namespace.
    Found(Value),
    /// `404`.
    Gone,
    /// Anything else: denied, timed out, too large, not JSON, another object, past the deadline.
    Failed,
}

/// A list that could not be read whole: denied, timed out, too large, malformed, too many pages,
/// past the deadline, or an item the caller could not map.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct ListFailed;

/// The requests of one incident, in its namespace, until its deadline.
pub(super) struct Api<'a> {
    client: &'a Client,
    namespace: &'a Namespace,
    deadline: Instant,
}

impl<'a> Api<'a> {
    pub(super) fn new(client: &'a Client, namespace: &'a Namespace, deadline: Instant) -> Self {
        Api {
            client,
            namespace,
            deadline,
        }
    }

    /// Reads one object by name.
    pub(super) async fn get(&self, resource: Resource, name: &ObjectName) -> Got {
        let Ok(request) =
            Request::new(resource.path(self.namespace)).get(name.as_str(), &GetParams::default())
        else {
            return Got::Failed;
        };
        let Some(response) = self.send(request.map(Body::from), MAX_OBJECT_BYTES).await else {
            return Got::Failed;
        };
        let bytes = match response {
            Response::Ok(bytes) => bytes,
            Response::NotFound => return Got::Gone,
            Response::Other => return Got::Failed,
        };
        let mut deserializer = serde_json::Deserializer::from_slice(&bytes);
        let mut budget = Budget::new(MAX_VALUE_BYTES);
        let Ok(value) = Budgeted(&mut budget).deserialize(&mut deserializer) else {
            return Got::Failed;
        };
        if deserializer.end().is_err() {
            return Got::Failed;
        }
        // The parser's scratch and the body, before the value is mapped.
        drop(deserializer);
        drop(bytes);
        if is_object(&value, resource, name, self.namespace) {
            Got::Found(value)
        } else {
            Got::Failed
        }
    }

    /// Lists the namespace's objects of `resource`, `PAGE_SIZE` per request, at most `MAX_PAGES`
    /// requests, and hands each item to `item` as it is deserialized: an item is mapped and
    /// dropped before the next, and a page before the next is requested. `item` returns `false`
    /// for an item it cannot map, which fails the list.
    pub(super) async fn list(
        &self,
        resource: Resource,
        mut item: impl FnMut(Value) -> bool,
    ) -> Result<(), ListFailed> {
        let mut token: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let mut params = ListParams::default().limit(PAGE_SIZE as u32);
            if let Some(token) = &token {
                params = params.continue_token(token);
            }
            let request = Request::new(resource.path(self.namespace))
                .list(&params)
                .map_err(|_| ListFailed)?;
            let response = self
                .send(request.map(Body::from), MAX_PAGE_BYTES)
                .await
                .ok_or(ListFailed)?;
            let Response::Ok(bytes) = response else {
                return Err(ListFailed);
            };
            let mut page = Page {
                list_kind: resource.kind(),
                api_version: resource.api_version(),
                namespace: self.namespace.as_str(),
                item: &mut item,
            };
            let mut deserializer = serde_json::Deserializer::from_slice(&bytes);
            let next = (&mut page)
                .deserialize(&mut deserializer)
                .map_err(|_| ListFailed)?;
            deserializer.end().map_err(|_| ListFailed)?;
            drop(deserializer);
            drop(bytes);
            match next {
                Some(next) => token = Some(next),
                None => return Ok(()),
            }
        }
        Err(ListFailed)
    }

    /// Sends one request and reads its body up to `cap` bytes, within `REQUEST_TIMEOUT` and the
    /// deadline. `None` when the request fails, times out, or the body is larger than `cap`.
    async fn send(&self, request: http::Request<Body>, cap: usize) -> Option<Response> {
        let now = Instant::now();
        if now >= self.deadline {
            return None;
        }
        let until = self.deadline.min(now + REQUEST_TIMEOUT);
        timeout_at(until, async {
            let response = self.client.send(request).await.ok()?;
            match response.status().as_u16() {
                200 => {}
                // The body of any other status is never read: it is the server's text.
                404 => return Some(Response::NotFound),
                _ => return Some(Response::Other),
            }
            let body = read_capped(response.into_body(), cap).await?;
            Some(Response::Ok(body))
        })
        .await
        .ok()
        .flatten()
    }
}

enum Response {
    Ok(Vec<u8>),
    NotFound,
    Other,
}

/// Reads a body frame by frame, giving up as soon as it passes `cap` bytes. The buffer doubles as
/// it fills but never past `cap`, so it holds at most `cap` bytes, and less than `2 × cap` while it
/// grows (the old buffer and the new one).
pub(crate) async fn read_capped(mut body: Body, cap: usize) -> Option<Vec<u8>> {
    let announced = body.size_hint().lower();
    if announced > cap as u64 {
        return None;
    }
    let mut out = Vec::with_capacity(usize::try_from(announced).ok()?);
    loop {
        match poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
            None => return Some(out),
            Some(Err(_)) => return None,
            Some(Ok(frame)) => {
                if let Ok(data) = frame.into_data() {
                    let len = out.len() + data.len();
                    if len > cap {
                        return None;
                    }
                    if len > out.capacity() {
                        let grown = len.max(out.capacity() * 2).min(cap);
                        out.reserve_exact(grown - out.len());
                    }
                    out.extend_from_slice(&data);
                }
            }
        }
    }
}

/// The heap a JSON value may still take, in bytes.
pub(crate) struct Budget {
    left: usize,
}

impl Budget {
    pub(crate) fn new(bytes: usize) -> Self {
        Budget { left: bytes }
    }

    fn charge<E: de::Error>(&mut self, bytes: usize) -> Result<(), E> {
        match self.left.checked_sub(bytes) {
            Some(left) => {
                self.left = left;
                Ok(())
            }
            None => Err(E::custom("the value is over its budget")),
        }
    }

    fn refund(&mut self, bytes: usize) {
        self.left += bytes;
    }
}

/// The keys of one node of the standard library's B-tree, which a [`Map`] is (serde_json without
/// `preserve_order`): `B = 6`, at most `2B - 1` keys per node.
const NODE_KEYS: usize = 11;
/// The largest node of a [`Map`]: an internal node, that is a leaf (its parent pointer, two `u16`
/// and padding, then eleven keys and eleven values) and twelve child pointers: 728 bytes.
const NODE_BYTES: usize = 16
    + NODE_KEYS * (size_of::<String>() + size_of::<Value>())
    + (NODE_KEYS + 1) * size_of::<usize>();
/// What one more entry of a [`Map`] costs, at most, beyond its key's text and its value's heap: a
/// node that is not the root holds at least `B - 1 = 5` keys, since the tree only grows here (an
/// insert splits a full node of eleven into two of at least five), so `n` entries take at most
/// `1 + n / 5` nodes: [`NODE_BYTES`] for the first entry, and a fifth of it for each entry.
const ENTRY_BYTES: usize = NODE_BYTES.div_ceil(5);

/// A JSON value built while its heap is charged to a [`Budget`]: a string its bytes, an array the
/// buffer it holds (the old one and the new one while it grows), an object its B-tree nodes
/// ([`NODE_BYTES`], [`ENTRY_BYTES`]). Numbers, booleans and `null` live in the value itself. Past
/// the budget, the deserialization fails and what was built is dropped.
pub(crate) struct Budgeted<'b>(pub(crate) &'b mut Budget);

impl<'de> DeserializeSeed<'de> for Budgeted<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Budgeted<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Value, E> {
        // As serde_json builds it: a number that is not finite is `null`.
        Ok(Number::from_f64(value).map_or(Value::Null, Value::Number))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Value, E> {
        self.0.charge(value.len())?;
        Ok(Value::String(value.to_owned()))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Value, E> {
        self.0.charge(value.capacity())?;
        Ok(Value::String(value))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_none<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut items: Vec<Value> = Vec::new();
        while let Some(item) = seq.next_element_seed(Budgeted(&mut *self.0))? {
            if items.len() == items.capacity() {
                // The old buffer and the new one, while the array grows; then the new one only.
                let old = items.capacity() * size_of::<Value>();
                let grown = (items.capacity() * 2).max(4);
                self.0.charge(grown * size_of::<Value>())?;
                items.reserve_exact(grown - items.len());
                self.0
                    .charge((items.capacity() - grown) * size_of::<Value>())?;
                self.0.refund(old);
            }
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut object = Map::new();
        while let Some(key) = map.next_key_seed(BudgetedKey(&mut *self.0))? {
            let node = if object.is_empty() { NODE_BYTES } else { 0 };
            self.0.charge(node + ENTRY_BYTES)?;
            let value = map.next_value_seed(Budgeted(&mut *self.0))?;
            object.insert(key, value);
        }
        Ok(Value::Object(object))
    }
}

/// An object's key, its bytes charged to the [`Budget`].
struct BudgetedKey<'b>(&'b mut Budget);

impl<'de> DeserializeSeed<'de> for BudgetedKey<'_> {
    type Value = String;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<String, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl Visitor<'_> for BudgetedKey<'_> {
    type Value = String;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a key")
    }

    fn visit_str<E: de::Error>(self, key: &str) -> Result<String, E> {
        self.0.charge(key.len())?;
        Ok(key.to_owned())
    }

    fn visit_string<E: de::Error>(self, key: String) -> Result<String, E> {
        self.0.charge(key.capacity())?;
        Ok(key)
    }
}

/// Whether a `get` returned the object asked for: its `apiVersion` and `kind`, its name and the
/// incident's namespace. Anything else is a malformed answer.
fn is_object(value: &Value, resource: Resource, name: &ObjectName, namespace: &Namespace) -> bool {
    let text = |pointer: &str| value.pointer(pointer).and_then(Value::as_str);
    text("/apiVersion") == Some(resource.api_version())
        && text("/kind") == Some(resource.kind())
        && text("/metadata/name") == Some(name.as_str())
        && text("/metadata/namespace") == Some(namespace.as_str())
}

/// One list page, deserialized in place: `kind` and `apiVersion` checked, each of `items` handed
/// to the caller as it is read, `metadata.continue` returned, everything else skipped.
struct Page<'f, F> {
    list_kind: &'static str,
    api_version: &'static str,
    namespace: &'f str,
    item: &'f mut F,
}

impl<'de, F: FnMut(Value) -> bool> DeserializeSeed<'de> for &mut Page<'_, F> {
    /// The continue token, when the server has more.
    type Value = Option<String>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de, F: FnMut(Value) -> bool> Visitor<'de> for &mut Page<'_, F> {
    type Value = Option<String>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a list")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let (mut kind, mut api_version, mut items, mut token) = (false, false, false, None);
        while let Some(key) = map.next_key::<KeyName>()? {
            match key {
                // Compared where they are, not copied.
                KeyName::Kind => {
                    kind = map.next_value_seed(Equals {
                        text: self.list_kind,
                        suffix: "List",
                    })?;
                }
                KeyName::ApiVersion => {
                    api_version = map.next_value_seed(Equals {
                        text: self.api_version,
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

/// Whether a string is `text` followed by `suffix`, without copying it.
pub(crate) struct Equals {
    pub(crate) text: &'static str,
    pub(crate) suffix: &'static str,
}

impl<'de> DeserializeSeed<'de> for Equals {
    type Value = bool;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<bool, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl Visitor<'_> for Equals {
    type Value = bool;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a string")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<bool, E> {
        Ok(value.strip_suffix(self.suffix) == Some(self.text))
    }
}

/// The keys of a list read: nothing else of the list is kept, not even the other keys' names.
pub(crate) enum KeyName {
    Kind,
    ApiVersion,
    Items,
    Metadata,
    Other,
}

impl<'de> de::Deserialize<'de> for KeyName {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl Visitor<'_> for V {
            type Value = KeyName;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a key")
            }
            fn visit_str<E: de::Error>(self, key: &str) -> Result<KeyName, E> {
                Ok(match key {
                    "kind" => KeyName::Kind,
                    "apiVersion" => KeyName::ApiVersion,
                    "items" => KeyName::Items,
                    "metadata" => KeyName::Metadata,
                    _ => KeyName::Other,
                })
            }
        }
        deserializer.deserialize_str(V)
    }
}

/// A page's `items`: at most `PAGE_SIZE`, each built under its own budget, checked to be in the
/// namespace asked for, handed to the caller and dropped.
struct Items<'f, F> {
    namespace: &'f str,
    item: &'f mut F,
}

impl<'de, F: FnMut(Value) -> bool> DeserializeSeed<'de> for Items<'_, F> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        // `items` is `null` in an empty list.
        deserializer.deserialize_option(self)
    }
}

impl<'de, F: FnMut(Value) -> bool> Visitor<'de> for Items<'_, F> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the items")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        let mut count = 0usize;
        loop {
            let mut budget = Budget::new(MAX_VALUE_BYTES);
            let Some(value) = seq.next_element_seed(Budgeted(&mut budget))? else {
                break;
            };
            count += 1;
            // The server returns at most `limit` items, all in the namespace asked for: anything
            // else is not the answer asked for.
            let namespace = value.pointer("/metadata/namespace").and_then(Value::as_str);
            if count > PAGE_SIZE || namespace != Some(self.namespace) || !(self.item)(value) {
                return Err(de::Error::custom("item"));
            }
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

/// A list's `metadata`: only `continue`, which is sent back with the next page and not kept. The
/// token is cluster text that reaches the request's URL, and the client's trace span records the
/// URL: only a token in the alphabet the API server writes (base64url, and `=`) of at most
/// [`MAX_CONTINUE_BYTES`] is accepted, and anything else fails the list before it is copied.
pub(crate) struct ListMeta;

impl<'de> DeserializeSeed<'de> for ListMeta {
    type Value = Option<String>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for ListMeta {
    type Value = Option<String>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the list's metadata")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut token = None;
        while let Some(key) = map.next_key::<MetaKey>()? {
            match key {
                MetaKey::Continue => token = map.next_value_seed(Token)?,
                MetaKey::Other => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(token)
    }
}

/// A continue token: `null` or empty is none; checked before it is copied.
pub(crate) struct Token;

impl<'de> DeserializeSeed<'de> for Token {
    type Value = Option<String>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_option(self)
    }
}

impl<'de> Visitor<'de> for Token {
    type Value = Option<String>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a continue token")
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_str(self)
    }

    fn visit_str<E: de::Error>(self, token: &str) -> Result<Self::Value, E> {
        let alphabet = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'=');
        if token.len() > MAX_CONTINUE_BYTES || !token.as_bytes().iter().all(alphabet) {
            return Err(E::custom("continue"));
        }
        Ok(Some(token.to_owned()).filter(|t| !t.is_empty()))
    }
}

enum MetaKey {
    Continue,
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
                Ok(if key == "continue" {
                    MetaKey::Continue
                } else {
                    MetaKey::Other
                })
            }
        }
        deserializer.deserialize_str(V)
    }
}

#[cfg(test)]
mod tests {
    use std::mem::size_of;

    use serde_json::{Map, Number, Value};

    use super::{ENTRY_BYTES, NODE_BYTES};

    // Why this test exists: `NODE_BYTES` and `ENTRY_BYTES` count the nodes of the standard
    // library's B-tree with a 32-byte `Value`, which holds only while `serde_json` is built without
    // `preserve_order` (a `Map` would be an `IndexMap`, with other nodes) and without
    // `arbitrary_precision` (a `Number` would hold a `String`). Kurita asks for neither, but any
    // dependency can turn either on through cargo's feature unification, and the value budget
    // would then undercount the heap without anything else failing.
    #[test]
    fn the_node_arithmetic_holds_for_this_serde_json() {
        // Without `preserve_order`, a map is a B-tree: its keys iterate sorted, not in text order.
        let map: Map<String, Value> = serde_json::from_str(r#"{"b":1,"c":2,"a":3}"#).unwrap();
        assert_eq!(map.keys().collect::<Vec<_>>(), ["a", "b", "c"]);
        // Without `arbitrary_precision`, a number is a `u64`, an `i64` or an `f64` and a tag.
        assert_eq!(size_of::<Number>(), 16);
        // The sizes the arithmetic multiplies, on a 64-bit target: 728 and 146 bytes.
        assert_eq!(size_of::<Value>(), 32);
        assert_eq!((NODE_BYTES, ENTRY_BYTES), (728, 146));
    }
}
