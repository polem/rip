//! `std::thread` where the platform has threads; in a browser's wasm, which has none, each spawned closure runs at
//! once on the caller's, to its end: only those that end on their own are spawned there.

#[cfg(not(target_family = "wasm"))]
pub(crate) use std::thread::{JoinHandle, scope, sleep, spawn};

#[cfg(target_family = "wasm")]
pub(crate) use inline::{JoinHandle, scope, sleep, spawn};

#[cfg(target_family = "wasm")]
mod inline {
    use std::time::Duration;

    pub(crate) struct JoinHandle<T>(T);

    impl<T> JoinHandle<T> {
        pub(crate) fn join(self) -> std::thread::Result<T> {
            Ok(self.0)
        }

        pub(crate) fn is_finished(&self) -> bool {
            true
        }
    }

    pub(crate) fn spawn<T>(f: impl FnOnce() -> T) -> JoinHandle<T> {
        JoinHandle(f())
    }

    pub(crate) struct Scope;

    impl Scope {
        pub(crate) fn spawn<T>(&self, f: impl FnOnce() -> T) -> JoinHandle<T> {
            spawn(f)
        }
    }

    pub(crate) fn scope<T>(f: impl FnOnce(&Scope) -> T) -> T {
        f(&Scope)
    }

    /// Nothing else runs meanwhile to wait for.
    pub(crate) fn sleep(_: Duration) {}
}
