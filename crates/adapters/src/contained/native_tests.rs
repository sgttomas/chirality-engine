//! Races at the transport boundary, independent of supplier syntax.

use super::*;
use crate::api::{AppTool, ToolApproval, ToolNamespace, ToolOutput};
use crate::mcp::Refusal;
use chirality_engine_anchor::SupervisedChild;
use std::sync::Weak;

struct Silent;

#[async_trait::async_trait]
impl FrameSource for Silent {
    async fn next(&mut self) -> Result<Vec<u8>, FrameError> {
        std::future::pending().await
    }
}

struct CloseOnWrite(Mutex<Weak<Shared>>);

#[async_trait::async_trait]
impl FrameSink for CloseOnWrite {
    async fn send(&self, _: &[u8]) -> Result<(), FrameError> {
        let shared = self.0.lock().unwrap().upgrade().unwrap();
        shared.close(&mut shared.lock(), TerminationCause::HostClosed);
        Ok(())
    }

    async fn close(&self) {}
}

struct TestProtocol {
    on_write: bool,
}

impl Protocol for TestProtocol {
    fn lease_start(&self) -> LeaseStart {
        if self.on_write { LeaseStart::PromptWritten } else { LeaseStart::Confirmed }
    }
    fn setup(&mut self, w: &mut Writer, _: &Endpoint, _: &str) {
        w.raw("{}");
    }
    fn thread(&self) -> &str {
        "thread"
    }
    fn prompt(&mut self, w: &mut Writer, _: &str, _: &str) {
        w.raw("42");
    }
    fn interrupt(&mut self, _: &mut Writer) {
        unreachable!()
    }
    fn receive<'a>(&mut self, text: &'a str, _: &Server, _: Option<&str>) -> Result<Incoming<'a>, TerminationCause> {
        if text == "1" { Ok(Incoming::Setup(Progress::Ready)) } else { Ok(Incoming::Note(Method::TurnStarted, None, None)) }
    }
}

const LIMITS: ContainedLimits = ContainedLimits {
    pending_calls: 1,
    calls_per_turn: 1,
    calls: 1,
    argument_bytes: 1024,
    response_bytes: 1024,
    event_bytes: 256 * 1024,
    catalog_bytes: 4096,
    connections: 1,
};

fn session() -> Session {
    let (child, _) = SupervisedChild::double().unwrap();
    let sink = Arc::new(CloseOnWrite(Mutex::new(Weak::new())));
    let frames = Frames { source: Box::new(Silent), sink: sink.clone(), supplier: Supplier::new(child.stop_handle(), None) };
    let tool = AppTool {
        name: "solve".into(),
        description: String::new(),
        input_schema: serde_json::json!({"type":"object"}),
        approval: ToolApproval::PreApproved,
    };
    let namespace = ToolNamespace { name: "contained".into(), description: String::new(), tools: vec![tool] };
    let catalog = Catalog { namespace, handler: Arc::new(|_| Box::pin(async { ToolOutput::text("") })) };
    let config = ContainedConfig { frames, work_dir: "/work".into(), project: ProjectId("p".into()), catalog, limits: LIMITS };
    let (session, _) = Session::new(config, TestProtocol { on_write: false }).unwrap();
    *sink.0.lock().unwrap() = Arc::downgrade(&session.0);
    session
}

async fn start(session: &Session) -> (Bridge, Task) {
    let task = session.0.ledger.task();
    let catalog = session.0.lock().catalog.take().unwrap();
    let plane =
        Bridge::start_contained(&catalog.namespace, LIMITS.plane(), session.registration(LIMITS), move |call| (catalog.handler)(call)).await.unwrap();
    (plane, task)
}

#[tokio::test]
async fn a_close_while_the_plane_starts_releases_it_and_ignores_a_late_refusal() {
    let session = session();
    let reporter = session.registration(LIMITS).refused;
    let (plane, task) = start(&session).await;
    let endpoint = plane.endpoint().clone();
    session.close(TerminationCause::HostClosed);
    assert_eq!(session.attach(plane, task), Err(ContainedError::Closed { cause: TerminationCause::HostClosed }));
    reporter(Refusal::InvalidRequest);
    assert_eq!(session.terminal_cause(), Some(TerminationCause::HostClosed));
    session.finished().await;
    assert!(endpoint.wait_for_discovery().await.is_err());
    drop(session);
    reporter(Refusal::InvalidRequest);
}

#[tokio::test]
async fn a_close_in_the_hosts_send_wakes_the_caller_and_frees_the_writer() {
    let session = session();
    assert_eq!(session.connect().await, Err(ContainedError::Closed { cause: TerminationCause::HostClosed }));
    session.finished().await;
    assert!(session.0.lock().writer.is_none());
}

#[tokio::test]
async fn a_duplicate_setup_is_invalid_and_draining_neither_advances_setup_nor_admits_a_turn() {
    let session = session();
    let (plane, task) = start(&session).await;
    session.attach(plane, task).unwrap();
    {
        let mut st = session.0.lock();
        let setup = || b"1".to_vec();
        session.0.handle(&mut st, setup()).unwrap();
        assert_eq!(session.0.handle(&mut st, setup()), Err(Fault::InvalidFrame.into()));
        st.setup = None;
        st.ready = true;
        assert_eq!(session.0.handle(&mut st, setup()), Err(Fault::InvalidFrame.into()));
        st.ready = false;
        st.cause = Some(TransportEnd::OutputClosed.into());
        session.0.handle(&mut st, setup()).unwrap();
        session.0.handle(&mut st, b"2".to_vec()).unwrap();
        assert!(st.setup.is_none() && st.lease.is_none() && st.ring.as_mut().unwrap().pop().is_none());
        st.cause = None;
    }
    session.close(TerminationCause::HostClosed);
    session.finished().await;
}

#[tokio::test]
async fn closing_wakes_the_send_and_a_caller_waiting_for_the_one_writer() {
    let session = session();
    let shared = &session.0;
    shared
        .queue(|_, w| {
            w.raw("{}");
            Ok(((), Write::Control))
        })
        .await
        .unwrap();
    let wait = shared.queue(|_, _| -> Result<((), Write), ContainedError> { panic!("the pending frame cannot be overwritten") });
    let ((), result, ()) = tokio::join!(biased; shared.closing(), wait, async { session.close(TerminationCause::HostClosed) });
    assert_eq!(result, Err(ContainedError::Closed { cause: TerminationCause::HostClosed }));
    session.finished().await;
}

#[tokio::test]
async fn an_accepted_prompt_closes_when_the_bridge_cannot_issue_its_lease() {
    struct Accepted(Notify);

    #[async_trait::async_trait]
    impl FrameSink for Accepted {
        async fn send(&self, frame: &[u8]) -> Result<(), FrameError> {
            assert_eq!(frame, b"42");
            self.0.notify_one();
            Ok(())
        }
        async fn close(&self) {}
    }

    let session = session();
    let sink = Arc::new(Accepted(Notify::new()));
    {
        let mut st = session.0.lock();
        st.frames.as_mut().unwrap().sink = sink.clone();
        st.protocol = Box::new(TestProtocol { on_write: true });
    }
    let (plane, task) = start(&session).await;
    plane.hold(ThreadId("another".into())).unwrap();
    session.attach(plane, task).unwrap();
    session.0.lock().ready = true;
    session.send_text("go").await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        sink.0.notified().await;
        session.finished().await;
    })
    .await
    .unwrap();
    let cause = TerminationCause::Protocol(Fault::WrongTurn);
    assert_eq!(session.terminal_cause(), Some(cause));
    let mut st = session.0.lock();
    assert!(st.lease.is_none());
    assert_eq!(st.event(None), Poll::Ready(Some(ContainedEvent::Closed { cause })));
    assert_eq!(st.event(None), Poll::Ready(None));
}

#[tokio::test]
async fn closing_wakes_an_idle_writer_without_sending_the_frame_queued_just_before_close() {
    struct NoWrite;

    #[async_trait::async_trait]
    impl FrameSink for NoWrite {
        async fn send(&self, _: &[u8]) -> Result<(), FrameError> {
            panic!("a closed session must not write the pending frame")
        }
        async fn close(&self) {}
    }

    let session = session();
    let shared = &session.0;
    let sink: Arc<dyn FrameSink> = Arc::new(NoWrite);
    let queue_and_close = async {
        shared.queue(|_, w| {
            w.raw("{}");
            Ok(((), Write::Control))
        }).await.unwrap();
        session.close(TerminationCause::HostClosed);
    };
    // Poll the idle writer first. Close before it can take the queued frame.
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(biased; shared.write(&sink), queue_and_close);
        session.finished().await;
    }).await.unwrap();
    assert_eq!(session.terminal_cause(), Some(TerminationCause::HostClosed));
}
