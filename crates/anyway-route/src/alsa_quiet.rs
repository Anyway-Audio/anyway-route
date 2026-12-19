// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Keeps alsa-lib's own lines off stderr while a sound device is opened. A machine with no sound
//! card makes alsa-lib print "capture slave is not defined" and the like at every try, straight to
//! stderr (the journal), beside the one line the engine says about the device. The engine says
//! what failed itself, from the error the open returns, so these lines add nothing.
//!
//! alsa-lib's thread-local handler (`snd_lib_error_set_local`) is used, not the global one: the
//! global handler is variadic in C, and a Rust function cannot be one on stable. The local
//! handler takes the `va_list` as an argument. It is set on the calling thread, which is the one
//! that opens the device; the global handler, and every other thread, are left as they are.
//! Only on Linux; elsewhere this does nothing.

/// How many lines the handler has swallowed (for the test, and to be asked).
#[cfg(target_os = "linux")]
static SWALLOWED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(target_os = "linux")]
unsafe extern "C" fn swallow(
    _file: *const std::os::raw::c_char,
    _line: std::os::raw::c_int,
    _function: *const std::os::raw::c_char,
    _err: std::os::raw::c_int,
    _fmt: *const std::os::raw::c_char,
    _args: *mut alsa_sys::__va_list_tag,
) {
    SWALLOWED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// Silences alsa-lib's messages on this thread from now on. Cheap, and safe to call at every
/// open.
pub fn quiet_this_thread() {
    #[cfg(target_os = "linux")]
    // SAFETY: snd_lib_error_set_local only stores the function pointer for this thread; `swallow`
    // reads none of its arguments and has the signature alsa-lib's local handler has.
    unsafe {
        alsa_sys::snd_lib_error_set_local(Some(swallow));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    /// Opens a device that does not exist, as a Pi with no card does.
    fn open_missing() -> i32 {
        let mut pcm: *mut alsa_sys::snd_pcm_t = std::ptr::null_mut();
        // SAFETY: a valid out pointer and a NUL-terminated name; the handle is closed if made.
        unsafe {
            let rc = alsa_sys::snd_pcm_open(
                &mut pcm,
                c"anyway_route_no_such_device".as_ptr(),
                alsa_sys::SND_PCM_STREAM_CAPTURE,
                0,
            );
            if rc == 0 {
                alsa_sys::snd_pcm_close(pcm);
            }
            rc
        }
    }

    #[test]
    fn a_failed_open_is_taken_by_the_handler_and_not_printed() {
        // The handler is per thread: a thread of the test's own, so that no other test's
        // opens count here.
        std::thread::spawn(|| {
            let before = SWALLOWED.load(Ordering::Relaxed);
            quiet_this_thread();
            assert_ne!(open_missing(), 0, "the device should not exist");
            let taken = SWALLOWED.load(Ordering::Relaxed) - before;
            assert!(taken > 0, "alsa-lib's message went to its own handler");
        })
        .join()
        .unwrap();
    }
}
