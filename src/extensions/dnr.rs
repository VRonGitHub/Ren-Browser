/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! declarativeNetRequest, applied to every network request a tab makes.
//!
//! Servo asks the embedder about each request (`load_web_resource`) and waits for the answer
//! while holding a lock, so this must answer immediately.

use std::time::Duration;

use content_security_policy::Destination;
use http::{HeaderMap, HeaderValue, StatusCode, header};
use ren_ext_host::ren_ext_core::dnr::{Outcome, RedirectTarget, RequestInfo, ResourceType};
use servo::{WebResourceLoad, WebResourceResponse, WebViewId};
use url::Url;

use crate::browser::Browser;

fn resource_type(destination: Destination, main_frame: bool) -> ResourceType {
    if main_frame {
        return ResourceType::MainFrame;
    }
    match destination {
        Destination::Document | Destination::Frame | Destination::IFrame => ResourceType::SubFrame,
        Destination::Script
        | Destination::ServiceWorker
        | Destination::SharedWorker
        | Destination::Worker
        | Destination::AudioWorklet
        | Destination::PaintWorklet
        | Destination::Xslt => ResourceType::Script,
        Destination::Style => ResourceType::Stylesheet,
        Destination::Image => ResourceType::Image,
        Destination::Font => ResourceType::Font,
        Destination::Audio | Destination::Video | Destination::Track => ResourceType::Media,
        Destination::Object | Destination::Embed => ResourceType::Object,
        Destination::Report => ResourceType::CspReport,
        Destination::None => ResourceType::XmlHttpRequest,
        _ => ResourceType::Other,
    }
}

/// The "site" of a host, roughly its registrable domain (eTLD+1), for third-party checks.
fn site(url: &Url) -> &str {
    let Some(host) = url.host_str() else {
        return "";
    };
    if host.parse::<std::net::IpAddr>().is_ok() || host.starts_with('[') {
        return host;
    }
    let labels: Vec<&str> = host.rsplitn(4, '.').collect();
    let take = match labels.as_slice() {
        // e.g. bbc.co.uk, example.com.au: two-letter country code with a generic second level.
        [tld, second, ..]
            if tld.len() == 2
                && matches!(*second, "co" | "com" | "net" | "org" | "gov" | "ac" | "edu" | "or" | "ne" | "go") =>
        {
            3
        },
        _ => 2,
    };
    let mut end_labels = 0;
    let mut start = host.len();
    for (i, c) in host.char_indices().rev() {
        if c == '.' {
            end_labels += 1;
            if end_labels == take {
                start = i + 1;
                break;
            }
        }
    }
    if end_labels < take { host } else { &host[start..] }
}

pub fn handle_resource(browser: &mut Browser, id: WebViewId, load: WebResourceLoad) {
    // Dropping `load` without intercepting lets the request continue normally.
    let Some(host) = browser.ext.host.as_ref() else {
        return;
    };
    let Some(tab) = browser.tabs.by_webview(id) else {
        return;
    };
    let request = load.request();
    let url = request.url.as_url().clone();
    if !matches!(url.scheme(), "http" | "https" | "ws" | "wss") {
        return;
    }
    let main_frame = request.is_for_main_frame;
    let is_redirect = request.is_redirect;
    let resource_type = resource_type(request.destination, main_frame);
    let initiator: Option<Url> = if main_frame {
        None
    } else {
        request
            .referrer_url
            .as_ref()
            .map(|u| u.as_url().clone())
            .or_else(|| Some(tab.url.clone()))
    };
    let third_party = initiator.as_ref().is_some_and(|i| site(i) != site(&url));
    let method = request.method.as_str().to_ascii_lowercase();
    let tab_id = tab.id;
    let allow_all = if main_frame { Vec::new() } else { tab.dnr_allow_all.clone() };
    let info = RequestInfo {
        url: &url,
        method: &method,
        resource_type,
        initiator: initiator.as_ref(),
        third_party,
        tab_id: Some(tab_id as i64),
        allow_all: &allow_all,
    };
    let outcome = host.evaluate_request(&info);

    // What to do, decided while `host` is borrowed.
    enum Decision {
        Continue,
        Block,
        Navigate(Url),
        Serve(String, String),
    }
    let decision = match &outcome {
        Outcome::None | Outcome::Allow { .. } | Outcome::AllowAllRequests { .. } => Decision::Continue,
        Outcome::Block { .. } => Decision::Block,
        Outcome::UpgradeScheme { .. } => {
            let mut upgraded = url.clone();
            let scheme = if url.scheme() == "ws" { "wss" } else { "https" };
            if main_frame && upgraded.set_scheme(scheme).is_ok() && upgraded != url {
                Decision::Navigate(upgraded)
            } else {
                Decision::Continue
            }
        },
        Outcome::Redirect { ext, target, .. } => match (target, host.redirect_url(ext, target)) {
            (_, None) => Decision::Continue,
            (RedirectTarget::ExtensionPath(_), Some(to)) if !main_frame => {
                // Serve the extension's replacement file in place of the request.
                match Url::parse(&to) {
                    Ok(to_url) => Decision::Serve(to_url.host_str().unwrap_or_default().to_owned(), to_url.path().to_owned()),
                    Err(_) => Decision::Continue,
                }
            },
            (_, Some(to)) if main_frame => match Url::parse(&to) {
                Ok(to) if to != url => Decision::Navigate(to),
                _ => Decision::Continue,
            },
            // Servo can't redirect subresources from here; blocking is the closest safe outcome.
            (_, Some(_)) => Decision::Block,
        },
    };

    let tab = browser.tabs.get_mut(tab_id).unwrap();
    if main_frame && !is_redirect {
        tab.dnr_allow_all.clear();
        tab.blocked_requests = 0;
    }
    if let Outcome::AllowAllRequests { ext, priority, .. } = &outcome
        && matches!(resource_type, ResourceType::MainFrame | ResourceType::SubFrame)
    {
        tab.dnr_allow_all.push((ext.clone(), *priority));
    }

    match decision {
        Decision::Continue => {},
        Decision::Block => {
            tab.blocked_requests += 1;
            load.intercept(WebResourceResponse::new(url)).cancel();
            if browser.tabs.active_id() == Some(tab_id) {
                browser.schedule_redraw(Duration::from_millis(100));
            }
        },
        Decision::Navigate(to) => {
            load.intercept(WebResourceResponse::new(url)).cancel();
            if let Some(webview) = browser.tabs.get(tab_id).and_then(|t| t.webview.as_ref()) {
                webview.load(to);
            }
        },
        Decision::Serve(ext_host, path) => {
            let served = browser.ext.resources().and_then(|r| r.load(&ext_host, &path, None).ok());
            match served {
                Some(served) => {
                    let mut headers = HeaderMap::new();
                    if let Ok(value) = HeaderValue::from_str(&served.mime) {
                        headers.insert(header::CONTENT_TYPE, value);
                    }
                    let mut intercepted = load.intercept(
                        WebResourceResponse::new(url).status_code(StatusCode::OK).headers(headers),
                    );
                    intercepted.send_body_data(served.body);
                    intercepted.finish();
                },
                None => load.intercept(WebResourceResponse::new(url)).cancel(),
            }
        },
    }

    if !matches!(outcome, Outcome::None)
        && let Some(host) = browser.ext.host.as_mut()
    {
        host.record_match(&outcome, Some(tab_id as i64));
    }
}

#[cfg(test)]
mod tests {
    use super::site;
    use url::Url;

    #[test]
    fn sites() {
        let s = |u: &str| site(&Url::parse(u).unwrap()).to_owned();
        assert_eq!(s("https://www.example.com/"), "example.com");
        assert_eq!(s("https://a.b.example.co.uk/"), "example.co.uk");
        assert_eq!(s("https://example.com/"), "example.com");
        assert_eq!(s("http://127.0.0.1:8000/"), "127.0.0.1");
        assert_eq!(s("https://localhost/"), "localhost");
    }
}
