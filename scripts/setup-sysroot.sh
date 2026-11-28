#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SYSROOT_DIR="$REPO_ROOT/.android-sysroot/lib64"
mkdir -p "$SYSROOT_DIR"

NEEDED_LIBS=(libc.so libm.so libdl.so liblog.so)
REQUIRED_ALL=("${NEEDED_LIBS[@]}" unwind_stub.o)

all_present=true
for f in "${REQUIRED_ALL[@]}"; do
  if [ ! -s "$SYSROOT_DIR/$f" ]; then
    all_present=false
    break
  fi
done

if [ "$all_present" = true ]; then
  echo "Sysroot already complete in $SYSROOT_DIR:"
  ls -lh "$SYSROOT_DIR"
  exit 0
fi

STAGE_DIR="$SYSROOT_DIR/.staging-$$"
rm -rf "$STAGE_DIR"
mkdir -p "$STAGE_DIR"
trap 'rm -rf "$STAGE_DIR"' EXIT

# Prefer Android NDK Bionic stubs when installed
NDK_LIB=""
for candidate_root in \
  "${ANDROID_NDK_HOME:-}" \
  "${ANDROID_NDK_ROOT:-}" \
  "${ANDROID_HOME:-}/ndk" \
  "${ANDROID_SDK_ROOT:-}/ndk" \
  "$HOME/Library/Android/sdk/ndk"
do
  if [ -n "$candidate_root" ] && [ -d "$candidate_root" ]; then
    found="$(find "$candidate_root" -type d -path "*/sysroot/usr/lib/aarch64-linux-android/*" 2>/dev/null | sort -V | tail -n 1 || true)"
    if [ -n "$found" ] && [ -f "$found/libc.so" ]; then
      NDK_LIB="$found"
      break
    fi
  fi
done

if [ -n "$NDK_LIB" ]; then
  echo "Copying Bionic stubs from NDK ($NDK_LIB)..."
  for lib in "${NEEDED_LIBS[@]}"; do
    if [ ! -s "$NDK_LIB/$lib" ]; then
      echo "Error: expected $NDK_LIB/$lib in Android NDK sysroot" >&2
      exit 1
    fi
    cp "$NDK_LIB/$lib" "$STAGE_DIR/$lib"
  done
else
  ADB_BIN="${ADB_BIN:-$(command -v adb || true)}"
  if [ -z "$ADB_BIN" ]; then
    for cand in \
      "${ANDROID_HOME:-}/platform-tools/adb" \
      "${ANDROID_SDK_ROOT:-}/platform-tools/adb" \
      "/opt/homebrew/share/android-commandlinetools/platform-tools/adb" \
      "$HOME/Library/Android/sdk/platform-tools/adb"
    do
      if [ -n "$cand" ] && [ -x "$cand" ]; then
        ADB_BIN="$cand"
        break
      fi
    done
  fi

  if [ -z "$ADB_BIN" ] || [ ! -x "$ADB_BIN" ]; then
    echo "Error: neither an Android NDK nor adb was found to obtain arm64 Bionic link libraries." >&2
    echo "Install Android platform-tools / NDK (e.g. set ANDROID_NDK_HOME or install android-commandlinetools) and retry." >&2
    exit 1
  fi

  ADB_ARGS=()
  if [ -n "${ANDROID_SERIAL:-}" ]; then
    ADB_ARGS=(-s "$ANDROID_SERIAL")
  fi

  if ! "$ADB_BIN" "${ADB_ARGS[@]}" get-state >/dev/null 2>&1; then
    echo "Error: no single ready Android device reachable via adb (and no ANDROID_NDK_HOME found)." >&2
    echo "Connect an arm64-v8a Android device via adb (or set ANDROID_SERIAL / ANDROID_NDK_HOME) and re-run ./scripts/setup-sysroot.sh." >&2
    "$ADB_BIN" devices -l >&2 || true
    exit 1
  fi

  ABI="$("$ADB_BIN" "${ADB_ARGS[@]}" shell getprop ro.product.cpu.abi | tr -d '\r\n')"
  if [[ "$ABI" != arm64-v8a* ]]; then
    echo "Error: connected adb device ABI is '$ABI'; expected 'arm64-v8a'." >&2
    exit 1
  fi

  echo "Pulling arm64-v8a Bionic shared libraries via adb (ABI=$ABI)..."
  for lib in "${NEEDED_LIBS[@]}"; do
    "$ADB_BIN" "${ADB_ARGS[@]}" pull "/system/lib64/$lib" "$STAGE_DIR/$lib"
    if [ ! -s "$STAGE_DIR/$lib" ]; then
      echo "Error: failed pulling /system/lib64/$lib from device" >&2
      exit 1
    fi
  done
fi

CLANG_BIN="${CLANG:-$(command -v clang || true)}"
if [ -z "$CLANG_BIN" ]; then
  echo "Error: clang not found in PATH (needed to compile scripts/unwind_stub.c)." >&2
  echo "Install Xcode Command Line Tools: xcode-select --install" >&2
  exit 1
fi

echo "Compiling scripts/unwind_stub.c -> unwind_stub.o (aarch64-linux-android)..."
"$CLANG_BIN" --target=aarch64-linux-android -ffreestanding -c "$REPO_ROOT/scripts/unwind_stub.c" -o "$STAGE_DIR/unwind_stub.o"

for f in "${REQUIRED_ALL[@]}"; do
  if [ ! -s "$STAGE_DIR/$f" ]; then
    echo "Error: staged sysroot file missing or empty: $STAGE_DIR/$f" >&2
    exit 1
  fi
done

for f in "${REQUIRED_ALL[@]}"; do
  mv -f "$STAGE_DIR/$f" "$SYSROOT_DIR/$f"
done

echo "Sysroot ready in $SYSROOT_DIR:"
ls -lh "$SYSROOT_DIR"
