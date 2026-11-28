#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SYSROOT_DIR="$REPO_ROOT/.android-sysroot/lib64"
mkdir -p "$SYSROOT_DIR"

NEEDED=(libc.so libm.so libdl.so liblog.so)

if [ ! -f "$SYSROOT_DIR/libc.so" ]; then
  if [ -n "${ANDROID_NDK_HOME:-}" ] && [ -d "$ANDROID_NDK_HOME" ]; then
    NDK_LIB="$(find "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt" -type d -path "*/aarch64-linux-android/28" | head -n 1 || true)"
    if [ -n "$NDK_LIB" ]; then
      echo "Copying Bionic stubs from NDK ($NDK_LIB)..."
      for lib in "${NEEDED[@]}"; do
        cp "$NDK_LIB/$lib" "$SYSROOT_DIR/$lib"
      done
    fi
  fi
fi

if [ ! -f "$SYSROOT_DIR/libc.so" ]; then
  ADB_BIN="${ADB_BIN:-$(command -v adb || echo /opt/homebrew/share/android-commandlinetools/platform-tools/adb)}"
  if [ ! -x "$ADB_BIN" ]; then
    echo "Error: neither ANDROID_NDK_HOME nor adb is available to populate $SYSROOT_DIR" >&2
    exit 1
  fi
  echo "Pulling arm64 Bionic shared libraries via adb..."
  for lib in "${NEEDED[@]}"; do
    "$ADB_BIN" pull "/system/lib64/$lib" "$SYSROOT_DIR/$lib"
  done
fi

if [ ! -f "$SYSROOT_DIR/unwind_stub.o" ]; then
  if command -v clang >/dev/null 2>&1; then
    echo "Compiling unwind_stub.c -> unwind_stub.o (aarch64-linux-android)..."
    clang --target=aarch64-linux-android -c "$REPO_ROOT/scripts/unwind_stub.c" -o "$SYSROOT_DIR/unwind_stub.o"
  else
    echo "Warning: clang not found; cannot build unwind_stub.o" >&2
    exit 1
  fi
fi

echo "Sysroot ready in $SYSROOT_DIR:"
ls -lh "$SYSROOT_DIR"
