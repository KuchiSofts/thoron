// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron's branding images, made as tools/branding made them: the logo as PNG sizes and a Windows .ico, the
//! wordmark, the social preview and release banner, and the icons of the files Thoron opens. The drawings are SVG; a headless Chromium-family browser
//! with a throwaway profile turns them into PNG, so the PNG bytes are the browser's, and the .ico packs them as
//! they are.

pub mod browser;
pub mod file_icons;
pub mod ico;
pub mod icons;
pub mod social;
pub mod wordmark;

#[cfg(test)]
mod tests;
