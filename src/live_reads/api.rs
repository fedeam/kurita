//! The requests: one `get` or one paginated `list` on one of the six resources of 0006 §11, in the
//! incident's namespace, each with a timeout, under the deadline of the incident's reads. No
//! retry, no `watch`, no write, and no other resource: [`Resource`] is the whole list.
//!
//! A response is read only when its status is `200`, and only up to a byte cap; the body of any
//! other status is never read, so no text of the server reaches kurita. What comes back is a JSON
//! value, or a list's items one at a time, for the mapping to type.

use std::future::poll_fn;
use std::pin::Pin;

use http_body::Body as _;
use kube::Client;
use kube::client::Body;
use kube::core::Request;
use kube::core::params::{GetParams, ListParams};
use serde::de::{self, DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use tokio::time::{Instant, timeout_at};

use super::{
    MAX_CONTINUE_BYTES, MAX_OBJECT_BYTES, MAX_PAGE_BYTES, MAX_PAGES, PAGE_SIZE, REQUEST_TIMEOUT,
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
        let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
            return Got::Failed;
        };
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
                item: &mut item,
            };
            let mut deserializer = serde_json::Deserializer::from_slice(&bytes);
            let next = (&mut page)
                .deserialize(&mut deserializer)
                .map_err(|_| ListFailed)?;
            deserializer.end().map_err(|_| ListFailed)?;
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

/// Reads a body frame by frame, giving up as soon as it passes `cap` bytes.
async fn read_capped(mut body: Body, cap: usize) -> Option<Vec<u8>> {
    if body.size_hint().lower() > cap as u64 {
        return None;
    }
    let mut out = Vec::new();
    loop {
        match poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
            None => return Some(out),
            Some(Err(_)) => return None,
            Some(Ok(frame)) => {
                if let Ok(data) = frame.into_data() {
                    if out.len() + data.len() > cap {
                        return None;
                    }
                    out.extend_from_slice(&data);
                }
            }
        }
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
                KeyName::Kind => {
                    let value: String = map.next_value()?;
                    kind = value.strip_suffix("List") == Some(self.list_kind);
                }
                KeyName::ApiVersion => {
                    let value: String = map.next_value()?;
                    api_version = value == self.api_version;
                }
                KeyName::Items if !items => {
                    map.next_value_seed(Items {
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

/// The keys of a list read: nothing else of the list is kept, not even the other keys' names.
enum KeyName {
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

/// A page's `items`: at most `PAGE_SIZE`, each handed to the caller and dropped.
struct Items<'f, F> {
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
        while let Some(value) = seq.next_element::<Value>()? {
            count += 1;
            // The server returns at most `limit` items: more is not the answer asked for.
            if count > PAGE_SIZE || !(self.item)(value) {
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

/// A list's `metadata`: only `continue`, which is sent back with the next page and not kept.
struct ListMeta;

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
                MetaKey::Continue => {
                    let value: Option<String> = map.next_value()?;
                    token = value.filter(|t| !t.is_empty());
                }
                MetaKey::Other => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        if token.as_ref().is_some_and(|t| t.len() > MAX_CONTINUE_BYTES) {
            return Err(de::Error::custom("continue"));
        }
        Ok(token)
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
