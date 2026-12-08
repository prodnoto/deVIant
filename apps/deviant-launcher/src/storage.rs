use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::platform;

const MANAGED: &str = ".deviant-shader-cache";
const MARKER: &[u8] = b"deVIant launcher shader cache v1\n";
pub const GIB: u64 = 1 << 30;

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Console {
    #[default]
    SeriesS,
    SeriesX,
}

impl Console {
    pub fn arg(self) -> &'static str {
        match self {
            Self::SeriesS => "series-s",
            Self::SeriesX => "series-x",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::SeriesS => "Xbox Series S",
            Self::SeriesX => "Xbox Series X",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Behavior {
    KeepOpen,
    #[default]
    Minimize,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Preset {
    #[default]
    Recommended,
    Compatibility,
    Performance,
    NativeHardware,
    Custom,
}

impl Preset {
    pub const ALL: [Self; 5] = [
        Self::Recommended,
        Self::Compatibility,
        Self::Performance,
        Self::NativeHardware,
        Self::Custom,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Recommended => "Recommended (Auto)",
            Self::Compatibility => "Compatibility",
            Self::Performance => "Performance",
            Self::NativeHardware => "Native Hardware",
            Self::Custom => "Custom",
        }
    }

    pub fn apply(self, settings: &mut Settings) {
        settings.preset = self;
        settings.preset_revision = 1;
        if self == Self::Custom {
            return;
        }
        settings.console = Console::SeriesS;
        settings.overrides.clear();
        // These are the measured Pascal defaults, also used without overrides by modern builds.
        if self == Self::Performance {
            settings
                .overrides
                .insert("VICTORY_SHADER_OPT".into(), "127".into());
            settings
                .overrides
                .insert("VICTORY_RDNA_FLOAT".into(), "7".into());
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Paths {
    pub game_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub data_dir: PathBuf,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub runtime: PathBuf,
    pub paths: Paths,
    pub logs: PathBuf,
    pub russian: bool,
    pub console: Console,
    pub behavior: Behavior,
    pub overrides: BTreeMap<String, String>,
    pub runtimes: Vec<PathBuf>,
    pub preset: Preset,
    pub preset_revision: u32,
    pub precompile: bool,
    pub advanced: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct KnownGood {
    pub settings: Settings,
    pub runtime_hash: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RunSummary {
    pub code: i32,
    pub seconds: f64,
    pub exception: Option<u32>,
    pub failed: bool,
}

pub struct Store {
    pub root: PathBuf,
    _lock: File,
}

impl Store {
    pub fn open() -> Result<Self> {
        let root = std::env::var_os("DEVIANT_LAUNCHER_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("deVIant Launcher"))
            })
            .context("LOCALAPPDATA is unavailable")?;
        ensure!(
            root.is_absolute(),
            "launcher settings directory must be absolute"
        );
        victory_core::ensure_outside_repo(&root)?;
        fs::create_dir_all(&root)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .share_mode(0)
            .open(root.join("launcher.lock"))
            .context(
                "opening the settings lock; check permissions and close other launcher instances",
            )?;
        Ok(Self {
            root: root.canonicalize()?,
            _lock: lock,
        })
    }

    pub fn load(&self) -> Result<Option<Settings>> {
        match fs::read_to_string(self.root.join("launcher.toml")) {
            Ok(text) => {
                let mut settings: Settings =
                    toml::from_str(&text).context("invalid launcher.toml")?;
                if settings.preset_revision == 0
                    && (settings.console != Console::SeriesS || !settings.overrides.is_empty())
                {
                    settings.preset = Preset::Custom;
                }
                Ok(Some(settings))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn last_run(&self) -> Result<Option<RunSummary>> {
        match fs::read_to_string(self.root.join("last-run.toml")) {
            Ok(text) => Ok(Some(toml::from_str(&text)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save_run(&self, run: &RunSummary) -> Result<()> {
        atomic(
            &self.root.join("last-run.toml"),
            toml::to_string_pretty(run)?.as_bytes(),
        )
    }

    pub fn good(&self) -> Result<Option<KnownGood>> {
        match fs::read_to_string(self.root.join("last-known-good.toml")) {
            Ok(text) => Ok(Some(toml::from_str(&text)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save_good(&self, good: &KnownGood) -> Result<()> {
        atomic(
            &self.root.join("last-known-good.toml"),
            toml::to_string_pretty(good)?.as_bytes(),
        )
    }

    pub fn save(&self, settings: &Settings) -> Result<()> {
        atomic(
            &self.root.join("launcher.toml"),
            toml::to_string_pretty(settings)?.as_bytes(),
        )
    }
}

pub fn atomic(path: &Path, contents: &[u8]) -> Result<()> {
    let dir = path
        .parent()
        .context("destination has no parent directory")?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(contents)?;
    file.as_file().sync_all()?;
    file.persist(path)
        .with_context(|| format!("saving {}", path.display()))?;
    Ok(())
}

pub fn write_runtime_config(root: &Path, paths: &Paths) -> Result<PathBuf> {
    #[derive(Serialize)]
    struct RuntimeConfig<'a> {
        paths: &'a Paths,
    }
    let file = root.join("victory.toml");
    atomic(
        &file,
        toml::to_string_pretty(&RuntimeConfig { paths })?.as_bytes(),
    )?;
    Ok(file)
}

pub fn import_runtime_settings() -> Result<Settings> {
    let cfg = victory_core::Config::load()?;
    let explicit = cfg.source.is_some();
    let use_path = |key| explicit || std::env::var_os(key).is_some_and(|v| !v.is_empty());
    let base = std::env::current_dir()?;
    let absolute = |path: PathBuf| {
        if path.is_absolute() {
            path
        } else {
            base.join(path)
        }
    };
    Ok(Settings {
        paths: Paths {
            game_dir: cfg.game_dir.map(&absolute).unwrap_or_default(),
            cache_dir: if use_path("VICTORY_CACHE_DIR") {
                absolute(cfg.cache_dir)
            } else {
                PathBuf::new()
            },
            data_dir: if use_path("VICTORY_DATA_DIR") {
                absolute(cfg.data_dir)
            } else {
                PathBuf::new()
            },
        },
        ..Settings::default()
    })
}

pub fn import_file(path: &Path) -> Result<Paths> {
    let cfg = victory_core::Config::from_file(path)?;
    let base = path.parent().context("config file has no parent")?;
    Ok(Paths {
        game_dir: cfg.game_dir.map_or_else(PathBuf::new, |p| base.join(p)),
        cache_dir: base.join(cfg.cache_dir),
        data_dir: base.join(cfg.data_dir),
    })
}

pub fn find_runtimes() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_owned))
    {
        roots.push(dir);
    }
    if let Ok(dir) = std::env::current_dir()
        && !roots.contains(&dir)
    {
        roots.push(dir);
    }
    let mut paths = Vec::new();
    for dir in roots {
        paths.push(dir.join("victory.exe"));
        if let Some(repo) = dir.ancestors().find(|p| p.join(".victory-root").is_file()) {
            for profile in ["diag", "release", "debug"] {
                paths.push(repo.join("target").join(profile).join("victory.exe"));
            }
        }
    }
    paths.retain(|p| p.is_file());
    paths.sort_unstable();
    paths.dedup();
    paths.sort_by_cached_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
    paths
}

#[derive(Clone)]
pub struct Layout {
    pub paths: Paths,
    pub title: PathBuf,
    pub logs: PathBuf,
    pub cache_free: u64,
    pub data_free: u64,
    pub managed_cache: bool,
}

/// The title mounts this path as a console drive. Keep DOS semantics for
/// ordinary DOS and UNC paths after using canonical paths for safety checks.
pub fn runtime_path(path: &Path) -> PathBuf {
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let prefix: Vec<_> = r"\\?\".encode_utf16().collect();
    let Some(rest) = wide.strip_prefix(prefix.as_slice()) else {
        return path.to_owned();
    };
    let unc: Vec<_> = r"UNC\".encode_utf16().collect();
    if let Some(tail) = rest.strip_prefix(unc.as_slice()) {
        let mut out: Vec<_> = r"\\".encode_utf16().collect();
        out.extend(tail);
        return OsString::from_wide(&out).into();
    }
    if rest.len() >= 3
        && rest[1..3] == [58, 92]
        && u8::try_from(rest[0]).is_ok_and(|c| c.is_ascii_alphabetic())
    {
        return OsString::from_wide(rest).into();
    }
    path.to_owned()
}

pub fn recommend_storage(settings: &mut Settings, repair_cache: bool) {
    if !settings.paths.game_dir.is_absolute() {
        return;
    }
    let volumes = platform::fixed_volumes();
    let game_volume = settings.paths.game_dir.ancestors().last();
    let game_volume = game_volume.map(runtime_path);
    let primary = volumes
        .iter()
        .filter(|v| !v.system && v.free >= GIB)
        .find(|v| game_volume.as_ref().is_some_and(|p| p.eq(&v.root)))
        .or_else(|| {
            volumes
                .iter()
                .filter(|v| !v.system && v.free >= GIB)
                .max_by_key(|v| v.free)
        });
    let system_cache = volumes
        .iter()
        .any(|v| v.system && runtime_path(&settings.paths.cache_dir).starts_with(&v.root));
    let default = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("victory"));
    if let Some(volume) = primary {
        let root = volume.root.join("deVIant");
        if settings.paths.cache_dir.as_os_str().is_empty() || (repair_cache && system_cache) {
            settings.paths.cache_dir = root.join("cache");
        }
        if settings.paths.data_dir.as_os_str().is_empty() {
            settings.paths.data_dir = root.join("data");
        }
        if settings.logs.as_os_str().is_empty() {
            let logs = volumes
                .iter()
                .filter(|v| !v.system && v.root != volume.root && v.free >= GIB)
                .max_by_key(|v| v.free)
                .unwrap_or(volume);
            settings.logs = logs.root.join("deVIant-logs");
        }
    } else if let Some(default) = default {
        if settings.paths.cache_dir.as_os_str().is_empty() {
            settings.paths.cache_dir = default.join("cache");
        }
        if settings.paths.data_dir.as_os_str().is_empty() {
            settings.paths.data_dir = default.join("data");
        }
    }
}

fn canonical_destination(path: &Path) -> Result<PathBuf> {
    ensure!(
        path.is_absolute(),
        "select an absolute directory: {}",
        path.display()
    );
    victory_core::ensure_outside_repo(path)?;
    if path.exists() {
        ensure!(path.is_dir(), "expected a directory: {}", path.display());
        return Ok(path.canonicalize()?);
    }
    let parent = path
        .parent()
        .context("directory has no accessible parent")?;
    let name = path.file_name().context("directory has no name")?;
    Ok(canonical_destination(parent)?.join(name))
}

fn separate(a: &Path, b: &Path) -> Result<()> {
    // Existing components have their canonical casing. Missing ones may be typed
    // with different casing and must also compare as aliases on Windows.
    let a = a.to_string_lossy().to_lowercase();
    let b = b.to_string_lossy().to_lowercase();
    let (a, b) = (Path::new(&a), Path::new(&b));
    ensure!(
        !a.starts_with(b) && !b.starts_with(a),
        "directories must be separate: {} and {}",
        a.display(),
        b.display()
    );
    Ok(())
}

fn writable(path: &Path) -> Result<u64> {
    fs::create_dir_all(path).with_context(|| format!("creating {}", path.display()))?;
    let _probe = tempfile::NamedTempFile::new_in(path)
        .with_context(|| format!("writing in {}", path.display()))?;
    platform::free_space(path)
}

pub fn title_in(game: &Path) -> Result<PathBuf> {
    ensure!(
        game.is_absolute() && game.is_dir(),
        "select the game's package directory"
    );
    victory_core::ensure_outside_repo(game)?;
    let title = game.join("game_scarlett_master.exe");
    ensure!(
        title.is_file(),
        "game_scarlett_master.exe is missing from {}",
        game.display()
    );
    ensure!(
        game.join("MicrosoftGame.config").is_file(),
        "MicrosoftGame.config is missing from {}",
        game.display()
    );
    victory_core::ensure_outside_repo(&title)?;
    Ok(title)
}

pub fn layout(settings: &Settings, root: &Path) -> Result<Layout> {
    title_in(&settings.paths.game_dir)?;
    let game = settings.paths.game_dir.canonicalize()?;
    let title = title_in(&game)?;
    let cache = canonical_destination(&settings.paths.cache_dir)?;
    let data = canonical_destination(&settings.paths.data_dir)?;
    let logs = if settings.logs.as_os_str().is_empty() {
        canonical_destination(&data.join("launcher-logs"))?
    } else {
        canonical_destination(&settings.logs)?
    };
    separate(&game, &cache)?;
    separate(&game, &data)?;
    separate(&game, &logs)?;
    separate(&game, root)?;
    separate(&cache, &data)?;
    separate(&cache, &logs)?;
    separate(&cache, root)?;
    separate(&data, root)?;
    if settings.logs.as_os_str().is_empty() {
        ensure!(
            logs != data && logs.starts_with(&data),
            "default log folder resolves outside the data directory"
        );
    } else {
        separate(&data, &logs)?;
    }
    let cache_free = writable(&cache)?;
    let data_free = writable(&data)?;
    let logs_free = writable(&logs)?;
    // Reserve room to prepare the title image and its DLLs. Shader-cache space is a
    // separate, workload-dependent estimate shown in Storage.
    let minimum = fs::metadata(&title)?.len().saturating_mul(2).max(256 << 20);
    ensure!(
        cache_free >= minimum,
        "cache disk needs at least {} free",
        size(minimum)
    );
    ensure!(
        data_free >= 128 << 20,
        "data disk needs at least 128 MiB free"
    );
    ensure!(logs_free >= 32 << 20, "log disk needs at least 32 MiB free");
    if fs::read_dir(&cache)?.next().is_none() {
        let mut marker = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(cache.join(MANAGED))?;
        marker.write_all(MARKER)?;
    }
    let managed_cache = is_managed(&cache);
    Ok(Layout {
        paths: Paths {
            game_dir: game,
            cache_dir: cache,
            data_dir: data,
        },
        title,
        logs,
        cache_free,
        data_free,
        managed_cache,
    })
}

pub fn size(bytes: u64) -> String {
    if bytes >= GIB {
        format!("{:.1} GiB", bytes as f64 / GIB as f64)
    } else if bytes >= 1 << 20 {
        format!("{:.1} MiB", bytes as f64 / (1 << 20) as f64)
    } else if bytes >= 1 << 10 {
        format!("{:.1} KiB", bytes as f64 / (1 << 10) as f64)
    } else {
        format!("{bytes} B")
    }
}

fn is_managed(dir: &Path) -> bool {
    let marker = dir.join(MANAGED);
    fs::symlink_metadata(&marker)
        .is_ok_and(|m| m.is_file() && m.len() == MARKER.len() as u64 && !reparse(&m))
        && fs::read(marker).is_ok_and(|content| content == MARKER)
}

fn reparse(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
}

pub struct CacheStats {
    pub bytes: u64,
    pub free: u64,
    pub managed: bool,
}

pub struct StorageDetail {
    pub name: &'static str,
    pub path: PathBuf,
    pub bytes: u64,
    pub free: u64,
}

pub fn storage_details(paths: &Paths, logs: &Path) -> Vec<StorageDetail> {
    let logs = if logs.as_os_str().is_empty() {
        paths.data_dir.join("launcher-logs")
    } else {
        logs.to_owned()
    };
    let mut groups = vec![
        ("Shaders", paths.cache_dir.join("shaders")),
        ("Pipelines", paths.cache_dir.join("pipelines")),
        ("User data", paths.data_dir.clone()),
        ("Logs", logs),
    ];
    if let Ok(titles) = fs::read_dir(&paths.data_dir) {
        groups.extend(
            titles
                .filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .map(|entry| ("Temporary files", entry.path().join("temp"))),
        );
    }
    groups
        .into_iter()
        .filter_map(|(name, path)| {
            let stats = cache_stats(&path).ok()?;
            Some(StorageDetail {
                name,
                path,
                bytes: stats.bytes,
                free: stats.free,
            })
        })
        .collect()
}

pub fn backup_saves(data: &Path, destination: &Path) -> Result<PathBuf> {
    let _game = platform::game_lock()?;
    let data = canonical_destination(data)?;
    let destination = canonical_destination(destination)?;
    ensure!(
        data.is_dir() && destination.is_dir(),
        "choose existing data and backup directories"
    );
    separate(&data, &destination)?;
    let temp = tempfile::Builder::new()
        .prefix("deviant-save-backup-")
        .tempdir_in(destination)?;
    let mut count = 0;
    for title in fs::read_dir(&data)? {
        let title = title?;
        if !title.file_type()?.is_dir() || reparse(&fs::symlink_metadata(title.path())?) {
            continue;
        }
        for kind in ["saves", "storage"] {
            let source = title.path().join(kind);
            if !source.is_dir() {
                continue;
            }
            for entry in WalkDir::new(&source).follow_links(false) {
                let entry = entry?;
                let metadata = fs::symlink_metadata(entry.path())?;
                ensure!(!reparse(&metadata), "save backup encountered a linked path");
                let target = temp
                    .path()
                    .join(title.file_name())
                    .join(kind)
                    .join(entry.path().strip_prefix(&source)?);
                if metadata.is_dir() {
                    fs::create_dir_all(&target)?;
                }
                if metadata.is_file() {
                    fs::copy(entry.path(), target)?;
                    count += 1;
                }
            }
        }
    }
    ensure!(
        count > 0,
        "no save files were found in the selected data directory"
    );
    Ok(temp.keep())
}

pub fn cache_stats(path: &Path) -> Result<CacheStats> {
    let dir = canonical_destination(path)?;
    ensure!(dir.is_dir(), "cache directory does not exist yet");
    let mut bytes = 0u64;
    let mut entries = WalkDir::new(&dir).follow_links(false).into_iter();
    while let Some(entry) = entries.next() {
        let entry = entry?;
        let meta = fs::symlink_metadata(entry.path())?;
        if reparse(&meta) {
            entries.skip_current_dir();
        } else if meta.is_file() {
            bytes = bytes.saturating_add(meta.len());
        }
    }
    Ok(CacheStats {
        bytes,
        free: platform::free_space(&dir)?,
        managed: is_managed(&dir),
    })
}

pub fn operation_lock(cache: &Path) -> Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .share_mode(0)
        .open(cache.join(".deviant-operation.lock"))
        .context("cache is in use by another launcher operation")
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum CacheKind {
    #[default]
    Both,
    Shaders,
    Pipelines,
}

pub fn clear_cache(layout: &Layout, kind: CacheKind) -> Result<()> {
    let cache = &layout.paths.cache_dir;
    ensure!(
        cache.canonicalize()? == *cache && is_managed(cache),
        "clear requires an unchanged launcher-managed cache"
    );
    separate(cache, &layout.paths.data_dir.canonicalize()?)?;
    separate(cache, &layout.paths.game_dir.canonicalize()?)?;
    separate(cache, &layout.logs.canonicalize()?)?;
    let _operation_lock = operation_lock(cache)?;
    let directories: &[&str] = match kind {
        CacheKind::Both => &["shaders", "pipelines"],
        CacheKind::Shaders => &["shaders"],
        CacheKind::Pipelines => &["pipelines"],
    };
    let mut existing = Vec::new();
    for name in directories {
        let dir = cache.join(name);
        match fs::symlink_metadata(&dir) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
            Ok(m) => ensure!(
                m.is_dir() && !reparse(&m),
                "refusing to clear {}",
                dir.display()
            ),
        }
        for entry in WalkDir::new(&dir).follow_links(false) {
            let entry = entry?;
            ensure!(
                !reparse(&fs::symlink_metadata(entry.path())?),
                "cache contains a link: {}",
                entry.path().display()
            );
        }
        existing.push(dir);
    }
    for dir in existing {
        fs::remove_dir_all(&dir).with_context(|| format!("clearing {}", dir.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_paths_cross_the_title_boundary_with_dos_semantics() {
        assert_eq!(
            runtime_path(Path::new(r"\\?\E:\Game folder\тест.exe")),
            Path::new(r"E:\Game folder\тест.exe")
        );
        assert_eq!(
            runtime_path(Path::new(r"\\?\UNC\server\share\title")),
            Path::new(r"\\server\share\title")
        );
        assert_eq!(
            runtime_path(Path::new(r"\\?\Volume{opaque}\path")),
            Path::new(r"\\?\Volume{opaque}\path")
        );
    }

    #[test]
    fn applying_a_preset_keeps_every_storage_path() {
        let mut settings = Settings {
            paths: Paths {
                game_dir: "game".into(),
                cache_dir: "cache".into(),
                data_dir: "data".into(),
            },
            logs: "logs".into(),
            ..Settings::default()
        };
        let paths = settings.paths.clone();
        Preset::Performance.apply(&mut settings);
        assert_eq!(settings.paths, paths);
        assert_eq!(settings.logs, Path::new("logs"));
        assert_eq!(settings.overrides.get("VICTORY_SHADER_OPT").unwrap(), "127");
        Preset::Compatibility.apply(&mut settings);
        assert!(settings.overrides.is_empty());
    }

    #[test]
    fn confirmed_gameplay_round_trips_as_a_separate_setting() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store {
            root: temp.path().to_owned(),
            _lock: tempfile::tempfile_in(temp.path()).unwrap(),
        };
        let confirmation = KnownGood {
            settings: Settings {
                console: Console::SeriesX,
                ..Settings::default()
            },
            runtime_hash: "recorded binary".into(),
        };
        store.save(&Settings::default()).unwrap();
        store.save_good(&confirmation).unwrap();
        let loaded = store.good().unwrap().unwrap();
        assert_eq!(loaded.runtime_hash, confirmation.runtime_hash);
        assert!(loaded.settings.console == Console::SeriesX);
        assert!(store.load().unwrap().unwrap().console == Console::SeriesS);
    }

    #[test]
    fn refuses_case_insensitive_directory_overlap() {
        assert!(separate(Path::new(r"E:\Cache"), Path::new(r"e:\CACHE\save")).is_err());
        assert!(separate(Path::new(r"E:\Cache"), Path::new(r"E:\Cache.backup")).is_ok());
    }

    #[test]
    fn clear_requires_marker_and_preserves_images_and_saves() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let cache = root.join("cache");
        let data = root.join("data");
        let game = root.join("game");
        let logs = root.join("logs");
        for p in [
            cache.join("shaders"),
            cache.join("images"),
            data.clone(),
            game.clone(),
            logs.clone(),
        ] {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(data.join("save"), b"keep").unwrap();
        let layout = Layout {
            paths: Paths {
                game_dir: game,
                data_dir: data.clone(),
                cache_dir: cache.clone(),
            },
            title: PathBuf::new(),
            logs,
            cache_free: 0,
            data_free: 0,
            managed_cache: false,
        };
        assert!(clear_cache(&layout, CacheKind::Both).is_err());
        fs::write(cache.join(MANAGED), MARKER).unwrap();
        clear_cache(&layout, CacheKind::Both).unwrap();
        assert!(!cache.join("shaders").exists());
        assert!(cache.join("images").exists());
        assert_eq!(fs::read(data.join("save")).unwrap(), b"keep");
    }
}
