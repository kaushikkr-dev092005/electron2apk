# `electron2apk` Architecture & Contributor Guide (`v0.4.0`)

## Scope & Philosophy

`electron2apk` is a **Wine-style compatibility runtime for desktop Electron applications on Android** (`arm64-v8a`), paired with a zero-Gradle APK compiler. Rather than emulating Linux/X11 or bundling ~180 MB of Chromium and ~80 MB of Node.js/V8 inside every APK, `electron2apk` runs the application's UI in the device's Zygote-shared **Android System WebView** and runs the Electron main process inside an embedded Rust native library (**`libelectron2apk_rt.so`**) powered by the `JsMainEngine` trait and Android JNI/POSIX adapters.

It targets **compatible desktop Electron apps** whose dependencies run in ES2023/CJS or map to an Android native adapter — not universal V8 C++ ABI binary emulation.

## System Architecture

```mermaid
flowchart LR
    subgraph Input["1. Package Ingestion (asar-core)"]
        A[".asar / .dmg / .zip / .app / dir"] --> B["ASAR & Bundle Extractor"]
        B --> C["4-Metric Analyzer & Feature Map"]
    end

    subgraph Compiler["2. Zero-Gradle APK Pipeline (electron2apk-cli)"]
        C --> D["Generated AndroidManifest + Java Shell"]
        D --> E["aapt2 -> javac -> d8"]
        F["libelectron2apk_rt.so (--specialize)"] --> G["ZIP Assembly + zipalign -P 16 + apksigner"]
        E --> G
    end

    subgraph Runtime["3. On-Device Execution (Android 15 arm64-v8a)"]
        G --> H["System WebView + Strict CSP"]
        H <-->|"Origin-locked WebMessageChannel"| I["MainActivity Java Shell"]
        I <-->|"JNI"| J["libelectron2apk_rt.so (JsMainEngine / Boa ESM)"]
        J -->|"Bionic forkpty"| K["/dev/ptmx Kernel PTY"]
        J -->|"JNI NativeAdapters"| L["SQLite + AndroidKeyStore (KeyInfo) + SAF Picker"]
        J -->|"Rust std::fs + flate2"| M["Sandboxed Storage + zlib"]
    end
```

## Security & Isolation Model

- **Zero `@JavascriptInterface`:** `MainActivity` registers no Java objects on `WebView`. Untrusted subframes, `data:` URLs, and third-party scripts have no direct Java bridge handles.
- **Origin-Restricted `WebMessageChannel`:** On page load for `https://appassets.electron2apk.local/`, `MainActivity` creates a `WebMessageChannel` and posts `channel[1]` with `targetOrigin = https://appassets.electron2apk.local` alongside a per-launch handshake secret. The isolated preload script accepts the port only when `ev.source === null`, strips the event (`stopImmediatePropagation()`), and flushes queued early IPC calls into the private closure port.
- **Response Hardening:** `shouldInterceptRequest` attaches `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `X-Frame-Options: SAMEORIGIN`, and `Content-Security-Policy` (`form-action 'none'; object-src 'none'; base-uri 'self'`) on HTML documents.
- **IPC & Storage Validation:** `android-rt` validates IPC channel names (`1..=256` bytes, no control characters), enforces `--specialize` capability policies, and confines `fs` operations to internal app storage directories (`filesDir`, `cacheDir`, `appDir`, `userData`, `documents`).

## Binary Specialization (`Cargo [features]`)

`crates/android-rt/Cargo.toml` defines compile-time Cargo features:
- `default = ["pty", "sqlite", "keytar", "zlib"]`
- `--specialize` passes `--no-default-features --features <detected>` so unused native adapters and `flate2` compression tables are stripped at link time (`4.13 MB` full $\rightarrow$ `4.00 MB` minimal / `4.10 MB` Draw.io).

## Adding a Native Adapter (Contributor Guide)

1. **Expose the Android API** in `native_adapters_java()` inside [templates.rs](file:///Users/beingthepraveen/Dev/projects/kirowin/crates/electron2apk-cli/src/templates.rs). Because the JS engine runs on the `"electron-main-rs"` pthread, JNI calls use the `JavaVM` and `GlobalRef` cached during `nativeInit`.
2. **Add the Rust wrapper & feature gate** in [adapters.rs](file:///Users/beingthepraveen/Dev/projects/kirowin/crates/android-rt/src/adapters.rs) (with a host fallback for `cargo test`) and register it on `__e2a` in [lib.rs](file:///Users/beingthepraveen/Dev/projects/kirowin/crates/android-rt/src/lib.rs).
3. **Wire the JS module shim** in [bootstrap.rs](file:///Users/beingthepraveen/Dev/projects/kirowin/crates/android-rt/src/bootstrap.rs) and register its specifier in [module_loader.rs](file:///Users/beingthepraveen/Dev/projects/kirowin/crates/android-rt/src/module_loader.rs).
4. **Register static detection & differential conformance vectors** in [analyzer.rs](file:///Users/beingthepraveen/Dev/projects/kirowin/crates/asar-core/src/analyzer.rs) and [conformance/suite.mjs](file:///Users/beingthepraveen/Dev/projects/kirowin/conformance/suite.mjs).
