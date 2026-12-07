//! The adapter: it sends what the machine asks for, through the client of a [`LiveClient`], and
//! feeds the machine every answer, byte and deadline. It holds, per stream, the request in
//! flight, its body and the frame being read, so that a dropped [`Source::next`] loses none of
//! them. It spawns nothing.

use std::fmt;
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::task::{Context, Poll};

use http_body::Body as _;
use kube::Client;
use kube::client::Body;
use kube::core::Request as KubeRequest;
use kube::core::params::{ListParams, WatchParams};
use tokio::time::{Instant, Sleep, sleep_until};

use super::machine::{Machine, Request};
use super::{
    API_VERSION, Event, LiveClient, MAX_STREAMS, PAGE_SIZE, PLURAL, STEPS_PER_POLL, Take,
    WATCH_TIMEOUT_SECONDS,
};
use crate::cli::Namespaces;
use crate::decision::Namespace;

/// The answer to one request, as the client sends it.
type Sending = Pin<Box<dyn Future<Output = Result<http::Response<Body>, kube::Error>> + Send>>;

/// One frame of a body.
type Data = <Body as http_body::Body>::Data;

/// The I/O of one stream: of the request whose serial it holds, and of no other.
#[derive(Default)]
struct Io {
    serial: u64,
    sending: Option<Sending>,
    body: Option<Body>,
    /// A frame, and how much of it the machine has taken.
    chunk: Option<(Data, usize)>,
    timer: Option<Pin<Box<Sleep>>>,
}

impl Io {
    /// Drops the request and its body: a request the machine no longer reads.
    fn clear(&mut self) {
        self.sending = None;
        self.body = None;
        self.chunk = None;
    }
}

/// The source of kausa's Incidents. Built from a [`LiveClient`], whose client has kube's retry
/// layer off, so that one request the machine asks for is one request sent.
pub struct Source {
    client: Client,
    machine: Machine,
    io: Vec<Io>,
    /// Set to [`Machine::force_at`] while it is some: the relist forced after a drop.
    force: Option<Pin<Box<Sleep>>>,
}

impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Source")
    }
}

/// The path of the Incidents of one namespace, or of every namespace.
pub(crate) fn path(namespace: Option<&Namespace>) -> String {
    match namespace {
        Some(namespace) => format!("/apis/{API_VERSION}/namespaces/{namespace}/{PLURAL}"),
        None => format!("/apis/{API_VERSION}/{PLURAL}"),
    }
}

/// The request the machine asks for: a page of the list with [`PAGE_SIZE`] and the last page's
/// `continue`, and no `resourceVersion`, so that it is a read of the latest state; or a watch
/// with bookmarks, [`WATCH_TIMEOUT_SECONDS`] and the last `resourceVersion`.
pub(crate) fn request(
    namespace: Option<&Namespace>,
    request: &Request,
) -> Option<http::Request<Vec<u8>>> {
    let builder = KubeRequest::new(path(namespace));
    match request {
        Request::List { token } => {
            let mut params = ListParams::default().limit(PAGE_SIZE as u32);
            if let Some(token) = token {
                params = params.continue_token(token);
            }
            builder.list(&params).ok()
        }
        Request::Watch { resource_version } => {
            let params = WatchParams::default().timeout(WATCH_TIMEOUT_SECONDS);
            builder.watch(&params, resource_version).ok()
        }
    }
}

impl Source {
    /// The source of `scope`: one stream across namespaces in [`Namespaces::All`], one per
    /// namespace of [`Namespaces::Listed`], the first [`MAX_STREAMS`] of them (kurita's arguments
    /// take no more). A listed scope with no namespace has no stream, and [`Source::next`] never
    /// returns: only `RunConfig` checks that a list names at least one.
    pub fn new(client: &LiveClient, scope: &Namespaces) -> Source {
        Source::with_client(client.kube().clone(), scope)
    }

    /// The source, through the fake API server of this module's tests. Not in a build without
    /// tests.
    #[cfg(test)]
    pub(crate) fn from_client(client: Client, scope: &Namespaces) -> Source {
        Source::with_client(client, scope)
    }

    fn with_client(client: Client, scope: &Namespaces) -> Source {
        let namespaces: Vec<Option<Namespace>> = match scope {
            Namespaces::All => vec![None],
            Namespaces::Listed(listed) => {
                listed.iter().take(MAX_STREAMS).cloned().map(Some).collect()
            }
        };
        let io = namespaces.iter().map(|_| Io::default()).collect();
        Source {
            client,
            machine: Machine::new(namespaces),
            io,
            force: None,
        }
    }

    /// The next event. Cancel safe: the future holds nothing, so dropping it at any point, as a
    /// `select!` does when another branch wins, loses no byte, no event and no state, and sends
    /// no request twice. With [`Take::NoIncident`], the streams are still read into the queue.
    pub async fn next(&mut self, take: Take) -> Event {
        poll_fn(|cx| self.poll_next(cx, take)).await
    }

    fn poll_next(&mut self, cx: &mut Context<'_>, take: Take) -> Poll<Event> {
        for _ in 0..STEPS_PER_POLL {
            self.machine.tick(Instant::now());
            if let Some(event) = self.machine.notice() {
                return Poll::Ready(event);
            }
            let mut moved = false;
            for stream in 0..self.io.len() {
                moved |= self.step(stream, cx);
            }
            if !moved && !self.forced(cx) {
                // Every stream polled something that registered the waker, and so did the
                // timer of a relist forced after a drop, if one is due.
                return self.out(take).map_or(Poll::Pending, Poll::Ready);
            }
        }
        // Still busy: hand out what is ready, or yield to the rest of the task and come back.
        if let Some(event) = self.out(take) {
            return Poll::Ready(event);
        }
        cx.waker().wake_by_ref();
        Poll::Pending
    }

    fn out(&mut self, take: Take) -> Option<Event> {
        self.machine.notice().or_else(|| match take {
            Take::All => self
                .machine
                .incident()
                .map(|parsed| Event::Incident(Box::new(parsed))),
            Take::NoIncident => None,
        })
    }

    /// One move of one stream: whether it moved, or else polled something that will wake it.
    fn step(&mut self, stream: usize, cx: &mut Context<'_>) -> bool {
        let now = Instant::now();
        let flight = self.machine.in_flight(stream);
        if flight != Some(self.io[stream].serial) {
            self.io[stream].clear();
        }
        let Some(_) = flight else {
            return match self.machine.start(stream, now) {
                Some(ask) => {
                    self.send(stream, ask.serial, &ask.request, now);
                    true
                }
                None => self.wait(stream, cx),
            };
        };
        let io = &mut self.io[stream];
        if let Some(sending) = &mut io.sending {
            return match sending.as_mut().poll(cx) {
                Poll::Ready(Ok(response)) => {
                    io.sending = None;
                    let status = response.status().as_u16();
                    self.machine.answered(stream, status, now);
                    if self.machine.reading(stream) {
                        io.body = Some(response.into_body());
                    }
                    true
                }
                Poll::Ready(Err(_)) => {
                    io.sending = None;
                    self.machine.broke(stream, now);
                    true
                }
                Poll::Pending => self.wait(stream, cx),
            };
        }
        if let Some((data, offset)) = io.chunk.take() {
            let taken = self.machine.read(stream, &data[offset..], now);
            let offset = offset + taken;
            // The rest of a frame the machine stopped reading is dropped at the next step.
            if offset < data.len() {
                io.chunk = Some((data, offset));
            }
            return true;
        }
        let Some(body) = &mut io.body else {
            // In flight with nothing to read: never, since an answer that is not read ends the
            // request; ended here so that the stream waits and moves on.
            self.machine.broke(stream, now);
            return true;
        };
        match Pin::new(body).poll_frame(cx) {
            Poll::Ready(Some(Ok(frame))) => {
                if let Ok(data) = frame.into_data()
                    && !data.is_empty()
                {
                    io.chunk = Some((data, 0));
                }
                true
            }
            Poll::Ready(Some(Err(_))) => {
                io.body = None;
                self.machine.broke(stream, now);
                true
            }
            Poll::Ready(None) => {
                io.body = None;
                self.machine.ended(stream, now);
                true
            }
            Poll::Pending => self.wait(stream, cx),
        }
    }

    /// Sends the request asked for: the future is held in the stream's I/O from now on, and
    /// polled there until its answer, so it is sent once.
    fn send(&mut self, stream: usize, serial: u64, asked: &Request, now: Instant) {
        let io = &mut self.io[stream];
        io.clear();
        io.serial = serial;
        let Some(built) = request(self.machine.namespace(stream), asked) else {
            // A request that cannot be built is a request that failed.
            self.machine.broke(stream, now);
            return;
        };
        let client = self.client.clone();
        io.sending = Some(Box::pin(
            async move { client.send(built.map(Body::from)).await },
        ));
    }

    /// Polls the timer of the relist forced after a drop, set to [`Machine::force_at`]: whether
    /// it fired, so that the next round's tick forces it.
    fn forced(&mut self, cx: &mut Context<'_>) -> bool {
        let Some(at) = self.machine.force_at() else {
            self.force = None;
            return false;
        };
        let timer = self.force.get_or_insert_with(|| Box::pin(sleep_until(at)));
        if timer.deadline() != at {
            timer.as_mut().reset(at);
        }
        timer.as_mut().poll(cx).is_ready()
    }

    /// Polls the stream's timer, set to its deadline: whether it fired.
    fn wait(&mut self, stream: usize, cx: &mut Context<'_>) -> bool {
        let Some(deadline) = self.machine.deadline(stream) else {
            return false;
        };
        let io = &mut self.io[stream];
        let timer = io
            .timer
            .get_or_insert_with(|| Box::pin(sleep_until(deadline)));
        if timer.deadline() != deadline {
            timer.as_mut().reset(deadline);
        }
        match timer.as_mut().poll(cx) {
            Poll::Ready(()) => {
                self.machine.expired(stream, Instant::now());
                true
            }
            Poll::Pending => false,
        }
    }
}
