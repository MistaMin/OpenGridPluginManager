//! OpenGrid Plugin Manager's window and its logic. The binary (`main.rs`) starts it; the tests
//! drive it through the same events a user produces.

pub mod app;
pub mod demo;
pub mod handoff;
pub mod install;
pub mod model;
pub mod tasks;
#[cfg(any(target_os = "linux", feature = "x11"))]
pub mod x11;
