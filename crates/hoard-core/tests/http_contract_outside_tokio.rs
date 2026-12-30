//! The bindings await `run_http_contract_case` from a foreign executor, outside any tokio
//! runtime. From Kotlin it panicked there until 2026-12-08, while every test that awaited
//! it inside `#[tokio::test]` passed.

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use hoard_core::http::testing::{MemoryHttpClient, run_http_contract_case};

/// Polls a future on the calling thread, which runs no tokio runtime.
fn block_on<F: Future>(future: F) -> F::Output {
    struct Unpark(Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::park(),
        }
    }
}

#[test]
fn a_case_runs_when_awaited_outside_tokio() {
    let client = Arc::new(MemoryHttpClient::new());
    let result = block_on(run_http_contract_case(
        "status_is_a_response".to_owned(),
        client,
        None,
    ));
    assert_eq!(result, Ok(()));
}
