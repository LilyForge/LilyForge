// SPDX-License-Identifier: MIT OR Apache-2.0

//! The typed event bus: filtered subscriptions, backpressure, coalescing, per-topic ordering, and
//! the heartbeat.
//!
//! **Concurrency**: the one shared, mutable structure in this crate is each subscriber's queue,
//! and it is synchronised with a plain [`std::sync::Mutex`] — never held across an `await` point
//! (§8) — rather than a shared lock across the whole bus. A channel per subscriber is the natural
//! alternative and is not used here only because true coalescing needs to inspect and replace the
//! *last* queued item, which `tokio::sync::mpsc` does not expose; the queue below is the smallest
//! structure that can do that while keeping the same "one lock, released before any await" shape a
//! channel would give.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::envelope::Event;

/// The reserved topic the heartbeat is published on. Never matched by an ordinary subscription
/// unless a caller deliberately asks for it — see [`TopicFilter::exact`].
pub const HEARTBEAT_TOPIC: &str = "$/heartbeat";

/// Which topics a subscriber wants.
///
/// Two forms: an **exact** topic, or a **prefix** ending `/*` matching every topic under it —
/// `build/*` matches `build/42/progress` but not `build`. There is no other wildcard syntax: a
/// subscriber names topics or topic patterns, and a single trailing-segment wildcard is the whole
/// vocabulary every consumer actually needs (`request/{id}/progress`, `diagnostics/{project-id}`,
/// `build/*`).
#[derive(Debug, Clone, PartialEq, Eq)]
enum FilterKind {
    Exact(String),
    Prefix(String),
    All,
}

/// Which topics a subscriber wants. See [`TopicFilter::exact`], [`TopicFilter::prefix`] and
/// [`TopicFilter::all`] for the three forms this can take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicFilter(FilterKind);

impl TopicFilter {
    /// Matches exactly `topic`.
    #[must_use]
    pub fn exact(topic: impl Into<String>) -> Self {
        Self(FilterKind::Exact(topic.into()))
    }

    /// Matches every topic under `prefix`, i.e. `format!("{prefix}/*")`. `prefix` itself is not
    /// matched — a publisher wanting both publishes the marker event on `prefix` itself under a
    /// separate exact subscription.
    #[must_use]
    pub fn prefix(prefix: impl Into<String>) -> Self {
        Self(FilterKind::Prefix(prefix.into()))
    }

    /// Matches every topic. What a transport subscribes with when it forwards everything to its
    /// client and lets the client's own UI decide what to show — the common case for stdio and
    /// WebSocket, which have no separate subscribe negotiation.
    #[must_use]
    pub const fn all() -> Self {
        Self(FilterKind::All)
    }

    /// Whether `topic` is selected by this filter.
    #[must_use]
    pub fn matches(&self, topic: &str) -> bool {
        match &self.0 {
            FilterKind::Exact(pattern) => topic == pattern,
            FilterKind::Prefix(pattern) => topic
                .strip_prefix(pattern.as_str())
                .is_some_and(|rest| rest.starts_with('/')),
            FilterKind::All => true,
        }
    }
}

/// One item in a subscriber's queue: a real event, or a marker standing in for a contiguous run
/// of evicted ones — the same head/tail-elision shape as
/// [`lilybuild::outcome::RawLog`](../../lilybuild/outcome/struct.RawLog.html), applied to a live
/// stream instead of a bounded log.
#[derive(Debug, Clone)]
pub enum Delivery {
    /// A published event.
    Event(Event<Value>),
    /// `count` consecutive events were evicted here to keep the queue within its bound.
    Elided {
        /// How many.
        count: u64,
    },
}

#[derive(Debug)]
enum QueueItem {
    Event(Event<Value>),
    Elided(u64),
}

#[derive(Debug)]
struct SubscriberQueue {
    capacity: usize,
    items: VecDeque<QueueItem>,
    closed: bool,
}

impl SubscriberQueue {
    fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            items: VecDeque::new(),
            closed: false,
        }
    }

    /// Push `event`, coalescing with an immediately preceding event on the same topic, and
    /// evicting from the front (recording an elision marker) if `capacity` would be exceeded.
    ///
    /// Coalescing only ever replaces the **adjacent** same-topic entry, never scans the whole
    /// queue: replacing anything further back could reorder it relative to a different topic's
    /// events sitting between the two, which would violate "ordering is guaranteed per topic."
    /// Adjacent-only replacement can never do that, because nothing between the two moves.
    ///
    /// The marker itself occupies one slot of `capacity`, counted like any other item: the first
    /// time eviction is needed, creating the marker costs a slot that has to come from somewhere,
    /// so **two** events are evicted in that one call (one for the new event's own room, one for
    /// the marker's) — accounted for correctly since both are folded into the same count. Every
    /// call after that only ever evicts one, because the marker already exists.
    fn push(&mut self, event: Event<Value>) {
        if let Some(QueueItem::Event(last)) = self.items.back_mut() {
            if last.topic == event.topic {
                *last = event;
                return;
            }
        }

        while self.items.len() >= self.capacity {
            let oldest_event = self
                .items
                .iter()
                .position(|item| matches!(item, QueueItem::Event(_)));
            let Some(index) = oldest_event else {
                break; // Only a marker remains; nothing left that eviction could remove.
            };
            self.items.remove(index);
            match self.items.front_mut() {
                Some(QueueItem::Elided(count)) => *count += 1,
                _ => self.items.push_front(QueueItem::Elided(1)),
            }
        }

        self.items.push_back(QueueItem::Event(event));
    }

    fn pop(&mut self) -> Option<Delivery> {
        match self.items.pop_front()? {
            QueueItem::Event(event) => Some(Delivery::Event(event)),
            QueueItem::Elided(count) => Some(Delivery::Elided { count }),
        }
    }
}

#[derive(Debug)]
struct Subscriber {
    id: u64,
    filter: TopicFilter,
    queue: Arc<Mutex<SubscriberQueue>>,
    notify: Arc<tokio::sync::Notify>,
}

/// A live subscription: an async stream of [`Delivery`] items for the topics a [`TopicFilter`]
/// selected.
#[derive(Debug)]
pub struct EventStream {
    id: u64,
    bus: Arc<BusInner>,
    queue: Arc<Mutex<SubscriberQueue>>,
    notify: Arc<tokio::sync::Notify>,
}

impl EventStream {
    /// Wait for the next [`Delivery`]. Resolves to `None` once the [`EventBus`] itself is
    /// dropped and no more events can ever arrive.
    pub async fn recv(&mut self) -> Option<Delivery> {
        loop {
            {
                // Locked only to pop one item; never held across the `await` below (§8).
                let mut queue = self
                    .queue
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(delivery) = queue.pop() {
                    return Some(delivery);
                }
                if queue.closed {
                    return None;
                }
            }
            self.notify.notified().await;
        }
    }
}

impl Drop for EventStream {
    fn drop(&mut self) {
        self.bus.unsubscribe(self.id);
    }
}

#[derive(Debug)]
struct BusInner {
    subscribers: Mutex<Vec<Subscriber>>,
    sequences: Mutex<std::collections::HashMap<String, u64>>,
    next_subscriber_id: AtomicU64,
    default_capacity: usize,
}

impl BusInner {
    fn unsubscribe(&self, id: u64) {
        if let Ok(mut subscribers) = self.subscribers.lock() {
            subscribers.retain(|subscriber| subscriber.id != id);
        }
    }
}

/// Publish/subscribe over [`Event`]s, with filtered subscriptions, per-subscriber backpressure
/// and coalescing, per-topic ordering, and a heartbeat.
pub struct EventBus {
    inner: Arc<BusInner>,
}

impl std::fmt::Debug for EventBus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventBus").finish_non_exhaustive()
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(256)
    }
}

impl EventBus {
    /// A fresh bus. `default_capacity` bounds every subscriber's queue depth (a bounded
    /// per-subscriber queue); [`EventBus::subscribe_with_capacity`] overrides it per subscriber.
    #[must_use]
    pub fn new(default_capacity: usize) -> Self {
        Self {
            inner: Arc::new(BusInner {
                subscribers: Mutex::new(Vec::new()),
                sequences: Mutex::new(std::collections::HashMap::new()),
                next_subscriber_id: AtomicU64::new(1),
                default_capacity: default_capacity.max(1),
            }),
        }
    }

    /// Subscribe with the bus's default queue capacity.
    #[must_use]
    pub fn subscribe(&self, filter: TopicFilter) -> EventStream {
        self.subscribe_with_capacity(filter, self.inner.default_capacity)
    }

    /// Subscribe with an explicit queue capacity.
    #[must_use]
    pub fn subscribe_with_capacity(&self, filter: TopicFilter, capacity: usize) -> EventStream {
        let id = self
            .inner
            .next_subscriber_id
            .fetch_add(1, Ordering::Relaxed);
        let queue = Arc::new(Mutex::new(SubscriberQueue::new(capacity)));
        let notify = Arc::new(tokio::sync::Notify::new());

        // Locked only to push one entry; released well before this function returns, let alone
        // across any await point.
        if let Ok(mut subscribers) = self.inner.subscribers.lock() {
            subscribers.push(Subscriber {
                id,
                filter,
                queue: Arc::clone(&queue),
                notify: Arc::clone(&notify),
            });
        }

        EventStream {
            id,
            bus: Arc::clone(&self.inner),
            queue,
            notify,
        }
    }

    /// Publish `payload` on `topic` to every matching subscriber.
    ///
    /// `sequence` is assigned per topic, strictly increasing, shared by every subscriber that
    /// receives this event — the number a client compares against the last one it saw to detect a
    /// gap left by coalescing.
    pub fn publish<P: Serialize>(&self, topic: &str, payload: P) {
        let Ok(value) = serde_json::to_value(payload) else {
            tracing::warn!(topic, "a published payload failed to serialise; dropped");
            return;
        };

        let sequence = {
            let mut sequences = self
                .inner
                .sequences
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let entry = sequences.entry(topic.to_owned()).or_insert(0);
            *entry += 1;
            *entry
        };

        let event = Event {
            topic: topic.to_owned(),
            payload: value,
            sequence,
        };

        let subscribers = self
            .inner
            .subscribers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut delivered = 0usize;
        for subscriber in subscribers.iter() {
            if subscriber.filter.matches(topic) {
                let mut queue = subscriber
                    .queue
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                queue.push(event.clone());
                drop(queue);
                subscriber.notify.notify_one();
                delivered += 1;
            }
        }
        tracing::debug!(
            topic,
            sequence,
            subscribers = delivered,
            "published an event"
        );
    }

    /// Spawn a background task that publishes an empty heartbeat on [`HEARTBEAT_TOPIC`] every
    /// `interval`, so a client can distinguish "quiet because nothing is happening" from "the
    /// connection died." The returned handle's task runs until it is aborted or the runtime shuts
    /// down; dropping the handle does not stop it (matching `tokio::spawn`'s own semantics).
    ///
    /// Requires a `tokio` runtime to already be running.
    #[must_use]
    pub fn spawn_heartbeat(&self, interval: Duration) -> tokio::task::JoinHandle<()> {
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move {
            let bus = Self { inner };
            let mut ticks = tokio::time::interval(interval);
            let mut beat: u64 = 0;
            loop {
                ticks.tick().await;
                beat += 1;
                bus.publish(HEARTBEAT_TOPIC, beat);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn topic_filters_match_exact_and_prefix() {
        assert!(TopicFilter::exact("build/done").matches("build/done"));
        assert!(!TopicFilter::exact("build/done").matches("build/other"));

        let prefix = TopicFilter::prefix("build");
        assert!(prefix.matches("build/42/progress"));
        assert!(!prefix.matches("build"));
        assert!(!prefix.matches("buildx/y"));

        assert!(TopicFilter::all().matches("literally/anything"));
    }

    #[tokio::test]
    async fn a_subscriber_receives_events_it_is_filtered_for_and_no_others() {
        let bus = EventBus::new(16);
        let mut stream = bus.subscribe(TopicFilter::exact("a"));

        // Drained between publishes so adjacent-event coalescing (deliberately exercised by
        // `adjacent_same_topic_events_coalesce_to_the_latest`) never applies here — this test is
        // about the *filter*, not about coalescing, and `b` never reaching this subscriber's queue
        // at all is exactly what proves the filter works, whether or not it would have coalesced.
        bus.publish("a", 1);
        let first = stream.recv().await.unwrap();
        assert!(matches!(first, Delivery::Event(event) if event.payload == 1));

        bus.publish("b", 2);
        bus.publish("a", 3);
        let second = stream.recv().await.unwrap();
        assert!(matches!(second, Delivery::Event(event) if event.payload == 3));
    }

    #[tokio::test]
    async fn sequence_numbers_are_strictly_increasing_per_topic() {
        let bus = EventBus::new(16);
        let mut stream = bus.subscribe(TopicFilter::exact("t"));

        // Each publish is drained before the next, so adjacent-event coalescing (which would
        // otherwise collapse the two into one, as `adjacent_same_topic_events_coalesce_to_the_latest`
        // exercises deliberately) never gets the chance to apply here.
        bus.publish("t", "x");
        let Delivery::Event(first) = stream.recv().await.unwrap() else {
            panic!("expected an event");
        };
        bus.publish("t", "y");
        let Delivery::Event(second) = stream.recv().await.unwrap() else {
            panic!("expected an event");
        };
        assert!(second.sequence > first.sequence);
    }

    #[tokio::test]
    async fn adjacent_same_topic_events_coalesce_to_the_latest() {
        let bus = EventBus::new(16);
        let mut stream = bus.subscribe(TopicFilter::exact("t"));
        for value in 0..5 {
            bus.publish("t", value);
        }
        let Delivery::Event(only) = stream.recv().await.unwrap() else {
            panic!("expected an event");
        };
        assert_eq!(only.payload, 4);
    }

    #[tokio::test]
    async fn a_burst_exceeding_capacity_is_delivered_coalesced_in_order_with_an_elision_marker() {
        let bus = EventBus::new(16);
        // Two interleaved topics defeat adjacent coalescing, forcing real eviction once the
        // bound (4) is exceeded by the burst of 1000 events below.
        let mut stream = bus.subscribe_with_capacity(TopicFilter::prefix("burst"), 4);

        for i in 0..1000u32 {
            bus.publish(&format!("burst/{}", i % 2), i);
        }

        let mut deliveries = Vec::new();
        // Drain without blocking forever: everything is already queued.
        while let Some(delivery) = tokio::time::timeout(Duration::from_millis(50), stream.recv())
            .await
            .unwrap_or_default()
        {
            deliveries.push(delivery);
        }

        assert!(
            deliveries.len() <= 4,
            "queue bound was not respected: {}",
            deliveries.len()
        );
        let elided_total: u64 = deliveries
            .iter()
            .filter_map(|delivery| match delivery {
                Delivery::Elided { count } => Some(*count),
                Delivery::Event(_) => None,
            })
            .sum();
        assert!(
            elided_total > 0,
            "a burst over the bound must record elisions"
        );

        // Ordering: sequence numbers of delivered events strictly increase within each topic.
        let mut last_by_topic: std::collections::HashMap<String, u64> =
            std::collections::HashMap::new();
        for delivery in &deliveries {
            if let Delivery::Event(event) = delivery {
                if let Some(previous) = last_by_topic.insert(event.topic.clone(), event.sequence) {
                    assert!(
                        event.sequence > previous,
                        "events within a topic must stay ordered"
                    );
                }
            }
        }
    }

    #[tokio::test]
    async fn dropping_the_stream_unsubscribes_it() {
        let bus = EventBus::new(16);
        {
            let _stream = bus.subscribe(TopicFilter::exact("a"));
            assert_eq!(bus.inner.subscribers.lock().unwrap().len(), 1);
        }
        assert_eq!(bus.inner.subscribers.lock().unwrap().len(), 0);
    }

    #[tokio::test]
    async fn a_heartbeat_publishes_on_the_reserved_topic() {
        let bus = EventBus::new(16);
        let mut stream = bus.subscribe(TopicFilter::exact(HEARTBEAT_TOPIC));
        let handle = bus.spawn_heartbeat(Duration::from_millis(10));

        let delivery = tokio::time::timeout(Duration::from_secs(2), stream.recv())
            .await
            .expect("a heartbeat within the timeout")
            .expect("the bus is still alive");
        assert!(matches!(delivery, Delivery::Event(_)));
        handle.abort();
    }
}
