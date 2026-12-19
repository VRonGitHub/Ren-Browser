/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Debug builds only: drive the interface from a script, for automated checks.
//!
//! `REN_TEST_SCRIPT=<file>` runs one command per line, through the same input path as real
//! events (synthetic winit events for the pointer, egui events for text):
//!
//! ```text
//! wait 2.5          # seconds
//! click 52 795      # physical pixels, left button
//! rclick 400 300    # right button
//! move 400 300
//! text hello        # type into the focused interface field
//! key enter         # enter | escape | tab | down | up
//! eval document.title   # run JavaScript in the active tab, log the result
//! memreport         # log Servo's memory report, largest entries first
//! quit
//! ```

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use winit::dpi::PhysicalPosition;
use winit::event::{DeviceId, ElementState, MouseButton, WindowEvent};

use crate::browser::Browser;

pub struct TestScript {
    steps: VecDeque<String>,
    next_at: Instant,
}

impl TestScript {
    pub fn from_env() -> Option<Self> {
        let path = std::env::var_os("REN_TEST_SCRIPT")?;
        let text = std::fs::read_to_string(path).ok()?;
        let steps = text
            .lines()
            .map(|line| line.split('#').next().unwrap_or("").trim().to_owned())
            .filter(|line| !line.is_empty())
            .collect();
        Some(Self { steps, next_at: Instant::now() + Duration::from_secs(1) })
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        (!self.steps.is_empty()).then_some(self.next_at)
    }
}

impl Browser {
    pub(crate) fn run_test_script(&mut self) {
        let Some(mut script) = self.test_script.take() else {
            return;
        };
        while script.next_at <= Instant::now() {
            let Some(step) = script.steps.pop_front() else {
                break;
            };
            log::info!("test step: {step}");
            let mut parts = step.split_whitespace();
            let command = parts.next().unwrap_or_default();
            let numbers: Vec<f64> = parts.clone().filter_map(|p| p.parse().ok()).collect();
            let device_id = DeviceId::dummy();
            let point = |n: &[f64]| PhysicalPosition::new(n.first().copied().unwrap_or(0.0), n.get(1).copied().unwrap_or(0.0));
            match command {
                "wait" => {
                    script.next_at = Instant::now() + Duration::from_secs_f64(numbers.first().copied().unwrap_or(1.0));
                },
                "move" => self.handle_window_event(WindowEvent::CursorMoved { device_id, position: point(&numbers) }),
                "click" | "rclick" => {
                    let button = if command == "click" { MouseButton::Left } else { MouseButton::Right };
                    self.handle_window_event(WindowEvent::CursorMoved { device_id, position: point(&numbers) });
                    for state in [ElementState::Pressed, ElementState::Released] {
                        self.handle_window_event(WindowEvent::MouseInput { device_id, state, button });
                    }
                    // Give the interface a frame between clicks.
                    script.next_at = Instant::now() + Duration::from_millis(150);
                },
                "text" => {
                    let text = step.splitn(2, ' ').nth(1).unwrap_or_default().to_owned();
                    self.egui.egui_winit.egui_input_mut().events.push(egui::Event::Text(text));
                    self.schedule_redraw(Duration::ZERO);
                },
                "key" => {
                    let key = match parts.next().unwrap_or_default() {
                        "enter" => egui::Key::Enter,
                        "escape" => egui::Key::Escape,
                        "tab" => egui::Key::Tab,
                        "down" => egui::Key::ArrowDown,
                        "up" => egui::Key::ArrowUp,
                        other => {
                            log::warn!("unknown key {other}");
                            continue;
                        },
                    };
                    for pressed in [true, false] {
                        self.egui.egui_winit.egui_input_mut().events.push(egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        });
                    }
                    self.schedule_redraw(Duration::ZERO);
                },
                "eval" => {
                    let script = step.splitn(2, ' ').nth(1).unwrap_or_default().to_owned();
                    match self.tabs.active().and_then(|t| t.webview.as_ref()) {
                        Some(webview) => webview.evaluate_javascript(script, |result| {
                            log::info!("eval result: {:?}", result.map(crate::extensions::js_to_json));
                        }),
                        None => log::warn!("eval: no loaded tab"),
                    }
                },
                "memreport" => {
                    let callback = servo_base::generic_channel::GenericCallback::new(
                        |result: Result<servo::profile_traits::mem::MemoryReportResult, _>| {
                            if let Ok(result) = result {
                                log_memory_report(result);
                            }
                        },
                    );
                    match callback {
                        Ok(callback) => self.servo.create_memory_report(callback),
                        Err(error) => log::warn!("memreport: {error:?}"),
                    }
                },
                "quit" => self.request_exit(),
                other => log::warn!("unknown test step: {other}"),
            }
        }
        self.test_script = Some(script);
    }
}

fn log_memory_report(result: servo::profile_traits::mem::MemoryReportResult) {
    use std::collections::BTreeMap;
    let mb = |n: usize| n as f64 / 1_048_576.0;
    for process in result.results {
        let mut reports = process.reports;
        reports.sort_by(|a, b| b.size.cmp(&a.size));
        // Totals by the first two path parts, then the largest single entries.
        let mut groups: BTreeMap<String, usize> = BTreeMap::new();
        for report in &reports {
            let key = report.path.iter().take(2).cloned().collect::<Vec<_>>().join(" / ");
            *groups.entry(key).or_default() += report.size;
        }
        let mut groups: Vec<_> = groups.into_iter().collect();
        groups.sort_by(|a, b| b.1.cmp(&a.1));
        for (key, size) in groups.iter().take(25) {
            log::info!("mem group {:8.1} MB  {key}", mb(*size));
        }
        for report in reports.iter().take(40) {
            log::info!("mem entry {:8.1} MB  {:?} {}", mb(report.size), report.kind, report.path.join(" / "));
        }
    }
}
