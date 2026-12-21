# Luminary Zapret — Android diagnostic

Rust NativeActivity with the same bounded adaptive HTTPS diagnostic as the desktop CLI.
Android 8+ (API 26), ARM64, no VPN/root, INTERNET permission only. The diagnostic
runs only on demand, compares status and time-to-response headers, and does not
change any system network settings. It is not a browser, a video playback test,
or a system-wide proxy. On Android TLS uses bundled WebPKI trust roots.

Install the signed debug APK from the **Luminary Zapret Android APK** GitHub Actions
artifact. Extract the ZIP, open the APK, allow installation from the chosen file
manager if prompted, then start the app. Tap the network check on Wi-Fi and on
mobile data separately. Capture the results, including the HTTP codes and times.
Do not enable other VPNs/proxies during the baseline measurement.

The APK is built with cargo-apk; from this directory run `cargo apk build`
with Android SDK/build-tools 35, NDK 27.2 and Rust target aarch64-linux-android.


0.2.0 adds separate direct IPv4/IPv6 traces using the first resolved address per family and a JPEG signature check for a public YouTube thumbnail. Stages have individual 5 s deadlines. HTTP/1.1 is local client setup. The clipboard button exports a sanitized report on demand. No disk history. The probes run concurrently and are not a throughput or playback benchmark.
