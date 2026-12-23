//! Android sidebar tab (devices, APK install, activity launch) and the
//! bottom Gradle / Logcat tabs.

use crate::android::{self, LogLevel, ADB_MISSING_MESSAGE, GRADLE_MISSING_MESSAGE};
use crate::app::IdeApp;
use crate::theme;
use eframe::egui::{self, RichText};

const PLATFORM_TOOLS_URL: &str = "https://developer.android.com/tools/releases/platform-tools";

fn open_url(app: &mut IdeApp, url: &str) {
    match crate::process::open_in_browser(url) {
        Ok(()) => app.status_message = Some((format!("Opened {url} in browser"), false)),
        Err(error) => app.status_message = Some((error, true)),
    }
}

pub fn sidebar(app: &mut IdeApp, ui: &mut egui::Ui) {
    theme::section_label(ui, "Android");
    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .id_salt("android_sidebar_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            devices_section(app, ui);
            ui.add_space(10.0);
            gradle_status_section(app, ui);
        });
}

fn devices_section(app: &mut IdeApp, ui: &mut egui::Ui) {
    let adb = android::detect_adb();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Devices (adb)")
                .small()
                .strong()
                .color(theme::gold_dim()),
        );
        if adb.is_some()
            && ui
                .small_button("Refresh")
                .on_hover_text("adb devices -l")
                .clicked()
        {
            app.android_refresh_devices();
        }
    });
    if adb.is_none() {
        ui.label(
            RichText::new(ADB_MISSING_MESSAGE)
                .small()
                .color(theme::warn()),
        );
        if ui.small_button("Get Android platform-tools").clicked() {
            open_url(app, PLATFORM_TOOLS_URL);
        }
        return;
    }
    if let Some(error) = app.android_device_error.clone() {
        ui.label(RichText::new(error).small().color(theme::err()));
    }
    if app.android_devices.is_empty() && app.android_device_error.is_none() {
        ui.label(
            RichText::new(
                "No devices yet. Connect a device or start an emulator, then press Refresh.",
            )
            .small()
            .color(theme::text_muted()),
        );
    }
    let devices = app.android_devices.clone();
    for device in &devices {
        let selected = app.android_selected_device.as_deref() == Some(device.serial.as_str());
        let state_color = match device.state.as_str() {
            "device" => theme::ok(),
            "unauthorized" | "offline" | "no permissions" => theme::warn(),
            _ => theme::text_muted(),
        };
        let response = ui.horizontal(|ui| {
            let mut chosen = selected;
            if ui.radio(chosen, "").clicked() || ui.selectable_label(selected, "").clicked() {
                chosen = true;
            }
            if chosen && !selected {
                app.android_selected_device = Some(device.serial.clone());
            }
            ui.label(
                RichText::new(device.display_name())
                    .small()
                    .color(theme::text()),
            );
            ui.label(RichText::new(&device.state).small().color(state_color));
        });
        let _ = response;
    }

    ui.add_space(6.0);
    let busy = app.android_tool_busy.is_some();
    let serial = app.selected_android_serial();
    if let Some(label) = app.android_tool_busy.clone() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(RichText::new(label).small().color(theme::warn()));
        });
    }
    if serial.is_none() {
        ui.label(
            RichText::new("Select an online device to install an APK or launch an activity.")
                .small()
                .color(theme::text_muted()),
        );
    } else if let Some(serial) = &serial {
        ui.label(
            RichText::new(format!("Target device: {serial}"))
                .small()
                .color(theme::text_muted()),
        );
    }

    ui.add_space(4.0);
    ui.label(
        RichText::new("APK")
            .small()
            .strong()
            .color(theme::gold_dim()),
    );
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut app.android_apk_path)
                .hint_text("Path to app.apk")
                .desired_width(150.0),
        );
        if ui.small_button("Browse…").clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Android package", &["apk"])
                .set_directory(&app.project_root)
                .pick_file()
            {
                app.android_apk_path = path.display().to_string();
            }
        }
    });
    if ui
        .add_enabled(
            !busy && serial.is_some() && !app.android_apk_path.trim().is_empty(),
            egui::Button::new("Install APK").small(),
        )
        .clicked()
    {
        app.android_install_apk();
    }

    ui.add_space(4.0);
    ui.label(
        RichText::new("Activity")
            .small()
            .strong()
            .color(theme::gold_dim()),
    );
    ui.add(
        egui::TextEdit::singleline(&mut app.android_component)
            .hint_text("com.example.app/.MainActivity")
            .desired_width(f32::INFINITY),
    );
    if ui
        .add_enabled(
            !busy && serial.is_some() && !app.android_component.trim().is_empty(),
            egui::Button::new("Launch activity").small(),
        )
        .clicked()
    {
        app.android_launch_activity();
    }

    if let Some((message, error)) = app.android_message.clone() {
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(RichText::new(message).small().color(if error {
                theme::err()
            } else {
                theme::ok()
            }))
            .wrap(),
        );
    }
}

fn gradle_status_section(app: &mut IdeApp, ui: &mut egui::Ui) {
    ui.label(
        RichText::new("Gradle")
            .small()
            .strong()
            .color(theme::gold_dim()),
    );
    match &app.gradle_tool {
        Some(tool) => {
            let label = if tool.wrapper {
                format!("Using Gradle wrapper: {}", tool.program.display())
            } else {
                format!("Using gradle on PATH: {}", tool.program.display())
            };
            ui.label(RichText::new(label).small().color(theme::text_muted()));
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !app.gradle_tasks_loading,
                        egui::Button::new("List tasks").small(),
                    )
                    .clicked()
                {
                    app.android_list_tasks();
                }
                if ui.small_button("Open Gradle tab").clicked() {
                    app.settings.layout.bottom_panel_visible = true;
                    app.bottom_tab = crate::app::BottomTab::Gradle;
                }
            });
        }
        None => {
            ui.label(
                RichText::new(GRADLE_MISSING_MESSAGE)
                    .small()
                    .color(theme::text_muted()),
            );
        }
    }
}

/// Bottom panel: Gradle tasks with filter and Run buttons.
pub fn gradle_tab(app: &mut IdeApp, ui: &mut egui::Ui) {
    let detected = android::detect_gradle(&app.project_root);
    if detected != app.gradle_tool && app.gradle_tool.is_none() {
        app.gradle_tool = detected;
    }
    ui.horizontal(|ui| {
        match &app.gradle_tool {
            Some(tool) => {
                let label = if tool.wrapper {
                    format!("Gradle wrapper: {}", tool.program.display())
                } else {
                    format!("Gradle: {}", tool.program.display())
                };
                ui.label(RichText::new(label).small().color(theme::text_muted()));
            }
            None => {
                ui.label(
                    RichText::new(GRADLE_MISSING_MESSAGE)
                        .small()
                        .color(theme::text_muted()),
                );
            }
        }
        if ui
            .add_enabled(
                !app.gradle_tasks_loading && app.gradle_tool.is_some(),
                egui::Button::new("List tasks").small(),
            )
            .on_hover_text("Run gradlew tasks --all")
            .clicked()
        {
            app.android_list_tasks();
        }
        if app.gradle_tasks_loading {
            ui.spinner();
            ui.label(RichText::new("Listing tasks…").small().color(theme::warn()));
        }
        if let Some(tool) = &app.gradle_tool {
            if !tool.wrapper {
                if ui.small_button("Open Android tab").clicked() {
                    app.sidebar_tab = crate::app::SidebarTab::Android;
                    app.settings.layout.sidebar_visible = true;
                }
            }
        }
    });
    if let Some(error) = app.gradle_error.clone() {
        ui.label(RichText::new(error).small().color(theme::err()));
    }
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut app.gradle_filter)
                .hint_text("Filter tasks")
                .desired_width(180.0),
        );
        ui.label(
            RichText::new(format!("{} task(s)", app.gradle_tasks.len()))
                .small()
                .color(theme::text_muted()),
        );
    });
    if let Some((message, error)) = app.android_message.clone() {
        ui.label(RichText::new(message).small().color(if error {
            theme::err()
        } else {
            theme::ok()
        }));
    }
    ui.separator();
    let filter = app.gradle_filter.trim().to_lowercase();
    let tasks = app.gradle_tasks.clone();
    let mut run: Option<String> = None;
    egui::ScrollArea::vertical()
        .id_salt("gradle_tasks_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if tasks.is_empty() && !app.gradle_tasks_loading && app.gradle_error.is_none() {
                ui.label(
                    RichText::new(
                        "No tasks loaded. Press List tasks to run Gradle and parse its task list.",
                    )
                    .small()
                    .color(theme::text_muted()),
                );
            }
            for task in &tasks {
                if !filter.is_empty()
                    && !task.name.to_lowercase().contains(&filter)
                    && !task.description.to_lowercase().contains(&filter)
                    && !task.group.to_lowercase().contains(&filter)
                {
                    continue;
                }
                ui.horizontal(|ui| {
                    if ui.small_button("Run").clicked() {
                        run = Some(task.name.clone());
                    }
                    ui.label(
                        RichText::new(&task.name)
                            .small()
                            .monospace()
                            .color(theme::gold_bright()),
                    );
                    if !task.group.is_empty() {
                        ui.label(
                            RichText::new(&task.group)
                                .small()
                                .color(theme::text_muted()),
                        );
                    }
                    if !task.description.is_empty() {
                        ui.label(
                            RichText::new(&task.description)
                                .small()
                                .color(theme::text()),
                        );
                    }
                });
            }
        });
    if let Some(task) = run {
        let ctx = ui.ctx().clone();
        app.android_run_task(task, &ctx);
    }
}

/// Bottom panel: streaming logcat viewer with level/text filters, pause and
/// clear. Lines are kept in a bounded buffer (`LOGCAT_LIMIT`).
pub fn logcat_tab(app: &mut IdeApp, ui: &mut egui::Ui) {
    let adb_missing = android::detect_adb().is_none();
    if adb_missing {
        ui.label(
            RichText::new(ADB_MISSING_MESSAGE)
                .small()
                .color(theme::warn()),
        );
        if ui.small_button("Get Android platform-tools").clicked() {
            open_url(app, PLATFORM_TOOLS_URL);
        }
        return;
    }
    let devices = app.android_devices.clone();
    ui.horizontal_wrapped(|ui| {
        let target = app.selected_android_serial();
        let label = match &target {
            Some(serial) => serial.clone(),
            None => "No online device".to_string(),
        };
        egui::ComboBox::from_id_salt("logcat_device")
            .selected_text(RichText::new(label).small())
            .show_ui(ui, |ui| {
                for device in &devices {
                    let selected = target.as_deref() == Some(device.serial.as_str());
                    if ui
                        .selectable_label(selected, format!("{} ({})", device.serial, device.state))
                        .clicked()
                    {
                        app.android_selected_device = Some(device.serial.clone());
                    }
                }
            });
        if ui.small_button("Refresh devices").clicked() {
            app.android_refresh_devices();
        }
        let running = app.logcat_stream.is_some();
        if running {
            if ui.small_button("Stop").clicked() {
                app.logcat_stop();
            }
        } else if ui
            .add_enabled(target.is_some(), egui::Button::new("Start logcat").small())
            .clicked()
        {
            app.logcat_start();
        }
        let mut paused = app.logcat_paused;
        if ui
            .add_enabled(running, egui::Checkbox::new(&mut paused, "Pause"))
            .changed()
        {
            app.logcat_paused = paused;
        }
        if ui
            .add_enabled(
                !app.logcat_buffer.is_empty(),
                egui::Button::new("Clear").small(),
            )
            .clicked()
        {
            app.logcat_clear();
        }
    });
    ui.horizontal_wrapped(|ui| {
        egui::ComboBox::from_id_salt("logcat_level")
            .selected_text(RichText::new(app.logcat_level.label()).small())
            .show_ui(ui, |ui| {
                for level in [
                    LogLevel::Verbose,
                    LogLevel::Debug,
                    LogLevel::Info,
                    LogLevel::Warn,
                    LogLevel::Error,
                    LogLevel::Fatal,
                ] {
                    if ui
                        .selectable_label(app.logcat_level == level, level.label())
                        .clicked()
                    {
                        app.logcat_level = level;
                    }
                }
            });
        ui.add(
            egui::TextEdit::singleline(&mut app.logcat_filter)
                .hint_text("Filter text")
                .desired_width(160.0),
        );
        let total = app.logcat_buffer.len();
        let shown = android::filter_logcat_lines(
            app.logcat_buffer.iter(),
            app.logcat_level,
            &app.logcat_filter,
        )
        .len();
        ui.label(
            RichText::new(format!(
                "{shown} / {total} lines (max {})",
                android::LOGCAT_LIMIT
            ))
            .small()
            .color(theme::text_muted()),
        );
        if let Some(serial) = &app.logcat_device {
            if app.logcat_stream.is_some() {
                ui.label(RichText::new(format!("streaming {serial}")).small().color(
                    if app.logcat_paused {
                        theme::warn()
                    } else {
                        theme::ok()
                    },
                ));
            }
        }
    });
    if let Some((message, error)) = app.android_message.clone() {
        ui.label(RichText::new(message).small().color(if error {
            theme::err()
        } else {
            theme::ok()
        }));
    }
    ui.separator();
    if app.logcat_buffer.is_empty() {
        ui.label(
            RichText::new("No log lines. Pick an online device and press Start logcat.")
                .small()
                .color(theme::text_muted()),
        );
        return;
    }
    let filtered = android::filter_logcat_lines(
        app.logcat_buffer.iter(),
        app.logcat_level,
        &app.logcat_filter,
    )
    .into_iter()
    .cloned()
    .collect::<Vec<_>>();
    egui::ScrollArea::vertical()
        .id_salt("logcat_scroll")
        .auto_shrink([false, false])
        .stick_to_bottom(!app.logcat_paused)
        .show(ui, |ui| {
            for line in &filtered {
                let color = match line.level {
                    LogLevel::Verbose | LogLevel::Debug => theme::text_muted(),
                    LogLevel::Info => theme::text(),
                    LogLevel::Warn => theme::warn(),
                    LogLevel::Error | LogLevel::Fatal => theme::err(),
                    LogLevel::Unknown => theme::text_muted(),
                };
                ui.horizontal(|ui| {
                    if let Some(time) = &line.time {
                        ui.label(
                            RichText::new(time)
                                .small()
                                .monospace()
                                .color(theme::text_muted()),
                        );
                    }
                    ui.label(
                        RichText::new(format!("{}", line.level.char()))
                            .small()
                            .strong()
                            .color(color),
                    );
                    if !line.tag.is_empty() {
                        ui.label(
                            RichText::new(&line.tag)
                                .small()
                                .monospace()
                                .color(theme::gold_bright()),
                        );
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(&line.message)
                                .small()
                                .monospace()
                                .color(color),
                        )
                        .selectable(true),
                    );
                });
            }
        });
}
