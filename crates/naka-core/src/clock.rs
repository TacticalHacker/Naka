//! Where Naka gets the time from, as something you can swap out.
//!
//! The gateway needs the time to know when a held call has waited too long.
//! If it read the system clock itself, a test of "refuse after 10 minutes"
//! would have to wait 10 minutes. So it asks a [`Clock`] it was given
//! instead: the real program passes [`SystemClock`], and a test passes a
//! clock it can move forward by hand.

use crate::message_log::now_ms;

/// Anything that can tell the time.
///
/// A trait is Rust's version of a Java interface: a list of methods a type
/// promises to have. Any struct can sign up with `impl Clock for MyStruct`.
/// Code that takes "some Clock" doesn't care which struct it gets, which is
/// exactly what makes it easy to hand it a fake one in a test.
pub trait Clock {
    /// Milliseconds since 1970, like JavaScript's `Date.now()`.
    fn now_ms(&self) -> u64;
}

/// The computer's own clock. The struct has no fields: it exists only so
/// there is something to hang the `impl Clock` on.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        now_ms()
    }
}
