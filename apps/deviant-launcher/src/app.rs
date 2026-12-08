use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use anyhow::Result;
use eframe::egui::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use victory_gpu::capabilities::Hardware;

use crate::{
    platform::{self, Dialog},
    runtime::{self, Execution, Job, Logs, Prepared},
    storage::{self, Behavior, CacheStats, Console, KnownGood, Preset, Settings, Store},
    style::*,
};

#[path = "settings.rs"]
mod settings_view;
#[path = "views.rs"]
mod views;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Settings,
    Storage,
    System,
    Diagnostics,
}

impl Page {
    const ALL: [Self; 5] = [
        Self::Home,
        Self::Settings,
        Self::Storage,
        Self::System,
        Self::Diagnostics,
    ];

    fn description(self) -> (&'static str, &'static str, Icon) {
        match self {
            Self::Home => ("Home", "Главная", Icon::Home),
            Self::Settings => ("Settings", "Настройки", Icon::Settings),
            Self::Storage => ("Storage", "Хранилище", Icon::Cache),
            Self::System => ("System", "Система", Icon::Chip),
            Self::Diagnostics => ("Diagnostics", "Диагностика", Icon::Log),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Runtime,
    Game,
    Cache,
    Data,
    Logs,
}

impl Field {
    fn value(self, settings: &Settings) -> &Path {
        match self {
            Self::Runtime => &settings.runtime,
            Self::Game => &settings.paths.game_dir,
            Self::Cache => &settings.paths.cache_dir,
            Self::Data => &settings.paths.data_dir,
            Self::Logs => &settings.logs,
        }
    }
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Runtime => ("Runtime executable", "Исполняемый файл runtime"),
            Self::Game => ("Game package", "Папка игры"),
            Self::Cache => ("Cache directory", "Каталог кэша"),
            Self::Data => (
                "Persistent data and saves",
                "Постоянные данные и сохранения",
            ),
            Self::Logs => ("Log directory (optional)", "Каталог логов (необязательно)"),
        }
    }
    fn set(self, settings: &mut Settings, path: PathBuf) {
        *match self {
            Self::Runtime => &mut settings.runtime,
            Self::Game => &mut settings.paths.game_dir,
            Self::Cache => &mut settings.paths.cache_dir,
            Self::Data => &mut settings.paths.data_dir,
            Self::Logs => &mut settings.logs,
        } = path;
    }
}

enum Event {
    Hardware(Result<Hardware>, Option<String>, platform::SystemInfo),
    Auto(Vec<PathBuf>, Result<Settings>),
    Pick(Field, Result<Option<PathBuf>>),
    Import(Result<Option<storage::Paths>>),
    Ready(Result<Box<Prepared>>),
    Started(Job, Arc<Prepared>),
    Finished(Job, Result<Execution>),
    Cache(
        storage::Paths,
        PathBuf,
        Result<CacheStats>,
        Vec<storage::StorageDetail>,
    ),
    Backup(Result<Option<PathBuf>>),
    Clear(Result<()>),
    Releases(Result<Option<platform::Release>>),
    Export(Result<bool>),
}

#[derive(Clone, Copy)]
enum Work {
    Detect,
    Dialog,
    Validate,
    Run(Job),
    Clear,
}

impl Work {
    fn name(self, ru: bool) -> &'static str {
        match self {
            Self::Detect => tr(ru, "Finding local builds…", "Поиск локальных сборок…"),
            Self::Dialog => tr(ru, "Waiting for a file dialog…", "Ожидание выбора файла…"),
            Self::Validate => tr(ru, "Validating configuration…", "Проверка конфигурации…"),
            Self::Run(Job::Launch) => tr(ru, "Game process active", "Процесс игры запущен"),
            Self::Run(Job::Shaders) => tr(ru, "Precompiling shaders…", "Компиляция шейдеров…"),
            Self::Run(Job::Warm) => tr(ru, "Warming pipelines…", "Подготовка пайплайнов…"),
            Self::Clear => tr(ru, "Clearing shader cache…", "Очистка кэша шейдеров…"),
        }
    }
}

pub fn run() -> Result<()> {
    let store = Store::open()?;
    let mark = wordmark()?;
    let icon = window_icon(&mark);
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: ViewportBuilder::default()
            .with_icon(icon)
            .with_inner_size([1010.0, 710.0])
            .with_min_inner_size([590.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native(
        "deVIant Launcher",
        options,
        Box::new(move |cc| {
            let owner = cc
                .window_handle()
                .ok()
                .and_then(|handle| match handle.as_raw() {
                    RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
                    _ => None,
                })
                .unwrap_or(0);
            install(&cc.egui_ctx);
            let logo = cc
                .egui_ctx
                .load_texture("deVIant wordmark", mark, TextureOptions::LINEAR);
            Ok(Box::new(Launcher::new(store, logo, owner, &cc.egui_ctx)))
        }),
    )
    .map_err(|error| anyhow::anyhow!("{error}"))
}

struct Launcher {
    store: Store,
    settings: Settings,
    owner: isize,
    logo: TextureHandle,
    page: Page,
    first_run: bool,
    initial_error: Option<String>,
    error: Option<String>,
    stage: &'static str,
    activity: VecDeque<(String, bool)>,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    work: Option<Work>,
    work_since: Instant,
    gpu: Option<Result<Hardware>>,
    cpu: Option<String>,
    candidates: Vec<PathBuf>,
    prepared: Option<Arc<Prepared>>,
    known_diagnostics: Option<(PathBuf, bool)>,
    used: Option<(Job, Arc<Prepared>)>,
    last_exit: Option<Execution>,
    last_run: Option<storage::RunSummary>,
    launched_settings: Option<Settings>,
    good: Option<KnownGood>,
    undo: Option<Settings>,
    valid: bool,
    validate_at: Option<Instant>,
    file_check_at: Instant,
    cancel: Arc<AtomicBool>,
    system: Option<platform::SystemInfo>,
    about_open: bool,
    why: bool,
    auto_pending: bool,
    log_query: String,
    log_filter: u8,
    follow_log: bool,
    advanced_query: String,
    confirm_restore: bool,

    live: Logs,
    cache: Option<Result<CacheStats>>,
    storage_detail: Vec<storage::StorageDetail>,
    scanning: bool,
    checking_updates: bool,
    update_result: Option<Result<Option<platform::Release>>>,
    confirm_clear: bool,
    clear_kind: storage::CacheKind,
    restored_on_exit: bool,
}

impl Launcher {
    fn new(store: Store, logo: TextureHandle, owner: isize, ctx: &Context) -> Self {
        let (tx, rx) = mpsc::channel();
        let (settings, first_run, initial_error) = match store.load() {
            Ok(Some(settings)) => (settings, false, None),
            Ok(None) => (Settings::default(), true, None),
            Err(error) => (Settings::default(), true, Some(format!("{error:#}"))),
        };
        let good = store.good().ok().flatten();
        let last_run = store.last_run().ok().flatten();
        let mut this = Self {
            store,
            settings,
            owner,
            logo,
            page: Page::Home,
            first_run,
            initial_error,
            error: None,
            stage: "none",
            activity: VecDeque::new(),
            tx,
            rx,
            work: None,
            work_since: Instant::now(),
            gpu: None,
            cpu: None,
            candidates: Vec::new(),
            prepared: None,
            known_diagnostics: None,
            used: None,
            last_exit: None,
            last_run,
            launched_settings: None,
            good,
            undo: None,
            valid: false,
            validate_at: None,
            file_check_at: Instant::now(),
            cancel: Arc::new(AtomicBool::new(false)),
            system: None,
            about_open: false,
            why: false,
            auto_pending: false,
            log_query: String::new(),
            log_filter: 0,
            follow_log: true,
            advanced_query: String::new(),
            confirm_restore: false,

            live: Logs::default(),
            cache: None,
            storage_detail: Vec::new(),
            scanning: false,
            checking_updates: false,
            update_result: None,
            confirm_clear: false,
            clear_kind: storage::CacheKind::Both,
            restored_on_exit: false,
        };
        this.probe(ctx);
        this.detect(ctx, false);
        this
    }

    fn task(&self, ctx: &Context, operation: impl FnOnce() -> Event + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(operation());
            ctx.request_repaint();
        });
    }

    fn work(&mut self, work: Work) {
        self.work = Some(work);
        self.work_since = Instant::now();
        self.error = None;
    }

    fn record(&mut self, message: impl Into<String>, failed: bool) {
        let message = message.into();
        self.activity.retain(|(existing, _)| existing != &message);
        if self.activity.len() == 4 {
            self.activity.pop_front();
        }
        self.activity.push_back((message, failed));
    }

    fn fail(&mut self, phase: &'static str, error: anyhow::Error) {
        self.stage = phase;
        self.error = Some(format!("{error:#}"));
        self.record(
            tr(
                self.settings.russian,
                "Operation failed. See Diagnostics.",
                "Операция завершилась ошибкой. См. диагностику.",
            ),
            true,
        );
    }

    fn complete_paths(&self) -> bool {
        !self.settings.runtime.as_os_str().is_empty()
            && !self.settings.paths.game_dir.as_os_str().is_empty()
            && !self.settings.paths.cache_dir.as_os_str().is_empty()
            && !self.settings.paths.data_dir.as_os_str().is_empty()
    }

    fn invalidate(&mut self) {
        self.valid = false;
        self.cache = None;
        self.storage_detail.clear();
        self.validate_at = Some(Instant::now() + Duration::from_millis(450));
    }

    fn persist_preferences(&mut self) {
        self.validate_at = Some(Instant::now() + Duration::from_millis(450));
    }

    fn changed_path(&mut self, field: Field, path: PathBuf) {
        if field == Field::Runtime
            && path.is_file()
            && !self.settings.runtimes.contains(&path)
            && !path.as_os_str().is_empty()
        {
            self.settings.runtimes.push(path.clone());
        }
        field.set(&mut self.settings, path);
        self.invalidate();
    }

    fn apply_preset(&mut self, preset: Preset) {
        self.undo = Some(self.settings.clone());
        preset.apply(&mut self.settings);
        self.why = true;
        self.persist_preferences();
        self.record(
            format!(
                "{} {}",
                tr(self.settings.russian, "Preset", "Пресет"),
                preset.label()
            ),
            false,
        );
    }

    fn detect(&mut self, ctx: &Context, apply: bool) {
        self.auto_pending = apply;
        self.work(Work::Detect);
        self.task(ctx, || {
            Event::Auto(storage::find_runtimes(), storage::import_runtime_settings())
        });
    }

    fn tick(&mut self, ctx: &Context) {
        if self.work.is_some() {
            return;
        }
        let now = Instant::now();
        if self.validate_at.is_some_and(|at| now >= at) {
            self.validate_at = None;
            if self.settings.paths.cache_dir.as_os_str().is_empty()
                || self.settings.paths.data_dir.as_os_str().is_empty()
            {
                storage::recommend_storage(&mut self.settings, false);
            }
            if self.complete_paths() {
                self.validate(ctx);
            }
        }
        if now >= self.file_check_at {
            self.file_check_at = now + Duration::from_secs(3);
            if self.valid && self.prepared.as_ref().is_some_and(|p| p.changed()) {
                self.invalidate();
            }
        }
        ctx.request_repaint_after(
            self.validate_at
                .unwrap_or(self.file_check_at)
                .saturating_duration_since(now),
        );
    }

    fn probe(&mut self, ctx: &Context) {
        self.gpu = None;
        self.task(ctx, || {
            Event::Hardware(
                Hardware::probe().map_err(Into::into),
                platform::cpu(),
                platform::system_info(),
            )
        });
    }

    fn pick(&mut self, ctx: &Context, field: Field) {
        self.work(Work::Dialog);
        let owner = self.owner;
        self.task(ctx, move || {
            Event::Pick(
                field,
                platform::pick(
                    if field == Field::Runtime {
                        Dialog::Executable
                    } else {
                        Dialog::Directory
                    },
                    owner,
                ),
            )
        });
    }

    fn validate(&mut self, ctx: &Context) {
        self.work(Work::Validate);
        let settings = self.settings.clone();
        let root = self.store.root.clone();
        let previous = self.prepared.clone();
        self.task(ctx, move || {
            Event::Ready(runtime::prepare(&settings, &root, previous.as_deref()).map(Box::new))
        });
    }

    fn import_config(&mut self, ctx: &Context) {
        self.work(Work::Dialog);
        let owner = self.owner;
        self.task(ctx, move || {
            Event::Import(
                platform::pick(Dialog::Executable, owner)
                    .and_then(|path| path.as_deref().map(storage::import_file).transpose()),
            )
        });
    }

    fn refresh_cache(&mut self, ctx: &Context) {
        if self.scanning || self.settings.paths.cache_dir.as_os_str().is_empty() {
            return;
        }
        self.scanning = true;
        let paths = self.settings.paths.clone();
        let logs = self.settings.logs.clone();
        self.task(ctx, move || {
            let size = storage::cache_stats(&paths.cache_dir);
            let detail = storage::storage_details(&paths, &logs);
            Event::Cache(paths, logs, size, detail)
        });
    }

    fn backup(&mut self, ctx: &Context) {
        self.work(Work::Dialog);
        let owner = self.owner;
        let data = self.settings.paths.data_dir.clone();
        self.task(ctx, move || {
            Event::Backup(platform::pick(Dialog::Directory, owner).and_then(|path| {
                path.as_deref()
                    .map(|p| storage::backup_saves(&data, p))
                    .transpose()
            }))
        });
    }

    fn execute(&mut self, ctx: &Context, job: Job) {
        if !self.valid {
            return;
        }
        self.work(Work::Run(job));
        self.last_exit = None;
        self.used = None;
        self.cancel = Arc::new(AtomicBool::new(false));
        self.live = Logs::default();
        let cancel = self.cancel.clone();
        let logs = self.live.clone();
        let settings = self.settings.clone();
        if job == Job::Launch {
            self.launched_settings = Some(settings.clone());
        }
        let root = self.store.root.clone();
        let notify = self.tx.clone();
        let checked = self.prepared.clone();
        let adapter = self
            .gpu
            .as_ref()
            .and_then(|gpu| gpu.as_ref().ok())
            .map(runtime::hardware_summary)
            .unwrap_or_default();
        let context = ctx.clone();
        self.task(ctx, move || {
            let result =
                runtime::prepare(&settings, &root, checked.as_deref()).and_then(|prepared| {
                    let prepared = Arc::new(prepared);
                    let run = |operation| {
                        runtime::execute(&prepared, operation, &logs, &cancel, || {
                            let _ = notify.send(Event::Started(operation, prepared.clone()));
                            context.request_repaint();
                        })
                    };
                    let key = prepared.shader_key(&adapter);
                    let marker = prepared.shader_marker();
                    let cached = std::fs::read_to_string(&marker).is_ok_and(|v| v == key);
                    if job == Job::Launch
                        && settings.precompile
                        && prepared.build.shaders
                        && !cached
                    {
                        let compiled = run(Job::Shaders)?;
                        if !compiled.status.success() || compiled.cancelled {
                            return Ok(compiled);
                        }
                        if logs
                            .lock()
                            .unwrap()
                            .shader_summary
                            .is_some_and(|(_, refused)| refused.is_some())
                        {
                            storage::atomic(&marker, key.as_bytes())?;
                        }
                    }
                    let execution = run(job)?;
                    if job == Job::Shaders
                        && execution.status.success()
                        && !execution.cancelled
                        && logs
                            .lock()
                            .unwrap()
                            .shader_summary
                            .is_some_and(|(_, refused)| refused.is_some())
                    {
                        storage::atomic(&marker, key.as_bytes())?;
                    }
                    Ok(execution)
                });
            Event::Finished(job, result)
        });
    }

    fn receive(&mut self, ctx: &Context) {
        let ru = self.settings.russian;
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Hardware(result, cpu, system) => {
                    self.gpu = Some(result);
                    self.cpu = cpu;
                    self.system = Some(system);
                }
                Event::Auto(candidates, imported) => {
                    self.work = None;
                    if self.auto_pending {
                        self.apply_preset(Preset::Recommended);
                    }
                    if self.settings.runtime.as_os_str().is_empty()
                        && let Some(runtime) = candidates.first()
                    {
                        self.settings.runtime.clone_from(runtime);
                    }
                    self.candidates = candidates;
                    match imported {
                        Ok(imported) => {
                            for field in [Field::Game, Field::Cache, Field::Data] {
                                if field.value(&self.settings).as_os_str().is_empty() {
                                    field
                                        .set(&mut self.settings, field.value(&imported).to_owned());
                                }
                            }
                        }
                        Err(error) => self.fail("import", error),
                    }
                    storage::recommend_storage(&mut self.settings, self.auto_pending);
                    self.auto_pending = false;
                    self.invalidate();
                }
                Event::Pick(field, result) => {
                    self.work = None;
                    match result {
                        Ok(Some(path)) => {
                            self.changed_path(field, path);
                        }
                        Ok(None) => {}
                        Err(error) => self.fail("dialog", error),
                    }
                }
                Event::Import(result) => {
                    self.work = None;
                    match result {
                        Ok(Some(paths)) => {
                            self.undo = Some(self.settings.clone());
                            self.settings.paths = paths;
                            storage::recommend_storage(&mut self.settings, false);
                            self.invalidate();
                        }
                        Ok(None) => {}
                        Err(error) => self.fail("import", error),
                    }
                }
                Event::Ready(result) => {
                    self.work = None;
                    match result {
                        Ok(prepared) => {
                            if let Err(error) = self.store.save(&self.settings) {
                                self.fail("settings", error);
                                continue;
                            }
                            self.initial_error = None;
                            self.first_run = false;
                            self.stage = "validated";
                            self.known_diagnostics = prepared
                                .build
                                .diagnostics
                                .map(|diag| (self.settings.runtime.clone(), diag));
                            self.prepared = Some(Arc::from(prepared));
                            self.valid = true;
                            if self.cache.is_none() {
                                self.refresh_cache(ctx);
                            }
                        }
                        Err(error) => {
                            self.valid = false;
                            self.fail("validation", error);
                        }
                    }
                }
                Event::Started(job, prepared) => {
                    self.work = Some(Work::Run(job));
                    self.prepared = Some(prepared.clone());
                    self.used = Some((job, prepared));
                    if job == Job::Launch
                        && let Err(error) = self.store.save(&self.settings)
                    {
                        self.fail("settings", error);
                    }
                    self.stage = "running";
                    self.record(
                        tr(ru, "Runtime process started.", "Процесс runtime запущен."),
                        false,
                    );
                    if job == Job::Launch && self.settings.behavior == Behavior::Minimize {
                        self.restored_on_exit = true;
                        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                    }
                }
                Event::Finished(job, result) => {
                    self.work = None;
                    if self.restored_on_exit {
                        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                        self.restored_on_exit = false;
                    }
                    match result {
                        Ok(exit) => {
                            self.stage = if exit.status.success() {
                                "exited"
                            } else {
                                "runtime-exit"
                            };
                            let exception = self.live.lock().unwrap().exception;
                            let actual_launch = self
                                .used
                                .as_ref()
                                .is_some_and(|(active, _)| *active == Job::Launch);
                            let failed =
                                (!exit.status.success() || exception.is_some()) && !exit.cancelled;
                            if failed {
                                self.error = Some(format!(
                                    "{} {}",
                                    tr(ru, "Runtime exited with", "Код завершения runtime"),
                                    exit.status
                                ));
                                self.page = Page::Home;
                            }
                            if job == Job::Launch && (actual_launch || failed) {
                                let result = storage::RunSummary {
                                    code: exit.status.code().unwrap_or(-1),
                                    seconds: exit.elapsed.as_secs_f64(),
                                    exception,
                                    failed,
                                };
                                if let Err(error) = self.store.save_run(&result) {
                                    self.fail("settings", error);
                                }
                                self.last_run = Some(result);
                            }
                            let label = if exit.cancelled {
                                tr(ru, "Cancelled", "Отменено")
                            } else {
                                job.name()
                            };
                            self.record(
                                format!("{label} · {:.1} s", exit.elapsed.as_secs_f32()),
                                failed,
                            );
                            self.last_exit = Some(exit);
                        }
                        Err(error) => {
                            self.fail("launch", error);
                            self.page = Page::Home;
                        }
                    }
                    self.refresh_cache(ctx);
                }
                Event::Cache(paths, logs, result, detail) => {
                    self.scanning = false;
                    if paths == self.settings.paths && logs == self.settings.logs {
                        self.cache = Some(result);
                        self.storage_detail = detail;
                    }
                }
                Event::Backup(result) => {
                    self.work = None;
                    match result {
                        Ok(Some(path)) => self.record(
                            format!(
                                "{} {}",
                                tr(ru, "Backup saved in", "Резервная копия сохранена в"),
                                path.display()
                            ),
                            false,
                        ),
                        Ok(None) => {}
                        Err(error) => self.fail("backup", error),
                    }
                }
                Event::Clear(result) => {
                    self.work = None;
                    self.cache = None;
                    match result {
                        Ok(()) => self.record(
                            tr(
                                ru,
                                "Shader and pipeline caches cleared.",
                                "Кэши шейдеров и пайплайнов очищены.",
                            ),
                            false,
                        ),
                        Err(error) => self.fail("cache-clear", error),
                    }
                    self.refresh_cache(ctx);
                }
                Event::Releases(result) => {
                    self.checking_updates = false;
                    self.update_result = Some(result);
                }
                Event::Export(result) => {
                    self.work = None;
                    match result {
                        Ok(true) => self.record(
                            tr(
                                ru,
                                "Public report exported.",
                                "Публичный отчёт экспортирован.",
                            ),
                            false,
                        ),
                        Ok(false) => {}
                        Err(error) => self.fail("report", error),
                    }
                }
            }
        }
    }

    fn ready(&self) -> bool {
        self.valid
            && self.preset_allowed(self.settings.preset)
            && self.work.is_none()
            && (self.gpu.as_ref().is_some_and(Result::is_ok) || self.warp())
            && std::arch::is_x86_feature_detected!("avx2")
    }

    fn preset_allowed(&self, preset: Preset) -> bool {
        let gpu = self.gpu.as_ref().and_then(|g| g.as_ref().ok());
        match preset {
            Preset::NativeHardware => {
                gpu.is_some_and(|g| g.native_mesh && g.barycentrics == Some(true))
            }
            Preset::Performance => {
                gpu.is_some_and(|g| g.vendor_id == 0x10de && g.name.contains("GTX 1070"))
                    && self.prepared.as_ref().is_some_and(|p| {
                        p.same_revision(runtime::COMMIT)
                            || p.build.commit.as_deref()
                                == Some("73cd0feb7882902bfa2506e4fb3564e8a7be7a66")
                    })
            }
            _ => true,
        }
    }

    fn confirm_gameplay(&mut self) {
        if let Some((Job::Launch, p)) = &self.used
            && let Some(settings) = self.launched_settings.clone()
            && self.live.lock().unwrap().renderer_ready
        {
            let good = KnownGood {
                settings,
                runtime_hash: p.build.hash.clone(),
            };
            match self.store.save_good(&good) {
                Ok(()) => self.good = Some(good),
                Err(error) => self.fail("settings", error),
            }
        }
    }

    fn warp(&self) -> bool {
        self.prepared.as_ref().is_some_and(|p| {
            p.overrides
                .get("VICTORY_D3D12_WARP")
                .is_some_and(|v| v == "1")
        })
    }

    fn status(&self) -> (&'static str, Color32) {
        let ru = self.settings.russian;
        if let Some(work) = self.work {
            if matches!(work, Work::Run(Job::Launch))
                && self.live.lock().unwrap().running_pid.is_none()
            {
                return (tr(ru, "Starting game…", "Запуск игры…"), AMBER);
            }
            return (work.name(ru), AMBER);
        }
        if !self.valid && self.error.is_some() {
            return (
                tr(ru, "Check configuration", "Проверьте конфигурацию"),
                ERROR,
            );
        }
        if self.ready() {
            (tr(ru, "Ready to launch", "Готово к запуску"), GREEN)
        } else {
            (tr(ru, "Setup required", "Требуется настройка"), MUTED)
        }
    }
}

fn tr(ru: bool, english: &'static str, russian: &'static str) -> &'static str {
    if ru { russian } else { english }
}

fn path_text(path: &Path) -> String {
    path.display().to_string()
}

fn primary(text: &str) -> Button<'_> {
    Button::new(RichText::new(text).strong().color(Color32::WHITE))
        .fill(Color32::from_rgb(181, 0, 76))
        .stroke(Stroke::new(1.0_f32, PINK))
        .min_size(vec2(132.0, 37.0))
}

fn status_line(ui: &mut Ui, status: &str, color: Color32) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(8.0, 12.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.2, color);
        ui.label(RichText::new(status).color(color).size(12.0));
    });
}
