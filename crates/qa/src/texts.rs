// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The long texts of the Python modules, word for word: their docstrings (the programs' help), the scripts the
//! checks run in Windows Sandbox and on the Ubuntu test machines, and the pages and scripts they give the browser.

/// The help of `thoron-qa cdp` (the Python tool's docstring).
pub const CDP_DOC: &str = r#"Minimal DevTools client for checking WebUI pages in a test build (ROADMAP P2.23).

Starts the browser headless on a throwaway profile with DevTools on 127.0.0.1 (random port), opens a
chrome:// page in a new tab and returns its text (shadow DOM included) and a PNG screenshot. Standard
library only: a small WebSocket client is enough for request/response DevTools calls.
    thoron-qa cdp --browser <out>\thoron.exe --work <scratch> --page chrome://settings/help
        --png about.png [--text about.txt]
"#;

/// The page's text, walking open shadow roots (settings pages are web components).
pub const TEXT_JS: &str = r#"(() => { const out = []; const walk = (n) => {
  if (n.nodeType === 3) { const t = n.textContent.trim(); if (t) out.push(t); return; }
  if (n.shadowRoot) walk(n.shadowRoot);
  for (const c of n.childNodes) walk(c);
}; walk(document.body); return out.join('\n'); })()"#;

/// The help of `thoron-qa bench` (the Python tool's docstring).
pub const BENCH_DOC: &str = r#"Offline benchmark harness (ROADMAP Q.1): start-up time, memory (private bytes) with 1 and 20 tabs, idle CPU.

Every run uses a throwaway profile of its own in --work (for start-up, a copy of a profile that one earlier start
made, as a returning person's is), the sandbox stays on, and every page comes from a
local server on 127.0.0.1, so nothing leaves the machine and no real profile is touched. Each value is
measured --runs times (start-up --startup-runs times, 30 unless given), after --warmup runs that are measured and dropped (the first start of a series
reads the program from disk and is much slower than the rest; on a PC in use it doubled the start-up time
and the memory of 20 tabs); the report gives the median and the spread ((max - min) / abs(median)), and marks a
value repeatable when the spread is within 3 %. Idle CPU is a value near 0, and 3 % of 0.1 % of the
processor is less than one timer of the browser adds, so it counts as repeatable when its runs are within
0.1 points of the whole processor (REPEATABLE_FLOOR). When a zero median has a nonzero range, only the
absolute limit applies. The report shows n/a for that spread. For compatibility the JSON keeps the numeric
zero and sets spread_defined or series_spread_defined to false. Identical zeroes have zero spread.
The online suites (Speedometer 3, JetStream 2, MotionMark) are `thoron-qa-browser online-bench`.

With --series N the whole measurement is made N times, one series after the other, and each measure also gets
the median of each series and their spread ((max - min) / abs(median of the medians)): the suite is repeatable when
the medians of its series agree within 3 % (or within the floor), whatever single runs did. The release gate
(thoron-perf-gate) compares medians, so that is the repeatability it needs; a single run on a PC in use can
still be thrown off by other work, and the per-run spread stays in the report beside it. The overall median and
per-run spread are then those of every run of every series. The baseline is measured in series, so a release
benchmark for the gate is too (--series 3); the gate refuses one in single runs.

The result names the build it measured in "version": the one version folder beside the program
(158.0.8127.3010), or the program's own file version in a build's out folder. It is read from the browser,
never from --label, and the release tools take a result only for the build it names. It also names the
binary it measured in "binary_sha256" (ROADMAP Q.16), on Windows and on Linux: the SHA-256 of chrome.dll of
that version folder (or beside the program), on Linux of the program itself; the release tools take a result
only when it is the build's own binary, so on Windows start the copy that ships, <out>\Chrome-bin\thoron.exe
(or the installed Application\thoron.exe), not the out dir's unsigned one.

A setting under test (ROADMAP Q.12 to Q.15): --setting <file> starts every browser of the measurement with the
switches of a file of tools/qa/settings and writes its preferences into each new profile before the start;
--browser-arg adds switches of one's own. Both are recorded in the result under "setting", and the release gate
refuses such a result, so a setting is never taken for the build as it ships. A setting that would give the
browser a switch twice with two values is refused before anything starts, and so is a run whose browser would
read a thoron-flags.conf (beside the program or in %APPDATA%\Thoron on Windows, in $XDG_CONFIG_HOME/thoron on
Linux), as its switches would be added unseen. --tabs N measures only the memory with N tabs
(memory_<N>_tabs_mb), the same way as with 20: 50 tabs against Chrome of the same version is ROADMAP Q.13's
measure. Memory is the private bytes of the browser's processes: on Linux Private_Clean and Private_Dirty of
each process's smaps_rollup, and a process the system will not show stops the measure.
With --different-sites, tab i is a page of its own site (site-<i>.test, mapped to 127.0.0.1 by the tool;
HTTPS upgrades are off in that run, as in the other checks with test sites), and the run is offline: every other
name is unreachable, while the one-site run is not, so the two keys' results also differ in the browser's
background traffic and are not to be compared with each other. Site isolation gives each tab its own renderer
as it does for a person's tabs; the result's key is then memory_<N>_tabs_<N>_sites_mb. Without it the N tabs
are pages of one site (the default).
--busy-tabs N measures only the idle CPU with N tabs in the background whose pages run a timer and an animation,
one still page in front (idle_cpu_<N>_busy_tabs_pct): the browser is meant to throttle such tabs, so the value
should stay near 0. A run fails when a busy tab is not in the background. It is measured in the first minute,
before Chromium's stronger throttling of tabs hidden for five minutes starts.
    thoron-qa bench --browser <out>\Chrome-bin\thoron.exe --work C:\thoron-build\bench --runs 5 --warmup 1
        --series 3 --out docs/perf/<name>.json --md docs/perf/<name>.md
    thoron-qa bench --browser <exe> --work <dir> --tabs 50 --setting tools/qa/settings/<name>.json --out <file>
"#;

/// The help of `thoron-qa sandbox-install-check` (the Python tool's docstring).
pub const SANDBOX_INSTALL_DOC: &str = r#"Thoron's installer on a clean Windows, in Windows Sandbox (ROADMAP P2.8, Q.6): install, first start, uninstall.

Nothing runs on this PC itself. A Windows Sandbox starts (a clean Windows every time, gone when it closes) with
networking off, the installer in a folder it may only read and an empty folder it writes its findings to. A
program inside it (thoron-qa-sandbox-inside, which the check copies in from --tools):

    install    runs the installer for the user (`--silent --do-not-launch-chrome`, from the Sandbox's own disk):
               Thoron's program, its version folder and its entry among the installed programs are there
    file types SHTML, XHTML (.xht, .xhtml), MHTML, SVG and WebP files have a ProgID of their own (ThoronSHT,
               ThoronXHT, ThoronMHT, ThoronSVG, ThoronWEBP; B.5) whose icon is the type's own in thoron.exe
               (7 to 11), and each type offers it ("Open with"); after the uninstall none of it is left
    task       the daily update task (P3.10): a per-user install registers it in Task Scheduler for the user
               (the installed version's ThoronSetup.exe --scheduled, with the user's own rights); started, its
               run waits in the queue for a network (the Sandbox has none), and ThoronSetup --scheduled run
               directly ends with 4 (no network); switched off by hand (with another
               program in it) and installed again, it is Thoron's task again and still off; the uninstall
               removes it; an install for every user has none
    start      starts Thoron once with its window and closes the window as a person would: Thoron ends by
               itself within 30 s and has made its profile (`User Data`)
    delta      (with --installed-delta, --delta-updater and --delta-to) applies an installed copy's delta
               with the updater (`--apply-installed-delta`, P4.1): the newer version's folder is there, the
               staged files are gone, and Thoron starts on the newer version with the profile kept
    update     (with --update) starts Thoron again and, while it runs, installs the newer build over it
               (Chromium's in-use update, status 30): new_thoron.exe waits beside thoron.exe; after the window
               is closed and Thoron started again it runs from the newer version folder, new_thoron.exe is
               gone and the profile is kept. For every user of the PC the installer ends the running browser
               and updates in place instead (status 2; the inherited installer patch)
    own task   (with --update-without-admin, P3.54; --installer is Thoron 0.1.13 or older) the newer build is
               installed without administrator rights, as a person's Thoron does it: Windows refuses it the task
               the first install made with them, so it makes one of its own, still switched off; on, that one
               runs. update.log says so. Switched off, it stays off at the next update. An install with
               administrator rights takes the first task again and removes the other, and the install after it
               and the uninstall, both without them, may change and remove the first
    uninstall  runs Thoron's own uninstaller (`--uninstall --force-uninstall`, no question asked): the program,
               its entry and the file types' ProgIDs are gone, and the profile, with a file put into it, is kept, as it is by default

With --system-level every step is the one for all users of the PC: the installer and uninstaller get
`--system-level`, the program goes to Program Files and its entry to the PC's list; the profile stays the
user's own. Then the program shuts the Sandbox down. Windows Sandbox must be on (Windows 11 Pro; it opens a
window for a few minutes).
    thoron-qa sandbox-install-check --installer <out>\thoron_AVX2_mini_installer.exe --work <scratch>
        [--update <newer build>\thoron_AVX2_mini_installer.exe [--update-without-admin]] [--system-level]
        [--timeout 900] [--tools <target>\release]
"#;

/// thoron-qa wsl-test-vm's docstring: the help of `thoron-qa wsl-test-vm`
pub const WSL_VM_DOC: &str = r#"Ubuntu test machines that go back to a clean state in one step (ROADMAP Q.6), as WSL distributions.

Each test machine is its own WSL distribution named `thoron-test-<release>` (Ubuntu 24.04 and 26.04 LTS from
Microsoft's store images), with a plain user `tester` who may use sudo, and nothing else installed. Its clean
state is a snapshot made right after that (`wsl --export`). `restore` throws the machine away and imports the
snapshot again: one step, a minute or so, whatever a test did to it. Only distributions whose name starts with
`thoron-test-` are ever touched; a person's own distributions are never named, stopped or changed.

    thoron-qa wsl-test-vm list --root <folder with clean\ and the machines' folders>
    thoron-qa wsl-test-vm restore --root <folder> --name thoron-test-2404
    thoron-qa wsl-test-vm run --root <folder> --name thoron-test-2604 -- <command and arguments>

What WSL is not: it has no AppArmor by default (so the AppArmor side of Chromium's sandbox, P2.9 and S.5, is not
what a desktop Ubuntu has), and its desktop is WSLg (Wayland and X11 windows, no GNOME or KDE session).
"#;

/// The help of `thoron-qa linux-package-check` (the Python tool's docstring).
pub const LINUX_PACKAGE_DOC: &str = r#"Thoron's Linux package on clean Ubuntu machines (ROADMAP P2.4, P2.9, P2.21, P2.6, S.5). Run on Windows.

On each test machine of thoron-qa wsl-test-vm (Ubuntu 24.04 and 26.04, WSL distributions put back to their
clean state first; networking on for apt and, with --online, for the Widevine step) this check, as root and as
the plain user `tester`:

    install      installs the .deb with apt, which brings what it depends on; its files are listed
    names        no installed file or folder is named after Thorium, no Widevine module is in it, and none of
                 upstream's extras (thoron-release package-audit's rules)
    coexists     upstream's thorium-browser .deb installs beside it: no file belongs to both, `thoron` and
                 `thorium-browser` are both there with a desktop entry each, each opens on the machine's
                 display (WSLg) for 20 s, and each keeps its profile in its own folder (~/.config/thoron,
                 ~/.config/thorium)
    sandbox      chrome://sandbox, read through DevTools (thoron-qa cdp), reports the sandbox as on: the
                 Seccomp-BPF layer and the namespace layer; the page's text is kept as the release's evidence
    lintian      lintian finds no error in the package, with the tags Chromium's own lint step accepts for its
                 packages (installed into /opt, libraries linked in, a set-user-id sandbox helper)
    upgrade      (the profile made by a headless start into ~/.config/thoron when no window could make it)
                 the same package with a higher version installs over it and leaves the profile byte for
                 byte as it was; Thoron opens it again afterwards
    remove       `apt remove` takes the program and its command away and leaves the person's profile
    widevine     (--online) thoron-qa-linux widevine-check on the installed browser: the module is fetched when
                 asked for and a page gets Widevine keys (no playback: the machine has no sound)
    network      (--netlog) thoron-qa-linux netlog-hosts on the installed browser: the hosts a fresh profile
                 contacts on its own, written next to the results (hosts.md) for docs/security/NETWORK.md

With `--ozone x11` the browsers use WSLg's X11 display instead of its Wayland one: after WSLg restarted, its
Wayland can stall every Chromium-based browser at the start (158 and 159 alike) until WSL starts again.

What WSL is not: it has no AppArmor (so chrome://sandbox runs without the AppArmor profile a desktop Ubuntu
needs for user namespaces; the .deb's profile is installed but not loaded) and no GNOME or KDE session.

    thoron-qa linux-package-check --deb <thoron-browser_*.deb> --upstream <thorium-browser_*.deb>
        --root <test machines folder> --work <scratch> [--machine thoron-test-2404] [--online]
Exit status 0 only when every step passes on every machine.
"#;

/// The script each Ubuntu test machine runs as root (written as check.sh, LF line ends).
pub const SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# Run as root inside a clean test machine: $1 work folder, $2 Thoron's .deb, $3 upstream's .deb, $4 tools, $5 online,
# $6 network log
set -u
W="$1"; DEB="$2"; UP="$3"; TOOLS="$4"; ONLINE="$5"; NETLOG="$6"; OZONE="${7:-wayland}"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"
export DEBIAN_FRONTEND=noninteractive
step() { echo "$1" > "$out/reached"; }
as_tester() { runuser -u tester -- env HOME=/home/tester DISPLAY=:0 WAYLAND_DISPLAY=wayland-0 \
  XDG_RUNTIME_DIR=/mnt/wslg/runtime-dir PULSE_SERVER=/mnt/wslg/PulseServer "$@"; }
opens() {  # $1 program, $2 name for the files: opens on the display for 20 s, then closes
  # WSLg's display sometimes is not there at all: then the browser starts without one (headless), which still
  # shows it starts and runs; the file "$2-mode" says which
  local how="--ozone-platform=$OZONE"
  [ -S /mnt/wslg/runtime-dir/wayland-0 ] || how="--headless=new --remote-debugging-port=0"
  echo "$how" > "$out/$2-mode"
  as_tester bash -c "'$1' --no-first-run --no-default-browser-check $how about:blank > '$out/$2-run.txt' 2>&1 & p=\$!; sleep 20; \
    if kill -0 \$p 2>/dev/null; then echo running > '$out/$2-ran'; kill -TERM \$p; sleep 5; kill -KILL \$p 2>/dev/null; fi; true"
}
cp "$DEB" /tmp/thoron.deb; cp "$UP" /tmp/upstream.deb
step install
apt-get update -qq > "$out/apt-update.txt" 2>&1
apt-get install -y -qq /tmp/thoron.deb > "$out/apt-install.txt" 2>&1; echo $? > "$out/install_exit"
dpkg -L thoron-browser > "$out/files.txt" 2>&1
while read -r f; do [ -f "$f" ] && echo "$f"; done < "$out/files.txt" > "$out/regular-files.txt"
dpkg-query -W -f='${Version}' thoron-browser > "$out/version.txt" 2>&1
# the machine's display (WSLg's Wayland; its X11 socket is not always there) comes up a little after the
# machine starts
for i in $(seq 90); do [ -S /mnt/wslg/runtime-dir/wayland-0 ] && break; sleep 1; done
[ -S /mnt/wslg/runtime-dir/wayland-0 ] && echo yes > "$out/display" || echo no > "$out/display"
step coexists
apt-get install -y -qq /tmp/upstream.deb > "$out/apt-upstream.txt" 2>&1; echo $? > "$out/upstream_exit"
dpkg -L thorium-browser > "$out/upstream-files.txt" 2>&1
while read -r f; do [ -f "$f" ] && echo "$f"; done < "$out/upstream-files.txt" > "$out/upstream-regular-files.txt"
command -v thoron-browser > "$out/which-thoron.txt"; command -v thorium-browser > "$out/which-thorium.txt"
ls /usr/share/applications > "$out/desktop.txt"
opens thoron-browser thoron
opens thorium-browser thorium
ls -A /home/tester/.config > "$out/config-dirs.txt" 2>&1
step sandbox
as_tester "$TOOLS/thoron-qa" cdp --browser /usr/bin/thoron-browser --work /tmp/cdp --page chrome://sandbox \
  --png /tmp/sandbox.png --text "$out/sandbox.txt" > "$out/cdp.txt" 2>&1
step lintian
apt-get install -y -qq lintian > "$out/apt-lintian.txt" 2>&1
# with the tags Chromium's own lint step accepts for its packages (chrome/installer/linux/debian/lint_package.py):
# a browser that is no distribution's package installs into /opt, links some libraries in, and its sandbox helper
# is set-user-id
lintian --tag-display-limit 0 --suppress-tags dir-or-file-in-opt,embedded-library,setuid-binary \
  /tmp/thoron.deb > "$out/lintian.txt" 2>&1; echo $? > "$out/lintian_exit"
step upgrade
# the profile the upgrade and the removal must keep: when the display let no window make it, a headless start
# pointed at the person's own profile folder makes it (headless otherwise keeps a folder of its own)
if [ ! -d /home/tester/.config/thoron/Default ]; then
  as_tester timeout 90 /usr/bin/thoron-browser --headless=new --no-first-run --no-default-browser-check \
    --user-data-dir=/home/tester/.config/thoron --dump-dom about:blank > "$out/headless-profile.txt" 2>&1
  echo headless > "$out/profile-by"
  # the launcher script can return before the browser has written the profile
  for i in $(seq 30); do [ -d /home/tester/.config/thoron/Default ] && break; sleep 1; done
fi
[ -d /home/tester/.config/thoron/Default ] && echo yes > "$out/profile-made"
before=$(cd /home/tester/.config/thoron && find . -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum)
rm -rf /tmp/up && dpkg-deb -R /tmp/thoron.deb /tmp/up
sed -i "s/^Version: \(.*\)$/Version: \1+upgradetest1/" /tmp/up/DEBIAN/control
dpkg-deb -Zgzip -z1 -b /tmp/up /tmp/thoron-up.deb > "$out/repack.txt" 2>&1
apt-get install -y -qq /tmp/thoron-up.deb > "$out/apt-upgrade.txt" 2>&1; echo $? > "$out/upgrade_exit"
dpkg-query -W -f='${Version}' thoron-browser > "$out/version-after.txt" 2>&1
after=$(cd /home/tester/.config/thoron && find . -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum)
[ "$before" = "$after" ] && echo same > "$out/profile-kept" || echo changed > "$out/profile-kept"
opens thoron-browser thoron-again
if [ "$ONLINE" = 1 ]; then
  step widevine
  as_tester "$TOOLS/thoron-qa-linux" widevine-check --browser /usr/bin/thoron-browser --work /tmp/widevine --no-playback \
    > "$out/widevine.txt" 2>&1; echo $? > "$out/widevine_exit"
fi
if [ "$NETLOG" = 1 ]; then
  step network
  as_tester "$TOOLS/thoron-qa-linux" netlog-hosts --browser /usr/bin/thoron-browser --work /tmp/netlog --seconds 240 --runs 2 \
    --label "Thoron 158 on Linux" --md "$out/hosts.md" --json "$out/hosts.json" > "$out/netlog.txt" 2>&1
  echo $? > "$out/netlog_exit"
fi
step remove
apt-get remove -y -qq thoron-browser > "$out/apt-remove.txt" 2>&1; echo $? > "$out/remove_exit"
{ [ -e /opt/kuchisofts/thoron ] && echo program; [ -e /usr/bin/thoron-browser ] && echo command
  [ -d /home/tester/.config/thoron/Default ] && echo profile; } > "$out/after-remove.txt"
step done
"#;

/// The warm-up page of the ad blocking checks: it reports nothing and frames nothing.
pub const WARM_HTML: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Thoron cosmetic check, warm-up</title></head><body><p>warm-up</p></body></html>"#;

/// `thoron-qa-mail about-updater-check`: reads the About page's update line.
pub const READ_STATUS: &str = r#"
(() => {
  const all = [];
  const walk = (root) => {
    for (const el of root.querySelectorAll('*')) {
      all.push(el);
      if (el.shadowRoot) walk(el.shadowRoot);
    }
  };
  walk(document);
  const leaf = all.find(el => el.children.length === 0 && /^Based on /.test((el.textContent || '').trim()));
  const based = leaf ? leaf.textContent.trim().slice(0, 80) : '';
  const line = all.find(el => el.id === 'updateStatusMessage');
  if (!line) return JSON.stringify({found: false, based});
  const box = line.getBoundingClientRect();
  const shown = !line.hidden && box.width > 0 && box.height > 0 &&
      getComputedStyle(line).display !== 'none' && getComputedStyle(line).visibility !== 'hidden';
  return JSON.stringify({found: true, shown, text: (line.innerText || '').trim().slice(0, 300), based});
})()
"#;

/// `thoron-qa-linux linux-keyring-check`: the KDE machine's set-up, as root.
pub const KDE_SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# As root inside a clean test machine: $1 work folder, $2 Thoron's .deb, $3 upstream's .deb, $4 tools, $5 the
# check whose probe runs in the KDE session (a command of thoron-qa-linux)
set -u
W="$1"; DEB="$2"; UP="$3"; TOOLS="$4"; CHECK="${5:-linux-keyring-check}"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"; chmod 777 "$out"
export DEBIAN_FRONTEND=noninteractive
cp "$DEB" /tmp/thoron.deb; cp "$UP" /tmp/upstream.deb
apt-get update -qq > "$out/apt-update.txt" 2>&1
# KWallet 6 where Ubuntu has it (26.04), KWallet 5 otherwise (24.04)
if apt-cache show kwallet6 > /dev/null 2>&1; then kde=6; wallet="kwallet6"; else kde=5; wallet="libkf5wallet-bin"; fi
echo "$kde" > "$out/kde"
apt-get install -y -qq /tmp/thoron.deb /tmp/upstream.deb $wallet dbus-x11 libglib2.0-bin xvfb x11-utils sqlite3 openssl \
  > "$out/apt-install.txt" 2>&1
echo $? > "$out/install_exit"
install -d -m 700 -o tester -g tester /tmp/xdg-tester
cp "$W/kde-session.sh" /tmp/kde-session.sh; chmod 755 /tmp/kde-session.sh
runuser -u tester -- env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE HOME=/home/tester XDG_RUNTIME_DIR=/tmp/xdg-tester \
  DISPLAY=:77 QT_QPA_PLATFORM=xcb XDG_CURRENT_DESKTOP=KDE KDE_SESSION_VERSION=$kde \
  dbus-run-session -- bash /tmp/kde-session.sh "$out" "$TOOLS" "$kde" "$CHECK"
echo done > "$out/reached"
"#;

/// `thoron-qa-linux linux-keyring-check`: the KDE session the probe runs in, as the user tester.
pub const KDE_SESSION: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# As the user tester in a D-Bus session: $1 results folder, $2 tools, $3 KWallet's version (5 or 6), $4 the check
out="$1"; TOOLS="$2"; kde="$3"; CHECK="$4"
call() { gdbus call --session --dest "$1" --object-path "$2" --method "org.kde.KWallet.$3" "${@:4}" 2>&1; }
Xvfb :77 -screen 0 1280x800x24 -nolisten tcp > "$out/xvfb.txt" 2>&1 &
for i in $(seq 20); do xdpyinfo > /dev/null 2>&1 && break; sleep 0.5; done
mkdir -p ~/.config ~/.local/share/kwalletd
printf '[Wallet]\nEnabled=true\nFirst Use=false\nUse One Wallet=true\nDefault Wallet=kdewallet\nClose When Idle=false\nPrompt on Open=false\n' \
  > ~/.config/kwalletrc
if [ "$kde" = 6 ]; then
  ksecretd > "$out/ksecretd.txt" 2>&1 &           # KWallet 6 keeps the wallets; kwalletd6 is its front
  store=org.kde.ksecretd; store_path=/ksecretd; front=org.kde.kwalletd6; front_path=/modules/kwalletd6
else
  kwalletd5 > "$out/kwalletd.txt" 2>&1 &
  store=org.kde.kwalletd5; store_path=/modules/kwalletd5; front=$store; front_path=$store_path
fi
for i in $(seq 30); do call $store $store_path isEnabled > /dev/null 2>&1 && break; sleep 1; done
# what KDE's PAM module does at sign-in: the wallet is opened with a 56-byte hash of the password (made up here)
hash="@ay [$(for i in $(seq 56); do printf '0x%02x, ' $((i * 7 % 256)); done | sed 's/, $//')]"
call $store $store_path pamOpen kdewallet "$hash" 0 > "$out/pamopen.txt"
call $store $store_path isOpen kdewallet > "$out/wallet-open.txt"
if [ "$kde" = 6 ]; then
  kwalletd6 > "$out/kwalletd.txt" 2>&1 &
  for i in $(seq 30); do call $front $front_path isEnabled > /dev/null 2>&1 && break; sleep 1; done
fi
"$TOOLS/thoron-qa-linux" "$CHECK" probe --tools "$TOOLS" --out "$out/probe.json" --store desktop > "$out/probe.txt" 2>&1
handle=$(call $front $front_path open kdewallet 0 thoron-keyring-check | tr -dc '0-9-')
call $front $front_path folderList "$handle" thoron-keyring-check > "$out/wallet-folders.txt"
call $front $front_path entryList "$handle" 'Chromium Keys' thoron-keyring-check > "$out/wallet-chromium-keys.txt"
"#;

/// `thoron-adblock-update-check`: the test page.
pub const UPDATE_PAGE: &str = r#"<!doctype html>
<meta charset="utf-8"><title>Thoron list update check</title>
<script>
let n = 0;
setInterval(() => {
  const i = n++;
  fetch("/tick?n=" + i).catch(() => {});
  const s = document.createElement("script");
  s.src = "http://%(host)s/probe.js?n=" + i;
  document.head.appendChild(s);
}, %(interval)d);
</script>
"#;
