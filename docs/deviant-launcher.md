# deVIant Launcher

## Use on Windows

Open `target/release/deviant-launcher.exe` from the workspace or place
the launcher next to a compatible `victory.exe`. Choose the game package
on Home, then use **Auto Configure (Recommended)** to configure Series S
and suggest storage. The current runtime remains selected when a newer
build becomes available. The runtime list includes saved executables and
local Cargo profiles, and a rebuild at the same path triggers revalidation.
The launcher checks the CLI and storage, then inspects and binds a new
package/runtime pair without starting the title.

Settings are stored atomically under `%LOCALAPPDATA%/deVIant Launcher`.
Set `DEVIANT_LAUNCHER_HOME` to an external absolute path to isolate a
test profile. On first run and when asked to auto-detect, the launcher can
import existing runtime paths. The current launcher choices are passed both
in a generated `victory.toml` and as the higher-priority runtime variables.
The child process starts with inherited `VICTORY_*` experiments filtered
out. Hardware D3D12 is explicit (`VICTORY_D3D12_WARP=0`).

Use an empty cache folder to enable clearing the `shaders` and `pipelines`
subdirectories. Existing caches can be used or warmed as-is. Game files,
cache and persistent data must use separate locations. Storage can back
up saves and record a precompile pass for the active build and adapter.
The launcher writes full local output as disk space allows and keeps a
bounded tail in memory. Public reports use structured build, hardware and
exit fields. The local PowerShell 7 reproduction includes paths, arguments,
environment and working directory.

See [the launcher rework notes](launcher-rework.md) for the runtime
boundary, the settings model and the available cache jobs.

## Experimental pre-release

Build both executables in a Windows x64 CI job with the pinned toolchain:

```powershell
cargo build --locked --release -p victory -p deviant-launcher
```

Stage `deviant-launcher.exe`, `victory.exe`, required redistributable runtime libraries, README and LICENSE in an external staging folder. Generate SHA-256 checksums for the staged files, then archive the folder. Test the archive on a Windows 11 x64 system with the supported GPU driver from a normal user account without Rust, Cargo or Visual Studio Build Tools. The runtime can need the Microsoft Visual C++ Redistributable, depending on how the binaries were linked.

Before publishing, provide corresponding source and build instructions under GPL-3.0-or-later, review dependency licenses and notices, and resolve distribution rights for the BCPack tables embedded in `victory.exe`. The current repository exception does not establish redistribution rights. Inspect the archive for proprietary game material, including derived shaders, caches and captures. Publication is a separate maintainer decision.
