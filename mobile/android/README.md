# Luminary Android Alpha 1

Experimental native Rust mobile browser (Servo 0.8.0, egui, winit and Android GameActivity). There is no custom Java or Kotlin application code and no Android WebView; AndroidX supplies platform lifecycle and keyboard glue. The mobile crate shares desktop address parsing, search preferences and keyboard mapping but uses its own lifecycle, touch routing and compact chrome. It is intentionally isolated from the desktop package.

Target: Android 10/API 29 and newer, ARM64 phones; x86_64 is built for emulator validation. First alpha offers basic HTTP(S) browsing, address/search, back/forward, reload, independent tabs, touch, and a centered tab switcher. TLS validation is left enabled. Site permissions default to deny. Browser storage uses the Android app's private directory.

## Verification and release

GitHub Actions `Luminary Android` builds both target architectures against the pinned upstream Servo Android NDK toolchain, packages and verifies APK signatures, and runs an emulator startup, HTTPS navigation, back/forward, tab creation and resume smoke test. The test captures real screenshots. A test prerelease is created only after both matrix jobs pass. Debug signing keys are ephemeral: this is not a stable update channel, and subsequent builds may need uninstall/reinstall (which deletes app data). No production signing key is committed or generated for users.

Known scope limits: Servo 0.8.0 has no working stop-loading API; the upstream Android implementation's stop method is a TODO. This alpha deliberately uses no fake stop button. Form dialogs and advanced controls, downloads, history/bookmarks/settings UI, tab persistence across process death, stable signing, accessibility and full site compatibility are not complete. Android Servo does not provide content-process sandboxing; this is a developer/early-test build, not a recommended everyday browser for sensitive sessions. Hardware ARM64 and keyboard/gesture behavior need physical-device verification before stable release.

The CI gate is not proof of broad compatibility or validation on physical ARM64 hardware. If any build or emulator test fails, no release is published.
