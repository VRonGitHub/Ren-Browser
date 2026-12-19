/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! WebExtension core logic for the Ren browser. Pure Rust; no Servo dependency.

pub mod dnr;
pub mod i18n;
pub mod install;
pub mod manifest;
pub mod patterns;
