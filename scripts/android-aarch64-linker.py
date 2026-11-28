#!/usr/bin/env python3
import os
import subprocess
import sys

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SYSROOT_LIB = os.path.join(REPO_ROOT, ".android-sysroot", "lib64")
UNWIND_OBJ = os.path.join(SYSROOT_LIB, "unwind_stub.o")
REQUIRED_SYSROOT_FILES = ["libc.so", "libm.so", "libdl.so", "liblog.so", "unwind_stub.o"]


def fail(msg):
    sys.stderr.write(f"Error (android-aarch64-linker): {msg}\n")
    sys.exit(1)


try:
    sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()
    rustc_vv = subprocess.check_output(["rustc", "-vV"], text=True)
except FileNotFoundError:
    fail("rustc not found in PATH. Install Rust via rustup (https://rustup.rs).")
except subprocess.CalledProcessError as exc:
    fail(f"failed invoking rustc: {exc}")

host_triple = "aarch64-apple-darwin"
for line in rustc_vv.splitlines():
    if line.startswith("host:"):
        host_triple = line.split(":", 1)[1].strip()
        break

android_target_dir = os.path.join(sysroot, "lib", "rustlib", "aarch64-linux-android")
if not os.path.isdir(android_target_dir):
    fail(
        "Rust target 'aarch64-linux-android' is not installed in active toolchain. "
        "Run: rustup target add aarch64-linux-android"
    )

rust_lld = os.path.join(sysroot, "lib", "rustlib", host_triple, "bin", "rust-lld")
if not os.path.isfile(rust_lld):
    fail(
        f"rust-lld not found at {rust_lld}. "
        "Reinstall or update the active Rust toolchain component (rustup component add llvm-tools or default profile)."
    )

missing = [
    f
    for f in REQUIRED_SYSROOT_FILES
    if not os.path.isfile(os.path.join(SYSROOT_LIB, f))
    or os.path.getsize(os.path.join(SYSROOT_LIB, f)) == 0
]
if missing:
    fail(
        f"Missing Android link sysroot files in {SYSROOT_LIB}: {', '.join(missing)}. "
        f"Run ./scripts/setup-sysroot.sh from '{REPO_ROOT}'."
    )

raw_args = []
for arg in sys.argv[1:]:
    if arg.startswith("@"):
        resp_path = arg[1:]
        with open(resp_path, "r", encoding="utf-8") as f:
            for line in f:
                tok = line.rstrip("\r\n")
                if tok:
                    raw_args.append(tok)
    else:
        raw_args.append(arg)

lld_args = [
    rust_lld,
    "-flavor",
    "gnu",
    "--eh-frame-hdr",
    "-z",
    "max-page-size=16384",
    "-L",
    SYSROOT_LIB,
]

skip_next = False
filtered = []
for arg in raw_args:
    if skip_next:
        skip_next = False
        continue
    if arg in ("-nodefaultlibs", "-nostdlib", "-lgcc", "-lunwind", "-Wl,-Bstatic", "-Wl,-Bdynamic"):
        if arg in ("-Wl,-Bstatic", "-Wl,-Bdynamic"):
            filtered.append(arg[4:])
        continue
    if arg.startswith("-Wl,"):
        parts = arg[4:].split(",")
        for p in parts:
            if p and p not in ("-lgcc", "-lunwind", "--as-needed", "--no-as-needed"):
                filtered.append(p)
        continue
    if arg.startswith("-target") or arg.startswith("--target="):
        if arg == "-target":
            skip_next = True
        continue
    if arg in ("-pie", "-fPIC", "-pthread"):
        continue
    filtered.append(arg)

cmd = lld_args + filtered + [UNWIND_OBJ, "-lc", "-lm", "-ldl", "-llog"]
env = os.environ.copy()
sysroot_lib = os.path.join(sysroot, "lib")
prev_dyld = env.get("DYLD_LIBRARY_PATH", "")
env["DYLD_LIBRARY_PATH"] = f"{sysroot_lib}:{prev_dyld}" if prev_dyld else sysroot_lib
proc = subprocess.run(cmd, env=env)
sys.exit(proc.returncode)
