# Launcher rework

## Verification plan

1. Compare title startup on the same runtime and copied save/cache. Record the path syntax received by Windows, environment, arguments, working directory and exit outcome.
2. Share one persisted settings model across the five pages. Reuse validation while the selected runtime and title stamps match. Keep actual launch results independent of configuration validity.
3. Use Series S and capability-driven runtime defaults for first-time setup. Gate presets on available hardware and build evidence. Keep all storage choices and existing saves independent of presets.
4. Use the existing shader and pipeline commands. Capture structured outcomes, keep local logs, and export only selected report fields. Check the native UI and the locked build gates.

## Runtime boundary

The launcher resolves canonical paths when checking ownership, directory
separation and free space. At the process boundary, a canonical
`VerbatimDisk` or `VerbatimUNC` path becomes an ordinary absolute DOS or
UNC path. The runtime owns the translation of console-drive paths into
host paths, including separator cleanup and its long-path handling.

With the same diagnostic runtime, Series S, WARP=0 and independent copies
of the same cache and save inputs, the direct command using verbatim
paths reproduced the title's `0x80000003` at RVA `0x3e42541`. Ordinary
paths passed that point in a direct command and through the GUI. Series X
and low system-disk space were present in the reported launch, and the
breakpoint also occurred on Series S with external storage. The exact
file request behind the title's breakpoint remains unidentified.

The command uses an explicit profile and `--execute`, a generated TOML,
and matching higher-priority paths in the child environment. The working
directory is the selected log directory. The launcher removes inherited
runtime overrides and keeps separate stdout/stderr readers. The
PowerShell 7 reproduction uses the same process options, arguments,
environment and working directory, with two private log files.

## Settings and design

- **Home** edits the package and runtime, displays the active preset and
  run outcome, and links to Storage or Diagnostics for additional work.
- **Settings** owns profiles, graphics and preferences. Advanced Mode
  exposes supported runtime overrides and the explicit config import.
- **Storage** owns independent locations, actual disk usage, shader and
  pipeline work and confirmed cleaning. Save backup copies `saves` and
  `storage` trees under recognized per-title data directories into a new
  folder selected by the user. It rejects linked content and overlaps.
- **System** queries device features through `victory-gpu::capabilities`,
  including the maximum D3D feature level, UMA and DXR. Windows reports
  the CPU topology and memory. Volume suggestions use fixed-drive free
  space. The launcher keeps existing save locations until the user edits them.
- **Diagnostics** retains a bounded tail in memory and writes all local
  output while the log disk remains writable. It strips terminal escape
  sequences for viewing, supports text search and severity filtering, and
  includes structured public fields for runtime identity and exit state.

The Home wordmark comes from the existing banner. Graphite surfaces and
pink primary actions share one style. Ordinary actions are neutral.
Paths edited in text fields are validated after 450 ms of inactivity.
Valid settings and accepted gameplay configurations are written via
atomic replacement. Binary and title metadata are reused until their
file stamps change. A new build at the same path triggers revalidation.
Runtime selection stays explicit when a newer build is found.

Preset schema revision 1 uses the runtime's automatic hardware choices.
Recommended and Compatibility select Series S and clean defaults.
Performance is available for the measured GTX 1070 on known matching
runtime builds, using the previously verified shader option mask 127
and NVIDIA float mask 7. Native Hardware requires native mesh support and
barycentrics, and delegates pipeline choice to the runtime. Custom keeps
manual settings. Presets do not edit the game, save, or cache paths.

Configuration validity checks the chosen package and runtime. A
successful gameplay configuration requires an explicit confirmation
after a real run. Its saved runtime hash is shown on restoration.

## Cache jobs

`victory shaders` translates the package's discoverable shaders into the
runtime cache. The output supplies cached and refused counts, without a
denominator for the entire scan. `victory warm --used` replays the
previously used pipeline records. It needs a cache with Pipeline Book
data. The launcher reuses runtime cache keys and remembers an optional
precompile pass per runtime, title, adapter/driver and translation
settings. Shader work and its children can be cancelled via a Windows
job object. Cache cleaning requires a launcher-managed folder and the
user selects which cache to remove.
