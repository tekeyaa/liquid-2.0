# Luminary Local 0.5.0 · Windows x64

Open luminary-zapret-probe.exe in a private console to start the authenticated loopback CONNECT proxy. Type edge and press Enter to open isolated InPrivate tabs. Use the displayed session credentials only in the browser's proxy dialog for the displayed loopback endpoint. Never share the console or enter credentials into a page. Close these windows then press Enter to stop. No system settings are touched. Edge profile files remain under %LOCALAPPDATA%/Luminary/Test-PORT. Other clients can use the endpoint and credentials with HTTP proxy auth. HTTPS on port 443 only, restricted to configured public service domains. Third-party dependencies and UDP voice may fail. No bypass guarantee. Use --noninteractive for the original diagnostic or --adaptive for comparison.

# Luminary Zapret — experimental strategy checkpoint

Target: native Rust, Windows x64, Servo integration via Luminary Modules SDK.
This is not a usable DPI bypass yet. The SDK Backend remains explicitly
Unavailable, and start() still returns NotImplemented. No system changes.

## Implemented

`src/strategy.rs` contains a bounded transformation of an initial, complete,
plaintext TLS ClientHello record into two consecutive handshake records.
It preserves the original handshake bytes, not TCP packet boundaries.
It never changes certificates, keys, encrypted TLS records, or device settings.
RFC 8446 section 5.1 permits handshake fragmentation subject to the record
boundary restrictions. See https://www.rfc-editor.org/rfc/rfc8446#section-5.1.

The transformation only applies to a single complete ClientHello with a
plausible record header and message length. It deliberately does not support
already-fragmented or coalesced handshakes, QUIC, encrypted records, or
arbitrary packet modification. It does not semantically validate a full
ClientHello. It is an experimental strategy, not a guarantee of efficacy
or server compatibility. The actual engine must never apply it to unknown
encrypted data and must preserve later bytes unchanged.

## Integration roadmap

1. Compile and test this strategy on Windows and Linux. Add a real TLS
   client/server test: matching handshake transcript, standard certificate
   verification, and failure on an untrusted server certificate.
2. Prove a safe Servo adapter and loopback HTTP CONNECT transport. No
   public listener, no HTTP tunnel target on arbitrary ports, bounded
   pending connections/bytes/time, cancellation and clean shutdown;
   prevent access to private destinations via the tunnel, including DNS
   rebinding; ensure only the browser uses the endpoint. If authentication
   and routing guarantees cannot be met, do not expose the listener.
3. Prove that live settings can change without losing browser state.
   If a route requires a browser restart, show the limitation explicitly.
   Test that HTTP, HTTPS, WebSocket and DNS behavior remain correct.
4. Create controlled DPI simulations and measure compatibility against
   direct connections. Add configurable strategies only after measured
   effectiveness. Use short, bounded retries before reporting failure;
   do not silently transmit requests through an unintended route.
5. Check from multiple consenting test networks in Russia, with different
   access providers and types of restrictions. Test entire legitimate site
   scenarios, not only DNS or an HTTP status. YouTube: search, playback,
   seek, adaptive quality and long sessions. Instagram: feed, media and
   navigation; private account operations only with explicit permission.
6. Keep unrelated traffic direct where policy allows. Measure total browser
   process-tree RSS/working set, CPU, first-byte time, time-to-play,
   buffering ratio, throughput and latency, with feature off/on under
   identical hardware, network and media conditions. No 4K or latency
   claim before measurement.
7. Only if the browser-local transport is demonstrably insufficient,
   evaluate privileged Windows Filtering Platform integration with
   isolation, signed components, permission and rollback. Treat IP/routing
   restrictions separately: no DPI-only guarantee. Coordinate VPN
   exclusivity and configuration with the SDK host.

## Checks

From the full SDK workspace containing this module:

    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test -p luminary-zapret
    cargo build --workspace

The six strategy unit tests cover valid splits, unfinished input, following
records, malformed record/handshake lengths, invalid split positions and
short arbitrary inputs. They have been written but NOT run: there is no
Rust/Cargo toolchain in the current environment. No Windows GUI, live TLS,
DPI efficacy or video performance has been verified.

No existing SDK API, host, or other module has been changed. This is a development checkpoint, not a public release or a system configuration change.

## Experimental diagnostic executable (feature probe)

The optional Rust transport binds only to a random IPv4 loopback port,
requires random credentials generated by the OS, limits active sessions,
restricts CONNECT to three predefined HTTPS hosts, checks resolved IP
addresses before connecting, and never modifies system proxy settings.
The listener is shut down after the diagnostic. No listener is exposed
to the browser or to the network. The SDK Backend still remains
Unavailable until there is a verified Servo adapter.

Run:
    cargo run -p luminary-zapret --features probe --bin luminary-zapret-probe

Or run the Windows executable from the branch's CI artifact.
For each site it reports the actual response status or broad error type,
elapsed time, and whether initial TLS records were reframed or forwarded
unchanged. No credentials or URL query parameters are logged. The two
requests run concurrently with the same ordinary certificate validation.

The probe measures response headers, not playback, site rendering or
throughput. HTTP 403/429 or a redirect is not proof of usable access.
The transport is IPv4-loopback only on its local side, with public IPv4
and conservative IPv6 targets supported. DNS uses the OS resolver, which
can retain a blocking resolver task until the OS completes it; the test
process is not a persistent service. It is not a replacement for a
production browser adapter and does not change Windows network settings.

    cargo test -p luminary-zapret --features probe
    cargo build --release -p luminary-zapret --features probe --bin luminary-zapret-probe

## Adaptive diagnostic

`luminary-zapret-probe --adaptive` checks four public service endpoints with
two independent HTTPS trials for each of three routes (direct, early TLS
record split, midpoint TLS record split). The diagnostic keeps a healthy
direct route and only proposes a local candidate after repeated direct
timeouts, resets, refusals or early closes, with two HTTP 2xx responses
and confirmed transformation on the candidate. A direct HTTP response,
TLS failure or ambiguous error precludes proposing a different route. A candidate
is not automatically installed or selected in the browser; redirects and
HTTP responses do not prove full service availability. Discord is tested
at its public gateway discovery API, not on voice or chat. Telegram requires
a separate MTProto/WebSocket adapter, not merely another TLS profile.

The probes run concurrently per trial; the elapsed values are diagnostic
samples, not a controlled throughput benchmark. No public remote relay,
system routing change, certificate substitution or account credentials are
involved. The desktop diagnostic includes Discord alongside the other sites.
