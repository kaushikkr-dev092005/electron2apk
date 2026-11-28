#!/usr/bin/env python3
import os
import subprocess
import sys

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SYSROOT_LIB = os.path.join(REPO_ROOT, ".android-sysroot", "lib64")
UNWIND_OBJ = os.path.join(SYSROOT_LIB, "unwind_stub.o")

sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()
rust_lld = os.path.join(sysroot, "lib", "rustlib", "aarch64-apple-darwin", "bin", "rust-lld")

raw_args = []
for arg in sys.argv[1:]:
    if arg.startswith("@"):
        resp_path = arg[1:]
        with open(resp_path, "r", encoding="utf-8") as f:
            for line in f:
                tok = line.strip()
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
for i, arg in enumerate(raw_args):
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

# Remove duplicate -lc/-lm/-ldl/-llog if rustc passed them before our trailing libs
cmd = lld_args + filtered + [UNWIND_OBJ, "-lc", "-lm", "-ldl", "-llog"]
env = os.environ.copy()
sysroot_lib = os.path.join(sysroot, "lib")
prev_dyld = env.get("DYLD_LIBRARY_PATH", "")
env["DYLD_LIBRARY_PATH"] = f"{sysroot_lib}:{prev_dyld}" if prev_dyld else sysroot_lib
proc = subprocess.run(cmd, env=env)
sys.exit(proc.returncode)
