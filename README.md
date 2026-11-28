# `electron2apk`

> **Desktop apps. Mobile devices. No desktop runtime.**

**`electron2apk`** is a lightweight, Rust-powered Electron compatibility runtime and zero-Gradle Android APK compiler that brings compatible desktop Electron applications (`.asar`, macOS `.dmg`, `.zip`, `.app`, or unpacked directories) to Android without bundling Node.js, Chromium, or `proot`/VMs.

---

## Architecture

Instead of shipping ~180 MB of Chromium and ~80 MB of Node.js/V8 inside every APK:

| Desktop Electron | `electron2apk` on Android |
| :--- | :--- |
| HTML / CSS / JS Renderer | Same HTML / CSS / JS Renderer |
| Bundled Chromium (~180 MB) | **Android System WebView** (Zygote-shared, `0 MB` APK overhead) |
| Node.js + V8 (~80 MB) | **Rust + Boa ES2023 Native Runtime** (`libelectron2apk_rt.so`, **4.11 MB** stripped `aarch64`) |
| Native `.node` Addons | **Android Native Adapters** (`forkpty`, `SQLiteDatabase`, `AndroidKeyStore`) |

### Core Modules
1. **`crates/asar-core/`** — Spec-compliant Chromium Pickle `.asar` reader/extractor/packer, `.dmg` (`hdiutil` macOS) / `.zip` / `.app` stager, and **Static Compatibility Analyzer** (`.node` binary detection, compatibility score %, and capability specialization manifest).
2. **`crates/android-rt/` (`libelectron2apk_rt.so`)** — Modular [`JsMainEngine`](crates/android-rt/src/engine.rs) runtime running on a dedicated `"electron-main-rs"` thread with:
   - **Native TC39 ESM Loader (`module_loader.rs`):** Implements Boa's `ModuleLoader` with live ESM bindings, circular dependency caching, JSON modules, `import.meta.url`, and CommonJS fallback.
   - **Real Event-Loop Timers (`lib.rs`):** `setTimeout` / `setInterval` scheduled via `recv_timeout` on the runtime thread.
   - **Real Binary `Buffer` + Rust `flate2` `zlib`:** `Uint8Array`-backed `Buffer` (`utf8`, `hex`, `base64`) and native `gzip`/`gunzip`/`deflate`/`inflate`.
   - **Native Android Adapter Registry (`adapters.rs` & `pty.rs`):**
     - `node-pty` $\rightarrow$ Bionic `forkpty` (`/dev/ptmx` + `/system/bin/sh` + `TIOCSWINSZ`)
     - `better-sqlite3` / `node:sqlite` (`DatabaseSync`) $\rightarrow$ Android `SQLiteDatabase` via JNI
     - `keytar` $\rightarrow$ Hardware-backed `AndroidKeyStore` (`AES/GCM/NoPadding`) via JNI
   - **Sandboxed Core APIs:** Path-canonicalized `fs` / `fs/promises`, `path`, `os`, `crypto`, `events`, `url`, `util`, `electron` (`app`, `BrowserWindow`, `ipcMain`, `clipboard`, `shell`, `dialog`, `Menu`, `screen`, `session`, `nativeTheme`), `electron-store`, `electron-log`, `electron-updater`.
3. **`crates/electron2apk-cli/`** — Zero-Gradle APK compiler driving `aapt2`, `javac`, `d8`, `zipalign -P 16` (paired with `-z max-page-size=16384` ELF alignment), and `apksigner`.

### WebView Security Model (`MainActivity.java`)
- **Per-launch capability token:** A random 128-bit UUID token gates every `@JavascriptInterface` call; `window.__e2aNative` is captured inside the isolated preload closure and deleted from `window` before application scripts run.
- **Frozen `contextBridge` APIs:** Exposed objects are locked via `Object.freeze` and non-writable `Object.defineProperty`.
- **Origin-locked navigation:** `shouldOverrideUrlLoading` restricts the WebView strictly to `https://appassets.electron2apk.local/`, routing external `http`/`https` links to Android's system browser.
- **Filesystem sandboxing:** Rust `fs` rejects any path outside the app's private internal storage (`filesDir`, `cacheDir`, `appDir`).

---

## Quick Start

```bash
# 1. Verify toolchain (Java, Android SDK build-tools, Rust .so, ADB)
./target/release/electron2apk doctor

# 2. Analyze compatibility and stripped Chromium bloat before building
./target/release/electron2apk inspect examples/voltpad
./target/release/electron2apk inspect /Applications/OpenCode.app
./target/release/electron2apk inspect /Applications/Discord.app

# 3. Pack and compile into a signed, 16KB-aligned arm64-v8a Android APK
./target/release/electron2apk pack-asar examples/voltpad -o dist/voltpad.asar
./target/release/electron2apk build dist/voltpad.asar -o dist/voltpad.apk \
  --package dev.kirowin.voltpad --name "VoltPad" --install --run
```

---

## Measured Results (Verified Live on iQOO `I2301`, Android 15 `aarch64`)

| Target App | Desktop Size | Static Compat Estimate | Output APK | Bloat Stripped | Build Time |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **VoltPad v0.3** (ESM + `node-pty` + `node:sqlite` + `keytar` + `zlib`) | `21.7 KB` `.asar` | **100%** (`11` supported, `3` adapters, `0` unsupported) | **`4.15 MB`** (`4.11 MB` `.so`) | — | `3.96 s` |
| **Official Draw.io Desktop v32.7.4** (`.dmg`) | `378.59 MB` `.app` | **93%** (`18` supported, `8` adapters, `2` unsupported) | **`32.79 MB`** | **82.7% (`313.17 MB`)** | `11.40 s` |
| **OpenCode Desktop** (`inspect`) | `762.04 MB` `.app` | **80%** (`16` supported, `12` adapters, `4` unsupported incl. `ffi-rs`) | `240.69 MB` payload | **68.4% (`521.35 MB`)** | — |
| **Discord** (`inspect`) | `514.32 MB` `.app` | **65%** (`19` supported, `3` adapters, `12` unsupported incl. `worker_threads`, `net`/`tls`) | `3.24 MB` payload | **99.4% (`511.08 MB`)** | — |

---

## Current Limitations
- `.dmg` extraction uses `hdiutil` and therefore requires macOS (Linux/Windows users can pass `.asar`, `.zip`, or unpacked directories).
- Apps requiring desktop-only `.node` native binaries without an adapter (e.g., `ffi-rs`, `sharp`, `serialport`, `usb`) or full Node TCP/TLS servers (`net`, `tls`, `http.createServer`) are flagged as `UNSUPPORTED` by `electron2apk inspect`.
- APK assembly still requires Android SDK `build-tools`, `android.jar`, and JDK (`javac`/`keytool`), even though Gradle is omitted.
