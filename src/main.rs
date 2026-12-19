/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Ren: a lightweight, Rust-native browser on the Servo engine, inspired by Zen Browser.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod browser;
mod delegate;
mod extensions;
mod input;
mod keyutils;
mod memory;
mod paths;
mod session;
mod tabs;
#[cfg(debug_assertions)]
mod testing;
mod ui;

use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use crate::browser::Browser;

/// Events delivered to the winit event loop from other threads.
#[derive(Debug)]
pub enum AppEvent {
    /// Servo has work to do on the main thread.
    WakeServo,
    /// A background job (such as downloading an extension) finished.
    Job(browser::JobResult),
}

/// Lets Servo wake the main thread.
#[derive(Clone)]
pub struct Waker(EventLoopProxy<AppEvent>);

impl servo::EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn servo::EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        let _ = self.0.send_event(AppEvent::WakeServo);
    }
}

struct App {
    proxy: EventLoopProxy<AppEvent>,
    browser: Option<Browser>,
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.browser.is_none() {
            match Browser::new(event_loop, self.proxy.clone()) {
                Ok(browser) => self.browser = Some(browser),
                Err(error) => {
                    log::error!("Could not start Ren: {error}");
                    event_loop.exit();
                },
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        if let Some(browser) = &mut self.browser {
            match event {
                AppEvent::WakeServo => {},
                AppEvent::Job(result) => browser.handle_job_result(result),
            }
            browser.pump();
            if browser.should_exit() {
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let Some(browser) = &mut self.browser {
            browser.handle_window_event(event);
            browser.pump();
            if browser.should_exit() {
                event_loop.exit();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(browser) = &mut self.browser else {
            return;
        };
        browser.housekeeping();
        if browser.should_exit() {
            event_loop.exit();
            return;
        }
        match browser.next_deadline() {
            Some(deadline) if deadline > Instant::now() => {
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline))
            },
            Some(_) => {
                browser.request_redraw();
                event_loop.set_control_flow(ControlFlow::Wait);
            },
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(browser) = &mut self.browser {
            browser.shutdown();
        }
    }
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,ren=info"))
        .init();

    if rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .is_err()
    {
        log::warn!("A TLS crypto provider was already installed");
    }

    let event_loop = match EventLoop::<AppEvent>::with_user_event().build() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            eprintln!("Could not create the event loop: {error}");
            std::process::exit(1);
        },
    };
    let mut app = App {
        proxy: event_loop.create_proxy(),
        browser: None,
    };
    if let Err(error) = event_loop.run_app(&mut app) {
        eprintln!("Ren exited with an error: {error}");
        std::process::exit(1);
    }
}
