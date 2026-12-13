//! Cielo's core: the patch, the patch file, the event history, the resolver and the AES70 face.
//! Nothing here depends on a particular operating system: the face serves over TCP with tokio,
//! which builds for the desktop and mobile systems alike.

pub mod control;
pub mod core;
pub mod history;
pub mod patch;
pub mod resolve;
pub mod store;
