param(
    [ValidateSet('Control','BinaryControl','Probe','Samplers','Plane','Alias','NanGuard','PictureFix','All','OutdoorControl','OutdoorPerf','RelayPerf','RelayControl','MeshPerf','MeshCompare','MemoryPerf','MemoryControl','DescriptorSurvey','DescriptorPerf','DescriptorReference','DescriptorRetire','DescriptorRecovery')]
    [string]$Mode = 'PictureFix',
    [string]$GameDir = 'C:\Games\xbox',
    [string]$SeedRoot = '',
    [string]$Lab = 'C:\Games\deVIant-picturefix',
    [string]$Keys = '',
    [ValidateSet('','SARC0000','SARC0001','SARC0015')]
    [string]$Checkpoint = '',
    [switch]$Dimensions,
    [switch]$RehashComparison,
    [string]$GpuProfileFrames = '',
    [string]$MemoryPerfExecutable = ''
)
$ErrorActionPreference = 'Stop'
if ($MemoryPerfExecutable -and ($Mode -ne 'MemoryPerf' -or !$SeedRoot)) {
    throw 'A MemoryPerf executable override requires MemoryPerf mode and a copied save seed.'
}
if ($RehashComparison -and $Mode -ne 'OutdoorPerf') {
    throw 'The rehash comparison requires OutdoorPerf.'
}
if ($GpuProfileFrames -and (($Mode -notin 'RelayPerf','MeshPerf','MeshCompare' -and !$MemoryPerfExecutable) -or
    $GpuProfileFrames -notmatch '^\d+\.\.\d+$')) {
    throw 'GPU profiling requires a profiling executable and a frame range such as 2600..2620.'
}
$repo = Split-Path -Parent $PSScriptRoot
$game = (Resolve-Path -LiteralPath (Join-Path $GameDir 'game_scarlett_master.exe')).Path
$persistent = Join-Path $env:LOCALAPPDATA 'DeVIant'
$descriptorSurvey = $Mode -eq 'DescriptorSurvey'
$descriptorRetire = $Mode -eq 'DescriptorRetire'
$descriptorRecovery = $Mode -eq 'DescriptorRecovery'
$descriptorTrial = $descriptorRecovery -or $Mode -in 'DescriptorSurvey','DescriptorPerf','DescriptorReference','DescriptorRetire'
$memoryTrial = $descriptorTrial -or $Mode -in 'MemoryPerf','MemoryControl'
$play = !$SeedRoot -and !$Checkpoint -and !$Keys -and !$Dimensions -and !$RehashComparison -and !$GpuProfileFrames -and
    ($descriptorRecovery -or $Mode -in 'MemoryPerf','MemoryControl','DescriptorPerf','DescriptorRetire','PictureFix','OutdoorPerf','RelayPerf','MeshPerf')
$seed = (Resolve-Path -LiteralPath $(if ($SeedRoot) { $SeedRoot } else { $persistent })).Path
$exe = if ($MemoryPerfExecutable) { $MemoryPerfExecutable }
    elseif ($Mode -eq 'Control') { Join-Path $repo 'target\release\victory.exe' }
    elseif ($Mode -in 'OutdoorPerf','RelayControl') { Join-Path $repo 'target\outdoorperf\release\victory.exe' }
    elseif ($Mode -eq 'MeshCompare' -or ($Mode -eq 'MeshPerf' -and $GpuProfileFrames)) { Join-Path $repo 'target\mesh-group\release\victory-profile.exe' }
    elseif ($Mode -eq 'MeshPerf') { Join-Path $repo 'target\mesh-group\release\victory.exe' }
    elseif ($GpuProfileFrames) { Join-Path $repo 'target\relayperf\release\victory-profile.exe' }
    elseif ($Mode -eq 'RelayPerf') { Join-Path $repo 'target\relayperf\release\victory.exe' }
    elseif ($descriptorSurvey) { Join-Path $repo 'target\descriptorsurvey\release\victory.exe' }
    elseif ($descriptorRetire) { Join-Path $repo 'target\descriptorretire\release\victory.exe' }
    elseif ($descriptorRecovery) { Join-Path $repo 'target\descriptorrecovery\release\victory.exe' }
    elseif ($Mode -eq 'DescriptorPerf') { Join-Path $repo 'target\descriptorperf\release\victory.exe' }
    elseif ($memoryTrial) { Join-Path $repo 'target\memoryperf\release\victory.exe' }
    else { Join-Path $repo 'target\picturefix\release\victory.exe' }
$exe = (Resolve-Path -LiteralPath $exe).Path
if (Get-Process -Name victory,victory-profile -ErrorAction SilentlyContinue) {
    throw 'Close the existing Victory runtime before starting this trial.'
}
$trialMode = if ($RehashComparison) { "$Mode-AB" } elseif ($GpuProfileFrames) { "$Mode-Profile" } else { $Mode }
$trial = Join-Path $Lab ('runs\{0}-{1}' -f (Get-Date -Format 'yyyyMMdd-HHmmssfff'), $trialMode)
New-Item -ItemType Directory -Path $trial -Force | Out-Null
$dataRoot = if ($play) { Join-Path $persistent 'data' } else { Join-Path $trial 'data' }
$state = Join-Path $dataRoot '7952987A'
foreach ($directory in $(if (!$play) { 'saves', 'storage' })) {
    New-Item -ItemType Directory -Path $state -Force | Out-Null
    $from = Join-Path $seed "data\7952987A\$directory"
    if ($directory -eq 'saves' -and $Checkpoint) {
        $identity = '0009000000000001\00000000-0000-0000-0000-00007952987a'
        $sourceSlots = Join-Path $from $identity
        $targetSlots = Join-Path $state "saves\$identity"
        $selected = @(Get-ChildItem -LiteralPath $sourceSlots -Directory -Filter "$Checkpoint~*")
        if (!$selected.Count) { throw "Checkpoint $Checkpoint is missing from the seed" }
        New-Item -ItemType Directory -Path $targetSlots -Force | Out-Null
        Get-ChildItem -LiteralPath $sourceSlots | Where-Object {
            $_.Name -notlike 'SARC*' -or $_.Name -like "$Checkpoint~*"
        } | ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination $targetSlots -Recurse }
    } elseif (Test-Path -LiteralPath $from -PathType Container) {
        Copy-Item -LiteralPath $from -Destination $state -Recurse
    }
}

$cacheMode = if ($descriptorTrial) { 'DescriptorSurvey' } elseif ($memoryTrial) { 'MemoryPerf' } else { $Mode }
$cache = Join-Path $Lab "caches\$cacheMode"
if (!(Test-Path -LiteralPath $cache -PathType Container)) {
    $cacheParent = Split-Path -Parent $cache
    New-Item -ItemType Directory -Path $cacheParent -Force | Out-Null
    $warmMode = if ($descriptorTrial) { 'MemoryPerf' }
        elseif ($memoryTrial -or $Mode -in 'RelayControl','RelayPerf','MeshPerf','MeshCompare') { 'OutdoorPerf' }
        else { 'PictureFix' }
    $warm = Join-Path $Lab "caches\$warmMode"
    if (!(Test-Path -LiteralPath $warm -PathType Container)) { $warm = Join-Path $seed 'cache' }
    Copy-Item -LiteralPath $warm -Destination $cache -Recurse
}
$config = Join-Path $trial 'victory.toml'
'[paths]' | Set-Content -LiteralPath $config -Encoding ascii
$settings = @{
    VICTORY_CONFIG = $config
    VICTORY_GAME_DIR = Split-Path -Parent $game
    VICTORY_CACHE_DIR = $cache
    VICTORY_DATA_DIR = $dataRoot
    VICTORY_D3D12_WARP = '0'
    VICTORY_WINDOW_MAX = '1280x720'
    VICTORY_BVH_BUILDER = '0'
    VICTORY_ACTIVATE_RAYS = '0'
    VICTORY_RT_RESOLVE = '0'
    VICTORY_BAKE_TEXTURES_MS = '10000'
    VICTORY_KEYS = $Keys
    VICTORY_LOG = 'warn,victory_gpu::host=info,victory_gpu::land=info,victory_gpu::pipeline::library=info'
    VICTORY_PROBE_RAYS = [string][int]($memoryTrial -or $Mode -in 'Probe','PictureFix','All','OutdoorControl','OutdoorPerf','RelayControl','RelayPerf','MeshPerf','MeshCompare')
    VICTORY_SAMPLERS_MADE = [string][int]($memoryTrial -or $Mode -in 'Samplers','PictureFix','All','OutdoorControl','OutdoorPerf','RelayControl','RelayPerf','MeshPerf','MeshCompare')
    VICTORY_GP104_REHASH_BATCH = [string][int]($memoryTrial -or $Mode -in 'OutdoorPerf','RelayControl','RelayPerf','MeshPerf','MeshCompare')
    VICTORY_GP104_NARROW_READBACK = [string][int]($Mode -eq 'RelayPerf')
    VICTORY_GP104_MESH_GROUP_VALIDATION = [string][int]($Mode -in 'MeshPerf','MeshCompare')
    VICTORY_GPU_PROFILE_FRAMES = $GpuProfileFrames
    VICTORY_GP104_REHASH_AB = [string][int]$RehashComparison.IsPresent
    VICTORY_RENDER_DIMENSIONS = [string][int]$Dimensions.IsPresent
    VICTORY_PLANE_NOW = [string][int]($Mode -in 'Plane','All')
    VICTORY_LIST_ALIAS_EXACT = [string][int]($Mode -in 'Alias','All')
    VICTORY_NAN_GUARD = [string][int]($Mode -in 'NanGuard','All')
}
if ($memoryTrial) {
    $settings.VICTORY_MEMORY_PERF = '1'
    $settings.VICTORY_GP104_BOUNDED_MIRRORS = [string][int]($Mode -ne 'MemoryControl')
    $settings.VICTORY_LOG += ',victory_gpu::memory_perf=info'
}
if ($descriptorSurvey -or $descriptorRetire -or $descriptorRecovery -or $Mode -eq 'DescriptorPerf') {
    $settings.VICTORY_DESCRIPTOR_SURVEY = '1'
    $settings.VICTORY_DESCRIPTOR_BEST_FIT = [string][int](!$descriptorSurvey)
    $settings.VICTORY_DESCRIPTOR_RECLAIM = [string][int]$descriptorRetire
    $settings.VICTORY_LOG += ',victory_gpu::descriptor_survey=info'
}
$settings.VICTORY_DESCRIPTOR_EARLY_RETURN = [string][int]$descriptorRecovery
if ($descriptorSurvey) { $settings.VICTORY_DSTORAGE_LOG = Join-Path $trial 'storage.tsv' }
if ($Mode -eq 'MeshCompare') {
    $settings.VICTORY_MESH_PAIRED_FROM = '2200'
    $settings.VICTORY_LOG += ',victory_gpu::host::indirects=info'
}
if ($Mode -in 'MeshPerf','MeshCompare') {
    $settings.VICTORY_LOG += ',victory_gpu::pipeline::host=info'
}
if ($MemoryPerfExecutable) {
    $settings.VICTORY_LOG += ',victory_gpu::pipeline::host=info'
}
if ($Dimensions) {
    $settings.VICTORY_LOG += ',victory_gpu::draw=info'
}
if ($GpuProfileFrames) {
    $settings.VICTORY_GPU_TIMING = '0'
    $settings.VICTORY_LOG += ',victory_gpu::copystat=info'
}
foreach ($key in 'VICTORY_GP104_MESH_COMPACT','VICTORY_FRAME_INTERVALS','VICTORY_D3D12_DEBUG','VICTORY_GPU_TIMING',
    'VICTORY_LAND_THREADS','VICTORY_UNDER_THREADS','VICTORY_VIEW_THREADS') {
    $value = [Environment]::GetEnvironmentVariable($key, 'Process')
    if ($null -ne $value) { $settings[$key] = $value }
}
@{ mode = $Mode; executable = $exe; sha256 = (Get-FileHash -LiteralPath $exe).Hash;
    game = $game; seed = $seed; checkpoint = $Checkpoint; persistentSaves = $play; environment = $settings } |
    ConvertTo-Json -Depth 3 | Set-Content -LiteralPath (Join-Path $trial 'trial.json') -Encoding utf8

Write-Host "Trial logs are in $trial"
$previous = @{}
foreach ($key in $settings.Keys) {
    $previous[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
    [Environment]::SetEnvironmentVariable($key, $settings[$key], 'Process')
}
try {
    $args = @('run', ('"{0}"' -f $game), '--console', 'series-s', '--execute')
    $runtime = Start-Process -FilePath $exe -ArgumentList $args -WorkingDirectory $trial -NoNewWindow -PassThru -Wait `
        -RedirectStandardOutput (Join-Path $trial 'stdout.log') `
        -RedirectStandardError (Join-Path $trial 'console.log')
    $code = $runtime.ExitCode
} finally {
    foreach ($key in $previous.Keys) {
        [Environment]::SetEnvironmentVariable($key, $previous[$key], 'Process')
    }
}
exit $code
