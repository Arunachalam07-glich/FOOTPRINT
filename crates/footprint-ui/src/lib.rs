//! FOOTPRINT native desktop UI (Slint).
//! Read-only monitoring front-end over the existing Rust backend crates.

pub mod monitor;
pub mod native;
pub mod theme;

slint::include_modules!();

use monitor::{Command, ProcRow, UiState};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use theme::{ThemeFile, ThemeSpec};

struct AppShared {
    theme_file: RefCell<ThemeFile>,
    ui_state: RefCell<Option<UiState>>,
    process_filter: RefCell<String>,
    hwnd: Cell<Option<isize>>,
    commands: RefCell<Sender<Command>>,
}

fn rgb(hex: &str) -> (u8, u8, u8) {
    theme::parse_hex(hex).unwrap_or((124, 140, 255))
}

fn col(c: (u8, u8, u8), a: f32) -> slint::Color {
    slint::Color::from_argb_f32(
        a.clamp(0.0, 1.0),
        c.0 as f32 / 255.0,
        c.1 as f32 / 255.0,
        c.2 as f32 / 255.0,
    )
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1_073_741_824.0)
}

fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_048_576.0)
}

fn backdrop_index(choice: &str) -> i32 {
    match choice {
        "mica" => 1,
        "acrylic" => 2,
        "off" => 3,
        _ => 0,
    }
}

fn backdrop_name(index: i32) -> &'static str {
    match index {
        1 => "mica",
        2 => "acrylic",
        3 => "off",
        _ => "auto",
    }
}

fn apply_theme_colors(ui: &App, spec: &ThemeSpec, backdrop_choice: &str) {
    let t = ui.global::<Theme>();
    let bg = rgb(&spec.background);
    let bg2 = rgb(&spec.background2);
    let panel = rgb(&spec.panel);
    let accent = rgb(&spec.accent);
    let accent2 = rgb(&spec.accent2);
    let text = rgb(&spec.text);
    let glass = spec.glass.clamp(0.15, 1.0);
    let dark = spec.dark;

    let muted = theme::mix_rgb(text, bg, if dark { 0.38 } else { 0.36 });
    let sidebar_base = theme::mix_rgb(panel, bg, 0.4);
    let input_base = theme::mix_rgb(panel, text, 0.07);
    let on_accent = if theme::luminance(accent) > 0.62 {
        (10, 12, 18)
    } else {
        (255, 255, 255)
    };

    t.set_bg(col(bg, 1.0));
    t.set_bg2(col(bg2, 1.0));
    t.set_panel(col(panel, glass));
    t.set_panel_solid(col(panel, 0.96));
    t.set_sidebar(col(sidebar_base, glass));
    t.set_input_bg(col(input_base, (glass * 0.75).clamp(0.25, 0.8)));
    t.set_border(col(text, if dark { 0.13 } else { 0.14 }));
    t.set_hover(col(text, if dark { 0.08 } else { 0.07 }));
    t.set_accent(col(accent, 1.0));
    t.set_accent2(col(accent2, 1.0));
    t.set_accent_soft(col(accent, 0.18));
    t.set_on_accent(col(on_accent, 1.0));
    t.set_text(col(text, 1.0));
    t.set_muted(col(muted, 1.0));
    t.set_danger(col((255, 93, 115), 1.0));
    t.set_danger_soft(col((255, 93, 115), 0.17));
    t.set_warn(col((255, 180, 84), 1.0));
    t.set_warn_soft(col((255, 180, 84), 0.17));
    t.set_ok(col((74, 222, 128), 1.0));
    t.set_ok_soft(col((74, 222, 128), 0.17));
    t.set_radius(spec.radius);

    let scale = |base: f32| -> i64 {
        if spec.reduced_motion {
            0
        } else {
            ((base / 200.0) * spec.animation_ms as f32).round() as i64
        }
    };
    t.set_dur_fast(scale(140.0));
    t.set_dur_med(scale(220.0));
    t.set_dur_side(scale(250.0));
    t.set_dur_chart(scale(350.0));

    let swatches: Vec<Swatch> = theme::presets()
        .iter()
        .map(|p| Swatch {
            id: p.id.clone().into(),
            name: p.name.clone().into(),
            c1: col(rgb(&p.background2), 1.0),
            c2: col(rgb(&p.background), 1.0),
            accent: col(rgb(&p.accent), 1.0),
        })
        .collect();
    ui.set_swatches(slint::ModelRc::new(slint::VecModel::from(swatches)));
    ui.set_active_theme(spec.id.clone().into());

    ui.set_edit_bg(spec.background.clone().into());
    ui.set_edit_panel(spec.panel.clone().into());
    ui.set_edit_accent(spec.accent.clone().into());
    ui.set_edit_text(spec.text.clone().into());
    ui.set_edit_glass(spec.glass);
    ui.set_edit_radius(spec.radius);
    ui.set_edit_anim(spec.animation_ms as f32);
    ui.set_edit_reduced(spec.reduced_motion);
    ui.set_edit_backdrop(backdrop_index(backdrop_choice));
}

fn refresh_theme(ui: &App, shared: &Rc<AppShared>, hwnd: Option<isize>, tray: Option<&Tray>) {
    let (spec, choice) = {
        let file = shared.theme_file.borrow();
        (file.effective(), file.backdrop_choice())
    };
    apply_theme_colors(ui, &spec, &choice);

    let result = match hwnd {
        Some(h) => native::apply_backdrop(h, &choice, spec.dark),
        None => native::BackdropResult {
            native: false,
            label: "Opaque (window not ready)".to_string(),
        },
    };
    let t = ui.global::<Theme>();
    if result.native {
        t.set_window_bg(col((0, 0, 0), 0.0));
        t.set_backdrop_on(true);
    } else {
        let bg = rgb(&spec.background);
        t.set_window_bg(col(bg, 1.0));
        t.set_backdrop_on(false);
    }
    ui.set_backdrop_status(result.label.clone().into());

    if let Some(tray) = tray {
        tray.set_icon_image(native::app_icon(rgb(&spec.accent)));
    }
}

fn apply_config_view(ui: &App, cfg: &monitor::ConfigView) {
    ui.set_cfg_elevated(cfg.elevated);
    ui.set_cfg_high(cfg.high);
    ui.set_cfg_critical(cfg.critical);
    ui.set_cfg_system(cfg.system_interval);
    ui.set_cfg_process(cfg.process_interval);
    ui.set_cfg_discovery(cfg.discovery_interval);
    ui.set_cfg_flush(cfg.flush_interval);
    ui.set_cfg_cooldown(cfg.cooldown);
    ui.set_cfg_min_obs(cfg.min_observation);
    ui.set_cfg_max_proc_samples(cfg.max_process_samples);
    ui.set_cfg_high_proc_mb(cfg.high_process_mb);
    ui.set_cfg_leak_mb(cfg.leak_mb);
    ui.set_cfg_rapid_mb(cfg.rapid_mb);
    ui.set_cfg_rapid_window(cfg.rapid_window);
    ui.set_cfg_raw_days(cfg.raw_days);
    ui.set_cfg_agg_days(cfg.agg_days);
    ui.set_cfg_audit_days(cfg.audit_days);
    ui.set_cfg_max_snapshots(cfg.max_snapshots);
    ui.set_cfg_db_warn_mb(cfg.db_warn_mb);
}

fn build_process_model(state: &UiState, filter: &str) -> Vec<ProcessRow> {
    let needle = filter.trim().to_lowercase();
    let overall_max = state
        .processes
        .iter()
        .map(|p| p.private)
        .max()
        .unwrap_or(1)
        .max(1);
    state
        .processes
        .iter()
        .filter(|p| {
            needle.is_empty()
                || p.name.to_lowercase().contains(&needle)
                || p.pid.to_string() == needle
        })
        .map(|p: &ProcRow| ProcessRow {
            pid: p.pid as i32,
            name: p.name.clone().into(),
            working_mb: mb(p.working).into(),
            private_mb: mb(p.private).into(),
            peak_mb: mb(p.peak).into(),
            share: (p.private as f32 / overall_max as f32).clamp(0.0, 1.0),
        })
        .collect()
}

fn apply_process_model(ui: &App, state: &UiState, filter: &str) {
    let rows = build_process_model(state, filter);
    let shown = rows.len();
    ui.set_process_total(shown as i32);
    ui.set_processes(slint::ModelRc::new(slint::VecModel::from(rows)));
    let text = if filter.trim().is_empty() {
        format!("{} processes", state.process_count)
    } else {
        format!("{} matching of {} processes", shown, state.process_count)
    };
    ui.set_process_count_text(text.into());
}

fn apply_state(ui: &App, state: &UiState, shared: &Rc<AppShared>) {
    ui.set_load_text(format!("{}%", state.memory.memory_load_percent).into());
    ui.set_load_percent(state.memory.memory_load_percent as f32);
    ui.set_pressure_text(state.pressure.clone().into());
    ui.set_pressure_level(state.pressure_level);
    ui.set_total_text(gb(state.memory.total_physical_bytes).into());
    ui.set_used_text(gb(state.memory.used_physical_bytes).into());
    ui.set_avail_text(gb(state.memory.available_physical_bytes).into());
    ui.set_committed_text(
        state
            .memory
            .committed_bytes
            .map(gb)
            .unwrap_or_else(|| "N/A".to_string())
            .into(),
    );
    ui.set_commit_limit_text(
        state
            .memory
            .commit_limit_bytes
            .map(gb)
            .unwrap_or_else(|| "N/A".to_string())
            .into(),
    );
    ui.set_page_total_text(gb(state.memory.total_page_file_bytes).into());
    ui.set_page_avail_text(gb(state.memory.available_page_file_bytes).into());
    ui.set_history(slint::ModelRc::new(slint::VecModel::from(
        state.history.clone(),
    )));

    let filter = shared.process_filter.borrow().clone();
    apply_process_model(ui, state, &filter);

    let alerts: Vec<AlertRow> = state
        .alerts
        .iter()
        .map(|a| AlertRow {
            severity: a.severity.clone().into(),
            kind: a.kind.clone().into(),
            message: a.message.clone().into(),
            time: a.time.clone().into(),
        })
        .collect();
    ui.set_alerts(slint::ModelRc::new(slint::VecModel::from(alerts)));

    let snapshots: Vec<SnapshotRow> = state
        .snapshots
        .iter()
        .map(|s| SnapshotRow {
            id: s.id.clone().into(),
            captured: s.captured.clone().into(),
            processes: s.processes,
            services: s.services,
            tasks: s.tasks,
            apps: s.apps,
        })
        .collect();
    ui.set_snapshots(slint::ModelRc::new(slint::VecModel::from(snapshots)));
    ui.set_snapshot_count(state.snapshot_count);

    let sessions: Vec<SessionRow> = state
        .sessions
        .iter()
        .map(|s| SessionRow {
            started: s.started.clone().into(),
            ended: s.ended.clone().into(),
            samples: s.samples,
            interval: s.interval,
        })
        .collect();
    ui.set_sessions(slint::ModelRc::new(slint::VecModel::from(sessions)));

    let apps: Vec<AppRow> = state
        .apps
        .iter()
        .map(|a| AppRow {
            name: a.name.clone().into(),
            version: a.version.clone().into(),
            publisher: a.publisher.clone().into(),
            location: a.location.clone().into(),
            source: a.source.clone().into(),
        })
        .collect();
    ui.set_apps(slint::ModelRc::new(slint::VecModel::from(apps)));

    let events: Vec<AuditRow> = state
        .audit_events
        .iter()
        .map(|e| AuditRow {
            severity: e.severity.clone().into(),
            kind: e.kind.clone().into(),
            message: e.message.clone().into(),
        })
        .collect();
    ui.set_audit_events(slint::ModelRc::new(slint::VecModel::from(events)));
    ui.set_audit_summary(state.audit_summary.clone().into());

    ui.set_db_path(state.db_path.clone().into());
    ui.set_db_size(format!("{:.2} MB", state.db_size_bytes as f64 / 1_048_576.0).into());
    ui.set_schema_version(state.schema_version);
    ui.set_retention_text(state.retention_text.clone().into());
    ui.set_last_updated(state.last_updated.clone().into());
    ui.set_status_text(state.status.clone().into());
    ui.set_scan_busy(state.scan_busy);
    apply_config_view(ui, &state.config);

    ui.set_battery_present(state.battery.present);
    ui.set_battery_percent(state.battery.percent);
    ui.set_battery_ac(state.battery.ac_line);
    ui.set_battery_charging(state.battery.charging);
    ui.set_loading(false);
}

fn request_exit(ui_weak: &slint::Weak<App>, tray_weak: &slint::Weak<Tray>, stop: &Arc<AtomicBool>) {
    stop.store(true, Ordering::SeqCst);
    if let Some(tray) = tray_weak.upgrade() {
        let _ = tray.hide();
    }
    if let Some(ui) = ui_weak.upgrade() {
        let _ = ui.hide();
    }
    let _ = slint::quit_event_loop();
}

/// Run the FOOTPRINT desktop application.
pub fn run() -> Result<(), String> {
    // Use Slint's software renderer by default: it keeps the process lightweight
    // (about 40 MB working set) and avoids OpenGL driver memory overhead on
    // systems without a capable GPU. SLINT_BACKEND still overrides this choice.
    if std::env::var_os("SLINT_BACKEND").is_none() {
        let _ = slint::BackendSelector::new()
            .backend_name("winit".into())
            .renderer_name("software".into())
            .select();
    }
    let cfg = footprint_memory::load_config();
    let theme_file = theme::load();

    let ui = App::new().map_err(|e| format!("failed to create UI: {}", e))?;
    let tray = Tray::new().map_err(|e| format!("failed to create tray: {}", e))?;

    let (cmd_tx, cmd_rx) = channel::<Command>();
    let worker_shared: Arc<Mutex<Option<UiState>>> = Arc::new(Mutex::new(None));
    let stop = Arc::new(AtomicBool::new(false));
    let worker = monitor::spawn_worker(cfg.clone(), worker_shared.clone(), cmd_rx, stop.clone());

    let shared = Rc::new(AppShared {
        theme_file: RefCell::new(theme_file),
        ui_state: RefCell::new(None),
        process_filter: RefCell::new(String::new()),
        hwnd: Cell::new(None),
        commands: RefCell::new(cmd_tx),
    });

    ui.set_computer_name(native::computer_name().into());
    if let Ok(p) = std::env::var("FOOTPRINT_UI_PAGE") {
        if let Ok(n) = p.trim().parse::<i32>() {
            ui.set_page(n.clamp(0, 9));
        }
    }
    let config_view = monitor::ConfigView::from_config(&cfg);
    apply_config_view(&ui, &config_view);
    let battery = native::battery_status();
    ui.set_battery_present(battery.present);
    ui.set_battery_percent(battery.percent);
    ui.set_battery_ac(battery.ac_line);
    ui.set_battery_charging(battery.charging);
    let minimize = shared.theme_file.borrow().minimize_to_tray;
    ui.set_minimize_to_tray(minimize);

    refresh_theme(&ui, &shared, None, Some(&tray));

    let ui_weak = ui.as_weak();
    let tray_weak = tray.as_weak();

    // Theme callbacks.
    {
        let ui_weak = ui_weak.clone();
        let tray_weak = tray_weak.clone();
        let shared = shared.clone();
        ui.on_select_theme(move |id| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let id = id.to_string();
            let saved = {
                let mut file = shared.theme_file.borrow_mut();
                if id == "custom" && file.custom.is_none() {
                    return;
                }
                if id != "custom" && theme::preset(&id).is_none() {
                    return;
                }
                let previous = file.active.clone();
                file.active = id;
                match theme::save(&file) {
                    Ok(()) => {
                        ui.set_theme_message("Theme applied and saved.".into());
                        true
                    }
                    Err(e) => {
                        file.active = previous;
                        ui.set_theme_message(format!("Theme not saved: {}", e).into());
                        false
                    }
                }
            };
            if saved {
                let hwnd = shared.hwnd.get();
                let tray = tray_weak.upgrade();
                refresh_theme(&ui, &shared, hwnd, tray.as_ref());
            }
        });
    }
    {
        let ui_weak = ui_weak.clone();
        let tray_weak = tray_weak.clone();
        let shared = shared.clone();
        ui.on_apply_custom(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let backdrop = backdrop_name(ui.get_edit_backdrop());
            let spec = ThemeFile::custom_from_editor(
                &ui.get_edit_bg(),
                &ui.get_edit_panel(),
                &ui.get_edit_accent(),
                &ui.get_edit_text(),
                ui.get_edit_glass(),
                ui.get_edit_radius(),
                ui.get_edit_anim().max(0.0) as u32,
                ui.get_edit_reduced(),
                backdrop,
            );
            match spec {
                Ok(spec) => {
                    {
                        let mut file = shared.theme_file.borrow_mut();
                        file.custom = Some(spec);
                        file.active = "custom".into();
                        if let Err(e) = theme::save(&file) {
                            ui.set_theme_message(format!("Theme not saved: {}", e).into());
                        } else {
                            ui.set_theme_message(
                                "Custom theme applied and saved to theme.toml.".into(),
                            );
                        }
                    }
                    let hwnd = shared.hwnd.get();
                    let tray = tray_weak.upgrade();
                    refresh_theme(&ui, &shared, hwnd, tray.as_ref());
                }
                Err(e) => ui.set_theme_message(format!("Error: {}", e).into()),
            }
        });
    }
    {
        let ui_weak = ui_weak.clone();
        let shared = shared.clone();
        ui.on_reset_editor(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let (spec, choice) = {
                let file = shared.theme_file.borrow();
                (file.effective(), file.backdrop_choice())
            };
            apply_theme_colors(&ui, &spec, &choice);
            ui.set_theme_message("Editor reloaded from the active theme.".into());
        });
    }
    {
        let ui_weak = ui_weak.clone();
        let shared = shared.clone();
        ui.on_export_theme(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let path = ui.get_io_path().to_string();
            let file = shared.theme_file.borrow().clone();
            match theme::export_theme(&file, Some(path.as_str())) {
                Ok(p) => ui.set_theme_message(format!("Exported to {}", p.display()).into()),
                Err(e) => ui.set_theme_message(format!("Export failed: {}", e).into()),
            }
        });
    }
    {
        let ui_weak = ui_weak.clone();
        let tray_weak = tray_weak.clone();
        let shared = shared.clone();
        ui.on_import_theme(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let path = ui.get_io_path().to_string();
            let mut file = shared.theme_file.borrow_mut();
            match theme::import_theme(&mut file, Some(path.as_str())) {
                Ok(spec) => {
                    let save = theme::save(&file);
                    drop(file);
                    if let Err(e) = save {
                        ui.set_theme_message(format!("Theme imported but not saved: {}", e).into());
                    } else {
                        ui.set_theme_message(
                            format!("Imported '{}' and saved as custom theme.", spec.name).into(),
                        );
                    }
                    let hwnd = shared.hwnd.get();
                    let tray = tray_weak.upgrade();
                    refresh_theme(&ui, &shared, hwnd, tray.as_ref());
                }
                Err(e) => ui.set_theme_message(format!("Import failed: {}", e).into()),
            }
        });
    }
    {
        let ui_weak = ui_weak.clone();
        let tray_weak = tray_weak.clone();
        let shared = shared.clone();
        ui.on_set_backdrop(move |index| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let choice = backdrop_name(index).to_string();
            {
                let mut file = shared.theme_file.borrow_mut();
                file.backdrop_override = Some(choice);
                let _ = theme::save(&file);
            }
            let hwnd = shared.hwnd.get();
            let tray = tray_weak.upgrade();
            refresh_theme(&ui, &shared, hwnd, tray.as_ref());
            ui.set_theme_message("Backdrop preference saved.".into());
        });
    }
    {
        let ui_weak = ui_weak.clone();
        let shared = shared.clone();
        ui.on_set_minimize_tray(move |value| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let mut file = shared.theme_file.borrow_mut();
            file.minimize_to_tray = value;
            if let Err(e) = theme::save(&file) {
                ui.set_theme_message(format!("Setting not saved: {}", e).into());
            }
            drop(file);
            ui.set_minimize_to_tray(value);
        });
    }

    // Window and command callbacks.
    {
        let ui_weak = ui_weak.clone();
        let tray_weak = tray_weak.clone();
        let stop = stop.clone();
        ui.on_exit_requested(move || request_exit(&ui_weak, &tray_weak, &stop));
    }
    {
        let ui_weak = ui_weak.clone();
        let shared = shared.clone();
        ui.on_minimize_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if shared.theme_file.borrow().minimize_to_tray {
                let _ = ui.hide();
            } else {
                ui.window().set_minimized(true);
            }
        });
    }
    {
        let ui_weak = ui_weak.clone();
        ui.on_maximize_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let maximized = ui.window().is_maximized();
            ui.window().set_maximized(!maximized);
        });
    }
    {
        let ui_weak = ui_weak.clone();
        ui.on_toggle_sidebar(move || {
            if let Some(ui) = ui_weak.upgrade() {
                let open = ui.get_sidebar_open();
                ui.set_sidebar_open(!open);
            }
        });
    }
    {
        let ui_weak = ui_weak.clone();
        let shared = shared.clone();
        ui.on_filter_processes(move |text| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let text = text.to_string();
            *shared.process_filter.borrow_mut() = text.clone();
            ui.set_process_filter(text.clone().into());
            if let Some(state) = shared.ui_state.borrow().as_ref() {
                apply_process_model(&ui, state, &text);
            }
        });
    }
    {
        let ui_weak = ui_weak.clone();
        let shared = shared.clone();
        ui.on_scan_now(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_scan_busy(true);
                ui.set_status_text("Scanning system...".into());
            }
            let _ = shared.commands.borrow().send(Command::ScanNow);
        });
    }
    {
        let ui_weak = ui_weak.clone();
        let shared = shared.clone();
        ui.on_set_baseline(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_scan_busy(true);
                ui.set_status_text("Capturing baseline...".into());
            }
            let _ = shared.commands.borrow().send(Command::SetBaseline);
        });
    }
    {
        let shared = shared.clone();
        ui.on_compare_latest(move || {
            let _ = shared.commands.borrow().send(Command::CompareLatest);
        });
    }
    {
        let shared = shared.clone();
        ui.on_retention_preview(move || {
            let _ = shared.commands.borrow().send(Command::RetentionPreview);
        });
    }

    // Tray callbacks.
    {
        let ui_weak = ui_weak.clone();
        tray.on_open_requested(move || {
            if let Some(ui) = ui_weak.upgrade() {
                let _ = ui.show();
                ui.window().set_minimized(false);
            }
        });
    }
    {
        let ui_weak = ui_weak.clone();
        let tray_weak = tray_weak.clone();
        let stop = stop.clone();
        tray.on_exit_requested(move || request_exit(&ui_weak, &tray_weak, &stop));
    }

    if let Err(e) = ui.show() {
        stop.store(true, Ordering::SeqCst);
        let _ = worker.join();
        return Err(format!("failed to show window: {}", e));
    }

    // Apply native backdrop shortly after the winit window exists.
    let backdrop_timer = slint::Timer::default();
    {
        let ui_weak = ui_weak.clone();
        let tray_weak = tray_weak.clone();
        let shared = shared.clone();
        backdrop_timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(300),
            move || {
                let Some(ui) = ui_weak.upgrade() else { return };
                let hwnd = native::hwnd_from_window(ui.window());
                shared.hwnd.set(hwnd);
                let tray = tray_weak.upgrade();
                refresh_theme(&ui, &shared, hwnd, tray.as_ref());
            },
        );
    }

    // Poll worker updates on the UI thread. Rendering work is skipped while minimized or hidden.
    let poll_timer = slint::Timer::default();
    {
        let ui_weak = ui_weak.clone();
        let shared = shared.clone();
        let worker_shared = worker_shared.clone();
        poll_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(200),
            move || {
                let Some(ui) = ui_weak.upgrade() else { return };
                if !ui.window().is_visible() || ui.window().is_minimized() {
                    return;
                }
                let latest = {
                    let mut guard = match worker_shared.lock() {
                        Ok(g) => g,
                        Err(_) => return,
                    };
                    guard.take()
                };
                let Some(state) = latest else { return };
                *shared.ui_state.borrow_mut() = Some(state.clone());
                apply_state(&ui, &state, &shared);
            },
        );
    }

    let result = ui.run().map_err(|e| format!("UI error: {}", e));

    // Graceful shutdown: stop monitoring, flush pending database rows, close the session.
    stop.store(true, Ordering::SeqCst);
    let _ = worker.join();
    let _ = tray.hide();
    drop(backdrop_timer);
    drop(poll_timer);

    result
}
