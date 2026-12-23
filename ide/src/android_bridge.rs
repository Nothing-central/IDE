//! Bridge between `IdeApp` state and the Android tools (Gradle, adb, logcat).
//!
//! adb and Gradle list/install/launch calls run on worker threads and report
//! back over a channel. Logcat streams lines from a child process into a
//! bounded buffer in the app state.

use crate::android::{
    self, AndroidDevice, GradleTask, LogLevel, LogcatStream, ADB_MISSING_MESSAGE,
};
use crate::app::IdeApp;
use eframe::egui;
use std::thread;

pub enum AndroidEvent {
    Devices(Result<Vec<AndroidDevice>, String>),
    Tasks(Result<Vec<GradleTask>, String>),
    Tool {
        label: String,
        result: Result<String, String>,
    },
}

impl IdeApp {
    /// Reset Android state when the project folder changes.
    pub fn reset_android_for_root(&mut self) {
        if let Some(stream) = self.logcat_stream.take() {
            stream.stop();
        }
        self.android_devices.clear();
        self.android_device_error = None;
        self.android_selected_device = None;
        self.android_message = None;
        self.android_tool_busy = None;
        self.gradle_tool = android::detect_gradle(&self.project_root);
        self.gradle_tasks.clear();
        self.gradle_error = None;
        self.gradle_tasks_loading = false;
        self.logcat_buffer.clear();
        self.logcat_device = None;
    }

    pub fn android_refresh_devices(&mut self) {
        self.android_device_error = None;
        match android::detect_adb() {
            None => {
                self.android_devices.clear();
                self.android_device_error = Some(ADB_MISSING_MESSAGE.to_string());
            }
            Some(adb) => {
                let tx = self.android_tx.clone();
                thread::spawn(move || {
                    let result = android::list_adb_devices(&adb);
                    let _ = tx.send(AndroidEvent::Devices(result));
                });
            }
        }
    }

    pub fn android_list_tasks(&mut self) {
        if self.gradle_tasks_loading {
            return;
        }
        self.gradle_error = None;
        self.gradle_tool = android::detect_gradle(&self.project_root);
        let Some(tool) = self.gradle_tool.clone() else {
            self.gradle_tasks.clear();
            self.gradle_error = Some(android::GRADLE_MISSING_MESSAGE.to_string());
            return;
        };
        self.gradle_tasks_loading = true;
        let root = self.project_root.clone();
        let tx = self.android_tx.clone();
        thread::spawn(move || {
            let result = android::list_gradle_tasks(&tool, &root);
            let _ = tx.send(AndroidEvent::Tasks(result));
        });
    }

    /// Run a Gradle task in a new terminal tab (streamed output in the PTY).
    pub fn android_run_task(&mut self, task: String, ctx: &egui::Context) {
        let Some(tool) = self.gradle_tool.clone() else {
            self.android_message = Some((android::GRADLE_MISSING_MESSAGE.to_string(), true));
            return;
        };
        let (program, args) = android::gradle_task_command(&tool, &task);
        let cwd = self.project_root.clone();
        let title = format!("Gradle: {task}");
        if self
            .terminal
            .new_command_tab(&cwd, &program, &args, &title, ctx)
            .is_some()
        {
            self.settings.layout.bottom_panel_visible = true;
            self.bottom_tab = crate::app::BottomTab::Terminal;
            self.android_message = Some((format!("Started Gradle task {task}"), false));
        } else {
            self.android_message = Some((format!("Could not start Gradle task {task}"), true));
        }
    }

    pub fn android_install_apk(&mut self) {
        let Some(serial) = self.selected_android_serial() else {
            self.android_message = Some(("Select an online device first".into(), true));
            return;
        };
        let Some(adb) = android::detect_adb() else {
            self.android_message = Some((ADB_MISSING_MESSAGE.to_string(), true));
            return;
        };
        let apk_text = self.android_apk_path.trim().to_string();
        if apk_text.is_empty() {
            self.android_message = Some(("Choose an APK file first".into(), true));
            return;
        }
        let apk = std::path::PathBuf::from(apk_text);
        self.android_tool_busy = Some("Installing APK…".into());
        let tx = self.android_tx.clone();
        thread::spawn(move || {
            let result = android::install_apk(&adb, &serial, &apk);
            let _ = tx.send(AndroidEvent::Tool {
                label: "APK install".into(),
                result,
            });
        });
    }

    pub fn android_launch_activity(&mut self) {
        let Some(serial) = self.selected_android_serial() else {
            self.android_message = Some(("Select an online device first".into(), true));
            return;
        };
        let Some(adb) = android::detect_adb() else {
            self.android_message = Some((ADB_MISSING_MESSAGE.to_string(), true));
            return;
        };
        let component = self.android_component.trim().to_string();
        if component.is_empty() {
            self.android_message = Some((
                "Enter an activity such as com.example.app/.MainActivity".into(),
                true,
            ));
            return;
        }
        self.android_tool_busy = Some("Launching activity…".into());
        let tx = self.android_tx.clone();
        thread::spawn(move || {
            let result = android::launch_activity(&adb, &serial, &component);
            let _ = tx.send(AndroidEvent::Tool {
                label: "Launch activity".into(),
                result,
            });
        });
    }

    /// The selected device when it is online, else the first online device.
    pub fn selected_android_serial(&self) -> Option<String> {
        if let Some(serial) = &self.android_selected_device {
            if self
                .android_devices
                .iter()
                .any(|device| &device.serial == serial && device.is_online())
            {
                return Some(serial.clone());
            }
        }
        self.android_devices
            .iter()
            .find(|device| device.is_online())
            .map(|device| device.serial.clone())
    }

    pub fn logcat_start(&mut self) {
        let Some(serial) = self.selected_android_serial() else {
            self.android_message = Some((
                "No online device for logcat. Refresh devices first.".into(),
                true,
            ));
            return;
        };
        let Some(adb) = android::detect_adb() else {
            self.android_message = Some((ADB_MISSING_MESSAGE.to_string(), true));
            return;
        };
        if let Some(old) = self.logcat_stream.take() {
            old.stop();
        }
        self.logcat_buffer.clear();
        match LogcatStream::start(&adb, &serial) {
            Ok(stream) => {
                self.logcat_stream = Some(stream);
                self.logcat_device = Some(serial.clone());
                self.logcat_paused = false;
                self.android_message = Some((format!("Logcat started for {serial}"), false));
            }
            Err(error) => {
                self.logcat_stream = None;
                self.android_message = Some((error, true));
            }
        }
    }

    pub fn logcat_stop(&mut self) {
        if let Some(stream) = self.logcat_stream.take() {
            stream.stop();
            self.android_message = Some(("Logcat stopped".into(), false));
        }
    }

    pub fn logcat_clear(&mut self) {
        self.logcat_buffer.clear();
    }

    /// Poll Android channels and the logcat stream. Returns true when the UI
    /// should repaint soon.
    pub fn poll_android(&mut self) -> bool {
        let mut repaint = false;
        while let Ok(event) = self.android_rx.try_recv() {
            match event {
                AndroidEvent::Devices(result) => match result {
                    Ok(devices) => {
                        self.android_devices = devices;
                        self.android_device_error = None;
                        if let Some(selected) = &self.android_selected_device {
                            if !self.android_devices.iter().any(|d| &d.serial == selected) {
                                self.android_selected_device = None;
                            }
                        }
                    }
                    Err(error) => {
                        self.android_devices.clear();
                        self.android_device_error = Some(error);
                    }
                },
                AndroidEvent::Tasks(result) => {
                    self.gradle_tasks_loading = false;
                    match result {
                        Ok(tasks) => {
                            self.gradle_tasks = tasks;
                            self.gradle_error = None;
                        }
                        Err(error) => {
                            self.gradle_tasks.clear();
                            self.gradle_error = Some(error);
                        }
                    }
                }
                AndroidEvent::Tool { label, result } => {
                    self.android_tool_busy = None;
                    match result {
                        Ok(message) => {
                            self.android_message = Some((
                                if message.trim().is_empty() {
                                    format!("{label}: done")
                                } else {
                                    format!("{label}: {}", message.trim())
                                },
                                false,
                            ));
                        }
                        Err(error) => {
                            self.android_message = Some((format!("{label}: {error}"), true))
                        }
                    }
                }
            }
        }
        if self.logcat_stream.is_some() {
            let paused = self.logcat_paused;
            let mut collected: Vec<String> = Vec::new();
            let mut alive = true;
            if let Some(stream) = &self.logcat_stream {
                alive = stream.is_alive();
                if !paused {
                    collected = stream.try_lines(500);
                    if collected.is_empty() {
                        // Also drain after exit.
                        if !alive {
                            collected = stream.try_lines(500);
                        }
                    }
                }
            }
            if !collected.is_empty() {
                android::push_bounded(
                    &mut self.logcat_buffer,
                    collected
                        .into_iter()
                        .map(|line| android::parse_logcat_line(&line)),
                );
            }
            if !paused && alive {
                repaint = true;
            }
            let drained_after_exit = !alive
                && self
                    .logcat_stream
                    .as_ref()
                    .is_some_and(|s| s.try_lines(1).is_empty());
            if !alive && drained_after_exit {
                if let Some(stream) = self.logcat_stream.take() {
                    stream.stop();
                }
                self.android_message = Some(("Logcat stream ended".into(), false));
            }
        }
        repaint
    }

    /// Parse helper used by the Logcat tab: current level filter.
    pub fn logcat_level(&self) -> LogLevel {
        self.logcat_level
    }
}
