//! A thread with room for a test that runs many legs in one function.
//!
//! `the_notebook_loop` brings up one Postgres cluster and then awaits some
//! sixty legs, one after the other, in a single `async fn`. In a debug build
//! the compiler gives every one of those legs' futures its own slot in that
//! function's stack frame (it reuses slots only when optimising), so the
//! frame grows with every leg added. On the 2 MiB a test thread gets, two
//! more legs overflowed it: the test aborted with `has overflowed its stack`
//! before any leg ran, and passed again at 2.15 MiB (issue 1105's session,
//! measured with `RUST_MIN_STACK`). Boxing a leg's future does not help: the
//! future is still built in that frame before it is moved to the heap.
//!
//! So such a test runs its legs on a thread of its own, with a stack sized
//! here, rather than on the one libtest hands it.

use std::future::Future;

/// The stack of a many-leg test's thread. Eight times what the notebook loop
/// needed when this was written; the pages are only touched when used, so a
/// generous number costs nothing.
pub(crate) const BIG_STACK_BYTES: usize = 16 * 1024 * 1024;

/// Run `legs` to its end on a new thread named `name` with a stack of
/// [`BIG_STACK_BYTES`], on a multi-thread runtime with two workers (what
/// `#[tokio::test(flavor = "multi_thread", worker_threads = 2)]` builds).
///
/// A panic in a leg is raised again on the calling thread, so the test fails
/// with the leg's own message. `legs` is a function, not a future, so that
/// the future is built on the big stack and never on the caller's.
pub(crate) fn block_on_big_stack<F>(name: &str, legs: impl FnOnce() -> F + Send + 'static)
where
    F: Future<Output = ()>,
{
    let thread = std::thread::Builder::new().name(name.into()).stack_size(BIG_STACK_BYTES).spawn(move || {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a tokio runtime for the test")
            .block_on(legs());
    });
    if let Err(panic) = thread.expect("spawn the test's thread").join() {
        std::panic::resume_unwind(panic);
    }
}
