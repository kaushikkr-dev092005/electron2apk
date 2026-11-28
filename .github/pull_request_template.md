## Summary
<!-- Describe what this PR changes and why. -->

## Verification & Security Checklist
- [ ] Zero `@JavascriptInterface` bridges added; renderer ↔ main IPC remains restricted to origin-locked `WebMessageChannel`.
- [ ] `android-rt` sandbox path confinement (`resolve_sandbox_path`) and `--specialize` capability boundaries remain intact.
- [ ] `cargo test --workspace` and `./target/release/electron2apk conformance` pass.
- [ ] Verified generated VoltPad APK passes `zipalign -c -v -P 16 4` and `apksigner verify`.
- [ ] No local machine paths, credentials, keystores, or build artifacts (`.apk`, `.so`, `.o`) committed.
