//! Cielo's engine: the sessions that receive the patched streams, the sound device they play
//! on, and the thread that keeps both in step with the core.

pub use cielo_core as core;

pub mod engine;
pub mod runner;
pub mod sink;
