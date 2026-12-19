/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use crate::patterns::domain;
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{BuildHasher, RandomState};
use url::{Position, Url};
/// Rule data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rule {
    /// id.
    pub id: u32,
    /// priority.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<u32>,
    /// action.
    pub action: RuleAction,
    /// condition.
    pub condition: RuleCondition,
}

/// Rule Action data.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleAction {
    /// r#type.
    pub r#type: ActionType,
    /// redirect.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redirect: Option<Redirect>,
    /// request headers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_headers: Option<Value>,
    /// response headers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_headers: Option<Value>,
}

/// Redirect data.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Redirect {
    /// url.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// extension path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extension_path: Option<String>,
    /// regex substitution.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub regex_substitution: Option<String>,
    /// transform.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transform: Option<Value>,
}

/// Rule Condition data.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RuleCondition {
    /// url filter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url_filter: Option<String>,
    /// regex filter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub regex_filter: Option<String>,
    /// is url filter case sensitive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_url_filter_case_sensitive: Option<bool>,
    /// initiator domains.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initiator_domains: Option<Vec<String>>,
    /// excluded initiator domains.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded_initiator_domains: Option<Vec<String>>,
    /// request domains.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_domains: Option<Vec<String>>,
    /// excluded request domains.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded_request_domains: Option<Vec<String>>,
    /// domains.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domains: Option<Vec<String>>,
    /// excluded domains.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded_domains: Option<Vec<String>>,
    /// resource types.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_types: Option<Vec<ResourceType>>,
    /// excluded resource types.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded_resource_types: Option<Vec<ResourceType>>,
    /// request methods.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_methods: Option<Vec<String>>,
    /// excluded request methods.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded_request_methods: Option<Vec<String>>,
    /// tab ids.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_ids: Option<Vec<i64>>,
    /// excluded tab ids.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded_tab_ids: Option<Vec<i64>>,
    /// domain type.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain_type: Option<DomainType>,
}

/// ActionType values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActionType {
    ModifyHeaders,
    Redirect,
    UpgradeScheme,
    Block,
    AllowAllRequests,
    Allow,
}

/// DomainType values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DomainType {
    FirstParty,
    ThirdParty,
}

/// ResourceType values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceType {
    MainFrame,
    SubFrame,
    Stylesheet,
    Script,
    Image,
    Font,
    Object,
    #[serde(rename = "xmlhttprequest")]
    XmlHttpRequest,
    Ping,
    CspReport,
    Media,
    Websocket,
    Webtransport,
    Webbundle,
    Other,
}

/// Request context supplied by the browser.
#[derive(Debug, Clone)]
pub struct RequestInfo<'a> {
    /// Destination.
    pub url: &'a Url,
    /// Lowercase HTTP method.
    pub method: &'a str,
    /// Fetch destination category.
    pub resource_type: ResourceType,
    /// Initiating document.
    pub initiator: Option<&'a Url>,
    /// Whether registrable domains differ.
    pub third_party: bool,
    /// Browser tab.
    pub tab_id: Option<i64>,
    /// Inherited frame exemptions.
    pub allow_all: &'a [(Box<str>, u32)],
}
/// Winning network decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    None,
    Block {
        ext: Box<str>,
        rule_id: u32,
    },
    Allow {
        ext: Box<str>,
        rule_id: u32,
    },
    AllowAllRequests {
        ext: Box<str>,
        rule_id: u32,
        priority: u32,
    },
    UpgradeScheme {
        ext: Box<str>,
        rule_id: u32,
    },
    Redirect {
        ext: Box<str>,
        rule_id: u32,
        target: RedirectTarget,
    },
}
/// Resolved URL or extension-relative redirect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedirectTarget {
    Url(String),
    ExtensionPath(String),
}
/// Rule Error data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleError {
    /// rule id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<u32>,
    /// message.
    pub message: String,
}

#[derive(Default, Debug)]
struct Set {
    enabled: bool,
    disabled: BTreeSet<u32>,
    rules: Vec<Entry>,
    hosts: Hosts,
    grams: HashMap<u64, Box<[u32]>>,
    gram_bits: Vec<u64>,
    fallback: Vec<u32>,
}
// Store a length byte for ordinary domains. Keep arbitrary inputs (including
// embedded NULs and long names) lossless without a pointer per string.
fn push_domain(bytes: &mut Vec<u8>, name: &str) {
    if name.len() >= 255 {
        bytes.push(255);
        bytes.extend_from_slice(&name.len().to_ne_bytes());
    } else {
        bytes.push(name.len() as u8);
    }
    bytes.extend_from_slice(name.as_bytes());
}

fn read_domain<'a>(bytes: &mut &'a [u8]) -> &'a [u8] {
    let mut len = bytes[0] as usize;
    *bytes = &bytes[1..];
    if len == 255 {
        let (n, rest) = bytes.split_at(size_of::<usize>());
        len = usize::from_ne_bytes(n.try_into().unwrap());
        *bytes = rest;
    }
    let (name, rest) = bytes.split_at(len);
    *bytes = rest;
    name
}

// Each bucket contains (rule index, length-prefixed host) records. Hashes
// only select a bucket. Exact byte comparisons resolve collisions.
#[derive(Default, Debug)]
struct Hosts {
    hash: RandomState,
    offsets: Vec<usize>,
    bytes: Vec<u8>,
}
impl Hosts {
    fn build(mut domains: Vec<(usize, u32, String)>, hash: RandomState) -> Self {
        let count = domains.len().div_ceil(4);
        for (key, _, _) in &mut domains {
            *key %= count;
        }
        // Preserve insertion order for tied rules.
        domains.sort_unstable_by_key(|&(bucket, id, _)| (bucket, id));
        let mut bytes = Vec::with_capacity(domains.iter().map(|d| 5 + d.2.len()).sum());
        let mut offsets = Vec::with_capacity(count + 1);
        for (bucket, id, name) in domains {
            while offsets.len() <= bucket {
                offsets.push(bytes.len());
            }
            bytes.extend_from_slice(&id.to_ne_bytes());
            push_domain(&mut bytes, &name);
        }
        offsets.resize(count + 1, bytes.len());
        bytes.shrink_to_fit();
        Self {
            hash,
            offsets,
            bytes,
        }
    }

    fn visit(&self, host: &str, mut visit: impl FnMut(u32)) {
        let bucket = self.hash.hash_one(host) as usize % (self.offsets.len() - 1);
        let mut bytes = &self.bytes[self.offsets[bucket]..self.offsets[bucket + 1]];
        while !bytes.is_empty() {
            let (id, rest) = bytes.split_at(4);
            bytes = rest;
            if read_domain(&mut bytes) == host.as_bytes() {
                visit(u32::from_ne_bytes(id.try_into().unwrap()))
            }
        }
    }
}

#[derive(Debug)]
struct Domains(Box<[u8]>);
impl Domains {
    fn new(names: Vec<String>) -> Self {
        let mut bytes = Vec::with_capacity(names.iter().map(|s| 1 + s.len()).sum());
        for name in names {
            push_domain(&mut bytes, &name);
        }
        Self(bytes.into())
    }
    fn matches(&self, host: Option<&str>) -> bool {
        let Some(host) = host else { return false };
        let mut bytes = &self.0[..];
        while !bytes.is_empty() {
            // push_domain only accepts UTF-8 strings.
            if domain(host, std::str::from_utf8(read_domain(&mut bytes)).unwrap()) {
                return true;
            }
        }
        false
    }
}

#[derive(Debug)]
struct Conditions {
    initiator: Option<Domains>,
    excluded_initiator: Domains,
    excluded_request: Domains,
    tab_ids: Option<Box<[i64]>>,
    excluded_tab_ids: Box<[i64]>,
    request_methods: Option<Box<[String]>>,
    excluded_request_methods: Box<[String]>,
}
#[derive(Debug)]
struct Entry {
    id: u32,
    priority: u32,
    kind: ActionType,
    types: u16,
    case: bool,
    filter: Box<str>,
    regex: Option<Box<Regex>>,
    redirect: Option<Box<Redirect>>,
    domain_type: Option<DomainType>,
    extra: Option<Box<Conditions>>,
}
#[derive(Default, Debug)]
struct Extension {
    off: bool,
    sets: BTreeMap<Box<str>, Set>,
    dynamic: Mutable,
    session: Mutable,
}
#[derive(Default, Debug)]
struct Mutable {
    raw: Vec<Rule>,
    set: Set,
}
/// Independent per-extension rulesets, in installation order.
#[derive(Default, Debug)]
pub struct Engine {
    extensions: Vec<(Box<str>, Extension)>,
}

// One bit per fingerprint skips most unsuccessful hash table probes.
// Always verify positives against the full five-byte gram.
fn fingerprint(key: u64, words: usize) -> (usize, u64) {
    let hash = key.wrapping_mul(0x9e3779b97f4a7c15) >> 32;
    ((hash as usize >> 6) & (words - 1), 1 << (hash & 63))
}

fn gram(b: &[u8]) -> u64 {
    b.iter()
        .fold(0, |n, c| (n << 8) | c.to_ascii_lowercase() as u64)
}
// Only select bytes guaranteed to occur in every match. For regexes use a
// mandatory literal prefix, dropping the last byte before a quantifier.
fn literal(s: &str, regex: bool) -> &str {
    if !regex {
        return s
            .split(['|', '^', '*'])
            .max_by_key(|p| p.len())
            .unwrap_or("");
    }
    if s.contains('|') || !s.is_ascii() {
        return "";
    }
    let s = s.strip_prefix('^').unwrap_or(s);
    // Skip common nonselective prefixes before choosing the required token.
    let s = ["https?://", r"https?:\/\/", "https://", "http://", ".*"]
        .iter()
        .find_map(|prefix| s.strip_prefix(prefix))
        .unwrap_or(s);
    let mut n = s
        .bytes()
        .take_while(|c| c.is_ascii_alphanumeric() || b":/_-%".contains(c))
        .count();
    if matches!(s.as_bytes().get(n), Some(b'?' | b'*' | b'{')) {
        n = n.saturating_sub(1)
    }
    &s[..n]
}
fn suffixes(host: &str) -> impl Iterator<Item = &str> {
    std::iter::once(host).chain(host.match_indices('.').map(|(i, _)| &host[i + 1..]))
}
impl Set {
    fn build(rules: impl Iterator<Item = Rule>) -> (Self, Vec<RuleError>) {
        let mut set = Self {
            enabled: true,
            rules: Vec::with_capacity(rules.size_hint().0),
            ..Self::default()
        };
        let mut errors = vec![];
        let mut ids = std::collections::HashSet::new();
        let hash = RandomState::new();
        let mut hosts = Vec::new();
        let mut grams = HashMap::<u64, Vec<u32>>::new();
        for mut rule in rules {
            let request_domains = rule.condition.request_domains.take();
            let id = rule.id;
            let result = Entry::compile(rule).and_then(|r| {
                if ids.insert(id) {
                    Ok(r)
                } else {
                    Err("duplicate rule id".into())
                }
            });
            match result {
                Ok(r) => {
                    let i = set.rules.len() as u32;
                    let anchored = r
                        .filter
                        .strip_prefix("||")
                        .and_then(|s| s.split_once(['^', '/', ':']))
                        .map(|p| p.0)
                        .filter(|d| {
                            r.regex.is_none()
                                && d.bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
                                && !d.is_empty()
                        });
                    // An exact suffix hit fully satisfies requestDomains. Rules
                    // with an empty inclusion list have no index entries.
                    let mut add_host = |mut name: String| {
                        name.make_ascii_lowercase();
                        hosts.push((hash.hash_one(&name) as usize, i, name));
                    };
                    if let Some(domains) = request_domains {
                        domains.into_iter().for_each(add_host);
                    } else if let Some(d) = anchored {
                        add_host(d.to_owned());
                    } else {
                        let lit = literal(&r.filter, r.regex.is_some()).as_bytes();
                        if lit.len() >= 5 {
                            // Avoid buckets shared by thousands of filters ending in e.g. .html.
                            let key = lit
                                .windows(5)
                                .rev()
                                .map(gram)
                                .min_by_key(|k| grams.get(k).map_or(0, Vec::len))
                                .unwrap();
                            grams.entry(key).or_default().push(i)
                        } else {
                            set.fallback.push(i)
                        }
                    }
                    set.rules.push(r)
                }
                Err(message) => errors.push(RuleError {
                    rule_id: Some(id),
                    message,
                }),
            }
        }
        drop(ids);
        set.rules.shrink_to_fit();
        set.hosts = Hosts::build(hosts, hash);
        if !grams.is_empty() {
            let words = grams.len().div_ceil(8).min(1024).next_power_of_two();
            set.gram_bits = vec![0; words];
            for &key in grams.keys() {
                let (i, bit) = fingerprint(key, words);
                set.gram_bits[i] |= bit;
            }
        }
        set.grams = grams
            .into_iter()
            .map(|(k, v)| (k, v.into_boxed_slice()))
            .collect();
        (set, errors)
    }
    fn visit(&self, req: &RequestInfo, mut f: impl FnMut(&Entry)) {
        if !self.enabled || self.rules.is_empty() {
            return;
        }
        let mut visit = |i: u32| {
            let r = &self.rules[i as usize];
            if !self.disabled.contains(&r.id) {
                f(r)
            }
        };
        self.fallback.iter().copied().for_each(&mut visit);
        if !self.hosts.bytes.is_empty() {
            if let Some(host) = req.url.host_str() {
                for d in suffixes(host) {
                    self.hosts.visit(d, &mut visit);
                }
            }
        }
        if !self.grams.is_empty() {
            let url = req.url.as_str().as_bytes();
            let mut key = gram(&url[..url.len().min(4)]);
            for &b in url.iter().skip(4) {
                key = ((key << 8) | b.to_ascii_lowercase() as u64) & 0xff_ffff_ffff;
                let (i, bit) = fingerprint(key, self.gram_bits.len());
                if self.gram_bits[i] & bit == 0 {
                    continue;
                }
                if let Some(ids) = self.grams.get(&key) {
                    ids.iter().copied().for_each(&mut visit)
                }
            }
        }
    }
}
fn mask(types: &[ResourceType]) -> u16 {
    types.iter().fold(0, |m, t| m | 1 << (*t as u8))
}
impl Entry {
    fn compile(rule: Rule) -> Result<Self, String> {
        let Rule {
            id,
            priority,
            action,
            condition: mut c,
        } = rule;
        let priority = priority.unwrap_or(1);
        if id == 0 || priority == 0 {
            return Err("id and priority must be positive".into());
        }
        let case = c.is_url_filter_case_sensitive.take().unwrap_or(false);
        if c.url_filter.is_some() && c.regex_filter.is_some() {
            return Err("conflicting URL filters".into());
        }
        let regex = c
            .regex_filter
            .as_ref()
            .map(|s| {
                RegexBuilder::new(s)
                    .case_insensitive(!case)
                    .build()
                    .map(Box::new)
            })
            .transpose()
            .map_err(|e| e.to_string())?;
        let filter = c.url_filter.take().or(c.regex_filter.take());
        if filter.as_ref().is_some_and(|s| {
            s.is_empty() || !s.is_ascii() || regex.is_none() && s.starts_with("|||")
        }) {
            return Err("invalid filter".into());
        }
        let kind = action.r#type;
        if kind == ActionType::Redirect {
            let d = action.redirect.as_ref().ok_or("missing redirect")?;
            if [
                d.url.is_some(),
                d.extension_path.is_some(),
                d.transform.is_some(),
                d.regex_substitution.is_some(),
            ]
            .into_iter()
            .filter(|x| *x)
            .count()
                != 1
                || d.url.as_ref().is_some_and(|s| !valid_url(s))
                || d.extension_path
                    .as_ref()
                    .is_some_and(|s| !s.starts_with('/'))
                || d.transform.as_ref().is_some_and(|v| !v.is_object())
                || d.regex_substitution.is_some() && regex.is_none()
            {
                return Err("invalid redirect".into());
            }
        }
        let mut types = c.resource_types.take().map_or(
            if c.excluded_resource_types.is_none() {
                !1
            } else {
                u16::MAX
            },
            |v| mask(&v),
        );
        types &= !mask(&c.excluded_resource_types.take().unwrap_or_default());
        if kind == ActionType::AllowAllRequests {
            types &= 3
        }
        if types == 0 {
            return Err("no eligible resource types".into());
        }
        let extra = (c.initiator_domains.is_some()
            || c.excluded_initiator_domains.is_some()
            || c.domains.is_some()
            || c.excluded_domains.is_some()
            || c.excluded_request_domains.is_some()
            || c.tab_ids.is_some()
            || c.excluded_tab_ids.is_some()
            || c.request_methods.is_some()
            || c.excluded_request_methods.is_some())
        .then(|| {
            Box::new(Conditions {
                initiator: c.initiator_domains.or(c.domains).map(Domains::new),
                excluded_initiator: Domains::new(
                    c.excluded_initiator_domains
                        .or(c.excluded_domains)
                        .unwrap_or_default(),
                ),
                excluded_request: Domains::new(c.excluded_request_domains.unwrap_or_default()),
                tab_ids: c.tab_ids.map(Vec::into_boxed_slice),
                excluded_tab_ids: c.excluded_tab_ids.unwrap_or_default().into(),
                request_methods: c.request_methods.map(Vec::into_boxed_slice),
                excluded_request_methods: c.excluded_request_methods.unwrap_or_default().into(),
            })
        });
        Ok(Self {
            id,
            priority,
            kind,
            types,
            case,
            filter: filter.unwrap_or_default().into(),
            regex,
            redirect: action.redirect.map(Box::new),
            domain_type: c.domain_type,
            extra,
        })
    }
    fn matches(&self, q: &RequestInfo) -> bool {
        self.types & (1 << (q.resource_type as u8)) != 0
            && self
                .domain_type
                .is_none_or(|d| (d == DomainType::ThirdParty) == q.third_party)
            && self.extra.as_ref().is_none_or(|c| conditions(c, q))
            && self.regex.as_ref().map_or_else(
                || url_matches(&self.filter, q.url, self.case),
                |r| r.is_match(q.url.as_str()),
            )
    }
}
fn conditions(c: &Conditions, q: &RequestInfo) -> bool {
    let initiator = q.initiator.and_then(Url::host_str);
    let tab = q.tab_id.unwrap_or(-1);
    !c.excluded_request.matches(q.url.host_str())
        && c.initiator.as_ref().is_none_or(|v| v.matches(initiator))
        && !c.excluded_initiator.matches(initiator)
        && c.tab_ids.as_ref().is_none_or(|v| v.contains(&tab))
        && !c.excluded_tab_ids.contains(&tab)
        && c.request_methods
            .as_ref()
            .is_none_or(|v| v.iter().any(|m| m.eq_ignore_ascii_case(q.method)))
        && !c
            .excluded_request_methods
            .iter()
            .any(|m| m.eq_ignore_ascii_case(q.method))
}
fn url_matches(p: &str, u: &Url, case: bool) -> bool {
    let end = p.ends_with('|');
    let p = p.strip_suffix('|').unwrap_or(p);
    let test =
        |p: &str, s: &str, any: bool| filter_bytes(p.as_bytes(), s.as_bytes(), case, end, any);
    if let Some(p) = p.strip_prefix("||") {
        let h = &u[Position::BeforeHost..Position::AfterHost];
        let rest = &u[Position::BeforeHost..];
        !h.is_empty() && suffixes(h).any(|d| test(p, &rest[h.len() - d.len()..], false))
    } else if let Some(p) = p.strip_prefix('|') {
        test(p, u.as_str(), false)
    } else {
        test(p, u.as_str(), true)
    }
}
fn filter_bytes(p: &[u8], s: &[u8], case: bool, end: bool, any: bool) -> bool {
    let (mut i, mut j, mut star) = (0, 0, any.then_some((0, 0)));
    loop {
        if i == p.len() && (!end || j == s.len()) {
            return true;
        }
        if p.get(i) == Some(&b'*') {
            i += 1;
            star = Some((i, j));
            continue;
        }
        if p.get(i) == Some(&b'^')
            && s.get(j)
                .is_none_or(|b| !b.is_ascii_alphanumeric() && !b"_.-%".contains(b))
        {
            i += 1;
            j += usize::from(j < s.len());
            continue;
        }
        if i < p.len()
            && j < s.len()
            && p[i] != b'^'
            && (p[i] == s[j] || !case && p[i].eq_ignore_ascii_case(&s[j]))
        {
            i += 1;
            j += 1;
            continue;
        }
        if let Some((a, b)) = star
            && b < s.len()
        {
            i = a;
            j = b + 1;
            star = Some((a, j))
        } else {
            return false;
        }
    }
}

fn valid_url(s: &str) -> bool {
    Url::parse(s).is_ok_and(|u| u.scheme() != "javascript")
}
fn transform(mut u: Url, t: &Value) -> Option<Url> {
    let get = |k: &str| t[k].as_str();
    if let Some(s) = get("scheme") {
        u.set_scheme(s).ok()?
    }
    if let Some(s) = get("host") {
        u.set_host(Some(s)).ok()?
    }
    if let Some(s) = get("port") {
        u.set_port(if s.is_empty() {
            None
        } else {
            Some(s.parse().ok()?)
        })
        .ok()?
    }
    if let Some(s) = get("username") {
        u.set_username(s).ok()?
    }
    if let Some(s) = get("password") {
        u.set_password(Some(s)).ok()?
    }
    if let Some(s) = get("path") {
        u.set_path(s)
    }
    if let Some(s) = get("query") {
        u.set_query((!s.is_empty()).then(|| s.strip_prefix('?').unwrap_or(s)))
    }
    if let Some(s) = get("fragment") {
        u.set_fragment((!s.is_empty()).then(|| s.strip_prefix('#').unwrap_or(s)))
    }
    if let Some(q) = t.get("queryTransform") {
        let mut pairs: Vec<_> = u
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        if let Some(remove) = q["removeParams"].as_array() {
            pairs.retain(|(k, _)| !remove.iter().any(|r| r == k))
        }
        for pair in q["addOrReplaceParams"].as_array().into_iter().flatten() {
            let k = pair["key"].as_str()?;
            let v = pair["value"].as_str()?;
            let mut found = false;
            for (key, value) in &mut pairs {
                if key == k {
                    *value = v.into();
                    found = true
                }
            }
            if !found && pair["replaceOnly"] != true {
                pairs.push((k.into(), v.into()))
            }
        }
        u.set_query(None);
        if !pairs.is_empty() {
            u.query_pairs_mut().extend_pairs(pairs);
        }
    }
    Some(u)
}
fn redirect(r: &Entry, u: &Url) -> Option<RedirectTarget> {
    let d = r.redirect.as_ref()?;
    if let Some(p) = &d.extension_path {
        return Some(RedirectTarget::ExtensionPath(p.clone()));
    }
    let target = if let Some(s) = &d.url {
        s.clone()
    } else if let Some(t) = &d.transform {
        transform(u.clone(), t)?.into()
    } else {
        let caps = r.regex.as_ref()?.captures(u.as_str())?;
        let m = caps.get(0)?;
        let mut result = u.as_str()[..m.start()].to_owned();
        let mut chars = d.regex_substitution.as_ref()?.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                let n = chars.next()?;
                if let Some(i) = n.to_digit(10) {
                    if let Some(m) = caps.get(i as usize) {
                        result.push_str(m.as_str())
                    }
                } else {
                    result.push(n)
                }
            } else {
                result.push(c)
            }
        }
        result.push_str(&u.as_str()[m.end()..]);
        result
    };
    (valid_url(&target) && target != u.as_str()).then_some(RedirectTarget::Url(target))
}
impl Mutable {
    fn update(&mut self, remove: &[u32], add: Vec<Rule>) -> Result<(), String> {
        let remove: std::collections::HashSet<_> = remove.iter().copied().collect();
        let candidate = self
            .raw
            .iter()
            .filter(|r| !remove.contains(&r.id))
            .chain(&add);
        let (set, errors) = Set::build(candidate.cloned());
        if let Some(e) = errors.first() {
            return Err(format!("rule {:?}: {}", e.rule_id, e.message));
        }
        self.raw.retain(|r| !remove.contains(&r.id));
        self.raw.extend(add);
        self.set = set;
        Ok(())
    }
}
impl Engine {
    /// Create an empty engine.
    pub fn new() -> Self {
        Self::default()
    }
    fn get(&self, id: &str) -> Option<&Extension> {
        self.extensions
            .iter()
            .find(|(e, _)| &**e == id)
            .map(|p| &p.1)
    }
    fn ext(&mut self, id: &str) -> &mut Extension {
        let index = self
            .extensions
            .iter()
            .position(|p| &*p.0 == id)
            .unwrap_or_else(|| {
                self.extensions.push((id.into(), Extension::default()));
                self.extensions.len() - 1
            });
        &mut self.extensions[index].1
    }
    /// Decode individual rules independently. Compilation validates filters.
    pub fn parse_rules(json: &str) -> (Vec<Rule>, Vec<RuleError>) {
        // Only retain the JSON tree for one rule at a time.
        struct Rules;
        impl<'de> serde::de::Visitor<'de> for Rules {
            type Value = (Vec<Rule>, Vec<RuleError>);
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an array of rules")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let (mut out, mut errors) = (vec![], vec![]);
                while let Some(v) = seq.next_element::<Value>()? {
                    let rule_id = v["id"].as_u64().and_then(|n| n.try_into().ok());
                    match serde_json::from_value(v) {
                        Ok(rule) => out.push(rule),
                        Err(e) => errors.push(RuleError {
                            rule_id,
                            message: e.to_string(),
                        }),
                    }
                }
                out.shrink_to_fit();
                Ok((out, errors))
            }
        }
        let mut de = serde_json::Deserializer::from_str(json.trim_start_matches('\u{feff}'));
        serde::Deserializer::deserialize_seq(&mut de, Rules)
            .and_then(|rules| de.end().map(|_| rules))
            .unwrap_or_else(|e| {
                (
                    vec![],
                    vec![RuleError {
                        rule_id: None,
                        message: e.to_string(),
                    }],
                )
            })
    }
    /// Replace and index one static ruleset.
    pub fn set_static_ruleset(
        &mut self,
        ext: &str,
        id: &str,
        rules: Vec<Rule>,
        enabled: bool,
    ) -> Vec<RuleError> {
        let (mut set, errors) = Set::build(rules.into_iter());
        set.enabled = enabled;
        self.ext(ext).sets.insert(id.into(), set);
        errors
    }
    /// Drop a static ruleset, so a disabled ruleset costs no memory.
    pub fn remove_static_ruleset(&mut self, ext: &str, id: &str) {
        self.ext(ext).sets.remove(id);
    }
    /// Toggle an installed ruleset.
    pub fn set_ruleset_enabled(&mut self, ext: &str, id: &str, enabled: bool) {
        if let Some(s) = self.ext(ext).sets.get_mut(id) {
            s.enabled = enabled
        }
    }
    /// Configured static ruleset IDs.
    pub fn enabled_rulesets(&self, ext: &str) -> Vec<String> {
        self.get(ext)
            .into_iter()
            .flat_map(|e| e.sets.iter())
            .filter(|p| p.1.enabled)
            .map(|p| p.0.to_string())
            .collect()
    }
    /// Apply individual static rule overrides.
    pub fn disable_static_rules(&mut self, ext: &str, id: &str, disable: &[u32], enable: &[u32]) {
        if let Some(s) = self.ext(ext).sets.get_mut(id) {
            let ids: BTreeSet<_> = disable.iter().copied().collect();
            s.disabled
                .extend(s.rules.iter().map(|r| r.id).filter(|i| ids.contains(i)));
            for i in enable {
                s.disabled.remove(i);
            }
        }
    }
    /// Disabled IDs in ascending order.
    pub fn disabled_static_rule_ids(&self, ext: &str, id: &str) -> Vec<u32> {
        self.get(ext)
            .and_then(|e| e.sets.get(id))
            .map_or_else(Vec::new, |s| s.disabled.iter().copied().collect())
    }
    /// Atomically update dynamic rules.
    pub fn update_dynamic_rules(
        &mut self,
        ext: &str,
        remove_ids: &[u32],
        add: Vec<Rule>,
    ) -> Result<(), String> {
        self.ext(ext).dynamic.update(remove_ids, add)
    }
    /// Snapshot current dynamic rules.
    pub fn dynamic_rules(&self, ext: &str) -> Vec<Rule> {
        self.get(ext)
            .map_or_else(Vec::new, |e| e.dynamic.raw.clone())
    }
    /// Atomically update session rules.
    pub fn update_session_rules(
        &mut self,
        ext: &str,
        remove_ids: &[u32],
        add: Vec<Rule>,
    ) -> Result<(), String> {
        self.ext(ext).session.update(remove_ids, add)
    }
    /// Snapshot current session rules.
    pub fn session_rules(&self, ext: &str) -> Vec<Rule> {
        self.get(ext)
            .map_or_else(Vec::new, |e| e.session.raw.clone())
    }
    /// Forget all data for an extension.
    pub fn remove_extension(&mut self, ext: &str) {
        self.extensions.retain(|p| &*p.0 != ext)
    }
    /// Suspend or resume matching.
    pub fn set_extension_enabled(&mut self, ext: &str, enabled: bool) {
        self.ext(ext).off = !enabled
    }
    /// Total enabled rules, including header rules.
    pub fn rule_count(&self) -> usize {
        self.extensions
            .iter()
            .filter(|p| !p.1.off)
            .flat_map(|p| p.1.sets())
            .filter(|s| s.enabled)
            .map(|s| s.rules.len() - s.disabled.len())
            .sum()
    }
    /// Resolve priority within extensions, then compare winning actions.
    pub fn evaluate(&self, q: &RequestInfo) -> Outcome {
        use ActionType::*;
        let mut result = Outcome::None;
        for (ext, e) in &self.extensions {
            if e.off {
                continue;
            }
            let floor = q
                .allow_all
                .iter()
                .filter(|p| p.0 == *ext)
                .map(|p| p.1)
                .max()
                .unwrap_or(0);
            let mut best = (floor, Allow as u8);
            let mut win = None;
            for s in e.sets() {
                s.visit(q, |r| {
                    let rank = (r.priority, r.kind as u8);
                    if rank <= best
                        || r.kind == ModifyHeaders
                        || r.kind == UpgradeScheme && !matches!(q.url.scheme(), "http" | "ws")
                        || !r.matches(q)
                    {
                        return;
                    }
                    let target = if r.kind == Redirect {
                        let Some(t) = redirect(r, q.url) else { return };
                        Some(t)
                    } else {
                        None
                    };
                    best = rank;
                    win = Some((r.kind, r.id, target))
                })
            }
            let Some((kind, rule_id, target)) = win else {
                continue;
            };
            if kind == Block {
                return Outcome::Block {
                    ext: ext.clone(),
                    rule_id,
                };
            }
            if matches!(
                result,
                Outcome::Redirect { .. } | Outcome::UpgradeScheme { .. }
            ) {
                continue;
            }
            let ext = ext.clone();
            result = match kind {
                AllowAllRequests => Outcome::AllowAllRequests {
                    ext,
                    rule_id,
                    priority: best.0,
                },
                Allow if matches!(result, Outcome::None) => Outcome::Allow { ext, rule_id },
                UpgradeScheme => Outcome::UpgradeScheme { ext, rule_id },
                Redirect => Outcome::Redirect {
                    ext,
                    rule_id,
                    target: target.unwrap(),
                },
                _ => result,
            };
        }
        result
    }
}
impl Extension {
    fn sets(&self) -> impl Iterator<Item = &Set> {
        self.sets
            .values()
            .chain([&self.dynamic.set, &self.session.set])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn indexes_preserve_matches() {
        let mut rules = vec![];
        for (idx, filter) in [
            "||example.com^",
            "||example.com/path",
            "|https://example.com/*",
            "abc^",
            "banner-123.js",
            "||*.example.com^",
            "*/PaTh*",
            "|http://example.com:88/|",
        ]
        .into_iter()
        .enumerate()
        {
            rules.push(serde_json::from_value::<Rule>(serde_json::json!({"id":idx+1,"action":{"type":"block"},"condition":{"urlFilter":filter}})).unwrap());
        }
        for (idx, filter) in [
            r"^https?://example\.com/",
            r"banner-123\.js",
            r"example|xyz",
            r"abcdef?",
        ]
        .into_iter()
        .enumerate()
        {
            rules.push(serde_json::from_value(serde_json::json!({"id":idx+100,"action":{"type":"block"},"condition":{"regexFilter":filter}})).unwrap());
        }
        let (set, errors) = Set::build(rules.into_iter());
        assert!(errors.is_empty());
        for s in [
            "https://example.com/path?banner-123.js",
            "https://a.example.com/abc",
            "http://example.com:88/",
            "https://xyz.org/path/abcde",
        ] {
            let q = RequestInfo {
                url: &Url::parse(s).unwrap(),
                method: "get",
                resource_type: ResourceType::Script,
                initiator: None,
                third_party: false,
                tab_id: None,
                allow_all: &[],
            };
            let mut indexed = BTreeSet::new();
            set.visit(&q, |r| {
                if r.matches(&q) {
                    indexed.insert(r.id);
                }
            });
            let direct = set
                .rules
                .iter()
                .filter(|r| r.matches(&q))
                .map(|r| r.id)
                .collect::<BTreeSet<_>>();
            assert_eq!(direct, indexed, "{s}");
        }
    }
}
