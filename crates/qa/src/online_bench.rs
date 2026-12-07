// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The part of `thoron-qa-browser online-bench` (the online benchmark suites, ROADMAP Q.1) that other checks use: the
//! switches that keep a covered window rendering at full speed.

/// A window another window covers is not slowed down, nor are its timers.
pub const KEEP_RENDERING: [&str; 4] = [
    "--disable-backgrounding-occluded-windows",
    "--disable-renderer-backgrounding",
    "--disable-background-timer-throttling",
    "--disable-features=CalculateNativeWinOcclusion",
];
