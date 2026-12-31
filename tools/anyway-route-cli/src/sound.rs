// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The sound outputs, inputs and cards `run` opens, and which it goes on with from the patch.

use super::*;

/// Opens the sound device, to learn its outputs. The sink is handed on to the runner's first
/// open, so the device is not opened twice.
pub(super) fn probe(device: Option<&str>) -> (Result<DeviceSink, String>, Option<Line>) {
    match DeviceSink::open(device) {
        Ok(sink) => {
            let said = entry!(
                Info,
                Sound,
                "device: {}",
                line::sound_card(sink.description())
            );
            (Ok(sink), Some(said))
        }
        Err(e) => (Err(e), None),
    }
}

/// The runner's way of opening the sound device: the probed one first, then fresh opens.
pub(super) fn opener(first: Option<DeviceSink>, device: Option<String>) -> SinkOpener {
    let mut first = first;
    Box::new(move || match first.take() {
        Some(sink) => Ok(Box::new(sink) as Box<dyn Sink>),
        None => DeviceSink::open(device.as_deref()).map(|s| Box::new(s) as Box<dyn Sink>),
    })
}

/// Reads the input device's inputs without opening it (`Input::probe`): its input stays off
/// until a send takes it, when the sends' opener opens it.
pub(super) fn probe_input(device: Option<&str>) -> Result<InputProbe, String> {
    DeviceSource::probe(device)
}

/// The sends' way of opening the input device: a fresh open each time a send needs it. `in_step`:
/// sent at the delay of every other input (`--inputs-in-step`).
pub(super) fn source_opener(device: Option<String>, in_step: bool) -> SourceOpener {
    Box::new(move || {
        let open = match in_step {
            true => DeviceSource::open_in_step,
            false => DeviceSource::open,
        };
        open(device.as_deref()).map(|s| Box::new(s) as Box<dyn SoundSource>)
    })
}

/// The device the patch file names, if it can be read and names one.
pub(super) fn stored_device(patch: &Path) -> Option<String> {
    match Store::at(patch.to_path_buf()).load() {
        Loaded::Patch(p) | Loaded::Recovered(p, _) => p.device,
        Loaded::Absent | Loaded::Unreadable(_) => None,
    }
}

/// The input device the patch file names, if it can be read and names one.
pub(super) fn stored_input_device(patch: &Path) -> Option<String> {
    match Store::at(patch.to_path_buf()).load() {
        Loaded::Patch(p) | Loaded::Recovered(p, _) => p.input_device,
        Loaded::Absent | Loaded::Unreadable(_) => None,
    }
}

/// The sound card the patch file names: a virtual card's kind, or None (the hardware device).
pub(super) fn stored_card(patch: &Path) -> Option<CardKind> {
    match Store::at(patch.to_path_buf()).load() {
        Loaded::Patch(p) | Loaded::Recovered(p, _) => p.card.map(|c| c.kind),
        Loaded::Absent | Loaded::Unreadable(_) => None,
    }
}

/// A card given that is not the patch's is saved to it, with a history line (a pinned patch
/// keeps its own, and that is said).
pub(super) fn adopt_card(core: &Shared, given: Option<CardArg>, (now_ms, unix_ms): (u64, u64)) {
    let Some(given) = given else { return };
    let mut core = lock(core);
    if let Err(e) = core.set_card(now_ms, unix_ms, given.kind()) {
        core.say(
            unix_ms,
            0,
            entry!(
                Error,
                Sound,
                "the sound card asked for could not be saved, so the patch's is used: {}",
                line::other(e)
            ),
        );
    }
}

/// How many outputs (or inputs) the patch's virtual card has now: read at each open of it.
pub(super) fn card_count(core: &Shared, outputs: bool) -> anyway_route::card::Count {
    let core = core.clone();
    Arc::new(move || {
        let core = lock(&core);
        let p = core.patch();
        if outputs {
            p.active_outputs().len()
        } else {
            p.active_inputs().len()
        }
    })
}

/// The openers of a virtual card's outputs and inputs, with the counts the patch has at each
/// open. The system's card where this build has it; else the null card, and that is said.
pub(super) fn card_openers(core: &Shared, kind: CardKind) -> (SinkOpener, SourceOpener) {
    let (outputs, inputs) = (card_count(core, true), card_count(core, false));
    if kind == CardKind::Virtual {
        if let Some(openers) = system_card_openers(core, outputs.clone(), inputs.clone()) {
            return openers;
        }
        let mut core = lock(core);
        let unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        core.say(unix_ms, 0, SYSTEM_CARD_MISSING);
    }
    (
        anyway_route::card::null_sink_opener(outputs),
        anyway_route::card::null_source_opener(inputs),
    )
}

/// Said when the system's virtual card is asked for and this build has none.
pub(super) const SYSTEM_CARD_MISSING: &str = "the system's virtual sound card is not in this build (on Linux it needs the feature pipewire; on Windows it is not written yet): the null card runs in its place, heard by nothing";

/// The system's own virtual card, where this build has one: on Linux with the feature
/// `pipewire`, two PipeWire nodes named after the engine (see anyway_route::pipewire_card).
#[cfg(all(target_os = "linux", feature = "pipewire"))]
pub(super) fn system_card_openers(
    core: &Shared,
    outputs: anyway_route::card::Count,
    inputs: anyway_route::card::Count,
) -> Option<(SinkOpener, SourceOpener)> {
    use anyway_route::pipewire_card as pw;
    let named = core.clone();
    let name: pw::Name = Arc::new(move || pw::card_name(&lock(&named).patch().name));
    Some((
        pw::sink_opener(name.clone(), outputs),
        pw::source_opener(name, inputs),
    ))
}

/// The system's own virtual card, where this build has one: on macOS the Anyway Card (Anyway
/// Stream's Core Audio plug-in, installed with the package; see anyway_route::mac_card).
#[cfg(target_os = "macos")]
pub(super) fn system_card_openers(
    _core: &Shared,
    outputs: anyway_route::card::Count,
    inputs: anyway_route::card::Count,
) -> Option<(SinkOpener, SourceOpener)> {
    Some(anyway_route::mac_card::openers(outputs, inputs))
}

/// The system's own virtual card, where this build has one: none in this one (on Windows the
/// card is a driver of its own, not built here yet).
#[cfg(not(any(all(target_os = "linux", feature = "pipewire"), target_os = "macos")))]
pub(super) fn system_card_openers(
    _core: &Shared,
    _outputs: anyway_route::card::Count,
    _inputs: anyway_route::card::Count,
) -> Option<(SinkOpener, SourceOpener)> {
    None
}

/// This computer's own sound outputs, which streams are routed to beside the card, where this
/// build can play on them; None with the null card, which is for a machine with no sound.
/// `true` with them: the card's first two outputs were heard on the speakers until 0.1.0-beta.6,
/// so what is routed there is routed to the Speakers too, once.
#[cfg_attr(
    not(all(target_os = "linux", feature = "pipewire")),
    allow(unused_variables)
)]
pub(super) fn own_outputs(core: &Shared, card: Option<CardKind>) -> Option<Outputs> {
    if card == Some(CardKind::Null) {
        return None;
    }
    #[cfg(all(target_os = "linux", feature = "pipewire"))]
    {
        use anyway_route::{pipewire_card as pw, pipewire_outputs::PwOutputs};
        let named = core.clone();
        let name: pw::Name = Arc::new(move || pw::card_name(&lock(&named).patch().name));
        let system = PwOutputs::new(name);
        return Some(Outputs::new(Box::new(system), card.is_some()));
    }
    #[cfg(any(target_os = "macos", windows))]
    {
        let system = anyway_route::device_outputs::DeviceOutputs::new();
        return Some(Outputs::new(Box::new(system), false));
    }
    #[allow(unreachable_code)]
    None
}

/// Whether this build plays on the computer's own sound outputs beside a card.
pub(super) const OWN_OUTPUTS: bool = cfg!(any(
    all(target_os = "linux", feature = "pipewire"),
    target_os = "macos",
    windows
));

/// The device to open: the one given, else the one the patch names.
pub(super) fn device_to_open(given: Option<&str>, stored: Option<&str>) -> Option<String> {
    given.or(stored).map(str::to_string)
}

/// A device given that is not the patch's is saved to it, with a history line.
pub(super) fn adopt_device(core: &Shared, given: Option<&str>, unix_ms: u64) {
    let Some(given) = given else { return };
    let mut core = lock(core);
    if core.patch().device.as_deref() != Some(given) {
        if let Err(e) = core.set_device(unix_ms, Some(given.to_string())) {
            core.say(
                unix_ms,
                0,
                entry!(
                    Error,
                    Sound,
                    "the sound device \"{}\" is used but could not be saved: {}",
                    line::sound_card(given),
                    line::other(format!("{e:?}"))
                ),
            );
        }
    }
}

/// An input device given that is not the patch's is saved to it, with a history line.
pub(super) fn adopt_input_device(core: &Shared, given: Option<&str>, unix_ms: u64) {
    let Some(given) = given else { return };
    let mut core = lock(core);
    if core.patch().input_device.as_deref() != Some(given) {
        if let Err(e) = core.set_input_device(unix_ms, Some(given.to_string())) {
            core.say(
                unix_ms,
                0,
                entry!(
                    Error,
                    Sound,
                    "the sound input device \"{}\" is used but could not be saved: {}",
                    line::sound_card(given),
                    line::other(format!("{e:?}"))
                ),
            );
        }
    }
}
