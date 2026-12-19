/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! The Servo `WebViewDelegate`. It only records what happened: `Browser::pump` handles the
//! queued events right after `Servo::spin_event_loop` returns, with full access to browser state.
//! This keeps the delegate free of re-entrancy and borrow problems.

use std::cell::RefCell;
use std::rc::Rc;

use servo::{
    AuthenticationRequest, ConsoleLogLevel, CreateNewWebViewRequest, Cursor, EmbedderControl,
    EmbedderControlId, LoadStatus, NavigationRequest, PermissionRequest, WebResourceLoad, WebView,
    WebViewDelegate, WebViewId,
};
use url::Url;

pub enum ServoEvent {
    FrameReady(WebViewId),
    UrlChanged(WebViewId, Url),
    TitleChanged(WebViewId, Option<String>),
    StatusText(WebViewId, Option<String>),
    LoadStatus(WebViewId, LoadStatus),
    Cursor(WebViewId, Cursor),
    Favicon(WebViewId),
    History(WebViewId, Vec<Url>, usize),
    Closed(WebViewId),
    Crashed(WebViewId, String),
    CreateNew(WebViewId, CreateNewWebViewRequest),
    ShowControl(WebViewId, EmbedderControl),
    HideControl(WebViewId, EmbedderControlId),
    Resource(WebViewId, WebResourceLoad),
    Permission(WebViewId, PermissionRequest),
    Authentication(WebViewId, AuthenticationRequest),
    Navigation(WebViewId, NavigationRequest),
    Fullscreen(WebViewId, bool),
    Console(WebViewId, ConsoleLogLevel, String),
}

/// Shared by every WebView Ren creates.
#[derive(Default)]
pub struct RenDelegate {
    pub events: RefCell<Vec<ServoEvent>>,
}

impl RenDelegate {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }

    fn push(&self, event: ServoEvent) {
        self.events.borrow_mut().push(event);
    }

    pub fn take_events(&self) -> Vec<ServoEvent> {
        std::mem::take(&mut *self.events.borrow_mut())
    }
}

impl WebViewDelegate for RenDelegate {
    fn notify_new_frame_ready(&self, webview: WebView) {
        self.push(ServoEvent::FrameReady(webview.id()));
    }

    fn notify_url_changed(&self, webview: WebView, url: Url) {
        self.push(ServoEvent::UrlChanged(webview.id(), url));
    }

    fn notify_page_title_changed(&self, webview: WebView, title: Option<String>) {
        self.push(ServoEvent::TitleChanged(webview.id(), title));
    }

    fn notify_status_text_changed(&self, webview: WebView, status: Option<String>) {
        self.push(ServoEvent::StatusText(webview.id(), status));
    }

    fn notify_load_status_changed(&self, webview: WebView, status: LoadStatus) {
        self.push(ServoEvent::LoadStatus(webview.id(), status));
    }

    fn notify_cursor_changed(&self, webview: WebView, cursor: Cursor) {
        self.push(ServoEvent::Cursor(webview.id(), cursor));
    }

    fn notify_favicon_changed(&self, webview: WebView) {
        self.push(ServoEvent::Favicon(webview.id()));
    }

    fn notify_history_changed(&self, webview: WebView, entries: Vec<Url>, current: usize) {
        self.push(ServoEvent::History(webview.id(), entries, current));
    }

    fn notify_closed(&self, webview: WebView) {
        self.push(ServoEvent::Closed(webview.id()));
    }

    fn notify_crashed(&self, webview: WebView, reason: String, _backtrace: Option<String>) {
        self.push(ServoEvent::Crashed(webview.id(), reason));
    }

    fn notify_fullscreen_state_changed(&self, webview: WebView, is_fullscreen: bool) {
        self.push(ServoEvent::Fullscreen(webview.id(), is_fullscreen));
    }

    fn request_navigation(&self, webview: WebView, navigation_request: NavigationRequest) {
        self.push(ServoEvent::Navigation(webview.id(), navigation_request));
    }

    fn request_create_new(&self, parent_webview: WebView, request: CreateNewWebViewRequest) {
        self.push(ServoEvent::CreateNew(parent_webview.id(), request));
    }

    fn request_permission(&self, webview: WebView, request: PermissionRequest) {
        self.push(ServoEvent::Permission(webview.id(), request));
    }

    fn request_authentication(&self, webview: WebView, request: AuthenticationRequest) {
        self.push(ServoEvent::Authentication(webview.id(), request));
    }

    fn show_embedder_control(&self, webview: WebView, embedder_control: EmbedderControl) {
        self.push(ServoEvent::ShowControl(webview.id(), embedder_control));
    }

    fn hide_embedder_control(&self, webview: WebView, control_id: EmbedderControlId) {
        self.push(ServoEvent::HideControl(webview.id(), control_id));
    }

    fn load_web_resource(&self, webview: WebView, load: WebResourceLoad) {
        self.push(ServoEvent::Resource(webview.id(), load));
    }

    fn show_console_message(&self, webview: WebView, level: ConsoleLogLevel, message: String) {
        self.push(ServoEvent::Console(webview.id(), level, message));
    }
}
