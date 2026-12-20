# Luminary AI Upscale — ArtCNN prototype

This is an internal Rust module of Luminary Player, not a second SDK service or a new process.
The shader is executed by the existing mpv GPU renderer; there is no Python, PyTorch,
CUDA runtime or per-frame CPU readback added by this implementation.

## Model and provenance

- ArtCNN C4F16 from https://github.com/Artoriuz/ArtCNN, release v1.6.2,
  commit f606e1f0ba7e6f0ab55049f33dac4d854819b00b.
- Original GLSL shader embedded byte-for-byte, SHA-256
  03d0b3d31cb82c898a94a46663021a3e8f02c5a21d69c5cfdf0208de4bfd453e.
- MIT license and original shader copyright headers are preserved.
- This is a single-frame 2x luma network primarily trained for anime; the model
  does not restore temporal information or guarantee improved live-action detail.
  1080p -> 2160p is its native 2x scale. 720p -> 1440p via AI, then ordinary
  GPU scaling to fit a 4K monitor; this is not native 3x neural SR.
- References: https://mpv.io/manual/master/#options-glsl-shaders and
  https://mpv.io/manual/master/#property-vo-passes.

## Controls

- Off (default): no model extraction or AI filter; use ordinary mpv scaling.
- Auto / economy: 256 MiB estimated shader-texture budget, safe input-size
  and viewport restrictions. Normally eligible for 720p input on a larger display,
  not 1080p -> 4K.
- ArtCNN 4K: 512 MiB estimated shader-texture budget, allows 1080p -> 4K when GPU and
  viewport support it. Estimates do NOT establish actual available/used VRAM.
- NVIDIA RTX VSR: separate driver-requested D3D11 filter, not an ArtCNN VRAM estimate.
  See RTX-VSR.md.
- For ArtCNN, audio, known HDR formats, hidden/minimized windows, 4K input, source above
  1080p pixel count, or viewport with insufficient scale do not run the shader.
  A worker-side native window-state check removes the shader when minimized
  even if the UI isn't rendering. Some occluded/hidden browser tabs will need
  an explicit future visibility signal.
- A per-session temporary shader file is created only on first enable, on the
  media worker. It is not downloaded at runtime. Removed at process cleanup.
- The controller checks actual mpv `vo-passes` data 1 Hz while playing. It shows a GPU time
  only if a pass named ArtCNN is observed; no fake "AI active" badge after a property
  acknowledgement. Three consecutive samples over 65% of the frame interval or
  four missing/nonconfirming samples disable AI for that session/mode.
  These render pass timings are not end-to-end render latency, FPS or GPU memory.
- Disable errors are visible; do not claim clean fallback if the clear command
  fails. Reopening the file establishes a new decoder session.
- The renderer now prefers gpu-next and attempts mpv's safe hardware decoding;
  ordinary hwdec/VO fallback behavior is provided by mpv, and AI is not considered
  active without pass evidence. Check this choice against the pre-feature baseline.

Texture estimates use FP16 RGBA for six packed 2x feature maps, one source-size
feature map, and one 2x output map (232 bytes per input pixel). Approx. 204 MiB at
720p, 459 MiB at 1080p. Actual texture formats, lifetimes/reuse, decoder surfaces,
driver caching, GPU memory pressure and composition will vary. This is a policy
estimate, not a strict allocation cap. Driver memory may remain cached until the
decoder session closes. No new manual GPU buffers are allocated by the Rust app.

## Twitch / online playback

This release only works within the existing local-file Player path. Twitch and
other web players run in Servo's web engine, not through this mpv process. The
SDK does not yet expose decoded frames, stream visibility or a render hook.
Do not sniff tokens, extract remote media URLs, read DRM-protected frames,
capture entire tabs, or route web content through privileged IPC.

For a real browser integration: first verify basic Servo video playback (Twitch,
MSE/HLS, codecs, hardware acceleration); add a trusted, optional video-frame
render hook that accepts GPU frame surfaces and visibility state, and reuses a
single GPU device/render graph when possible. Keep captions, controls and web
content unmodified by the model. The same policy module can be reused; the
GLSL shader backend will need a compatible renderer or a port to a supported
GPU compute backend. LiveActionSR remains a future adapter. RTX VSR now has a separate local-player driver adapter; see RTX-VSR.md.

## Windows verification

Use a real Windows GPU, current trusted mpv build, and the same 1080p clip,
position, playback FPS, 4K display/video rectangle and hardware decoder for
both runs. The local clip is a baseline for shader verification, not a Twitch test.

1. With AI off, verify smooth playback, time/seek/control responsiveness.
2. Repeat with Auto and 720p; confirm named ArtCNN GPU passes and finite timing.
3. On 4K output with 1080p video, switch to 4K mode. Use a visually detailed clip.
   Compare with off mode; record render time, dropped frames, GPU power, memory.
4. Minimize and restore; AI must clear when hidden and resume according to policy.
   Reopen 4K/HDR/audio content; AI should not run. Try slow or unsupported GPU;
   verify a visible fallback/error while ordinary playback stays responsive.
5. On the same configuration, after a warmup, sample process memory:
   ```powershell
   .\scripts\measure-upscale.ps1 -PlayerPid 1234 -Mode off -Seconds 30
   .\scripts\measure-upscale.ps1 -PlayerPid 1234 -Mode 4k -Seconds 30
   ```
   Replace the PID with the actual player process; adjust path for workspace root.
   Compare medians and peaks of private bytes, summed working sets (may double-count
   shared pages), dedicated and shared GPU process-memory counters for player +
   descendants. Blank GPU data means unavailable. Also record video drop counter,
   total FPS and screenshot crops; don't infer VRAM from model weights or GPU timings.
6. Run cargo fmt -p luminary-player --check, cargo clippy -p luminary-player
   --all-targets, cargo test -p luminary-player --all-targets, cargo build -p
   luminary-player --release.

Current environment has no Rust/Cargo, Windows, mpv or GPU. Source, pinned shader
hash and policy wiring were checked; no compile, runtime, performance, actual
image quality or Twitch claim is verified.
