//! Message Batches mode (`--batch`): the calls of the single-shot roles and of
//! the judge wait in a queue, go to the Batches API together at half the price
//! and are answered when it ends. Minutes instead of seconds per round, so it
//! is for runs nobody waits on.
//!
//! Which calls: while a suite of the Generator, Planner, Grader, Recorder or
//! Skills runs (see [`suite_is_batchable`]) every `complete` of the subject
//! and of the judge is batched, repairs included: a repair is just the next
//! round. The Tutor and the Researcher suites (streaming, tool turns, a judge
//! call after each turn) stay on the normal path at full price: a batch per
//! turn would take hours and a turn depends on the previous one.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use domain::llm::{
    LlmCapabilities, LlmError, LlmEventStream, LlmProvider, LlmRequest, LlmResponse, LlmRole,
};
use infrastructure::AnthropicProvider;
use infrastructure::anthropic::{BatchFailure, BatchItem, BatchStatus};
use tokio::sync::oneshot;

use crate::suite::Role;

/// Whether the suites of this role run through the Batches API in batch mode.
#[must_use]
pub fn suite_is_batchable(role: Role) -> bool {
    matches!(
        role,
        Role::Generator | Role::Planner | Role::Grader | Role::Recorder | Role::Skills
    )
}

/// How much longer than usual the runner waits for a job while calls are
/// batched: a round takes minutes, not seconds, and a job has several. Passed
/// down through `Tuning::wait_factor`.
pub const BATCH_WAIT_FACTOR: u32 = 12;

/// Whether calls go to the Batches API right now. Flipped by the runner at
/// the boundary between suites, read by the provider and by the pricing.
#[derive(Debug, Default)]
pub struct BatchPolicy {
    enabled: AtomicBool,
}

impl BatchPolicy {
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    #[must_use]
    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::SeqCst);
    }
}

/// Timing of a batch round.
#[derive(Debug, Clone, Copy)]
pub struct BatchTiming {
    /// Requests are sent when no new one has arrived for this long: runs in
    /// flight together enqueue their next call within moments of each other.
    pub quiet: Duration,
    /// First pause between two polls; it grows by half each time up to `poll_max`.
    pub poll_first: Duration,
    pub poll_max: Duration,
    /// Longest wait for a batch to end, from its creation.
    pub timeout: Duration,
    /// Consecutive failed polls or reads that still count as transient.
    pub transient_retries: u32,
}

impl Default for BatchTiming {
    fn default() -> Self {
        Self {
            quiet: Duration::from_secs(3),
            poll_first: Duration::from_secs(10),
            poll_max: Duration::from_secs(60),
            timeout: Duration::from_hours(2),
            transient_retries: 5,
        }
    }
}

/// What the batcher needs from the Batches API: a seam for tests.
#[async_trait]
pub trait BatchTransport: Send + Sync {
    /// Creates a batch. Called once per batch: **never retried**.
    async fn submit(&self, requests: &[(String, LlmRequest)]) -> Result<String, LlmError>;
    async fn status(&self, id: &str) -> Result<BatchStatus, LlmError>;
    async fn results(&self, id: &str, url: Option<&str>) -> Result<Vec<BatchItem>, LlmError>;
    /// Best effort: stops a batch the runner has given up on.
    async fn cancel(&self, id: &str) -> Result<(), LlmError>;
}

#[async_trait]
impl BatchTransport for AnthropicProvider {
    async fn submit(&self, requests: &[(String, LlmRequest)]) -> Result<String, LlmError> {
        self.submit_batch(requests).await
    }

    async fn status(&self, id: &str) -> Result<BatchStatus, LlmError> {
        self.batch_status(id).await
    }

    async fn results(&self, id: &str, url: Option<&str>) -> Result<Vec<BatchItem>, LlmError> {
        self.batch_results(id, url).await
    }

    async fn cancel(&self, id: &str) -> Result<(), LlmError> {
        self.cancel_batch(id).await
    }
}

type Answer = Result<LlmResponse, LlmError>;

struct Pending {
    request: LlmRequest,
    reply: oneshot::Sender<Answer>,
}

#[derive(Default)]
struct Queue {
    pending: Vec<Pending>,
    flusher_running: bool,
    /// Ids are unique over the run: a result is never matched to the wrong call.
    next_id: u64,
}

struct Shared {
    transport: Arc<dyn BatchTransport>,
    timing: BatchTiming,
    queue: Mutex<Queue>,
}

/// Routes `complete` to the Batches API while the policy is on, to `direct`
/// otherwise. `stream` always goes direct (only the Tutor streams).
pub struct BatchingLlm {
    direct: Arc<dyn LlmProvider>,
    policy: Arc<BatchPolicy>,
    shared: Arc<Shared>,
}

impl BatchingLlm {
    #[must_use]
    pub fn new(
        direct: Arc<dyn LlmProvider>,
        transport: Arc<dyn BatchTransport>,
        policy: Arc<BatchPolicy>,
        timing: BatchTiming,
    ) -> Self {
        Self {
            direct,
            policy,
            shared: Arc::new(Shared {
                transport,
                timing,
                queue: Mutex::default(),
            }),
        }
    }

    /// A second decorator over the same queue: the subject and the judge
    /// share it, so their calls travel in the same batches.
    #[must_use]
    pub fn sharing_queue(&self, direct: Arc<dyn LlmProvider>) -> Self {
        Self {
            direct,
            policy: self.policy.clone(),
            shared: self.shared.clone(),
        }
    }
}

fn lock(shared: &Shared) -> std::sync::MutexGuard<'_, Queue> {
    shared
        .queue
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[async_trait]
impl LlmProvider for BatchingLlm {
    fn capabilities(&self, role: LlmRole) -> LlmCapabilities {
        self.direct.capabilities(role)
    }

    async fn stream(&self, req: LlmRequest) -> Result<Box<dyn LlmEventStream>, LlmError> {
        self.direct.stream(req).await
    }

    async fn complete(&self, req: LlmRequest) -> Result<LlmResponse, LlmError> {
        if !self.policy.enabled() {
            return self.direct.complete(req).await;
        }
        let (reply, answer) = oneshot::channel();
        {
            let mut queue = lock(&self.shared);
            queue.pending.push(Pending {
                request: req,
                reply,
            });
            if !queue.flusher_running {
                queue.flusher_running = true;
                tokio::spawn(flush_loop(self.shared.clone()));
            }
        }
        answer.await.unwrap_or_else(|_| {
            // The task that owned the reply died (a panic): not a silent loss.
            Err(LlmError::MalformedResponse(
                "the batch task ended without an answer".into(),
            ))
        })
    }
}

/// Sends what is queued once the queue has been quiet for `quiet`, and ends
/// when nothing is left.
async fn flush_loop(shared: Arc<Shared>) {
    let mut seen = 0;
    loop {
        tokio::time::sleep(shared.timing.quiet).await;
        let batch = {
            let mut queue = lock(&shared);
            let len = queue.pending.len();
            if len == 0 {
                queue.flusher_running = false;
                return;
            }
            if len != seen {
                seen = len;
                continue;
            }
            seen = 0;
            let mut requests = Vec::with_capacity(len);
            let mut replies = HashMap::new();
            for p in std::mem::take(&mut queue.pending) {
                queue.next_id += 1;
                let id = format!("req-{}", queue.next_id);
                replies.insert(id.clone(), p.reply);
                requests.push((id, p.request));
            }
            (requests, replies)
        };
        tokio::spawn(run_batch(shared.clone(), batch.0, batch.1, 0));
    }
}

/// How many times a request the API failed with a transient error (overloaded,
/// server error, rate limit) goes into a new batch before its caller sees it.
const ERROR_RETRIES: u32 = 2;

/// An API error kind, as the caller's error: a transient one stays
/// retryable (`Overloaded`, `Unavailable`, `RateLimited`), only an invalid
/// request is reported as one.
fn failure_error(failure: &BatchFailure) -> LlmError {
    match failure {
        BatchFailure::Expired => LlmError::Timeout,
        BatchFailure::Canceled => LlmError::Unavailable,
        BatchFailure::Errored { kind, message } => match kind.as_str() {
            "overloaded_error" => LlmError::Overloaded,
            "rate_limit_error" => LlmError::RateLimited { retry_after: None },
            "invalid_request_error" => {
                LlmError::InvalidRequest(format!("batch request errored ({kind}): {message}"))
            }
            _ => LlmError::Unavailable,
        },
    }
}

/// Gives up on a batch the runner can no longer follow: asks the API to stop
/// it (best effort) and says which batch, since requests it already processed
/// are paid whether or not anybody reads them.
async fn abandon(shared: &Shared, id: &str, why: &str) {
    eprintln!("batch {id}: {why}");
    match shared.transport.cancel(id).await {
        Ok(()) => eprintln!("batch {id}: cancel requested"),
        Err(e) => eprintln!("batch {id}: cancel failed: {e}"),
    }
    eprintln!(
        "WARNING batch {id}: unaccounted spend possible (requests processed before the cancel are billed but not in the report): check the usage of the batch in the console"
    );
}

/// One batch: submit, poll, read, answer every caller. Every caller gets an
/// answer or an error; none is dropped. Transient failures of single
/// requests go into a new batch (`attempt` counts them).
fn run_batch(
    shared: Arc<Shared>,
    requests: Vec<(String, LlmRequest)>,
    replies: HashMap<String, oneshot::Sender<Answer>>,
    attempt: u32,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
    // Boxed: a retry spawns another round of itself.
    Box::pin(run_batch_round(shared, requests, replies, attempt))
}

async fn run_batch_round(
    shared: Arc<Shared>,
    requests: Vec<(String, LlmRequest)>,
    mut replies: HashMap<String, oneshot::Sender<Answer>>,
    attempt: u32,
) {
    let fail_all = |replies: HashMap<String, oneshot::Sender<Answer>>, error: LlmError| {
        for (_, reply) in replies {
            let _ = reply.send(Err(error.clone()));
        }
    };
    let id = match shared.transport.submit(&requests).await {
        Ok(id) => id,
        Err(e) => {
            eprintln!("batch of {} request(s) not created: {e}", requests.len());
            return fail_all(replies, e);
        }
    };
    // The id is the only handle on money already committed: always shown.
    eprintln!("batch {id}: {} request(s) submitted", requests.len());

    let timing = shared.timing;
    let deadline = tokio::time::Instant::now() + timing.timeout;
    let mut pause = timing.poll_first;
    let mut failures = 0;
    let status = loop {
        tokio::time::sleep(pause).await;
        pause = pause.mul_f32(1.5).min(timing.poll_max);
        match shared.transport.status(&id).await {
            Ok(s) if s.ended => break s,
            Ok(_) => failures = 0,
            Err(e) if e.is_retryable() && failures < timing.transient_retries => failures += 1,
            Err(e) => {
                abandon(&shared, &id, &format!("polling failed: {e}")).await;
                return fail_all(replies, e);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            abandon(
                &shared,
                &id,
                &format!("not ended after {:?}, giving up", timing.timeout),
            )
            .await;
            return fail_all(replies, LlmError::Timeout);
        }
    };

    let mut failures = 0;
    let items = loop {
        match shared
            .transport
            .results(&id, status.results_url.as_deref())
            .await
        {
            Ok(items) => break items,
            Err(e) if e.is_retryable() && failures < timing.transient_retries => {
                failures += 1;
                tokio::time::sleep(timing.poll_first).await;
            }
            Err(e) => {
                abandon(&shared, &id, &format!("results not readable: {e}")).await;
                return fail_all(replies, e);
            }
        }
    };
    let mut by_id: HashMap<String, LlmRequest> = requests.into_iter().collect();
    let mut again: Vec<(String, LlmRequest)> = Vec::new();
    let mut again_replies = HashMap::new();
    let (mut errored, mut sent) = (0, 0);
    for item in items {
        let Some(reply) = replies.remove(&item.custom_id) else {
            continue;
        };
        let request = by_id.remove(&item.custom_id);
        let answer = match item.outcome {
            Ok(r) => {
                sent += 1;
                Ok(r)
            }
            Err(f) => {
                eprintln!("batch {id}: {}: {f}", item.custom_id);
                let error = failure_error(&f);
                if let Some(request) = request
                    && error.is_retryable()
                    && attempt < ERROR_RETRIES
                {
                    // Not billed and not the caller's fault: another batch.
                    let mut queue = lock(&shared);
                    queue.next_id += 1;
                    let fresh = format!("req-{}", queue.next_id);
                    again_replies.insert(fresh.clone(), reply);
                    again.push((fresh, request));
                    continue;
                }
                errored += 1;
                Err(error)
            }
        };
        let _ = reply.send(answer);
    }
    // A request the results do not mention is an error, never a silent drop.
    for (custom_id, reply) in replies {
        errored += 1;
        eprintln!("batch {id}: {custom_id}: missing from the results");
        let _ = reply.send(Err(LlmError::MalformedResponse(
            "batch request missing from the results".into(),
        )));
    }
    eprintln!(
        "batch {id}: ended ({sent} answered, {errored} failed, {} to retry)",
        again.len()
    );
    if !again.is_empty() {
        tokio::spawn(run_batch(shared, again, again_replies, attempt + 1));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use domain::llm::{LlmMessage, MessageRole, Part, StopReason, StructuredOutput, Usage};

    use super::*;

    /// Direct path: answers "direct". Batch path: a scripted transport.
    struct Direct;

    #[async_trait]
    impl LlmProvider for Direct {
        fn capabilities(&self, _: LlmRole) -> LlmCapabilities {
            LlmCapabilities {
                tools: true,
                parallel_tool_calls: true,
                forced_tool_choice: false,
                structured_output: StructuredOutput::Native,
                streaming_tool_input: true,
                prompt_caching: true,
                max_cache_breakpoints: 4,
                context_window_tokens: 1_000_000,
                max_output_tokens: 1000,
                effort: None,
                server_web_search: false,
                server_web_fetch: false,
            }
        }
        async fn stream(&self, _: LlmRequest) -> Result<Box<dyn LlmEventStream>, LlmError> {
            Err(LlmError::Unsupported("no streams here".into()))
        }
        async fn complete(&self, _: LlmRequest) -> Result<LlmResponse, LlmError> {
            Ok(response("direct"))
        }
    }

    fn response(text: &str) -> LlmResponse {
        LlmResponse {
            message: LlmMessage {
                role: MessageRole::Assistant,
                parts: vec![Part::Text(text.into())],
                cache_breakpoint: false,
            },
            stop_reason: StopReason::EndTurn,
            usage: Usage::default(),
            model: "m".into(),
            request_id: None,
            server_tool_uses: Vec::new(),
            search_result_urls: Vec::new(),
            fetch_errors: Vec::new(),
        }
    }

    fn text(r: &LlmResponse) -> String {
        r.message
            .parts
            .iter()
            .filter_map(|p| match p {
                Part::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Echoes each request's label back, in reverse order, and can make
    /// some of them fail or vanish.
    #[derive(Default)]
    struct Fake {
        submitted: Mutex<Vec<Vec<(String, String)>>>,
        statuses_before_end: AtomicUsize,
        polls: AtomicUsize,
        /// Labels answered with an error / left out of the results.
        errored: Vec<(&'static str, &'static str)>,
        missing: Vec<&'static str>,
        submit_error: Option<LlmError>,
        /// Labels that fail transiently the first time only.
        errored_once: Mutex<Vec<&'static str>>,
        cancels: Mutex<Vec<String>>,
        results_error: Option<LlmError>,
    }

    impl Fake {
        /// True the first time `label` is asked about, if it is in `errored_once`.
        fn fail_once(&self, label: &str) -> bool {
            let mut once = self.errored_once.lock().unwrap();
            let hit = once.iter().position(|l| *l == label);
            hit.map(|i| once.remove(i)).is_some()
        }
    }

    #[async_trait]
    impl BatchTransport for Fake {
        async fn submit(&self, requests: &[(String, LlmRequest)]) -> Result<String, LlmError> {
            if let Some(e) = &self.submit_error {
                return Err(e.clone());
            }
            let mut all = self.submitted.lock().unwrap();
            all.push(
                requests
                    .iter()
                    .map(|(id, r)| (id.clone(), r.trace_label.to_owned()))
                    .collect(),
            );
            Ok(format!("msgbatch_{}", all.len()))
        }

        async fn status(&self, _: &str) -> Result<BatchStatus, LlmError> {
            let n = self.polls.fetch_add(1, Ordering::SeqCst);
            Ok(BatchStatus {
                ended: n >= self.statuses_before_end.load(Ordering::SeqCst),
                results_url: None,
            })
        }

        async fn results(&self, id: &str, _: Option<&str>) -> Result<Vec<BatchItem>, LlmError> {
            if let Some(e) = &self.results_error {
                return Err(e.clone());
            }
            let n: usize = id.trim_start_matches("msgbatch_").parse().unwrap();
            let sent = self.submitted.lock().unwrap()[n - 1].clone();
            Ok(sent
                .into_iter()
                .rev()
                .filter(|(_, label)| !self.missing.contains(&label.as_str()))
                .map(|(custom_id, label)| BatchItem {
                    outcome: if let Some((_, kind)) =
                        self.errored.iter().find(|(l, _)| *l == label.as_str())
                    {
                        Err(BatchFailure::Errored {
                            kind: (*kind).into(),
                            message: "busy".into(),
                        })
                    } else if self.fail_once(&label) {
                        Err(BatchFailure::Errored {
                            kind: "overloaded_error".into(),
                            message: "busy".into(),
                        })
                    } else {
                        Ok(response(&format!("answer to {label}")))
                    },
                    custom_id,
                })
                .collect())
        }

        async fn cancel(&self, id: &str) -> Result<(), LlmError> {
            self.cancels.lock().unwrap().push(id.to_owned());
            Ok(())
        }
    }

    fn timing() -> BatchTiming {
        BatchTiming {
            quiet: Duration::from_millis(30),
            poll_first: Duration::from_millis(5),
            poll_max: Duration::from_millis(10),
            timeout: Duration::from_secs(5),
            transient_retries: 2,
        }
    }

    fn llm(fake: Fake, on: bool) -> (Arc<BatchingLlm>, Arc<Fake>) {
        let fake = Arc::new(fake);
        let policy = BatchPolicy::new();
        policy.set_enabled(on);
        let llm = BatchingLlm::new(Arc::new(Direct), fake.clone(), policy, timing());
        (Arc::new(llm), fake)
    }

    fn call(label: &'static str) -> LlmRequest {
        LlmRequest::new(LlmRole::Generator, label)
    }

    #[tokio::test]
    async fn concurrent_calls_share_one_batch_and_are_matched_by_id() {
        let (llm, fake) = llm(Fake::default(), true);
        let handles: Vec<_> = ["a", "b", "c"]
            .into_iter()
            .map(|label| {
                let llm = llm.clone();
                tokio::spawn(async move { llm.complete(call(label)).await })
            })
            .collect();
        for (label, h) in ["a", "b", "c"].into_iter().zip(handles) {
            let r = h.await.unwrap().unwrap();
            // The fake answers in reverse order: each caller still gets its own.
            assert_eq!(text(&r), format!("answer to {label}"));
        }
        let submitted = fake.submitted.lock().unwrap();
        assert_eq!(submitted.len(), 1, "one batch for the three calls");
        assert_eq!(submitted[0].len(), 3);
    }

    #[tokio::test]
    async fn a_later_call_goes_in_a_later_batch_with_a_fresh_id() {
        let (llm, fake) = llm(Fake::default(), true);
        assert_eq!(text(&llm.complete(call("a")).await.unwrap()), "answer to a");
        assert_eq!(text(&llm.complete(call("b")).await.unwrap()), "answer to b");
        let submitted = fake.submitted.lock().unwrap();
        assert_eq!(submitted.len(), 2);
        assert_ne!(submitted[0][0].0, submitted[1][0].0);
    }

    #[tokio::test]
    async fn polling_goes_on_until_the_batch_ends() {
        let fake = Fake {
            statuses_before_end: AtomicUsize::new(3),
            ..Fake::default()
        };
        let (llm, fake) = llm(fake, true);
        llm.complete(call("a")).await.unwrap();
        assert_eq!(fake.polls.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn errored_and_missing_results_are_errors_for_their_caller_only() {
        let fake = Fake {
            errored: vec![
                ("bad", "invalid_request_error"),
                ("busy", "overloaded_error"),
                ("broken", "api_error"),
            ],
            missing: vec!["lost"],
            ..Fake::default()
        };
        let (llm, fake) = llm(fake, true);
        let spawn = |label: &'static str| {
            let llm = llm.clone();
            tokio::spawn(async move { llm.complete(call(label)).await })
        };
        let (good, bad, lost) = (spawn("good"), spawn("bad"), spawn("lost"));
        let (busy, broken) = (spawn("busy"), spawn("broken"));
        assert_eq!(text(&good.await.unwrap().unwrap()), "answer to good");
        let bad = bad.await.unwrap().unwrap_err();
        assert!(
            matches!(&bad, LlmError::InvalidRequest(m) if m.contains("invalid_request_error")),
            "{bad}"
        );
        // Transient kinds keep their meaning once the retries are spent.
        assert_eq!(busy.await.unwrap().unwrap_err(), LlmError::Overloaded);
        assert_eq!(broken.await.unwrap().unwrap_err(), LlmError::Unavailable);
        // Retried twice in new batches, the invalid request never.
        let sent = |wanted: &str| {
            fake.submitted
                .lock()
                .unwrap()
                .iter()
                .flatten()
                .filter(|(_, l)| l == wanted)
                .count()
        };
        assert_eq!((sent("busy"), sent("bad")), (3, 1));
        let lost = lost.await.unwrap().unwrap_err();
        assert!(matches!(lost, LlmError::MalformedResponse(m) if m.contains("missing")));
    }

    #[tokio::test]
    async fn a_transient_error_is_retried_in_a_new_batch_and_the_caller_never_sees_it() {
        let fake = Fake {
            errored_once: Mutex::new(vec!["flaky"]),
            ..Fake::default()
        };
        let (llm, fake) = llm(fake, true);
        let r = llm.complete(call("flaky")).await.unwrap();
        assert_eq!(text(&r), "answer to flaky");
        assert_eq!(fake.submitted.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn giving_up_on_a_batch_cancels_it() {
        let fake = Fake {
            results_error: Some(LlmError::Authentication),
            ..Fake::default()
        };
        let (llm, fake) = llm(fake, true);
        assert_eq!(
            llm.complete(call("a")).await.unwrap_err(),
            LlmError::Authentication
        );
        assert_eq!(*fake.cancels.lock().unwrap(), vec!["msgbatch_1".to_owned()]);
    }

    #[tokio::test]
    async fn a_refused_submit_fails_every_call_and_is_not_retried() {
        let fake = Fake {
            submit_error: Some(LlmError::Overloaded),
            ..Fake::default()
        };
        let (llm, fake) = llm(fake, true);
        let error = llm.complete(call("a")).await.unwrap_err();
        assert_eq!(error, LlmError::Overloaded);
        assert!(fake.submitted.lock().unwrap().is_empty());
        assert_eq!(fake.polls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_batch_that_never_ends_times_out_every_call() {
        let fake = Fake {
            statuses_before_end: AtomicUsize::new(usize::MAX),
            ..Fake::default()
        };
        let fake = Arc::new(fake);
        let handle = fake.clone();
        let policy = BatchPolicy::new();
        policy.set_enabled(true);
        let llm = BatchingLlm::new(
            Arc::new(Direct),
            fake,
            policy,
            BatchTiming {
                timeout: Duration::from_millis(60),
                ..timing()
            },
        );
        assert_eq!(
            llm.complete(call("a")).await.unwrap_err(),
            LlmError::Timeout
        );
        assert_eq!(handle.cancels.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn with_the_policy_off_calls_go_direct() {
        let (llm, fake) = llm(Fake::default(), false);
        assert_eq!(text(&llm.complete(call("a")).await.unwrap()), "direct");
        assert!(fake.submitted.lock().unwrap().is_empty());
    }

    #[test]
    fn only_the_single_shot_roles_are_batchable() {
        assert!(suite_is_batchable(Role::Generator));
        assert!(suite_is_batchable(Role::Skills));
        assert!(!suite_is_batchable(Role::Tutor));
        assert!(!suite_is_batchable(Role::Researcher));
    }
}
