# Windowless Servo experiment

`coy-engine-spike` tests whether Servo 0.9.0 can paint a local page into Coy's frame channel and accept input from the other end. It is a separate Rust workspace, not a shipped browser, a sandbox, or a test of the desktop UI. Synthetic composition does not exercise a system IME.

The first build takes 4 to 5 GiB of disk and 10 to 20 minutes on a hosted runner of four cores. It includes WebRender; SpiderMonkey comes as a prebuilt archive. If that archive is unavailable, the build can fall back to source and needs far more.

## Results

Measured on 23 December 2026, on GitHub's runners without a graphics card.

|                               | Linux (llvmpipe)     | Windows (ANGLE on Direct3D 11, WARP) |
| ----------------------------- | -------------------- | ------------------------------------ |
| First build                   | 8 to 11 min, 3.7 GiB | 17 min, 5.0 GiB                      |
| Program                       | 148 MB               | 112 MB, and 7 MB of ANGLE            |
| First correct frame           | 1.1 s                | 0.8 s                                |
| Animation at 1280×900         | 123 frames/s         | 66 frames/s                          |
| Animation at 2560×1800        | 60 frames/s          | 68 frames/s                          |
| Processor time in 5 s of rest | 6 ms                 | under 16 ms, the clock's step        |
| Memory at most                | 427 MB               | 222 MB                               |

Every step passed on both: Hangul is drawn, and composed syllables arrive in a field and in a text area; keys, clicks and the wheel work; cookies and `localStorage` outlive a restart. What a page stored just before the engine was killed is lost.

On Windows the system's OpenGL gave no context without a graphics driver. The program therefore draws through ANGLE there, which uses Direct3D 11 and needs no graphics card. ANGLE's `libEGL.dll` and `libGLESv2.dll` have to lie beside the program.

## CI

The `servo-spike` workflow builds a locked release binary with Rust 1.99.1 on Linux and Windows. CI stages the binary and adjacent libraries, unsets `DISPLAY` and `WAYLAND_DISPLAY`, and runs:

```text
coy-engine-spike --self-test <evidence-folder>
```

The software context still needs a working GL implementation. Install a font with Hangul coverage such as Noto Sans CJK KR or Malgun Gothic. The test records GL strings and the presence of the two display variables, not their values.

The parent serves the embedded fixture on a fresh IPv4 loopback port. It starts the same executable in private `--guest` mode, sends input through `FrameReader`, and copies the newest available BGRA frame. Only the guest main thread owns Servo. A one-slot wake channel coalesces notifications. A `Ping` requests a timing sample and resets the counters; `u64::MAX` requests shutdown. These conventions are local to the experiment. Guest telemetry uses a pipe, not the pixel buffer.

## Evidence

`first.png` is the first correct frame, or the last available frame if the corner check times out. `result.json` contains a `steps` array, updated after each step. Each entry gives `name`, `needed`, `ok`, elapsed `ms` and `detail`. The program exits 1 for a failed required step or an evidence I/O error. The whole probe has eight minutes. The parent allows ten seconds for each clean shutdown before killing its child.

- Required: startup, opaque corners in the right places, distinct Hangul cells and dark Latin text, click and keyboard input, wheel movement in the DOM and pixels, and the profile sequence. The profile check requires setting the fixture data and completing the restarts, not a particular persistence policy. The third guest is killed deliberately. The temporary profile is outside the evidence folder and removed at the end.
- Observations: Hangul composition in both controls, throughput, idle activity, resize and scale, and peak guest resident bytes. A missing measurement is not a zero rate. The animation runs for ten seconds at each size. Mean FPS counts reader arrivals; p5 uses the nearest rank of reciprocal interarrival times. Spin, paint, readback, swizzle into the mapping and reader copy are means per operation in milliseconds. Idle CPU is a process-time delta over the five-second sample, not wall time or a percentage. Memory is the largest reported guest high-water mark, not the sum across processes.
