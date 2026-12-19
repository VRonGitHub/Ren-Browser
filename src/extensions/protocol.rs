/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Serves `ren-extension://<host>/<path>` from installed extensions. Runs on network threads.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use http::{HeaderValue, header};
use ren_ext_host::{LoadError, Resources};
use servo::protocol_handler::{
    DoneChannel, FetchContext, HttpStatus, NetworkError, ProtocolHandler, Request, ResourceFetchTiming,
    Response, ResponseBody,
};
use url::Url;

pub struct ExtensionProtocol {
    resources: Arc<Resources>,
}

impl ExtensionProtocol {
    pub fn new(resources: Arc<Resources>) -> Self {
        Self { resources }
    }
}

impl ProtocolHandler for ExtensionProtocol {
    fn is_fetchable(&self) -> bool {
        true
    }

    fn is_secure(&self) -> bool {
        true
    }

    fn load<'a>(
        &'a self,
        request: &'a mut Request,
        _done_chan: &mut DoneChannel,
        _context: &FetchContext,
    ) -> Pin<Box<dyn Future<Output = Response> + Send + 'a>> {
        let url = request.current_url();
        let host = url.host_str().unwrap_or_default().to_owned();
        let mut path = url.path().to_owned();
        if let Some(query) = url.query() {
            path.push('?');
            path.push_str(query);
        }
        let initiator: Option<Url> = request.referrer.to_url().map(|u| u.as_url().clone());

        let response = match self.resources.load(&host, &path, initiator.as_ref()) {
            Ok(served) => {
                let mut response = Response::new(url, ResourceFetchTiming::new(request.timing_type()));
                if let Ok(value) = HeaderValue::from_str(&served.mime) {
                    response.headers.insert(header::CONTENT_TYPE, value);
                }
                // Web-accessible resources may be fetched by pages; access was checked above.
                response
                    .headers
                    .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
                response.status = HttpStatus::default();
                *response.body.lock() = ResponseBody::Done(served.body);
                response
            },
            Err(LoadError::Forbidden) => Response::network_error(NetworkError::ResourceLoadError(
                "This extension resource is not web-accessible".to_owned(),
            )),
            Err(LoadError::NotFound) => {
                Response::network_error(NetworkError::ResourceLoadError("Not found".to_owned()))
            },
        };
        Box::pin(std::future::ready(response))
    }
}
