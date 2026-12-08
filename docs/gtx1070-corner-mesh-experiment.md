# GTX 1070 corner-mesh experiment

Status: profiling and eligibility investigation. This document does not enable or replace a renderer path.

## Why investigate it

The current portable path translates a console mesh shader into a compute expansion pass, writes mesh outputs to a scratch buffer, transitions that buffer for shader reads, and rasterizes through a vertex puller. The existing implementation already has Original, GroupValidation and Compact layouts, shared scratch allocation, and indirect batching.

A corner-vertex path is a separate experiment. It would run eligible mesh-shader logic from a vertex shader, derive the primitive's three indices, and produce the requested corner's vertex outputs without the compute expansion buffer. That can remove a compute dispatch and scratch-buffer dependency, but repeats shader work for each corner. It is not a universal win: high group counts or expensive mesh-shader bodies can make it slower.

Reference algorithm: [Pascal GTX10 / Meshemu corner ABI v11](https://github.com/cicicitroen/pascal-gtx10/blob/main/meshemu/conv/src/ir.rs). DeVIant translates native console shader programs to host DXIL, so this is an algorithmic reference, not a drop-in converter.

## First step: find the right workloads

Build a diagnostics executable and set:

```powershell
$env:VICTORY_MESH_PROFILE = '1'
$env:VICTORY_LOG = 'info'
```

The profiler emits one summary after each 300-frame window. It reports:

- Direct and indirect mesh dispatch counts, grouped by host mesh pipeline name (mesh and pixel shader hashes).
- Average and maximum groups per direct dispatch.
- Direct dispatch-size buckets: 0, 1–4, 5–16, 17–64, and 65+ groups.

Indirect arguments are GPU-resident and may not be current in the CPU shadow when the command is recorded. The profiler therefore counts indirect dispatches but does not guess their group counts or include them in the direct-size buckets.

The first report is emitted at frame 301 and covers frames 1–300. Let the title run for at least 301 frames to receive the first complete window. The profiler is diagnostics-only and adds CPU work; unset it for representative FPS measurements.

## Candidate constraints

The Pascal reference only converts a restricted subset. A DeVIant implementation must independently prove equivalent conditions against its native shader IR. Initial candidate checks should include:

- Triangle-list mesh output and one-dimensional group dispatch.
- No groupshared/LDS memory or group barriers.
- No per-primitive output attributes or mesh payload.
- No UAV writes, atomics, or other side effects that would be duplicated.
- Every primitive export must be attributable to a supported thread/primitive slot.
- Vertex outputs must be valid as ordinary vertex-shader outputs.
- Wave operations must either be absent or proven safe under the corner execution model.
- The mesh and pixel shader signatures must link exactly, including clip distances and barycentric handling.

These are conservative gates, not a claim that the current DeVIant shaders meet them.

## Implementation and acceptance plan

1. Use the profile to identify high-frequency pipelines and their groups-per-dispatch distribution.
2. Add a separate, opt-in corner translation result. Keep the current compute expansion as the default and fallback.
3. Enable one shader hash at a time; never globally convert all mesh shaders.
4. Validate generated DXIL and stage linkage, then test direct and indirect dispatch semantics.
5. Compare the same save, camera path, output resolution, warm cache, and frame-generation-off configuration over at least three runs.
6. Accept a candidate only if it improves median frame time without a material p95 regression, visual differences, D3D12 validation errors, or driver resets.

Record native frame time, p50/p95, GPU time when measured, draw/dispatch counts, GPU utilization, VRAM use, and any visual or stability regressions. Generated frames must not be used as the primary success metric.
