# Reproducing Official Draw.io Desktop v32.7.4 on Android

This guide reproduces the `electron2apk v0.4.0` **Draw.io Desktop** build from the official upstream macOS arm64 release (`378.59 MB` `.app` bundle $\rightarrow$ `32.79 MB` specialized Android `.apk`).

> **Benchmark Note:** The uncompressed macOS `.app` directory (`378.59 MB`) and compressed Android `.apk` archive (`32.79 MB`) use different packaging formats. Inside the bundle, the application's extracted payload is **`65.41 MB`** (`4,068` files) — `electron2apk` omits Chromium and desktop Electron frameworks completely and uses `--specialize` to compile only the `zlib` native adapter (`4.10 MB` `libelectron2apk_rt.so`).

## Prerequisites

- macOS (for `hdiutil` `.dmg` mounting; Linux/Windows users can pass `app.asar` directly)
- Rust `1.80+` with `aarch64-linux-android` target installed (`rustup target add aarch64-linux-android`)
- JDK (`javac`, `keytool`) and Android SDK `build-tools` + `platforms/android-34/android.jar` + `adb`
- Bionic micro-sysroot populated via [setup-sysroot.sh](file:///Users/beingthepraveen/Dev/projects/kirowin/scripts/setup-sysroot.sh)

## Steps

```bash
# 1. Populate the arm64 Bionic link sysroot (once)
./scripts/setup-sysroot.sh

# 2. Build the Rust Android runtime & CLI
cargo build --release -p android-rt --target aarch64-linux-android
cargo build --release -p electron2apk-cli

# 3. Verify local Android toolchain & connected ADB device
./target/release/electron2apk doctor

# 4. Fetch official Draw.io Desktop v32.7.4 macOS arm64 DMG
curl -L -o /tmp/drawio.dmg \
  "https://github.com/jgraph/drawio-desktop/releases/download/v32.7.4/draw.io-arm64-32.7.4.dmg"

# 5. Inspect 4-metric compatibility & specialized capabilities
./target/release/electron2apk inspect /tmp/drawio.dmg

# 6. Build signed, 16KB-aligned, feature-specialized arm64-v8a APK & deploy over ADB
./target/release/electron2apk build /tmp/drawio.dmg \
  -o dist/drawio.apk \
  --package dev.kirowin.drawio \
  --name "Draw.io" \
  --specialize \
  --install --run

# 7. Verify WebMessageChannel origin binding & main-process JS bootstrap
adb logcat -d | grep -E "Electron2Apk"
```

Expected log signature on device:

```text
Electron2ApkRt: Initialized Electron main.js -> title='Draw.io' entry='drawio/src/main/webapp/index.html'
Electron2Apk: RustBridge.nativeInit -> {"ok":true,"title":"Draw.io","entryHtml":"drawio/src/main/webapp/index.html",...}
Electron2Apk: WebMessageChannel bound exclusively to origin https://appassets.electron2apk.local
```
