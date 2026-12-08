use super::*;

impl Launcher {
    pub(super) fn path_row(&mut self, ui: &mut Ui, ctx: &Context, field: Field, idle: bool) {
        let ru = self.settings.russian;
        let (en, rus) = field.label();
        ui.push_id(field as u8, |ui| {
            let inline = ui.available_width() >= 570.0;
            if !inline {
                ui.strong(tr(ru, en, rus));
            }
            ui.horizontal(|ui| {
                if inline {
                    ui.add_sized(
                        [139.0, 27.0],
                        Label::new(tr(ru, en, rus)).halign(Align::Min).truncate(),
                    );
                }
                let mut value = path_text(field.value(&self.settings));
                let editor = TextEdit::singleline(&mut value)
                    .hint_text(tr(
                        ru,
                        "Choose or enter a path",
                        "Выберите или введите путь",
                    ))
                    .desired_width((ui.available_width() - 105.0).max(85.0));
                if ui.add_enabled(idle, editor).changed() {
                    self.changed_path(field, PathBuf::from(value));
                }
                if ui
                    .add_enabled(idle, Button::new(tr(ru, "Browse…", "Обзор…")))
                    .clicked()
                {
                    self.pick(ctx, field);
                }
            });
        });
    }

    pub(super) fn runtime_choice(&mut self, ui: &mut Ui, idle: bool) {
        let ru = self.settings.russian;
        let mut paths = self.candidates.clone();
        for path in &self.settings.runtimes {
            if !paths.contains(path) {
                paths.push(path.clone());
            }
        }
        let mut selected = None;
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(idle && !paths.is_empty(), |ui| {
                ComboBox::from_id_salt("local-runtime")
                    .selected_text(tr(
                        ru,
                        "Detected & saved builds",
                        "Найденные и сохранённые сборки",
                    ))
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for path in paths {
                            let date = path
                                .metadata()
                                .ok()
                                .and_then(|m| m.modified().ok())
                                .map(platform::local_date)
                                .unwrap_or_default();
                            if ui
                                .selectable_label(
                                    path == self.settings.runtime,
                                    format!("{} · {date}", path.display()),
                                )
                                .clicked()
                            {
                                selected = Some(path);
                            }
                        }
                    });
            });
            if let Some(p) = &self.prepared {
                ui.label(tr(ru, "Build details", "Сведения о сборке"))
                    .on_hover_text(format!(
                        "{}
{}
BLAKE3 {}",
                        p.executable.display(),
                        platform::local_date(p.modified()),
                        p.build.hash
                    ));
            }
        });
        if let Some(path) = selected {
            self.changed_path(Field::Runtime, path);
        }
    }

    pub(super) fn settings(&mut self, ui: &mut Ui, ctx: &Context, busy: bool) {
        let ru = self.settings.russian;
        ui.heading(RichText::new(tr(ru, "Settings", "Настройки")).strong());
        caption(
            ui,
            tr(
                ru,
                "Valid changes save automatically.",
                "Корректные изменения сохраняются автоматически.",
            ),
        );
        card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(tr(ru, "Launch preset", "Пресет запуска"));
                let mut selected = None;
                ui.add_enabled_ui(!busy, |ui| {
                    ComboBox::from_id_salt("preset")
                        .selected_text(self.settings.preset.label())
                        .show_ui(ui, |ui| {
                            for preset in Preset::ALL {
                                if ui
                                    .add_enabled(
                                        self.preset_allowed(preset),
                                        Button::selectable(
                                            preset == self.settings.preset,
                                            preset.label(),
                                        ),
                                    )
                                    .clicked()
                                {
                                    selected = Some(preset);
                                }
                            }
                        });
                });
                if let Some(preset) = selected {
                    self.apply_preset(preset);
                }
                if ui
                    .add_enabled(
                        !busy,
                        Button::new(tr(ru, "Reset to Recommended", "Сбросить к Recommended")),
                    )
                    .clicked()
                {
                    self.apply_preset(Preset::Recommended);
                }
            });
            caption(
                ui,
                match self.settings.preset {
                    Preset::Recommended => tr(
                        ru,
                        "Series S with automatic hardware paths.",
                        "Series S с автоматическим выбором графического пути.",
                    ),
                    Preset::Compatibility => tr(
                        ru,
                        "Series S and clean runtime defaults. Gameplay compatibility depends on the system.",
                        "Series S и штатные параметры runtime. Игровая совместимость зависит от системы.",
                    ),
                    Preset::Performance => tr(
                        ru,
                        "Verified Pascal shader settings: WIDE loads and NVIDIA float mask.",
                        "Проверенные настройки Pascal: WIDE Loads и маска float для NVIDIA.",
                    ),
                    Preset::NativeHardware => tr(
                        ru,
                        "Hardware mesh shaders and barycentrics when the runtime selects them.",
                        "Аппаратные mesh shaders и барицентрики при выборе runtime.",
                    ),
                    Preset::Custom => tr(
                        ru,
                        "Your console profile and manual overrides.",
                        "Ваш профиль консоли и ручные параметры.",
                    ),
                },
            );
        });
        CollapsingHeader::new(tr(ru, "Graphics & console", "Графика и консоль"))
            .show(ui, |ui| self.graphics(ui, busy));
        card(ui, |ui| {
            ui.add_enabled_ui(!busy, |ui| {
                let previous = (
                    self.settings.russian,
                    self.settings.behavior,
                    self.settings.advanced,
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr(ru, "Language", "Язык"));
                    ComboBox::from_id_salt("language")
                        .selected_text(if ru { "Русский" } else { "English" })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.settings.russian, false, "English");
                            ui.selectable_value(&mut self.settings.russian, true, "Русский");
                        });
                    ui.checkbox(&mut self.settings.advanced, "Advanced Mode");
                    let mut minimize = self.settings.behavior == Behavior::Minimize;
                    if ui
                        .checkbox(
                            &mut minimize,
                            tr(ru, "Minimize during gameplay", "Сворачивать во время игры"),
                        )
                        .changed()
                    {
                        self.settings.behavior = if minimize {
                            Behavior::Minimize
                        } else {
                            Behavior::KeepOpen
                        };
                    }
                });
                if previous
                    != (
                        self.settings.russian,
                        self.settings.behavior,
                        self.settings.advanced,
                    )
                {
                    self.persist_preferences();
                }
            });
        });
        if self.settings.advanced {
            self.advanced(ui, busy);
        }
        self.releases(ui, ctx);
        if ui
            .add_enabled(
                !busy,
                Button::new(tr(
                    ru,
                    "Import victory.toml…",
                    "Импортировать victory.toml…",
                )),
            )
            .clicked()
        {
            self.import_config(ctx);
        }
    }

    pub(super) fn restore_dialog(&mut self, ctx: &Context, busy: bool) {
        let ru = self.settings.russian;
        let mut open = true;
        Window::new(tr(
            ru,
            "Restore gameplay configuration",
            "Восстановление игровой конфигурации",
        ))
        .open(&mut open)
        .collapsible(false)
        .default_width(420.0)
        .show(ctx, |ui| {
            let Some(good) = self.good.clone() else {
                return;
            };
            caption(ui, format!("BLAKE3 {}", good.runtime_hash));
            if let Some(p) = &self.prepared
                && p.build.hash != good.runtime_hash
            {
                ui.colored_label(
                    AMBER,
                    tr(
                        ru,
                        "The runtime binary differs from the confirmed build.",
                        "Бинарник отличается от проверенной сборки.",
                    ),
                );
            }
            for field in [
                Field::Game,
                Field::Runtime,
                Field::Cache,
                Field::Data,
                Field::Logs,
            ] {
                if field.value(&self.settings) != field.value(&good.settings) {
                    let (en, rus) = field.label();
                    key_value(ui, tr(ru, en, rus), path_text(field.value(&good.settings)));
                }
            }
            if self.settings.console != good.settings.console {
                ui.label(good.settings.console.label());
            }
            if self.settings.preset != good.settings.preset {
                ui.label(good.settings.preset.label());
            }
            let keys = self
                .settings
                .overrides
                .keys()
                .chain(good.settings.overrides.keys())
                .collect::<std::collections::BTreeSet<_>>();
            for key in keys {
                let before = self.settings.overrides.get(key);
                let after = good.settings.overrides.get(key);
                if before != after {
                    key_value(
                        ui,
                        key,
                        format!(
                            "{} → {}",
                            before.map_or("Auto", String::as_str),
                            after.map_or("Auto", String::as_str)
                        ),
                    );
                }
            }
            if ui
                .add_enabled(!busy, primary(tr(ru, "Restore", "Восстановить")))
                .clicked()
            {
                self.undo = Some(self.settings.clone());
                self.settings = good.settings;
                self.invalidate();
                self.confirm_restore = false;
            }
        });
        self.confirm_restore &= open;
    }

    fn releases(&mut self, ui: &mut Ui, ctx: &Context) {
        let ru = self.settings.russian;
        card(ui, |ui| {
            ui.strong(tr(ru, "Updates", "Обновления"));
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !self.checking_updates,
                        Button::new(tr(ru, "Check GitHub Releases", "Проверить GitHub Releases")),
                    )
                    .clicked()
                {
                    self.checking_updates = true;
                    self.update_result = None;
                    self.task(ctx, || Event::Releases(platform::check_releases()));
                }
                ui.hyperlink_to("GitHub Releases ↗", platform::RELEASES);
                if self.checking_updates {
                    ui.spinner();
                }
            });
            if let Some(result) = &self.update_result {
                match result {
                    Ok(Some(release)) => {
                        let state = match release.newer {
                            Some(true) => tr(ru, "Newer release", "Доступен новый релиз"),
                            Some(false) => tr(ru, "No newer version", "Более новой версии нет"),
                            None => tr(
                                ru,
                                "Version could not be compared",
                                "Не удалось сравнить версии",
                            ),
                        };
                        ui.label(format!(
                            "{state} · {}{}",
                            release.tag,
                            if release.prerelease {
                                " · Pre-release"
                            } else {
                                ""
                            }
                        ));
                    }
                    Ok(None) => {
                        caption(ui, tr(ru, "No public releases.", "Публичных релизов нет."));
                    }
                    Err(error) => {
                        ui.colored_label(ERROR, error.to_string());
                    }
                }
            }
        });
    }

    fn advanced(&mut self, ui: &mut Ui, busy: bool) {
        let ru = self.settings.russian;
        ui.add_space(6.0);
        ui.strong(tr(ru, "Runtime overrides", "Переопределения runtime"));
        ui.add(TextEdit::singleline(&mut self.advanced_query).hint_text(tr(
            ru,
            "Filter parameters",
            "Поиск параметров",
        )));
        let diagnostics = self
            .known_diagnostics
            .as_ref()
            .is_some_and(|(path, supported)| *supported && *path == self.settings.runtime);
        let query = self.advanced_query.to_lowercase();
        let mut changed = false;
        for spec in runtime::OPTIONS
            .iter()
            .filter(|s| s.name != runtime::WINDOW_LIMIT)
        {
            let description = if ru { spec.ru } else { spec.en };
            if !query.is_empty()
                && !spec.name.to_lowercase().contains(&query)
                && !description.to_lowercase().contains(&query)
            {
                continue;
            }
            ui.separator();
            ui.push_id(spec.name, |ui| {
                let old = self
                    .settings
                    .overrides
                    .get(spec.name)
                    .cloned()
                    .unwrap_or_default();
                let mut current = old.clone();
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(spec.name).monospace().strong())
                        .on_hover_text(description);
                    caption(
                        ui,
                        format!(
                            "{} · {}",
                            if old.is_empty() { "runtime" } else { "custom" },
                            spec.default
                        ),
                    );
                    if spec.experimental {
                        ui.colored_label(AMBER, tr(ru, "Experimental", "Эксперимент"));
                    }
                    ui.add_enabled_ui(
                        !busy && (!spec.diagnostics || diagnostics || !old.is_empty()),
                        |ui| {
                            if spec.values.is_empty() {
                                ui.add_enabled(
                                    diagnostics,
                                    TextEdit::singleline(&mut current)
                                        .hint_text("2:Enter")
                                        .desired_width(185.0),
                                );
                            } else {
                                ComboBox::from_id_salt("value")
                                    .selected_text(if old.is_empty() { "Auto" } else { &old })
                                    .width(65.0)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut current, String::new(), "Auto");
                                        if !spec.diagnostics || diagnostics {
                                            for &value in spec.values {
                                                ui.selectable_value(
                                                    &mut current,
                                                    value.into(),
                                                    value,
                                                );
                                            }
                                        }
                                    });
                            }
                            if !old.is_empty()
                                && ui.small_button(tr(ru, "Reset", "Сброс")).clicked()
                            {
                                current.clear();
                            }
                        },
                    );
                });
                caption(ui, description);
                if current != old {
                    if current.is_empty() {
                        self.settings.overrides.remove(spec.name);
                    } else {
                        self.settings.overrides.insert(spec.name.into(), current);
                    }
                    changed = true;
                }
            });
        }
        if changed {
            self.settings.preset = Preset::Custom;
            self.persist_preferences();
        }
    }

    pub(super) fn diagnostics(&mut self, ui: &mut Ui, ctx: &Context) {
        let ru = self.settings.russian;
        ui.heading(RichText::new(tr(ru, "Diagnostics", "Диагностика")).strong());
        if let Some(error) = &self.error {
            ui.colored_label(ERROR, error);
            caption(
                ui,
                tr(
                    ru,
                    "The actual cause is shown only when the runtime identifies it.",
                    "Причина указывается, когда её установил runtime.",
                ),
            );
        }
        let config = self
            .used
            .as_ref()
            .map(|(_, p)| p.clone())
            .or_else(|| self.prepared.clone());
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(tr(
                    ru,
                    "Copy report for GitHub",
                    "Скопировать отчёт для GitHub",
                ))
                .clicked()
            {
                ctx.copy_text(self.public_report());
            }
            if ui
                .add_enabled(
                    config.is_some(),
                    Button::new(tr(ru, "Copy launch command", "Скопировать команду запуска")),
                )
                .clicked()
                && let Some(p) = &config
            {
                ctx.copy_text(p.powershell());
            }
            if ui
                .add_enabled(
                    self.work.is_none(),
                    Button::new(tr(ru, "Export report…", "Экспортировать отчёт…")),
                )
                .clicked()
            {
                let report = self.public_report();
                let owner = self.owner;
                self.work(Work::Dialog);
                self.task(ctx, move || {
                    Event::Export((|| {
                        let Some(path) = platform::pick(Dialog::Report, owner)? else {
                            return Ok(false);
                        };
                        victory_core::ensure_outside_repo(&path)?;
                        storage::atomic(&path, report.as_bytes())?;
                        Ok(true)
                    })())
                });
            }
            if ui
                .add_enabled(
                    config.is_some(),
                    Button::new(tr(ru, "Open logs", "Открыть логи")),
                )
                .clicked()
                && let Some(p) = &config
                && let Err(error) = platform::open_folder(&p.layout.logs)
            {
                self.fail("log-folder", error);
            }
        });
        if let Some(exit) = &self.last_exit {
            ui.label(format!(
                "{} · {:.1} s",
                exit.status,
                exit.elapsed.as_secs_f32()
            ));
            if exit.log_failed {
                ui.colored_label(
                    ERROR,
                    tr(
                        ru,
                        "Writing the local log failed.",
                        "Ошибка записи локального лога.",
                    ),
                );
            }
        }
        let (lines, exception, title_exit, renderer_ready) = {
            let live = self.live.lock().unwrap();
            let query = self.log_query.to_lowercase();
            let lines = live
                .lines
                .iter()
                .filter(|line| self.log_filter == 0 || severity(line) == self.log_filter)
                .filter(|line| query.is_empty() || line.to_lowercase().contains(&query))
                .cloned()
                .collect::<Vec<_>>();
            (lines, live.exception, live.title_exit, live.renderer_ready)
        };
        if let Some(code) = exception {
            ui.colored_label(
                ERROR,
                format!(
                    "{} 0x{code:08X}",
                    tr(ru, "Unhandled exception", "Необработанное исключение")
                ),
            );
        }
        if let Some(code) = title_exit {
            caption(
                ui,
                format!(
                    "{} {code}",
                    tr(ru, "Title exit code", "Код завершения игры")
                ),
            );
        }
        if renderer_ready
            && self
                .used
                .as_ref()
                .is_some_and(|(job, _)| *job == Job::Launch)
            && ui
                .button(tr(
                    ru,
                    "Confirm I reached gameplay",
                    "Подтвердить выход в геймплей",
                ))
                .clicked()
        {
            self.confirm_gameplay();
        }
        if self.good.is_some()
            && ui
                .link(tr(
                    ru,
                    "Compare with confirmed gameplay configuration",
                    "Сравнить с рабочей конфигурацией",
                ))
                .clicked()
        {
            self.confirm_restore = true;
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.add(TextEdit::singleline(&mut self.log_query).hint_text(tr(
                ru,
                "Search recent lines",
                "Поиск по последним строкам",
            )));
            for (index, label) in [tr(ru, "All", "Все"), "INFO", "WARN", "ERROR"]
                .into_iter()
                .enumerate()
            {
                ui.selectable_value(&mut self.log_filter, index as u8, label);
            }
            ui.checkbox(&mut self.follow_log, tr(ru, "Follow", "Автопрокрутка"));
        });
        ScrollArea::vertical()
            .id_salt("live")
            .max_height(280.0)
            .stick_to_bottom(self.follow_log)
            .show_rows(ui, 18.0, lines.len(), |ui, rows| {
                for line in &lines[rows] {
                    let color = match severity(line) {
                        2 => AMBER,
                        3 => ERROR,
                        _ => TEXT,
                    };
                    ui.add(Label::new(RichText::new(line).monospace().color(color)).truncate())
                        .on_hover_text(line);
                }
            });
        if lines.is_empty() {
            caption(
                ui,
                tr(ru, "No matching lines.", "Подходящих строк пока нет."),
            );
        }
        if matches!(self.work, Some(Work::Run(_))) {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if let Some(p) = config {
            CollapsingHeader::new(tr(
                ru,
                "Effective configuration · local only",
                "Применённая конфигурация · локально",
            ))
            .show(ui, |ui| {
                key_value(ui, "Runtime", path_text(&p.executable));
                key_value(ui, "BLAKE3", p.build.hash.as_str());
                key_value(
                    ui,
                    tr(ru, "Working directory", "Рабочая папка"),
                    path_text(&p.cwd()),
                );
                caption(
                    ui,
                    format!(
                        "{} · {} B",
                        p.title_build.as_deref().unwrap_or("—"),
                        p.title_bytes
                    ),
                );
                ui.label(RichText::new(p.env_display()).monospace());
            });
        }
    }

    fn public_report(&self) -> String {
        let mut text = format!(
            "# deVIant diagnostics\n\nLauncher: {} ({})\nStage: {}\nAVX2: {}\n",
            env!("CARGO_PKG_VERSION"),
            runtime::COMMIT.unwrap_or("unknown"),
            self.stage,
            std::arch::is_x86_feature_detected!("avx2")
        );
        if let Some(cpu) = &self.cpu {
            let _ = writeln!(text, "CPU: {cpu}");
        }
        if let Some(Ok(hw)) = &self.gpu {
            let _ = writeln!(text, "GPU: {}", runtime::hardware_summary(hw));
        }
        if let Some((job, config)) = &self.used {
            let _ = writeln!(
                text,
                "Runtime: {}\nRuntime commit: {}\nDiagnostics build: {:?}\nOperation: {}\nConsole: {}",
                config.build.version.as_deref().unwrap_or("unknown"),
                config.build.commit.as_deref().unwrap_or("unknown"),
                config.build.diagnostics,
                job.name(),
                config.console.arg()
            );
            let _ = writeln!(
                text,
                "Title bytes: {}\nTitle BLAKE3: {}",
                config.title_bytes,
                config.title_hash.as_deref().unwrap_or("unknown")
            );
            let _ = writeln!(
                text,
                "VICTORY_CONFIG=<launcher-generated>\nVICTORY_GAME_DIR=<game>\nVICTORY_CACHE_DIR=<cache>\nVICTORY_DATA_DIR=<data>\nVICTORY_D3D12_WARP={}",
                config
                    .overrides
                    .get("VICTORY_D3D12_WARP")
                    .map_or("0", String::as_str)
            );
            for (key, value) in config
                .overrides
                .iter()
                .filter(|(k, _)| *k != "VICTORY_D3D12_WARP")
            {
                let _ = writeln!(text, "{key}={value}");
            }
            let _ = writeln!(text, "Runtime BLAKE3: {}", config.build.hash);
            let live = self.live.lock().unwrap();
            let _ = writeln!(
                text,
                "D3D12 device reported ready: {}\nRuntime error lines: {}",
                live.renderer_ready, live.error_lines
            );
            if let Some(code) = live.exception {
                let _ = writeln!(text, "Unhandled exception: 0x{code:08X}");
            }
            if let Some(code) = live.title_exit {
                let _ = writeln!(text, "Title exit code: {code}");
            }
        }
        if let Some(exit) = &self.last_exit {
            let _ = writeln!(
                text,
                "Exit: {} · {:.1} s",
                exit.status,
                exit.elapsed.as_secs_f32()
            );
        }
        text
    }

    pub(super) fn about(&self, ui: &mut Ui) {
        let ru = self.settings.russian;
        card(ui, |ui| {
            ui.heading("Xbox Series Compatibility Layer");
            caption(
                ui,
                tr(
                    ru,
                    "Experimental Pre-release",
                    "Экспериментальный предварительный выпуск",
                ),
            );
            ui.separator();
            key_value(
                ui,
                tr(ru, "LAUNCHER VERSION", "ВЕРСИЯ ЛАУНЧЕРА"),
                env!("CARGO_PKG_VERSION"),
            );
            key_value(ui, "GIT COMMIT", runtime::COMMIT.unwrap_or("—"));
            ui.label(tr(ru, "deVIant is a fork of VIctory focused on graphics compatibility and performance. Thanks to Marvisak and the upstream contributors.",
                "deVIant — форк VIctory, ориентированный на графическую совместимость и производительность. Спасибо Marvisak и разработчикам upstream."));
            ui.horizontal_wrapped(|ui| {
                ui.hyperlink_to("deVIant ↗", platform::REPOSITORY);
                ui.hyperlink_to("VIctory ↗", "https://github.com/Marvisak/VIctory");
                ui.hyperlink_to(
                    tr(ru, "Documentation ↗", "Документация ↗"),
                    "https://github.com/DanShag/deVIant/blob/main/docs/deviant-launcher.md",
                );
                ui.hyperlink_to(
                    "GPL-3.0-or-later ↗",
                    "https://github.com/DanShag/deVIant/blob/main/LICENSE",
                );
            });
        });
    }
}

fn severity(line: &str) -> u8 {
    if line.contains(" ERROR ")
        || line.starts_with("[stderr] Error:")
        || line.contains("VIctory: unhandled exception")
    {
        3
    } else if line.contains(" WARN ") {
        2
    } else {
        1
    }
}
