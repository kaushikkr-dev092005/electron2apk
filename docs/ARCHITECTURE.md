# `electron2apk` Architecture & Contributor Guide

## Scope & Philosophy

`electron2apk` is a **Wine-style compatibility runtime for desktop Electron applications on Android** (`arm64-v8a`), paired with a zero-Gradle APK compiler. Rather than emulating Linux/X11 or bundling ~180 MB of Chromium and ~80 MB of Node.js/V8 inside every APK, `electron2apk` runs the application's UI in the device's Zygote-shared **Android System WebView** and runs the Electron main process inside an embedded Rust native library (**`libelectron2apk_rt.so`**) powered by the `JsMainEngine` trait and Android JNI/POSIX adapters.

It intentionally targets **compatible desktop Electron apps** whose native dependencies either run in JS, map to an Android native adapter, or fail cleanly under static analysis — not universal desktop V8/C++ ABI emulation.

## System Architecture

```mermaid
flowchart LR
    subgraph Input["1. Package Ingestion (asar-core)"]
        A[".asar / .dmg / .zip / .app / dir"] --> B["ASAR & Bundle Extractor"]
        B --> C["Static Analyzer & Manifest Builder"]
    end

    subgraph Compiler["2. Zero-Gradle APK Pipeline (electron2apk-cli)"]
        C --> D["Generated AndroidManifest + Java Bridge"]
        D --> E["aapt2 -> javac -> d8"]
        F["libelectron2apk_rt.so (aarch64)"] --> G["ZIP Assembly + zipalign -P 16 + apksigner"]
        E --> G
    end

    subgraph Runtime["3. On-Device Execution (Android 15 arm64-v8a)"]
        G --> H["Android System WebView (Renderer UI)"]
        H <-->|"Isolated Preload + Native IPC"| I["MainActivity Java Shell"]
        I <-->|"JNI"| J["libelectron2apk_rt.so (JsMainEngine / Boa ESM)"]
        J -->|"Bionic forkpty"| K["/dev/ptmx Kernel PTY"]
        J -->|"JNI NativeAdapters"| L["Android SQLiteDatabase + AndroidKeyStore"]
        J -->|"Rust std::fs + flate2"| M["App-Sandboxed Storage + zlib"]
    end
```

## Crate Layout

| Crate | Purpose |
| :--- | :--- |
| [asar-core](file:///Users/beingthepraveen/Dev/projects/kirowin/crates/asar-core/src/lib.rs) | Chromium Pickle `.asar` parser/extractor/packer, macOS `.dmg` (`hdiutil`), `.zip`, and `.app` stager, plus static compatibility analyzer |
| [android-rt](file:///Users/beingthepraveen/Dev/projects/kirowin/crates/android-rt/src/lib.rs) | Cross-compiled `aarch64-linux-android` `cdylib` (`libelectron2apk_rt.so`) implementing `JsMainEngine`, TC39 `E2AModuleLoader`, real event-loop timers, `Uint8Array` `Buffer`, `flate2` `zlib`, Bionic `forkpty`, and JNI bridges |
| [electron2apk-cli](file:///Users/beingthepraveen/Dev/projects/kirowin/crates/electron2apk-cli/src/main.rs) | CLI (`doctor`, `inspect`, `pack-asar`, `build`) orchestrating `aapt2`, `javac`, `d8`, `zipalign -P 16`, `apksigner`, and `adb` |

## Adding a Native Adapter (Contributor Guide)

When a target Electron app depends on a desktop native addon (`.node`) or Node API that cannot run as pure JS on Android:

1. **Expose the Java/Android backing (if JVM API needed)** in `native_adapters_java()` inside [templates.rs](file:///Users/beingthepraveen/Dev/projects/kirowin/crates/electron2apk-cli/src/templates.rs). Because Rust's runtime runs on the dedicated `"electron-main-rs"` pthread, JNI calls must use the cached `JavaVM` and `GlobalRef` captured during `nativeInit`.
2. **Add the Rust JNI/POSIX wrapper** in [adapters.rs](file:///Users/beingthepraveen/Dev/projects/kirowin/crates/android-rt/src/adapters.rs) (including a deterministic host fallback for `cargo test`) and register the host function on `__e2a` in [lib.rs](file:///Users/beingthepraveen/Dev/projects/kirowin/crates/android-rt/src/lib.rs).
3. **Wire the JavaScript module shim** in [bootstrap.rs](file:///Users/beingthepraveen/Dev/projects/kirowin/crates/android-rt/src/bootstrap.rs) and add its specifier to `BUILTIN_SPECIFIERS` in [module_loader.rs](file:///Users/beingthepraveen/Dev/projects/kirowin/crates/android-rt/src/module_loader.rs).
4. **Register static detection** in [analyzer.rs](file:///Users/beingthepraveen/Dev/projects/kirowin/crates/asar-core/src/analyzer.rs) so `electron2apk inspect` classifies the dependency as `AdapterProvided`.
