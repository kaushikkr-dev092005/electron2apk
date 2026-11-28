# Security Policy

## Supported Versions

| Version | Supported |
| :--- | :--- |
| `0.4.x` | Yes |
| `< 0.4.0` | No |

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Report vulnerabilities privately through GitHub Security Advisories:

- https://github.com/praveenkumarpranjal/electron2apk/security/advisories/new

We aim to acknowledge new reports within **72 hours** and provide an assessment or remediation timeline after reproducing the issue.

## Security Boundary & In-Scope Vulnerabilities

`electron2apk` executes desktop Electron application bundles on Android (`arm64-v8a`) by combining an embedded Rust + Boa main-process runtime with Android System WebView. Reports in the following areas are in scope:

1. **WebView ↔ Rust IPC Isolation (`MainActivity.java`)**:
   - Any bypass of the `WebView.createWebMessageChannel()` origin lock (`https://appassets.electron2apk.local`), per-launch handshake secret, or preload `ev.source === null` verification.
   - Any re-introduction of `@JavascriptInterface` or exposure of native bridge capabilities to untrusted origins or subframes.
2. **HTTP & CSP Response Hardening (`shouldInterceptRequest`)**:
   - Bypassing the `Content-Security-Policy` (`form-action 'none'; object-src 'none'; base-uri 'self'`) or response headers (`X-Content-Type-Options: nosniff`, `X-Frame-Options: SAMEORIGIN`, `Referrer-Policy: no-referrer`).
3. **Filesystem Sandbox & Capability Isolation (`android-rt`)**:
   - Escaping sandbox confinement (`resolve_sandbox_path`) via symlinks, path traversal, or uncanonicalized paths.
   - Invoking native capabilities (`pty`, `sqlite`, `keytar`, `zlib`) when stripped at compile time via `--specialize`.
4. **Storage Access Framework & Keystore Adapters (`NativeAdapters.java`)**:
   - Incomplete SAF document truncation (`ftruncate` / `fsync`) leaving stale trailing bytes or swallowing `EIO` write failures.
   - Weaknesses in `AndroidKeyStore` AES-GCM credential storage (`keytar`) or hardware-backing checks (`KeyInfo.getSecurityLevel()`).

## Out of Scope

- Vulnerabilities inside third-party Electron applications themselves prior to packaging, unless triggered or worsened by an `electron2apk` shim.
- Vulnerabilities confined to upstream Android OS System WebView or unpatched vendor firmware.
