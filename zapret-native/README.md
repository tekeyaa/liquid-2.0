# Luminary Zapret · 0.9.0 native Rust

Standalone Windows x64 application, not a wrapper around the former Go window.
The supplied logo is used in the UI and executable resources. Original dark
graphite/champagne glass material: Windows 11 Acrylic when the compositor supports
it, locally tinted surfaces when it does not, no color gradients. Motion is
optional. Settings appear in a modal overlay.

The native core binds HTTP and SOCKS5 (TCP CONNECT and UDP ASSOCIATE) on
127.0.0.1:17890 and serves HTTP forwarding. Start/stop is explicit.
Existing port users are not terminated. Real relay counters and diagnostics are
separate from engine status; HTTP forwarding body bytes are not included in the
tunnel graph. Direct HTTPS diagnostics use certificate validation. Windows proxy
settings are changed only on explicit request and restored on normal stop/exit.

Keep the existing optional components in the folder beside Luminary-Zapret.exe:
Voice-Session.ps1, Desktop.ps1, tun.json, engine/sing-box.exe, engine/LICENSE.
The supplied existing TUN helper needs administrator consent. Its process state
is reported separately from actual active TUN routes. The existing Go executable
is not started. No network configuration is changed automatically.

This port implements standard transport, not the experimental Discord-specific
packet prefixes/retries from the Go archive; no claim that network restrictions
are bypassed. The old 0.8.1 remains untouched. Tray restoration and abrupt-crash
registry recovery require further integration testing; close stops the service.
Do not use a system proxy already configured by another application.

Build: cargo fmt --all; cargo check; cargo clippy; cargo test; cargo build --release.
