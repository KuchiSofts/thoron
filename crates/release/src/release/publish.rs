// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The update manifest of a release (ROADMAP P3.2), Thoron adblock's signed resources (P5.23), several variants
//! in one release (P2.12), and what `publish` checks before it asks GitHub for a draft.

use std::fs;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::{self, Value as Json};
use thoron_update_manifest as mf;

use super::*;

// --- the update manifest (ROADMAP P3.2) --------------------------------------------------------------------------

/// Where GitHub serves the asset `name` of the release tagged `tag`.
pub fn download_url(gh_repo: &str, tag: &str, name: &str) -> String {
    format!("https://github.com/{gh_repo}/releases/download/{tag}/{name}")
}

/// What the update manifest of a release says besides its packages. No key is kept here.
#[derive(Clone, Debug, PartialEq)]
pub struct ManifestPlan {
    pub channel: String,
    pub thoron_version: String,
    pub critical: bool,
    pub min_updater_version: String,
    /// The content of the manifest this one replaces on the channel.
    pub previous: Option<Json>,
    /// The fix after a halt: the content of the manifest the halt replaced, the halted release's (`--halted`).
    pub halted: Option<Json>,
    pub gh_repo: String,
    /// The clock, in seconds since 1970.
    pub published: i64,
    pub valid_days: i64,
}

impl ManifestPlan {
    pub fn tag(&self) -> String {
        release_tag(&self.thoron_version)
    }

    /// The Thoron version of the release a halt went back to, which the channel offers now, when this release is
    /// the fix after a halt: the manifest before this one is the halt, and it names that release as it is.
    pub fn back_to(&self) -> Option<&str> {
        self.halted.as_ref()?;
        self.previous.as_ref()?.get("thoron_version")?.as_str()
    }
}

/// What a manifest is planned from, besides the build tree.
#[derive(Clone, Copy, Debug)]
pub struct PlanOptions<'a> {
    pub channel: &'a str,
    pub critical: bool,
    pub min_updater_version: Option<&'a str>,
    pub previous_manifest: Option<&'a Path>,
    pub halted_manifest: Option<&'a Path>,
    pub gh_repo: &'a str,
    pub published: i64,
    pub valid_days: i64,
}

/// The content of a manifest a person gives with `option`.
fn given_manifest(path: &Path, option: &str) -> Result<Json, Error> {
    let raw = read_at_most(path, mf::MAX_MANIFEST_BYTES + 1)?;
    match mf::parse(&raw, &manifest_hosts()) {
        Ok(data) => Ok(data),
        Err(mf::Error::Manifest(problems)) => refuse(format!("{option} is not a manifest: {}", problems.join("; "))),
        Err(other) => Err(other.into()),
    }
}

/// The plan of a release's manifest, from the build tree and the manifest before it. The oldest updater allowed is
/// kept from the manifest before; only --min-updater-version changes it.
pub fn manifest_plan(src: &Path, o: &PlanOptions) -> Result<ManifestPlan, Error> {
    let Some(thoron) = read_thoron_version(src)?.filter(|t| !t.is_empty()) else {
        return refuse(
            "chrome/VERSION has no THORON_VERSION, which the update manifest names: run thoron-release version \
             thoron first",
        );
    };
    if !gh_repo_re().is_match(o.gh_repo) {
        return refuse(format!(
            "--gh-repo must look like KuchiSofts/thoron, got {}",
            py::repr(o.gh_repo)
        ));
    }
    let previous = o
        .previous_manifest
        .map(|path| given_manifest(path, "--previous-manifest"))
        .transpose()?;
    let halted = o
        .halted_manifest
        .map(|path| given_manifest(path, "--halted"))
        .transpose()?;
    let min_updater_version = match (o.min_updater_version, &previous) {
        (Some(given), _) => given.to_string(),
        (None, None) => {
            return refuse(
                "the first manifest of a channel needs --min-updater-version: the build version of the oldest \
                 updater that may apply this release",
            )
        }
        (None, Some(previous)) => previous
            .get("min_updater_version")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string(),
    };
    Ok(ManifestPlan {
        channel: o.channel.to_string(),
        thoron_version: thoron,
        critical: o.critical,
        min_updater_version,
        previous,
        halted,
        gh_repo: o.gh_repo.to_string(),
        published: o.published,
        valid_days: o.valid_days,
    })
}

/// The packages a release of `variant` is made of, by the kind of package a manifest knows. A Linux copy that
/// updates itself takes the .zip of the version folder: the browser's updater opens no .tar.xz (P3.23).
pub fn package_names(version: &str, variant: &str) -> [(&'static str, String); 2] {
    let portable = if variant.starts_with("linux-") {
        crate::portable_linux::update_zip_name(version, variant)
    } else {
        portable_name(version, variant)
    };
    [("installed", installer_name(version, variant)), ("portable", portable)]
}

/// The packages of the release folder an update can be made of, by kind of package.
pub fn package_files(dist: &Path, version: &str, variant: &str) -> Vec<(&'static str, PathBuf)> {
    package_names(version, variant)
        .into_iter()
        .map(|(kind, name)| (kind, dist.join(name)))
        .filter(|(_, path)| path.is_file())
        .collect()
}

fn file_entry(path: &Path, url: &str) -> Result<Json, Error> {
    mf::file_entry(path, url).map_err(|e| open_error(&e, path))
}

/// The deltas of a release folder whose names end with `suffix`, by the version each turns into this one.
fn deltas(dist: &Path, suffix: &str, gh_repo: &str, tag: &str) -> Result<Vec<(String, Json)>, Error> {
    let mut out = Vec::new();
    for path in glob(dist, &format!("thoron-*{suffix}")) {
        let name = name_of(&path);
        let base = name
            .get("thoron-".len()..name.len().saturating_sub(suffix.len()))
            .unwrap_or("")
            .to_string();
        out.push((base, file_entry(&path, &download_url(gh_repo, tag, &name))?));
    }
    Ok(out)
}

/// The `packages` of a manifest: the size and SHA-256 of each package as it lies in the release folder, and the
/// address the draft will serve it from.
pub fn manifest_packages(dist: &Path, version: &str, variant: &str, gh_repo: &str, tag: &str) -> Result<Json, Error> {
    let mut kinds = Json::map(Vec::<(&str, Json)>::new());
    for (kind, path) in package_files(dist, version, variant) {
        let entry = file_entry(&path, &download_url(gh_repo, tag, &name_of(&path)))?;
        kinds.set(kind, Json::map([("full", entry)]));
    }
    // The deltas of the portable package, keyed by the version each turns into this one (P4.1); the installed
    // copies' deltas carry the newer setup.exe, which installs what they make.
    for (kind, suffix) in [
        ("portable", format!("-to-{version}-{variant}-portable.delta")),
        ("installed", format!("-to-{version}-{variant}-installed.delta")),
    ] {
        let found = deltas(dist, &suffix, gh_repo, tag)?;
        if let (false, Some(package)) = (found.is_empty(), kinds.get_mut(kind)) {
            package.set("deltas", Json::map(found));
        }
    }
    if kinds.truthy() {
        Ok(Json::map([(variant, kinds)]))
    } else {
        Ok(Json::map(Vec::<(&str, Json)>::new()))
    }
}

/// The manifest's bytes for the plan, this build and these packages.
pub fn build_manifest(plan: &ManifestPlan, version: &str, packages: Json) -> Result<Vec<u8>, mf::Error> {
    mf::build(
        &mf::NewManifest {
            channel: plan.channel.as_str().into(),
            version: version.into(),
            thoron_version: plan.thoron_version.as_str().into(),
            critical: plan.critical.into(),
            min_updater_version: plan.min_updater_version.as_str().into(),
            packages,
            published: plan.published,
            valid_days: plan.valid_days,
            previous: plan.previous.as_ref(),
        },
        &manifest_hosts(),
    )
}

/// Why this release is not shown to be the fix after a halt, when the plan holds the manifest of the release that
/// was halted (ROADMAP P3.29). A halt has the content of the release it went back to, so by itself it reads as that
/// release's own manifest, given by mistake: the manifest it replaced is what shows it to be a halt, with a serial
/// above that one's. And the fix (`new`, this release's manifest when it could be built) is above the release that
/// was halted, or the copies that took it would read the fix as a downgrade and never take it.
fn after_halt_problems(plan: &ManifestPlan, new: Option<&Json>) -> Vec<String> {
    let (Some(halted), Some(previous)) = (&plan.halted, &plan.previous) else {
        return Vec::new();
    };
    let mut out: Vec<String> = mf::halt_problems(previous, halted)
        .into_iter()
        .map(|problem| {
            format!(
                "the manifest before this one (--previous-manifest) is not a halt of the one --halted names: \
                 {problem}"
            )
        })
        .collect();
    if let Some(new) = new {
        out.extend(
            mf::after_halt_problems(new, halted)
                .into_iter()
                .map(|problem| format!("after the halt of the release --halted names: {problem}")),
        );
    }
    out
}

/// Why no manifest could be signed for this release. Found before anything is packaged: the manifest is built once
/// with a stand-in for each package, so that only the packages themselves are still missing.
pub fn manifest_problems(
    plan: &ManifestPlan,
    version: &str,
    variant: &str,
    private_key: &[u8; 32],
    public_key: &[u8; 32],
) -> Result<Vec<String>, Error> {
    let mut out = Vec::new();
    if mf::public_key_of(private_key) != *public_key {
        out.push(
            "--manifest-key does not belong to the public key that copies of Thoron hold (--manifest-public-key)"
                .into(),
        );
    }
    if !mf::VARIANTS.contains(&variant) {
        out.push(format!(
            "{variant} is not a variant a manifest can name (known: {})",
            mf::VARIANTS.join(", ")
        ));
        return Ok(out);
    }
    let stand_ins = Json::map(package_names(version, variant).map(|(kind, name)| {
        let entry = Json::map([
            ("url", Json::from(download_url(&plan.gh_repo, &plan.tag(), &name))),
            ("size", Json::from(1i64)),
            ("sha256", Json::from("0".repeat(64))),
        ]);
        (kind, Json::map([("full", entry)]))
    }));
    let built = match build_manifest(plan, version, Json::map([(variant, stand_ins)])) {
        Ok(raw) => Some(mf::parse(&raw, &manifest_hosts())?),
        Err(mf::Error::Manifest(problems)) => {
            out.extend(problems);
            None
        }
        Err(other) => return Err(other.into()),
    };
    out.extend(after_halt_problems(plan, built.as_ref()));
    Ok(out)
}

/// Builds the manifest from the packages in the release folder, signs it and writes update.json and
/// update.json.sig. The signature is made, and verified, before either file is written; what was written is read
/// back and verified with the public key. A manifest never stays in the folder without a signature that holds:
/// when anything fails, what this call wrote is taken away again.
#[allow(clippy::too_many_arguments)]
pub fn write_manifest(
    dist: &Path,
    plan: &ManifestPlan,
    version: &str,
    variant: &str,
    private_key: &[u8; 32],
    public_key: &[u8; 32],
    now: i64,
    hooks: &Hooks,
) -> Result<Vec<PathBuf>, Error> {
    let packages = manifest_packages(dist, version, variant, &plan.gh_repo, &plan.tag())?;
    if !packages.truthy() {
        return refuse(format!(
            "no package of {variant} in {}; a manifest has nothing to name",
            shown(dist)
        ));
    }
    let hosts = manifest_hosts();
    let raw = build_manifest(plan, version, packages)?;
    let signature = (hooks.sign_manifest)(&raw, private_key, public_key, &hosts, now)?;
    let mut written: Vec<PathBuf> = Vec::new();
    let done = (|| -> Result<(), Error> {
        written.push(write_new(&dist.join(mf::MANIFEST_NAME), &raw)?);
        written.push(write_new(&dist.join(mf::SIGNATURE_NAME), &signature)?);
        (hooks.verify_manifest)(&read_bytes(&written[0])?, &read_bytes(&written[1])?, public_key, &hosts)?;
        Ok(())
    })();
    if let Err(error) = done {
        for path in &written {
            let _ = fs::remove_file(path);
        }
        return Err(error);
    }
    Ok(written)
}

/// Every file a manifest names, with where it stands in the manifest.
pub fn manifest_entries(data: &Json) -> Vec<(String, Json)> {
    let mut out = Vec::new();
    let pairs = |value: Option<&Json>| -> Vec<(String, Json)> {
        value
            .and_then(Json::as_map)
            .map(|pairs| {
                pairs
                    .iter()
                    .map(|(k, v)| (k.as_str().unwrap_or("").to_string(), v.clone()))
                    .collect()
            })
            .unwrap_or_default()
    };
    for (variant, kinds) in pairs(data.get("packages")) {
        for (kind, package) in pairs(Some(&kinds)) {
            out.push((
                format!("{variant}/{kind}/full"),
                package.get("full").cloned().unwrap_or(Json::Null),
            ));
            for (base, entry) in pairs(package.get("deltas")) {
                out.push((format!("{variant}/{kind}/deltas/{base}"), entry));
            }
        }
    }
    out
}

/// Why a verified manifest does not describe the files of this folder as the draft will serve them.
pub fn manifest_file_problems(data: &Json, dist: &Path, gh_repo: &str, tag: &str) -> Result<Vec<String>, Error> {
    let mut out = Vec::new();
    let base = download_url(gh_repo, tag, "");
    for (at, entry) in manifest_entries(data) {
        let url = entry.get("url").and_then(Json::as_str).unwrap_or("").to_string();
        let name = url.strip_prefix(&base).unwrap_or("");
        if name.is_empty() || name.contains('/') {
            out.push(format!(
                "{at} is at {url}, which is no file of release {tag} of {gh_repo}"
            ));
        } else if !dist.join(name).is_file() {
            out.push(format!("{at} names {name}, which is not in the folder"));
        } else if file_entry(&dist.join(name), &url)? != entry {
            out.push(format!(
                "{at}: the size and SHA-256 are not those of {name} in the folder"
            ));
        }
    }
    Ok(out)
}

/// The variants a manifest names packages of.
fn manifest_variants(data: &Json) -> Vec<String> {
    data.get("packages")
        .and_then(Json::as_map)
        .map(|pairs| {
            pairs
                .iter()
                .map(|(variant, _)| variant.as_str().unwrap_or("").to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// Why the manifest does not offer each variant of the folder its own packages. Copies are offered what the
/// manifest's `packages` name, and the gates of `publish` that ask which variants a release is made for read the
/// build records, so the two are held against each other: every variant the folder holds a build record of has
/// its packages in the manifest, each kind at the address of that variant's own file, and the manifest names no
/// other variant. `prepare` writes both for one variant and `combine` joins the manifests of its parts. The
/// manifest of one part in the folder of several, or one changed by hand and signed again, leaves copies with
/// nothing, or with another variant's package, while every other gate passes: each file it names is in the
/// folder, and its signature holds. That an entry is of its file's size and SHA-256 is `manifest_file_problems`'
/// to say. With no build record that names a variant there is nothing to hold the manifest against, and
/// `follow_up::publish_problems` refuses such a folder (from Thoron 0.1.10 on, when a release owes a record).
pub fn manifest_variant_problems(data: &Json, dist: &Path, gh_repo: &str, tag: &str) -> Vec<String> {
    let held = held_builds(dist);
    if held.is_empty() {
        return Vec::new();
    }
    let manifest = mf::MANIFEST_NAME;
    let mut out = Vec::new();
    for (build, variant) in &held {
        let Some(kinds) = data.get("packages").and_then(|packages| packages.get(variant.as_str())) else {
            out.push(format!(
                "{manifest} names no package of {variant}, which the folder holds a build of: copies of {variant} \
                 would be offered nothing by this release. A release folder keeps the manifest that prepare or \
                 combine wrote for it"
            ));
            continue;
        };
        for (kind, name) in package_names(build, variant) {
            let named = kinds
                .get(kind)
                .and_then(|package| package.get("full"))
                .and_then(|full| full.get("url"))
                .and_then(Json::as_str);
            match named {
                None if dist.join(&name).is_file() => out.push(format!(
                    "{manifest} names no {kind} package of {variant}, and the folder holds {name}: those copies \
                     would be offered nothing by this release"
                )),
                Some(url) if url != download_url(gh_repo, tag, &name) => out.push(format!(
                    "{manifest} gives the {kind} copies of {variant} {}, and their package is {name}",
                    url.rsplit('/').next().unwrap_or(url)
                )),
                _ => {}
            }
        }
    }
    out.extend(
        manifest_variants(data)
            .iter()
            .filter(|variant| !held.iter().any(|(_, held)| held == *variant))
            .map(|variant| {
                format!("{manifest} names packages of {variant}, and the folder holds no build record of it")
            }),
    );
    out
}

/// Why the manifest of a release folder may not be published: it is missing, unsigned, does not verify with the
/// public key, would be refused by a copy of Thoron today, names other files than the folder's, or names other
/// variants than the folder holds a build of.
pub fn signed_manifest_problems(
    dist: &Path,
    gh_repo: &str,
    tag: &str,
    public_key: &[u8; 32],
    now: i64,
) -> Result<Vec<String>, Error> {
    let (manifest, signature) = (dist.join(mf::MANIFEST_NAME), dist.join(mf::SIGNATURE_NAME));
    if !manifest.is_file() {
        return Ok(vec![format!(
            "there is none ({}); prepare makes it when it is given --manifest-key",
            name_of(&manifest)
        )]);
    }
    if !signature.is_file() {
        return Ok(vec![format!(
            "{} is not signed (no {})",
            name_of(&manifest),
            name_of(&signature)
        )]);
    }
    let raw = read_at_most(&manifest, mf::MAX_MANIFEST_BYTES + 1)?;
    let sig = read_at_most(&signature, mf::SIGNATURE_BYTES + 1)?;
    let data = match mf::verify(&raw, &sig, public_key, &manifest_hosts()) {
        Ok(data) => data,
        Err(mf::Error::Signature(_)) => {
            return Ok(vec![format!(
                "the signature does not hold with the public key given: {} or {} was changed after signing, or \
                 another key signed it",
                name_of(&manifest),
                name_of(&signature)
            )])
        }
        Err(mf::Error::Manifest(problems)) => return Ok(problems),
        Err(other) => return Err(other.into()),
    };
    let channel = data.get("channel").and_then(Json::as_str).unwrap_or("").to_string();
    let stale = mf::freshness(&data, &channel, 0, now, mf::CLOCK_SKEW_SECONDS)?;
    let mut out: Vec<String> = stale.into_iter().map(|(_, text)| text).collect();
    out.extend(manifest_file_problems(&data, dist, gh_repo, tag)?);
    out.extend(manifest_variant_problems(&data, dist, gh_repo, tag));
    Ok(out)
}

// --- Thoron adblock's scriptlets and stand-ins (ROADMAP P5.23) ---------------------------------------------------

/// The signed copy of Thoron adblock's scriptlets and stand-ins, as copies of Thoron take it in between releases.
/// Nothing is handed out that does not verify with the key those copies hold.
pub fn sign_adblock_bundle(
    resources: &str,
    serial: &str,
    private_key: &[u8; 32],
    public_key: &[u8; 32],
    hooks: &Hooks,
) -> Result<String, Error> {
    if mf::public_key_of(private_key) != *public_key {
        return refuse(
            "--adblock-key does not belong to the public key that copies of Thoron hold (--adblock-public-key)",
        );
    }
    let text = thoron_adblock_resources::sign(resources, serial, private_key)
        .map_err(|e| Error::Release(format!("Thoron adblock's resources: {}", e.text)))?;
    if (hooks.verify_adblock)(&text, public_key).as_deref() != Some(serial) {
        return refuse("Thoron adblock's signed resources do not verify; nothing is written");
    }
    Ok(text)
}

// --- publishing --------------------------------------------------------------------------------------------------

/// Why the folder is not what SHA256SUMS lists: a file that is missing, changed, or was put there later. Every file
/// of the folder is uploaded, so nothing else belongs in it.
pub fn checksum_problems(dist: &Path) -> Result<Vec<String>, Error> {
    let mut out = Vec::new();
    let mut listed: Vec<(String, String)> = Vec::new();
    for line in py::splitlines(&read_text(&dist.join("SHA256SUMS"), false)?) {
        match sum_line_re().captures(line) {
            Some(m) => {
                let (digest, name) = (m[1].to_string(), m[2].to_string());
                match listed.iter_mut().find(|(n, _)| *n == name) {
                    Some(pair) => pair.1 = digest,
                    None => listed.push((name, digest)),
                }
            }
            None => out.push("SHA256SUMS has a line that is not `<sha256>  <file name>`".into()),
        }
    }
    for (name, digest) in &listed {
        let path = dist.join(name);
        if !path.is_file() {
            out.push(format!("{name} is in SHA256SUMS and not in the folder"));
        } else if &sha256_file(&path)? != digest {
            out.push(format!("{name} does not have the SHA-256 that SHA256SUMS lists"));
        }
    }
    for path in iterdir(dist)? {
        let name = name_of(&path);
        if path.is_dir() {
            out.push(format!("{name} is a folder; a release folder holds files only"));
        } else if !listed.iter().any(|(n, _)| *n == name) && !UNLISTED.contains(&name.as_str()) {
            out.push(format!(
                "{name} is not in SHA256SUMS; only what prepare wrote belongs in the folder"
            ));
        }
    }
    Ok(out)
}

/// Every reason the release folder may not become a draft; empty when it may. This is all `publish` checks before
/// it asks GitHub for anything, and none of it leaves this computer.
///
/// Stricter than the Python release script on purpose: SHA256SUMS.minisig must hold with the published minisign
/// key (`published`, docs/release/keys/minisign.pub of --repo); the Python script only looked for the file.
pub fn publish_problems(
    dist: &Path,
    version: &str,
    gh_repo: &str,
    public_key: &[u8; 32],
    published: &str,
    now: i64,
) -> Result<Vec<String>, Error> {
    let mut out: Vec<String> = REQUIRED
        .iter()
        .filter(|(need, _)| !dist.join(need).is_file())
        .map(|(need, why)| format!("no {why} ({need}) in {}; nothing is published without it", shown(dist)))
        .collect();
    if dist.join("SHA256SUMS").is_file() {
        out.extend(checksum_problems(dist)?);
        if dist.join("SHA256SUMS.minisig").is_file() {
            out.extend(minisig_problems(dist, published)?);
        }
    }
    let tag = release_tag(version);
    out.extend(
        source_tag_problems(dist, &tag)
            .into_iter()
            .map(|p| format!("source: {p}")),
    );
    out.extend(
        licence_bundle_problems(dist)
            .into_iter()
            .map(|p| format!("licences: {p}")),
    );
    out.extend(
        signed_manifest_problems(dist, gh_repo, &tag, public_key, now)?
            .into_iter()
            .map(|p| format!("update manifest: {p}")),
    );
    Ok(out)
}

/// Creates the draft from a release folder; the `publish` command runs publish_problems() first. The tag a person
/// makes by publishing the draft is put on the commit the build was made from, so that the source tag the build
/// record names is the source of what is handed out. The announcement in Discussions is not asked for here: `gh`
/// refuses it for a draft, so the command that publishes the draft opens it. `gh` runs the command (the tests take
/// it instead).
pub fn publish(
    dist: &Path,
    version: &str,
    gh_repo: &str,
    gh: &dyn Fn(&[String]) -> Result<(), Error>,
) -> Result<(), Error> {
    for (need, why) in REQUIRED {
        if !dist.join(need).is_file() {
            return refuse(format!(
                "no {why} ({need}) in {}; nothing is published without it",
                shown(dist)
            ));
        }
    }
    let files: Vec<String> = iterdir(dist)?
        .into_iter()
        .filter(|p| !NOT_UPLOADED.contains(&name_of(p).as_str()))
        .map(|p| shown(&p))
        .collect();
    let mut command: Vec<String> = [
        "gh",
        "release",
        "create",
        &release_tag(version),
        "--draft",
        "--repo",
        gh_repo,
        "--target",
        &release_commit(dist)?,
        "--title",
        &format!("Thoron {version}"),
        "--notes-file",
        &shown(&dist.join("NOTES.md")),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    command.extend(files);
    gh(&command)
}

// --- several variants in one release (ROADMAP P2.12) -------------------------------------------------------------

/// The version and the variant of a single-variant release folder (its one build record), or None.
pub fn variant_of(folder: &Path) -> Option<(String, String)> {
    match held_builds(folder).as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    }
}

/// The notes without their "Downloads" section, which lists a folder's own files.
pub fn without_downloads(notes: &str) -> String {
    const HEAD: &str = "## Downloads\n";
    let at_line_start = |at: usize| at == 0 || notes.as_bytes()[at - 1] == b'\n';
    let mut out = String::new();
    let mut from = 0;
    loop {
        let found = notes[from..]
            .match_indices(HEAD)
            .map(|(i, _)| from + i)
            .find(|&i| at_line_start(i));
        let Some(start) = found else {
            out.push_str(&notes[from..]);
            return out;
        };
        out.push_str(&notes[from..start]);
        let body = start + HEAD.len();
        let end = (body..notes.len())
            .filter(|&i| notes.is_char_boundary(i) && at_line_start(i) && notes[i..].starts_with("## "))
            .find(|_| true)
            .unwrap_or(notes.len());
        from = end;
    }
}

/// A folder's notes without their "Update sizes" section, and that section ("" when there is none). The sizes of
/// a variant's packages and deltas are the folder's own, as its list of files is (P4.1): never the same for two
/// variants, and a Linux folder has none. The section is cut out as `prepare` adds it (`update_sizes`), with the
/// empty line before its head, so that what is left is the text every folder of the release must share.
pub fn split_update_sizes(notes: &str) -> (String, String) {
    let head = format!("{UPDATE_SIZES_HEAD}\n");
    let at_line_start = |at: usize| at == 0 || notes.as_bytes()[at - 1] == b'\n';
    let found = notes.match_indices(&head).map(|(i, _)| i).find(|&i| at_line_start(i));
    let Some(start) = found else {
        return (notes.to_string(), String::new());
    };
    let end = (start + head.len()..notes.len())
        .find(|&i| notes.is_char_boundary(i) && at_line_start(i) && notes[i..].starts_with("## "))
        .unwrap_or(notes.len());
    let start = if notes[..start].ends_with("\n\n") {
        start - 1
    } else {
        start
    };
    (
        format!("{}{}", &notes[..start], &notes[end..]),
        notes[start..end].to_string(),
    )
}

/// The "Update sizes" section the files of the single-variant release folder `folder` give: what its notes must
/// say of them, to the byte.
fn own_update_sizes(folder: &Path, version: &str, variant: &str) -> Result<String, Error> {
    let reports = folder_delta_reports(folder, version, variant)?;
    Ok(folder_update_sizes(folder, version, variant, &reports))
}

/// The notes' "Downloads" section for these sums.
pub fn downloads(sums: &str) -> String {
    let mut lines: Vec<String> = vec![
        "## Downloads".into(),
        String::new(),
        "| File | SHA-256 |".into(),
        "|---|---|".into(),
    ];
    for line in py::splitlines(sums).into_iter().filter(|l| !py::strip(l).is_empty()) {
        let line = line.trim_start_matches(py::is_space);
        let (digest, rest) = match line.find(py::is_space) {
            Some(at) => (&line[..at], line[at..].trim_start_matches(py::is_space)),
            None => (line, ""),
        };
        lines.push(format!(
            "| `{}` | `{digest}` |",
            py::strip(rest).trim_start_matches('*')
        ));
    }
    lines.extend([
        String::new(),
        "Check the files against `SHA256SUMS` and its signature, as described in the README (Verifying downloads)."
            .into(),
        String::new(),
        String::new(),
    ]);
    lines.join("\n")
}

/// What to do when a file several variants carry differs between them: the ones each build makes on its own, and
/// the ones a signature makes differ, go into one variant's folder only (ROADMAP P2.29).
fn one_carries_it(file: &str) -> &'static str {
    if file == SETUP || file == SETUP_ARM64 {
        "; each build makes its own and a signature differs each time: prepare the other variants with \
         --without-setup"
    } else if file.ends_with("-tools.zip") || file.ends_with("-tools.tar.xz") {
        "; give --tools to one variant of each processor"
    } else {
        ""
    }
}

/// Why these single-variant release folders do not make one release: each must be whole (its files as its
/// SHA256SUMS lists them, its manifest signed by the release key), all of one build from one commit, each of
/// another variant, with the same notes apart from what is each folder's own (its list of files, and the sizes
/// of its packages and deltas, which must be those of its files), the same manifest apart from its packages, and
/// the files they share (the licence bundle; ThoronSetup.exe and a tools archive, which one variant should
/// carry) the same.
///
/// Stricter than the Python release script on purpose: each part's SHA256SUMS.minisig must hold with the published
/// minisign key (`published`, docs/release/keys/minisign.pub of --repo), so that no file and its line in SHA256SUMS
/// can be swapped between prepare and combine.
pub fn combine_problems(
    sources: &[PathBuf],
    public_key: &[u8; 32],
    published: &str,
    now: i64,
) -> Result<Vec<String>, Error> {
    let mut out: Vec<String> = Vec::new();
    if sources.len() < 2 {
        return Ok(vec![
            "combine takes two release folders or more (--from, once for each)".into(),
        ]);
    }
    let mut seen: Vec<(String, PathBuf)> = Vec::new();
    let (mut variants, mut versions, mut commits, mut notes, mut manifests) = (
        Vec::new(),
        Vec::<String>::new(),
        Vec::<String>::new(),
        Vec::<String>::new(),
        Vec::<Json>::new(),
    );
    let hosts = manifest_hosts();
    for folder in sources {
        let name = name_of(folder);
        if !folder.is_dir() {
            out.push(format!("{name}: not a folder"));
            continue;
        }
        let Some((version, variant)) = variant_of(folder) else {
            out.push(format!(
                "{name}: not a release folder of one variant (one BUILDINFO-<version>-<variant>.json)"
            ));
            continue;
        };
        if !versions.contains(&version) {
            versions.push(version.clone());
        }
        variants.push(variant.clone());
        if folder.join("SHA256SUMS").is_file() {
            out.extend(checksum_problems(folder)?.into_iter().map(|p| format!("{name}: {p}")));
            out.extend(
                minisig_problems(folder, published)?
                    .into_iter()
                    .map(|p| format!("{name}: {p}")),
            );
        } else {
            out.push(format!("{name}: no SHA256SUMS"));
        }
        match release_commit(folder) {
            Ok(commit) => {
                if !commits.contains(&commit) {
                    commits.push(commit);
                }
            }
            Err(error) => out.push(format!("{name}: {}", error.text())),
        }
        if folder.join("NOTES.md").is_file() {
            let (text, sizes) = split_update_sizes(&without_downloads(&read_text(&folder.join("NOTES.md"), false)?));
            // a folder's sizes are compared with no other folder's: they are held against its own files
            match own_update_sizes(folder, &version, &variant) {
                Ok(own) if own == sizes => {}
                Ok(_) => out.push(format!(
                    "{name}: the update sizes in its notes are not those of its packages and deltas"
                )),
                Err(error) => out.push(format!("{name}: {}", error.text())),
            }
            if !notes.contains(&text) {
                notes.push(text);
            }
        } else {
            out.push(format!("{name}: no NOTES.md"));
        }
        let read = read_at_most(&folder.join(mf::MANIFEST_NAME), mf::MAX_MANIFEST_BYTES + 1).and_then(|raw| {
            read_at_most(&folder.join(mf::SIGNATURE_NAME), mf::SIGNATURE_BYTES + 1).map(|sig| (raw, sig))
        });
        let verified = read.and_then(|(raw, sig)| mf::verify(&raw, &sig, public_key, &hosts).map_err(Error::from));
        match verified {
            Ok(data) => {
                // the manifest of another part verifies too, and its packages would be joined in for this one
                let named = manifest_variants(&data);
                if named != [variant.clone()] {
                    out.push(format!(
                        "{name}: its update manifest names {}, and the folder is of {variant}: it is not the \
                         manifest prepare wrote for this folder",
                        if named.is_empty() {
                            "no variant".to_string()
                        } else {
                            named.join(", ")
                        }
                    ));
                }
                manifests.push(data)
            }
            Err(error) => out.push(format!(
                "{name}: its update manifest does not verify with the public key ({})",
                class_name(&error)
            )),
        }
        for path in iterdir(folder)? {
            let file = name_of(&path);
            if REMADE.contains(&file.as_str()) || !path.is_file() {
                continue;
            }
            match seen.iter().find(|(n, _)| *n == file) {
                Some((_, first)) => {
                    if sha256_file(&path)? != sha256_file(first)? {
                        out.push(format!(
                            "{file} differs between {} and {name}{}",
                            name_of(&parent_of(first)),
                            one_carries_it(&file)
                        ));
                    }
                }
                None => seen.push((file, path)),
            }
        }
    }
    if versions.len() > 1 {
        versions.sort();
        out.push(format!("the folders are of different builds: {}", versions.join(", ")));
    }
    let mut distinct = variants.clone();
    distinct.sort();
    distinct.dedup();
    if distinct.len() != variants.len() {
        out.push("two folders are of the same variant".into());
    }
    if commits.len() > 1 {
        out.push("the folders were built from different commits".into());
    }
    if notes.len() > 1 {
        out.push("the notes differ beyond their lists of files".into());
    }
    if let Some(first) = manifests.first() {
        let style = pyjson::Style::default().sort_keys(true);
        let mut rest: Vec<String> = manifests
            .iter()
            .map(|m| {
                let mut m = m.clone();
                // each prepare signs at its own time: those fields differ, and combine keeps the newest
                for field in ["packages", "published", "expires", "serial"] {
                    m.remove(field);
                }
                pyjson::dumps(&m, style)
            })
            .collect();
        rest.sort();
        rest.dedup();
        if rest.len() > 1 {
            out.push("the update manifests differ beyond their packages and signing times (channel, version, critical or oldest updater)".into());
        }
        let channel = first.get("channel").and_then(Json::as_str).unwrap_or("").to_string();
        if let Some((_, text)) = mf::freshness(first, &channel, 0, now, mf::CLOCK_SKEW_SECONDS)? {
            out.push(format!("update manifest: {text}"));
        }
    }
    Ok(out)
}

/// One release folder from several single-variant ones (combine_problems first): their files, one SHA256SUMS of
/// all of them, the notes with all of them, and one update manifest that names every variant, signed, with
/// everything else as each manifest had it and the signing time (published, expires, serial) of the newest. The SHA256SUMS signature (minisign) is made by the caller.
pub fn combine(
    sources: &[PathBuf],
    dist: &Path,
    private_key: &[u8; 32],
    public_key: &[u8; 32],
    now: i64,
    hooks: &Hooks,
) -> Result<Vec<PathBuf>, Error> {
    if not_empty(dist)? {
        return refuse(format!(
            "{} is not empty; a release folder is never overwritten",
            shown(dist)
        ));
    }
    make_dirs(dist)?;
    let done = (|| -> Result<(), Error> {
        let hosts = manifest_hosts();
        let mut packages = Json::map(Vec::<(&str, Json)>::new());
        let mut data = None;
        for folder in sources {
            for path in iterdir(folder)? {
                let name = name_of(&path);
                if path.is_file() && !REMADE.contains(&name.as_str()) && !dist.join(&name).exists() {
                    copy2(&path, &dist.join(&name))?;
                }
            }
            let manifest = mf::verify(
                &read_bytes(&folder.join(mf::MANIFEST_NAME))?,
                &read_bytes(&folder.join(mf::SIGNATURE_NAME))?,
                public_key,
                &hosts,
            )?;
            for (variant, kinds) in manifest
                .get("packages")
                .and_then(Json::as_map)
                .map(<[_]>::to_vec)
                .unwrap_or_default()
            {
                packages.set(variant, kinds);
            }
            // the parts differ only in packages and signing time (combine_problems): the newest is kept
            let published = |m: &Json| m.get("published").and_then(Json::as_str).unwrap_or("").to_string();
            if data
                .as_ref()
                .is_none_or(|kept: &Json| published(&manifest) > published(kept))
            {
                data = Some(manifest);
            }
        }
        let mut listed: Vec<PathBuf> = iterdir(dist)?
            .into_iter()
            .filter(|p| p.is_file() && !UNLISTED.contains(&name_of(p).as_str()))
            .collect();
        sort_paths(&mut listed);
        let sums = sums_of(&listed)?;
        write_lf(&dist.join("SHA256SUMS"), &sums)?;
        let first = sources.first().map(|s| s.join("NOTES.md")).unwrap_or_default();
        let (notes, _) = split_update_sizes(&without_downloads(&read_text(&first, false)?));
        let marker = "## Source and licences";
        let mut notes = if notes.contains(marker) {
            notes.replacen(marker, &(downloads(&sums) + marker), 1)
        } else {
            format!("{}\n\n{}", notes.trim_end_matches('\n'), downloads(&sums))
        };
        // what every folder says, then the sizes of each variant's own packages and deltas under its name
        // (combine_problems held each folder's against its files)
        let section = format!("\n{UPDATE_SIZES_HEAD}\n\n");
        let mut sizes: Vec<(String, String)> = Vec::new();
        for folder in sources {
            let Some((version, variant)) = variant_of(folder) else {
                continue;
            };
            let own = own_update_sizes(folder, &version, &variant)?;
            if let Some(lines) = own.strip_prefix(&section) {
                sizes.push((variant, lines.to_string()));
            }
        }
        sizes.sort();
        if !sizes.is_empty() {
            notes += &format!("\n{UPDATE_SIZES_HEAD}\n");
            for (variant, lines) in &sizes {
                notes += &format!("\n{variant}:\n\n{lines}");
            }
        }
        write_lf(&dist.join("NOTES.md"), &notes)?;
        let mut whole = data.unwrap_or(Json::Null);
        whole.set("packages", packages);
        let raw = mf::serialize(&whole, &hosts)?;
        let signature = (hooks.sign_manifest)(&raw, private_key, public_key, &hosts, now)?;
        write_new(&dist.join(mf::MANIFEST_NAME), &raw)?;
        write_new(&dist.join(mf::SIGNATURE_NAME), &signature)?;
        mf::verify(
            &read_bytes(&dist.join(mf::MANIFEST_NAME))?,
            &read_bytes(&dist.join(mf::SIGNATURE_NAME))?,
            public_key,
            &hosts,
        )?;
        Ok(())
    })();
    if let Err(error) = done {
        let _ = fs::remove_dir_all(dist);
        return Err(error);
    }
    iterdir(dist)
}
