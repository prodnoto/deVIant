# DeVIant

**A different path to modern rendering on older hardware.**

![deVIant — Still in the Game](docs/branding/banner.png)

An experimental fork of [VIctory](https://github.com/Marvisak/VIctory), focused on mesh shader emulation, rendering accuracy, and performance on GPUs without native mesh shader support.

![Status](https://img.shields.io/badge/status-experimental-orange) ![Platform](https://img.shields.io/badge/platform-Windows%20x64-blue) ![API](https://img.shields.io/badge/graphics-Direct3D%2012-blue) ![Language](https://img.shields.io/badge/language-Rust-orange) ![License](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)

DeVIant extends the existing Xbox Series compatibility layer with a portable graphics path for hardware that falls outside the native mesh shader requirements. The primary development target is NVIDIA Pascal, starting with the GeForce GTX 1070. This is a work in progress, not a finished PC port or a general-purpose emulator.

> **Development snapshot — December 2, 2026.** The title reaches interactive 3D scenes on the GTX 1070. Recent runs verified fixes for a startup D3D12 resource-state error and one source of water artifacts. Rendering defects, variable frame times and occasional crashes still limit playability.

## Performance

### Primary test system

| Component | Configuration |
| --- | --- |
| CPU | AMD Ryzen 7 5700X |
| GPU | ASUS ROG Strix GeForce GTX 1070 OC, 8 GB (Pascal) |
| RAM | 32 GB DDR4-3600 |
| Graphics API | Direct3D 12, hardware rendering |
| Console profile | Xbox Series S |
| Scene / output | 1280 × 720 scene targets observed; 1920 × 1080 swap chain confirmed |
| Frame generation | None added by DeVIant |
| FSR 3.1 | Under investigation; not integrated |

### December 2 GTX 1070 measurements

Two 245-second indoor prologue runs used the Series S profile, a diagnostics build from `d21a588`, a warm pipeline cache and hardware rendering. Capture and the Debug Layer were disabled. The table uses consecutive Present intervals from seconds 190–240.

| Submission settings | Median | p95 | Intervals over 200 ms |
| --- | ---: | ---: | ---: |
| Defaults | 119.81 ms | 169.90 ms | 4 |
| Async submission and up to 8 parts joined | 110.97 ms | 149.88 ms | 0 |

Both runs reached the time limit with zero recorded NVIDIA driver events. Median draw counts differed (5,042 and 4,449), so these runs leave the speedup for a matched scene unmeasured. Async submission and joining remain opt-in for this configuration.

### Historical gameplay benchmarks

Local development measurements on the system above, from November 27–28, 2026. These are selected diagnostic-build runs with the default graphics path, not independent benchmarks or minimum performance guarantees.

| Date / run suffix | Scene / build state | Run duration | Median frame time | FPS equivalent |
| --- | --- | ---: | ---: | ---: |
| Nov 27 / `134300` | Indoor prologue — Phase E baseline | Not recorded | 119.05 ms | 8.40 |
| Nov 27 / `144912` | Indoor prologue — eight-source indirect batching | 245 s | 101.70 ms | 9.83 |
| Nov 27 / `153707` | Indoor prologue — Phase F reference | 245 s | 100.30 ms | 9.97 |
| Nov 27 / `153133` | House / deck / phone | 110 s | 147.05 ms | 6.80 |
| Nov 27 / `153333` | Free-roam save — earlier run | 205 s | 99.10 ms | 10.09 |
| Nov 27 / `192854` | Free-roam save — triangle-strip candidate, reached street | 205 s | 145.85 ms | 6.86 |
| Nov 27 / `194334` | Free-roam save — submission-wait reference | 155 s | 148.55 ms | 6.73 |
| Nov 28 / `060008` | Free-roam save — mirrored placed fills | 155 s | 120.15 ms | 8.32 |
| Nov 28 / `062756` | Indoor prologue — default-path check | 245 s | 120.05 ms | 8.33 |

FPS equivalent is `1000 / median frame time`, rounded to two decimals. This historical table uses the median of the final 12 reporting windows. Scene progression differed across runs, and visual acceptance remains open.

The free-roam optimization reduced the recorded late-window submission-wait median from 51.5 ms to 11.2 ms in two 155-second runs. The scene progression differed, so this is evidence of reduced waiting, not a controlled FPS uplift. Mesh expansion remains a major cost in instrumented GPU profiles.

### Performance targets

| Milestone | Frame-time target | Status |
| --- | ---: | --- |
| 10 FPS | 100 ms | Observed in earlier windows; not sustained across all scenes |
| 15 FPS | 66.7 ms | In progress |
| 20 FPS | 50 ms | Long-term gameplay target |

The goal is real rendered frames with correct geometry and lighting, not higher counters obtained by dropping required rendering work. Some passes are still unsupported in the present implementation.

## Hardware compatibility

| GPU family | Status |
| --- | --- |
| NVIDIA Pascal (GTX 10 series) | GTX 1070 tested; GTX 1080 Ti (by ghnb90909) Median of 7.8 FPS, with artifacts, crashes after 5 minutes; other models unverified |
| NVIDIA Maxwell (GTX 900 series) / Turing (GTX 16 series) | Not tested on this fork |
| AMD RDNA 1 (RX 5000 series) | Compatibility target; not tested |
| AMD Polaris / Vega | Unverified; hardware and driver limitations may apply |
| NVIDIA RTX / newer AMD GPUs with mesh shaders | Inherited native rendering path; not validated here |
| Intel GPUs | Not tested |

Native mesh shader support is **not required for the experimental fallback path**. This does not guarantee that every GPU with Direct3D 12 support can run it. Shader model support, wave operations, resource binding, memory capacity and driver capabilities still matter.

## Current development progress

- Portable mesh expansion and indirect rendering on hardware without native mesh shaders.
- Portable barycentric geometry path with triangle-strip support: a GTX 1070 hardware test matched all 64 sampled pixels against an equivalent triangle list.
- Indirect argument batching with up to eight input sources; zero recorded mesh-expansion overflow in the selected validation runs.
- More precise resource lifetime and barrier handling, including retirement of stale clamped indirect arguments.
- Reduced submission waits through guarded mirroring of eligible placed fills; experiments that produced visual regressions were rejected.
- Async Present now reads resource state after the preceding submissions on its worker. Three GTX 1070 Debug Layer startup runs with async submission had zero occurrences of the previously reproducible error 538.
- Corrected a water tile list that omitted selected tiles. Broad dark bands near the player were absent in follow-up exterior captures. Distant rectangular patches remain.
- DXIL uses native high-word integer multiply for the affected lowering. The same 19,024 of 19,125 shaders from a recorded Wave32 translation set validated before and after the change. The frame-time effect is still unmeasured.
- Ambient lighting fallback for indoor and shaded scenes, and correction of an unused depth-SRV binding.
- Close-range hair and beard rendering observed in some recent captures; other hair cases still require validation.
- Local GPU capture, replay, shader inspection and timing tools inherited from VIctory and extended for diagnosis. A programmatic PIX GPU capture on GTX 1070 also produced a readable event list with temporary storage on NVMe.

Selected runs reported no `nvlddmkm` events, but that is not proof of crash-free gameplay or complete GPU correctness.

## Known issues

- Incomplete rendering: certain mesh-pixel signatures, wave64 compute programs, and BVH/ray-tracing passes remain unsupported or skipped on the tested path.
- LOD and texture streaming delays, intermittent missing geometry and stretched triangles. A window frame can disappear briefly in one indoor scene while the grille and exterior remain visible. The cause is still open.
- Dark rectangles remain on distant water. Some exterior and startup artifacts are visible in the scene HDR buffer before final composition.
- Dark smears, displaced patches and lighting inconsistencies in some indoor scenes.
- Intermittent close-range hair defects, excessive reflections and occasional colored skin artifacts. Clean follow-up captures exist, but a reliable fix for every case has not been established.
- The in-game phone may open with a blank screen and work after reopening.
- Occasional title access violations or D3D12 device/command-list failures.
- Frame capture/replay may omit necessary GPU addresses, descriptors or barriers, so replay is not always a faithful reproduction.

## Build and run

### deVIant Launcher

The native Windows launcher configures a compatible game package, selects
Series S or Series X, and starts the runtime with hardware Direct3D 12.
It can use a `victory.exe` next to the launcher or detect local Cargo
builds, including `target/diag` and `target/release`.

```powershell
cargo build --locked --release -p victory -p deviant-launcher
.\target\release\deviant-launcher.exe
```

On Home, choose the game package, use **Auto Configure (Recommended)**,
and launch when the status reads **Ready to launch**. Series S is the
recommended starting profile. Changes are checked and saved automatically.
Storage contains shader precompilation, pipeline warming and save backup.
System shows the default adapter's capabilities. Diagnostics streams local
output and can copy a public report or a PowerShell 7 reproduction command.

See [the launcher guide](docs/deviant-launcher.md) for storage, validation,
and experimental pre-release packaging.

### Requirements

- Windows x64 (Windows 10/11), with a Direct3D 12-compatible driver.
- x86-64 CPU with AVX2, as required by the inherited runtime.
- Rust with Cargo and the MSVC toolchain. The workspace declares Rust 1.88 as its minimum; prefer the repository's pinned toolchain when present.
- Visual Studio C++ Build Tools and a Windows SDK.
- A complete, legally obtained and compatible Xbox Series title dump supplied by the user. No game executable, game assets or pre-generated game shaders are distributed as part of the source project.
- Sufficient memory and disk space for local shader caches and runtime data. The 32 GB / 8 GB setup above is a tested configuration, not a universal minimum.

### Build from source

Open PowerShell in the repository root.

```powershell
# Development / diagnostic build (the profile used for local benchmarks)
cargo build --locked --profile diag -p victory --features diagnostics

# Standard release build
cargo build --release --locked -p victory
```

Executables are placed in `target\diag\victory.exe` and `target\release\victory.exe`, respectively. The internal executable and crate names remain `victory` for compatibility with the upstream workspace.

### Start with the Series S profile

Use a clean PowerShell session so old tuning variables do not unintentionally change the run. Replace the example paths with your own. Keep title data and caches outside the repository.

```powershell
$env:VICTORY_GAME_DIR = 'D:\MyTitleDump'
$env:VICTORY_CACHE_DIR = "$env:LOCALAPPDATA\DeVIant\cache"
$env:VICTORY_DATA_DIR = "$env:LOCALAPPDATA\DeVIant\data"

.\target\diag\victory.exe run "$env:VICTORY_GAME_DIR\game_scarlett_master.exe" --console series-s --execute
```

For the release executable, replace `target\diag` with `target\release` in the command. Hardware rendering is the normal path; leave `VICTORY_D3D12_WARP` unset. Back up your own saves and use copies for experiments.

**Important:** `run` defaults to `series-x` if `--console` is omitted. Always specify `--console series-s` when reproducing the GTX 1070 results. The `--execute` option is required to actually start the title.

### Optional configuration file

Instead of environment variables, create an untracked `victory.toml` in the repository root (or set `VICTORY_CONFIG` to a separate file):

```toml
[paths]
game_dir = 'D:\MyTitleDump'
cache_dir = 'D:\DeVIantRuntime\cache'
data_dir = 'D:\DeVIantRuntime\data'
```

Environment variables override the configuration file. The `data_dir` contains persistent runtime data; do not delete it when clearing the shader cache.

```powershell
.\target\diag\victory.exe config
```

### Inherited launch scripts

`Play-VIctory.cmd pareto-residency` explicitly selects Series S but applies inherited RTX-oriented tuning overrides. It can also prefer a pre-existing release executable over a newly compiled one. `scripts/play.ps1` applies upstream tuning and does not explicitly select Series S. Neither script is the recommended clean-default GTX 1070 benchmark entry point. Use the direct command above for reproducibility.

## Command-line reference

The following subcommands are implemented in `apps/victory/src/main.rs`. Use `--help` for complete argument details.

| Command | Purpose |
| --- | --- |
| `victory run <exe> --console series-s --execute` | Start the title with the Series S profile |
| `victory run <exe>` | Prepare, map and bind an executable without starting it |
| `victory config` | Display resolved configuration and path checks |
| `victory inspect <file> --imports --exports` | Inspect a PE image and its imports/exports |
| `victory census [paths...] --missing` | Report imported functions and runtime coverage |
| `victory lib-exports <lib> --list` | List import-library exports |
| `victory shader-info <paths...> --verbose` | Inspect shader container metadata |
| `victory translate <paths...> --list` | Translate shaders and report unsupported programs |
| `victory shaders <paths...>` | Precompile discoverable shaders into the local cache |
| `victory warm --used` | Warm previously used host pipelines |
| `victory replay <folder> --loops 5 --timing detailed` | Replay a local GPU capture (diagnostics only) |

For example:

```powershell
.\target\diag\victory.exe --help
.\target\diag\victory.exe run --help
.\target\diag\victory.exe shaders 'D:\MyTitleDump'
.\target\diag\victory.exe warm --used
```

Shader precompilation can take time. It does not make every unsupported shader compatible. Pipeline warming uses locally recorded pipeline information; enable `VICTORY_PIPELINE_BOOK=1` for a recording run if needed. See [the inherited command reference](docs/README-fxceless.md) and [replay documentation](docs/replay.md) for advanced workflows. Keep all outputs outside the repository.

### Selected environment variables

These are existing settings, not a list of recommended overrides. Start with defaults and change one at a time for diagnosis.

| Variable | Meaning |
| --- | --- |
| `VICTORY_GAME_DIR` | Path to the user's own title files |
| `VICTORY_CACHE_DIR` | Derived shader/asset cache location |
| `VICTORY_DATA_DIR` | Persistent runtime data and saves |
| `VICTORY_CONFIG` | Explicit configuration-file path |
| `VICTORY_LOG=warn` | Reduce logging verbosity |
| `VICTORY_MESH_EXPANSION=0` | Disable the portable mesh expansion path; diagnostic only on unsupported hardware |
| `VICTORY_MESH_BATCH=0` | Disable mesh batching for A/B testing |
| `VICTORY_MESH_PROFILE=1` | Diagnostics build: report per-pipeline direct/indirect mesh dispatch counts every 300 frames; direct group-size buckets only, profiling not for FPS benchmarks |
| `VICTORY_INDIRECT_BATCH=0` | Disable indirect batching for A/B testing |
| `VICTORY_ASYNC_SUBMIT=1` | Opt into preparing submissions on a worker when the queue supports it |
| `VICTORY_JOIN_PARTS=8` | Allow up to eight submission parts to share resource preparation on the supported async path |
| `VICTORY_AMBIENT=0.6` | Set the ambient estimate strength (current default when unset and applicable) |
| `VICTORY_PIPELINE_BOOK=1` | Record pipeline information for warming |
| `VICTORY_D3D12_DEBUG=1` | Enable D3D12 Debug Layer (diagnostics build) |
| `VICTORY_D3D12_DRED=light` | Lightweight device-removed diagnostics (diagnostics build) |
| `VICTORY_GPU_TIMING=1` | GPU command/list timing (diagnostics build; alters execution timing) |
| `VICTORY_D3D12_WARP=1` | Software adapter (diagnostics only; not for performance testing) |

Do not enable debug layers, capture or serialized GPU timing for representative FPS measurements. Disabling rendering passes can invalidate comparisons.

## Roadmap

- [x] Establish an experimental hardware-rendered path on GTX 1070.
- [x] Add portable triangle-strip handling and validate it on Pascal.
- [x] Improve indirect batching and address several resource synchronization issues.
- [ ] Complete missing wave64, mesh-pixel and other rendering paths where feasible.
- [ ] Improve geometry/LOD streaming and resolve persistent visual defects.
- [ ] Reduce mesh expansion cost and improve CPU/GPU submission overlap.
- [ ] Integrate official AMD FSR 3.1 Super Resolution through the pre-upscale render path, if feasible, without frame generation. No implementation or FSR performance claim yet.
- [ ] Reach sustained 15 FPS, then 20 FPS, with correct rendering in actual gameplay on GTX 1070.
- [ ] Validate compatibility on RDNA 1 and additional GPU families.

## Contributing and reporting results

Reports from different GPU architectures are welcome. Include the GPU and VRAM, CPU, RAM, operating system, driver version, commit/build, console profile, scene and resolution. If available, include median frame time, average FPS, test duration and known rendering errors. Specify whether the shader cache was warm and whether any diagnostics or rendering overrides were enabled.

Before submitting changes, run the applicable workspace checks:

```powershell
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo xtask policy
```

Install the supplied pre-commit hooks with `cargo xtask install-hooks` if the repository includes `.githooks`. Tests that depend on actual hardware or local title files may require a suitable Windows test system. Do not submit proprietary files, extracted shaders, game screenshots or captures with issues or contributions; the inherited asset policy also excludes these from the repository.

## Project structure

| Directory | Role |
| --- | --- |
| `apps/victory` | CLI and runtime entry point |
| `crates/victory-gpu` | D3D12 backend, resource management and rendering fallback |
| `crates/victory-shader` | Shader translation and portable mesh expansion |
| `crates/victory-hle` | Console runtime and API compatibility |
| `crates/victory-loader`, `victory-pe` | Native executable loading and PE inspection |
| `crates/victory-formats`, `victory-pipeline`, `victory-game` | Format support and local asset/cache processing |
| `crates/victory-core` | Configuration, logging and asset policy |
| `xtask` | Repository maintenance and policy checks |
| `docs` | Architecture and inherited technical documentation |

See [architecture](docs/architecture.md), [technical findings](docs/findings.md), and [asset policy](docs/asset-policy.md). Some inherited documentation describes upstream hardware and results rather than DeVIant's Pascal development branch.

## Credits

DeVIant builds on the work of the VIctory community. The existing upstream README attributes the following projects and contributors; their work is not claimed as original to DeVIant.

- [Marvisak / VIctory](https://github.com/Marvisak/VIctory) — original compatibility layer, loader, runtime, D3D12 backend and shader recompiler.
- [fxceless / victory-fork](https://github.com/fxceless/victory-fork) — upstream fork and incorporated contributions.
- [avatarmanz / VIctory-7900XTX](https://github.com/avatarmanz/VIctory-7900XTX) — inherited AMD optimization work and documentation.
- [codec-d / cool_fox](https://github.com/codec-d/cool_fox) — inherited development tree; repository availability may vary.
- [DexNom / VIctory](https://github.com/DexNom/VIctory) — ray-tracing fixes, cube gradients and sparse textures.
- [Belobug / VIctory-Belobug-AMD](https://github.com/Belobug/VIctory-Belobug-AMD) — ambient lighting and pipeline work, including contributions by romainhedouin.
- [FQY55kai / ZJOU-VICTORY](https://github.com/FQY55kai/ZJOU-VICTORY), [myokex / victory-amd](https://github.com/myokex/victory-amd), Geckomacabre, cxy0072019-sketch, Spexivus, joroyt, tightfall, Joshua Odom, and other upstream contributors.
- [XCL](https://github.com/ivall/xcl) — referenced by upstream for comparative research; the inherited README states no XCL code was incorporated.

## License and asset policy

The project source is licensed under **GPL-3.0-or-later**, following VIctory. See [LICENSE](LICENSE). The inherited [asset policy](docs/asset-policy.md) documents a specific BCPack constant-table exception not covered by the project's license. That exception is not a grant of redistribution rights; review its provenance and legal status before distribution.

The project is independent and is not affiliated with or endorsed by the title's developer, publisher, Microsoft, NVIDIA or AMD. It does not provide a copy of any commercial title. Users must supply their own legally obtained compatible files, and are responsible for applicable rights and license terms.
