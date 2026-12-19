/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use url::{Position, Url};
/// Parsed extension URL selector.
#[derive(Debug, Clone)]
pub struct MatchPattern {
    scheme: Box<str>,
    host: Box<str>,
    path: Box<str>,
    sub: bool,
}
/// Rejected pattern.
#[derive(Debug, Clone)]
pub enum PatternError {
    Invalid(String),
}
impl std::fmt::Display for PatternError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Invalid pattern: {self:?}")
    }
}
impl std::error::Error for PatternError {}
fn supported(s: &str) -> bool {
    matches!(
        s,
        "http" | "https" | "ws" | "wss" | "file" | "ftp" | "data" | "urn"
    )
}
pub(crate) fn domain(h: &str, d: &str) -> bool {
    h.eq_ignore_ascii_case(d)
        || h.get(h.len().saturating_sub(d.len() + 1)..)
            .is_some_and(|s| s.starts_with('.') && s[1..].eq_ignore_ascii_case(d))
}
impl MatchPattern {
    /// Validate and normalize a match pattern.
    pub fn parse(s: &str) -> Result<Self, PatternError> {
        let err = || PatternError::Invalid(s.into());
        if s == "<all_urls>" {
            return Ok(Self {
                scheme: "".into(),
                host: "*".into(),
                path: "*".into(),
                sub: false,
            });
        }
        let (scheme, rest) = s.split_once(':').ok_or_else(err)?;
        if scheme != "*" && !supported(scheme) {
            return Err(err());
        }
        let (mut host, path) = if let Some(r) = rest.strip_prefix("//") {
            let i = r.find('/').ok_or_else(err)?;
            r.split_at(i)
        } else if matches!(scheme, "data" | "urn") {
            ("*", rest)
        } else {
            return Err(err());
        };
        if !host.ends_with(']')
            && let Some((h, p)) = host.rsplit_once(':')
        {
            if p != "*" && p.parse::<u16>().is_err() {
                return Err(err());
            }
            host = h
        }
        let sub = host.starts_with("*.");
        if sub {
            host = &host[2..]
        }
        let host = if host == "*" && !sub
            || host.is_empty() && matches!(scheme, "file" | "data" | "urn") && !sub
        {
            "*".into()
        } else {
            if host.contains('*') {
                return Err(err());
            }
            url::Host::parse(host).map_err(|_| err())?.to_string()
        };
        Ok(Self {
            scheme: scheme.into(),
            host: host.into(),
            path: path.into(),
            sub,
        })
    }
    /// Test the path and query without the fragment.
    pub fn matches(&self, u: &Url) -> bool {
        (match &*self.scheme {
            "" => supported(u.scheme()),
            "*" => matches!(u.scheme(), "http" | "https" | "ws" | "wss"),
            s => s == u.scheme(),
        }) && (&*self.host == "*"
            || u.host_str().is_some_and(|h| {
                if self.sub {
                    domain(h, &self.host)
                } else {
                    h == &*self.host
                }
            }))
            && (wild(
                &self.path,
                &u[Position::BeforePath..Position::AfterQuery],
                false,
            ) || matches!(u.scheme(), "data" | "urn")
                && self.path.starts_with('/')
                && wild(
                    &self.path[1..],
                    &u[Position::BeforePath..Position::AfterQuery],
                    false,
                ))
    }
    /// Parse a URL before matching.
    pub fn matches_str(&self, s: &str) -> bool {
        Url::parse(s).is_ok_and(|u| self.matches(&u))
    }
}
/// Match a whole string with star and single-character wildcards.
pub fn glob_matches(glob: &str, s: &str) -> bool {
    wild(glob, s, true)
}
fn wild(mut g: &str, mut s: &str, q: bool) -> bool {
    let mut retry = None;
    while !s.is_empty() {
        if let Some(t) = g.strip_prefix('*') {
            g = t;
            retry = Some((g, s))
        } else if q && g.starts_with('?') {
            g = &g[1..];
            s = &s[s.chars().next().unwrap().len_utf8()..]
        } else if let Some(c) = g.chars().next()
            && s.starts_with(c)
        {
            g = &g[c.len_utf8()..];
            s = &s[c.len_utf8()..]
        } else if let Some((pat, tail)) = retry
            && !tail.is_empty()
        {
            g = pat;
            s = &tail[tail.chars().next().unwrap().len_utf8()..];
            retry = Some((g, s))
        } else {
            return false;
        }
    }
    g.trim_matches('*').is_empty()
}
/// Content script URL selection.
#[derive(Debug, Clone, Default)]
pub struct UrlFilter {
    /// Positive patterns.
    pub matches: Vec<MatchPattern>,
    /// Negative patterns.
    pub exclude_matches: Vec<MatchPattern>,
    /// Optional required globs.
    pub include_globs: Vec<String>,
    /// Veto globs.
    pub exclude_globs: Vec<String>,
}
impl UrlFilter {
    /// Compile valid patterns.
    pub fn new(m: &[String], e: &[String], i: &[String], x: &[String]) -> Self {
        let parse = |v: &[String]| {
            v.iter()
                .filter_map(|s| {
                    MatchPattern::parse(s)
                        .inspect_err(|e| log::warn!("{e}"))
                        .ok()
                })
                .collect()
        };
        Self {
            matches: parse(m),
            exclude_matches: parse(e),
            include_globs: i.to_vec(),
            exclude_globs: x.to_vec(),
        }
    }
    /// Apply all four conditions.
    pub fn matches(&self, u: &Url) -> bool {
        let test = |s: &String| glob_matches(s, u.as_str());
        self.matches.iter().any(|p| p.matches(u))
            && !self.exclude_matches.iter().any(|p| p.matches(u))
            && (self.include_globs.is_empty() || self.include_globs.iter().any(test))
            && !self.exclude_globs.iter().any(test)
    }
}
