// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What `run` does with the files it keeps, before anything plays: whose store it is, an older file brought forward, the core opened.

use super::*;

/// The line the program prints when the patch file could not be read, which goes to stderr.
pub(super) const UNREADABLE: &str = "the patch file could not be read";

/// The core, opened on the patch file: a new patch names its outputs from the device and its
/// inputs from the input device, and gets the default send.
pub(super) fn open_core(
    run: &Run,
    (device, input_device): (Option<&str>, Option<&str>),
    store: Store,
    (sound, input): (&Result<DeviceSink, String>, &Result<InputProbe, String>),
    clock: Clock,
) -> Result<Shared, String> {
    // With no sound device a new patch has no outputs, and the engine runs headless (the page and
    // control work, nothing is played): the first device opened later gives it its outputs
    // (`Core::set_outputs`). A patch file that exists is read as it is.
    let outputs = match sound {
        Ok(sink) => (1..=sink.channels()).map(|n| format!("Out {n}")).collect(),
        Err(_) => Vec::new(),
    };
    let (now_ms, unix_ms) = clock.now();
    let new = NewPatch {
        card: None,
        // Two engines installed with no options are told apart by their computers' names.
        name: run.name.clone().unwrap_or_else(send_name),
        device: device.map(str::to_string),
        outputs,
        input_device: input_device.map(str::to_string),
        inputs: input
            .as_ref()
            .map_or(Vec::new(), |i| input_names(i.channels)),
        send_name: default_send_name(run.name.as_deref(), &send_name(), run.port),
    };
    Ok(Arc::new(Mutex::new(Core::open_with(
        store.with_profile(run.profile.profile()),
        journal::sink(),
        new,
        run.send_rules(),
        sound.is_ok(),
        now_ms,
        unix_ms,
    ))))
}

/// The history log: the patch path with the extension log.
pub(super) fn log_path(patch: &Path) -> PathBuf {
    patch.with_extension("log")
}

/// The lock of the store at `patch`, taken before anything of it is read or written. Err when
/// another engine holds it: this copy stops. None when it cannot be taken for another reason
/// (no lock file in a mode that writes none, a folder that cannot be written): the engine
/// tries again as it starts, and says why. In the mode that writes, the store's folder is made
/// first, as the first save would make it: the lock file lives there.
pub(super) fn hold_store(
    patch: &Path,
    mode: Mode,
) -> Result<Option<Arc<anyway_route::core::store::StoreLock>>, String> {
    use anyway_route::core::store::LockError;
    if mode == Mode::Normal {
        if let Some(dir) = patch.parent().filter(|d| !d.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(dir);
        }
    }
    match anyway_route::engine::claim_store(patch, mode) {
        Ok(held) => Ok(Some(Arc::new(held))),
        Err(e @ LockError::Held(_)) => Err(e.to_string()),
        Err(_) => Ok(None),
    }
}

/// Copies the patch file from `old` (where it was kept under the name Cielo) to `new` when only
/// `old` has one, and says so in a line for the start report; None when there was nothing to do.
pub(super) fn bring_legacy_patch_forward(
    new: &std::path::Path,
    old: Option<&std::path::Path>,
) -> Option<Line> {
    let old = old?;
    match adopt_legacy_patch(new, old) {
        Ok(true) => Some(entry!(
            Info, File,
            "patch file: copied from {} (where it was kept when this program was called Cielo); the old file is left in place",
            line::path(old)
        )),
        Ok(false) => None,
        Err(e) => Some(entry!(
            Error, File,
            "patch file: could not copy {} (where it was kept when this program was called Cielo): {}; starting without it",
            line::path(old), line::other(e)
        )),
    }
}

/// The old patch file brought forward (`bring_legacy_patch_forward`) only when this copy holds
/// the store's lock (`held`). Without it nothing is written to the store: the lock that could
/// not be taken for another reason than "held" proves nothing about another engine. Then, when
/// only `old` has a patch file, the line says it was left where it is.
pub(super) fn legacy_patch_note(held: bool, new: &Path, old: Option<&Path>) -> Option<Line> {
    if held {
        return bring_legacy_patch_forward(new, old);
    }
    let old = old?;
    (old.is_file() && new.symlink_metadata().is_err()).then(|| {
        entry!(
            Warn, File,
            "patch file: not copied from {} (where it was kept when this program was called Cielo): the store at {} could not be locked, so nothing is written to it yet; starting without it",
            line::path(old),
            line::path(new)
        )
    })
}

/// On a Mac with both the package's (or install.sh's) launchd agent and Homebrew's service
/// set to run for the user whose home is `home`: the line that says so. Each has a label of
/// its own, so neither replaces the other; the second engine stops at once (one engine to a
/// patch file) and launchd starts it again every few seconds, for good.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn two_services_line(home: &Path) -> Option<Line> {
    let agents = home.join("Library/LaunchAgents");
    let (ours, brews) = (
        agents.join("audio.anyway.route.plist"),
        agents.join("homebrew.mxcl.anyway-route.plist"),
    );
    (ours.exists() && brews.exists()).then(|| {
        entry!(
            Warn, Engine,
            "service: both the Anyway Route agent ({}) and Homebrew's service ({}) are set to run at login; two engines cannot share one patch file, so the second stops and is started again every few seconds. Keep one: brew services stop anyway-route, or launchctl bootout gui/$(id -u)/audio.anyway.route and remove its file",
            line::path(&ours),
            line::path(&brews)
        )
    })
}
