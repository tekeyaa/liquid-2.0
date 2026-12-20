# RTX Video Super Resolution — Windows prototype

Target GPU: GeForce RTX 4070. RTX VSR is optional and disabled by default.
This is a local-video playback adapter inside Luminary Player. It does not
change browser code, run another decoder, download weights, or add CUDA.
It requests NVIDIA's driver extension through the mpv Direct3D 11 video
post-processing filter. An accepted filter or 4K output does **not** prove
that the proprietary neural network was active; the driver can use conventional
scaling. Artifact reduction, speed, VRAM and visual quality are not yet measured.

## Implementation

- Select NVIDIA RTX VSR in the AI menu. A native `hwdec-current=d3d11va` stream
  is required (copy-back/software decoding is not silently uploaded).
- The requested factor is quantized down in 0.25 steps, minimum 1.5x and max 4x,
  fitted to the visible aspect-correct viewport. Capped to UHD (3840×2160
  landscape / 2160×3840 portrait), with input ≤1440p pixels. HDR is skipped in
  this iteration. Small windows or native UHD sources do not need this filter.
  For 1080p on a 4K viewport the factor is 2.0; for 720p it is 3.0.
- The worker sends a closed, typed mpv command such as
  `vf add @luminary-rtx:d3d11vpp=scale=2.00:scaling-mode=nvidia`.
  Only our filter is removed on disable; other filters are untouched.
- ArtCNN and RTX must never intentionally run together: the old effect's removal
  must be acknowledged before enabling the other effect. A timed-out or rejected
  removal blocks switching rather than assuming it succeeded. The native worker
  also attempts removal of its active effect if the window becomes minimized.
- The UI displays output size only after the video-out-params dimensions match
  the requested factor; it never claims NVIDIA AI activation from dimensions
  alone. For the RTX path, mpv's shader-pass times would not account for the
  driver's VPP operation: use output size and VO frame-drop counts instead.
  After four missing size samples or three consecutive one-second samples each
  with at least three new dropped frames, the controller requests disable.
- Native fullscreen uses the full client area (no sidebar or controls), so a
  4K 16:9 screen can actually have a full UHD video viewport. Esc exits; the
  native fallback checks only Escape when the player is the foreground app.
  Loading remains visible; playback failure or finish exits fullscreen.
- No fixed VRAM promise. Driver allocations, resolution, quality and hardware
  decoding must be measured. NVIDIA recommends Auto quality to manage GPU load.

## Real acceptance on RTX 4070

1. Install a supported recent NVIDIA driver and trusted mpv Windows distribution
   (mpv 0.39+ with D3D11 VPP support; verify the exact build's available options).
   Enable Super Resolution in NVIDIA App → System → Video (Auto quality first).
2. Open the same locally stored 1080p60 H.264 sample used for baseline, select
   RTX and fullscreen on a 4K display. Check native decoding, 3840×2160 filter
   output and NVIDIA App's real-time VSR activity. If the driver doesn't report
   Active, treat it as unverified, even if the image is 4K.
3. Switch ArtCNN → RTX → Off → RTX at the same time position. Confirm only one
   effect is present, no duplicated filters or stale callbacks, A/V sync intact.
   Test 720p -> UHD, 1440p -> UHD, resize, a smaller viewport, native 4K, HDR,
   software-only decoding, minimize/restore, Esc with focus inside the video.
4. Compare Off, ArtCNN, RTX on the same monitor, same driver/decoder/clip and
   playback interval. Use `scripts/measure-upscale.ps1 -PlayerPid PID -Mode rtx`
   after warmup and record private RAM, dedicated/shared VRAM counters, drops,
   subjective detail and GPU activity. Test with other GPU-heavy apps running.
5. Confirm no second GPU scaler when switching and no extra CPU frame copies
   in GPU profiling. Driver may cache allocations after removal; observe idle
   and after closing the file. On low headroom disable VSR or select Auto quality
   in the NVIDIA driver; don't claim actual memory savings without benchmarks.
6. If the driver or D3D11 path is unavailable, the ordinary video path should
   remain usable; user can explicitly choose ArtCNN. No unverified silent
   auto-selection of a vendor or inference backend.

SDK/Servo browser hooks still aren't connected. Twitch needs an actual trusted
video-frame path in Servo before either local-player adapter can apply to web
video. No URL/token extraction, DRM manipulation or screenshot-based upscaling.

References:
- https://mpv.io/manual/master/#video-filters (d3d11vpp)
- https://www.nvidia.com/en-us/geforce/news/nvidia-app-beta-update-rtx-vsr-hdr-controls-and-more/
- https://developer.nvidia.com/rtx-video-sdk

No local Rust/Cargo, Windows, mpv or GPU is available in the authoring
environment. The policy and IPC regression tests are included, but compilation,
GUI, actual driver activation, throughput and memory are not verified.
