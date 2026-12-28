//! Shared by the two programs: `wokwi-diagram` (the wiring picture) and `wokwi-perfboard`
//! (the same circuit laid out on a 2.54 mm prototype board).

pub mod autoroute;
pub mod browser;
pub mod parts;
pub mod perf;
pub mod render;
pub mod route;
pub mod setup;
pub mod util;

/// Run a program's async main. Must be called first thing in `main`.
pub fn block_on<F: Future>(f: F) -> F::Output {
    // Edge relaunches itself as a detached process when started under a Windows compatibility
    // layer (inherited through __COMPAT_LAYER); the launcher then exits and the CDP connection
    // can never be made. Removed before the runtime starts, while this is the only thread.
    unsafe { std::env::remove_var("__COMPAT_LAYER") };
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("cannot start the async runtime")
        .block_on(f)
}
