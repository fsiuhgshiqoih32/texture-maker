//! Texture Maker: seamless textures for games, computed from short material files.

pub mod blueprint;
pub mod core;
pub mod fit;
pub mod glb;
pub mod graph;
pub mod guide;
pub mod hand;
pub mod lang;
pub mod live;
pub mod materials;
pub mod model;
pub mod photo;
pub mod preview;
pub mod real;
pub mod rng;
pub mod run;
pub mod scene;
pub mod server;
pub mod set;
pub mod stamps;
pub mod tiles;
pub mod update;
pub mod whole;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Let games and other programs go first.
pub fn be_polite() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> isize;
            fn SetPriorityClass(process: isize, class: u32) -> i32;
        }
        unsafe { SetPriorityClass(GetCurrentProcess(), 0x4000) };
    }
}

/// For the window: it stays quick itself, but the threads that calculate let other programs go first.
pub fn polite_threads() {
    let _ = rayon::ThreadPoolBuilder::new().start_handler(|_| {
        #[cfg(windows)]
        {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetCurrentThread() -> isize;
                fn SetThreadPriority(thread: isize, priority: i32) -> i32;
            }
            unsafe { SetThreadPriority(GetCurrentThread(), -1) };
        }
    }).build_global();
}
