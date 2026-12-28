// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The Swift bindings are made from the built library, as the app's build makes them, and say
//! the surface the app is written against. Where `swiftc` is on the path, the Swift written is
//! also type-checked against the header and module map written with it.

use std::path::PathBuf;
use std::process::Command;

/// The cdylib cargo built for this test, the newest: beside the test or in a folder above it
/// (target/<profile>/, cargo's older layout), or in one of the package's build folders
/// (target/<profile>/build/<package>/<hash>/out/, the newer layout).
fn library() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let name = format!(
        "{}anyway_route_mobile{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    );
    let mut found: Vec<PathBuf> = exe.ancestors().map(|d| d.join(&name)).collect();
    if let Some(package) = exe.ancestors().nth(3) {
        if let Ok(builds) = std::fs::read_dir(package) {
            found.extend(builds.flatten().map(|b| b.path().join("out").join(&name)));
        }
    }
    found
        .into_iter()
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .max()
        .map(|(_, p)| p)
        .unwrap_or_else(|| panic!("no {name} for {}", exe.display()))
}

#[test]
fn swift_bindings_are_made_and_say_the_agreed_surface() {
    let out =
        std::env::temp_dir().join(format!("anyway-route-mobile-swift-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    uniffi::generate_swift_bindings(uniffi::SwiftBindingsOptions {
        generate_swift_sources: true,
        generate_headers: true,
        generate_modulemap: true,
        source: library().to_string_lossy().into_owned().into(),
        out_dir: out.to_string_lossy().into_owned().into(),
        xcframework: false,
        // The module the Swift imports (`anyway_route_mobileFFI`, UniFFI's FFI module name):
        // the module map must declare the same one.
        module_name: Some("anyway_route_mobileFFI".to_string()),
        modulemap_filename: Some("module.modulemap".to_string()),
        metadata_no_deps: false,
        link_frameworks: Vec::new(),
        config: None,
    })
    .expect("the bindings are made");
    let swift = std::fs::read_to_string(out.join("anyway_route_mobile.swift")).unwrap();
    // One space for any run of them, so that the checks do not hang on the layout.
    let swift = swift.split_whitespace().collect::<Vec<_>>().join(" ");
    for item in [
        "open class MobileCore",
        "public convenience init(config: CoreConfig)",
        "func devices() -> [DeviceRow]",
        "func addAddress(host: String, port: UInt16) -> String?",
        "func canForget(device: String) -> Bool",
        "func pairReplaces(shown: ShownDevice) -> ShownDevice?",
        "public func connectLines(codeName: String, addresses: [String], shown: ShownDevice?, replaces: ShownDevice?) -> [String]",
        "func forget(shown: ShownDevice) throws",
        "func deviceNote(device: String) -> String?",
        "func question(device: String) -> DeviceQuestion?",
        "func shownDevice(device: String) -> ShownDevice?",
        "func savedDevice(device: String) -> ShownDevice?",
        "func silentDevices() -> SilentDevices",
        "func forgetSilent(picked: [SilentDevice]) -> [String]",
        "public struct SilentDevices",
        "public var cannotTell: [SilentDevice]",
        "public struct SilentDevice",
        "public var lastAnswered: UInt64?",
        "func notNow(shown: ShownDevice)",
        "public func appWords() -> AppWords",
        "func pageOpened()",
        "func pageLeft()",
        "func pageState() -> String",
        "func pagePress(word: String)",
        "public func shownLines(shown: ShownDevice) -> [String]",
        "func useThisOne(shown: ShownDevice) throws",
        "func askEngine(code: String) throws",
        "func pair(shown: ShownDevice, replaces: ShownDevice?) throws",
        "func foundNearby(host: String, port: UInt16, name: String)",
        "func trust() -> [DeviceTrust]",
        "func setName(device: String, name: String) throws",
        "func setLocation(device: String, text: String) throws",
        "func setPortName(device: String, output: Bool, index: UInt16, name: String) throws",
        "func streams() -> [StreamRow]",
        "func setListen(patch: ListenPatch) throws",
        "func listenPatch() -> ListenPatch",
        "func listenReport() -> ListenReport?",
        "func listenColumns() -> [ListenColumn]",
        // The screens: the core's view, as JSON.
        "open class RouteView",
        "public static func sample() -> RouteView",
        "func matrix() -> String",
        "func rows(folds: [String]) -> String",
        "func columns(folds: [String]) -> String",
        "func summary(rows: [String], cols: [String]) -> String",
        "func focus(device: String) -> RouteView",
        "func traceView(fromJson: String) -> String",
        "func tree(optionsJson: String) -> String",
        "func tap(mode: String, targetJson: String) -> String",
        "func crossing(mode: String, row: String, col: String) -> String?",
        "func alerts() -> String",
        "func devicePage(id: String) -> String?",
        "func locationSuggest(except: String, typed: String) -> String",
        "func locationQuestion(except: String, typed: String) -> String?",
        "func lockDefault() -> String",
        // The lock and what waits for TAKE: the core's rules, as on the page.
        "open class Lock",
        "func lock() -> Lock",
        "func state(view: RouteView) -> String",
        "func press(word: String, downAgoMs: UInt64) -> Bool",
        "func hold(downAgoMs: UInt64) -> String",
        "func edit(view: RouteView, row: String, col: String) -> String",
        "func again(view: RouteView) -> String",
        "func cancel() -> String",
        "func dropEdit(n: UInt32) -> String",
        "func opened()",
        "func beat() -> Bool",
        "func list() -> String",
        "func take()",
        "func routeView() -> RouteView",
        "func act(mode: String, targetJson: String) throws -> String",
        "func linkWord() -> String",
        "func listenNote() -> String",
        "func stop()",
        "func interrupt()",
        "func exportFiles() -> [String]",
        "func setObserver(observer: CoreObserver?)",
        "func setAudioActive(active: Bool)",
        // The app's life: the network looked at again on the foreground, and what an
        // interruption, the output going and the background do to listening (the core's rules).
        "func networkChanged()",
        "func setBackground(background: Bool)",
        "func listenStep(life: ListenLife, event: ListenEvent) -> ListenStep",
        "case interruptionEnded(shouldResume: Bool",
        "public protocol CoreObserver",
        "func coreChanged()",
        "public struct DeviceRow",
        "public var answers: Bool",
        "public var old: String?",
        "public struct FeedOption",
        "public struct FeedGroup",
        "public struct OutputPick",
        "public struct SendPick",
        "public struct DeviceDetail",
        "public struct StreamRow",
        "public struct ListenStats",
        "public struct CoreConfig",
        "public var interface: String?",
        // A default, so that CoreConfig(stateDir:) still builds.
        "interface: String? = nil",
        // Whether the app can receive multicast (its entitlement): what a stream not heard is
        // said to be.
        "public var multicast: Bool",
        "multicast: Bool = true",
        // Names as shown and the listen rules come from the core (one copy for every
        // controller), not from Swift.
        "public var displayName: String",
        "public struct ListenPatch",
        "public struct ListenSource",
        "public struct ListenColumn",
        "public enum Ear",
        "public struct ListenReport",
        "public struct ListenEarReport",
        "public enum ListenTiming",
        "case byArrival(why: String",
        "func listenSet(patch: ListenPatch, ear: Ear, source: ListenSource?) -> ListenPatch",
        "func listenToggle(patch: ListenPatch, ear: Ear, source: ListenSource) -> ListenPatch",
        "func displayName(name: String) -> String",
        "public enum DeviceKind",
        "public enum Health",
        "enum CoreError: Swift.Error",
        // UniFFI keeps an error enum's case names as Rust has them.
        "case Refused(reason: String",
        "case Unreachable",
        "case NotFound",
    ] {
        assert!(swift.contains(item), "the Swift lacks `{item}`");
    }
    // The one-stream listen is retired (Listen L and R are two patches).
    // So are the old device-list writes: the screens patch through `act`, whose rules are the
    // core's (and the device page reads through `RouteView.devicePage`).
    for gone in [
        "func listen(stream:",
        "func stats()",
        "ListenSelection",
        "func device(id:",
        "func setFeed(",
        "func setSendInput(",
    ] {
        assert!(!swift.contains(gone), "the Swift still has `{gone}`");
    }
    assert!(out.join("anyway_route_mobileFFI.h").exists());
    // The module the Swift imports is the one the module map declares (checked here too, where
    // there is no swiftc to find out).
    let modulemap = std::fs::read_to_string(out.join("module.modulemap")).unwrap();
    assert!(
        modulemap.contains("module anyway_route_mobileFFI {"),
        "{modulemap}"
    );
    assert!(swift.contains("import anyway_route_mobileFFI"));

    // Type-checked where Swift is installed (the Mac; not Linux CI).
    if Command::new("swiftc").arg("--version").output().is_ok() {
        let checked = Command::new("swiftc")
            .arg("-typecheck")
            .arg("-Xcc")
            .arg(format!(
                "-fmodule-map-file={}",
                out.join("module.modulemap").display()
            ))
            .arg("-I")
            .arg(&out)
            .arg(out.join("anyway_route_mobile.swift"))
            .output()
            .unwrap();
        assert!(
            checked.status.success(),
            "swiftc -typecheck failed:\n{}",
            String::from_utf8_lossy(&checked.stderr)
        );
    }
    let _ = std::fs::remove_dir_all(&out);
}
