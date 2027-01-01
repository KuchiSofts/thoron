// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The texts of the checks, word for word as the Python checks have them: their docstrings (the help of each
//! command), the shell scripts they run in the test machines, and the scripts they give the browser.

/// The help of `thoron-qa-linux linux-about-updater-check`.
pub const LINUX_ABOUT_UPDATER_DOC: &str = r"The About page and the updater of a Linux copy (ROADMAP P3.23), as thoron-qa-linux about-updater-check checks them
on Windows. Run on Windows.

On a clean Ubuntu test machine of thoron-qa wsl-test-vm, as the user `tester`, headless, with every outside name
unresolvable and a network log, thoron-qa-linux about-updater-check runs twice:

    deb         the copy the `.deb` installed (updated by apt; the updater only says what is out)
    portable    a portable copy unpacked from the `.tar.xz` (it updates itself: its version folder sits beside
                `current`)

Without a release key (every build until P2.11) each shows no update line on chrome://settings/help and asks no
host, neither on its own nor when the page opens; with --expect-key each shows a line and asked github.com.

    thoron-qa-linux linux-about-updater-check --deb <thoron-browser_*.deb> --archive <portable .tar.xz>
        --root <test machines folder> --work <scratch> [--machine thoron-test-2604] [--expect-key]
Exit status 0 only when both pass.
";

/// `thoron-qa-linux linux-about-updater-check`: SCRIPT.
pub const LINUX_ABOUT_UPDATER_SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# As root inside a clean test machine: $1 work folder, $2 the .deb, $3 the portable .tar.xz, $4 tools, $5 --expect-key or ""
set -u
W="$1"; DEB="$2"; ARCHIVE="$3"; TOOLS="$4"; KEY="$5"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"; chmod 777 "$out"
export DEBIAN_FRONTEND=noninteractive
cp "$DEB" /tmp/thoron.deb
apt-get update -qq > "$out/apt-update.txt" 2>&1
apt-get install -y -qq /tmp/thoron.deb > "$out/apt-install.txt" 2>&1; echo $? > "$out/install_exit"
runuser -u tester -- mkdir -p /home/tester/portable
runuser -u tester -- tar -xf "$ARCHIVE" -C /home/tester/portable; echo $? > "$out/unpack_exit"
prog=$(ls -d /home/tester/portable/ThoronPortable/Application/*/thoron | head -1)
for step in deb portable; do
  [ "$step" = deb ] && browser=/opt/kuchisofts/thoron/thoron || browser="$prog"
  runuser -u tester -- env HOME=/home/tester "$TOOLS/thoron-qa-linux" about-updater-check --browser "$browser" \
    --work "/tmp/about-$step" $KEY > "$out/$step.txt" 2>&1
  echo $? > "$out/${step}_exit"
done
"#;

/// The help of `thoron-qa-linux linux-apparmor-vm-check`.
pub const APPARMOR_DOC: &str = r#"Thoron's sandbox under AppArmor on a real Ubuntu kernel (ROADMAP S.5, D.2). Run on Windows.

WSL's kernel has no AppArmor, so the Linux package check cannot see whether the .deb's AppArmor profile lets
the sandbox make its user namespaces on an Ubuntu that restricts them (23.10 and later). This check boots
Ubuntu's own 24.04 cloud image (its checksum list signed by Ubuntu's cloud image key, checked with gpgv) in QEMU
inside a clean test machine of thoron-qa wsl-test-vm, without KVM (QEMU emulates the processor, so it is slow),
and inside it, with cloud-init:

    system       the kernel restricts unprivileged user namespaces and AppArmor is on
    deb          the .deb installs, its profile `thoron-browser` is loaded, and its chrome://sandbox reads
                 "You are adequately sandboxed" with the namespace and Seccomp-BPF layers
    portable     the portable copy without a profile of its own: its launcher says what to do, and the browser
                 refuses to run without its sandbox (no page is shown)
    readme       with a profile made as the portable package's README says (the .deb's, with the copy's path),
                 the portable copy's chrome://sandbox reads "You are adequately sandboxed"

The results come back on the VM's second serial port. Nothing of this PC goes into the VM but the packages and
the check's own tools.

    thoron-qa-linux linux-apparmor-vm-check --deb <thoron-browser_*.deb> --archive <portable .tar.xz>
        --root <test machines folder> --work <scratch> [--machine thoron-test-2404] [--evidence <file>]
With --evidence the file `thoron-release release prepare --sandbox-evidence` asks of a Linux release (ROADMAP S.5) is written:
the build's version, the kernel's AppArmor state, the chrome://sandbox texts and, on the line "binary_sha256:", the
SHA-256 of the browser program the .deb installs (ROADMAP Q.16: prepare takes it only for the build's own); it stays
with the build's records.
Exit status 0 only when every step passes.
"#;

/// `thoron-qa-linux linux-apparmor-vm-check`: HOST_SCRIPT.
pub const APPARMOR_HOST_SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
set -u
W="$1"; DEB="$2"; ARCHIVE="$3"; TOOLS="$4"; CACHE="$5"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq > /dev/null 2>&1
apt-get install -y -qq qemu-system-x86 qemu-utils cloud-image-utils ubuntu-cloudimage-keyring gpgv curl \
  > "$out/apt-host.txt" 2>&1; echo $? > "$out/host_deps_exit"
mkdir -p "$CACHE"; cd "$CACHE" || exit 1
# the image, checked against Ubuntu's signed checksum list (fetched again each run)
curl -fsSL -o SHA256SUMS "@@IMAGE_URL@@/SHA256SUMS" && curl -fsSL -o SHA256SUMS.gpg "@@IMAGE_URL@@/SHA256SUMS.gpg"
gpgv --keyring /usr/share/keyrings/ubuntu-cloudimage-keyring.gpg SHA256SUMS.gpg SHA256SUMS > "$out/gpgv.txt" 2>&1
echo $? > "$out/gpgv_exit"
want=$(grep " \*\?@@IMAGE@@$" SHA256SUMS | cut -d' ' -f1)
if [ -z "$want" ] || [ "$(sha256sum @@IMAGE@@ 2>/dev/null | cut -d' ' -f1)" != "$want" ]; then
  curl -fsSL -o @@IMAGE@@.part "@@IMAGE_URL@@/@@IMAGE@@" && mv @@IMAGE@@.part @@IMAGE@@
fi
[ -n "$want" ] && [ "$(sha256sum @@IMAGE@@ | cut -d' ' -f1)" = "$want" ]; echo $? > "$out/image_exit"
# what the VM fetches from this machine (QEMU's user network: this machine is 10.0.2.2 there)
serve=/var/tmp/serve; rm -rf "$serve"; mkdir -p "$serve"
cp "$DEB" "$serve/thoron.deb"; cp "$ARCHIVE" "$serve/portable.tar.xz"
tar -C "$(dirname "$TOOLS")" -cf "$serve/tools.tar" "$(basename "$TOOLS")"
cp "$W/vm-check.sh" "$serve/vm-check.sh"
( cd "$serve" && exec "$TOOLS/thoron-qa-linux" http-server 18099 --bind 0.0.0.0 ) > "$out/http.txt" 2>&1 &
http=$!
vmdir=/var/tmp/vm; rm -rf "$vmdir"; mkdir -p "$vmdir"
cp "$CACHE/@@IMAGE@@" "$vmdir/base.img"   # on this machine's own disk, not the Windows drive
qemu-img create -q -f qcow2 -F qcow2 -b "$vmdir/base.img" "$vmdir/disk.qcow2" 20G
cloud-localds "$vmdir/seed.img" "$W/user-data" "$W/meta-data"
start=$(date +%s)
timeout 9000 qemu-system-x86_64 -machine q35 -cpu max -smp 4 -m 4096 -accel tcg,thread=multi \
  -drive file="$vmdir/disk.qcow2",if=virtio -drive file="$vmdir/seed.img",if=virtio,format=raw \
  -nic user,model=virtio-net-pci -display none -no-reboot \
  -serial file:"$out/console.txt" -serial file:"$out/results.txt" > "$out/qemu.txt" 2>&1
echo $? > "$out/qemu_exit"; echo $(( $(date +%s) - start )) > "$out/vm_seconds"
kill "$http" 2>/dev/null
echo done > "$out/reached"
"#;

/// `thoron-qa-linux linux-apparmor-vm-check`: USER_DATA.
pub const APPARMOR_USER_DATA: &str = r#"#cloud-config
users:
  - name: tester
    shell: /bin/bash
    lock_passwd: true
runcmd:
  - [bash, -c, "curl -fsS http://10.0.2.2:18099/vm-check.sh -o /root/vm-check.sh && bash /root/vm-check.sh; poweroff"]
"#;

/// `thoron-qa-linux linux-apparmor-vm-check`: META_DATA.
pub const APPARMOR_META_DATA: &str = r"instance-id: thoron-apparmor-check
local-hostname: thoron-apparmor-check
";

/// `thoron-qa-linux linux-apparmor-vm-check`: VM_SCRIPT.
pub const APPARMOR_VM_SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
set -u
H=http://10.0.2.2:18099
# a folder the user tester can write in (root's own is closed to it)
out=/var/tmp/out; rm -rf "$out"; mkdir -p "$out"; chmod 777 "$out"
{ uname -r; echo "restrict=$(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns 2>&1)";
  echo "enabled=$(aa-enabled 2>&1)"; } > "$out/system.txt"
mkdir -p /var/tmp/qa; chmod 755 /var/tmp/qa; cd /var/tmp/qa || exit 1
curl -fsS $H/thoron.deb -o thoron.deb && curl -fsS $H/portable.tar.xz -o portable.tar.xz \
  && curl -fsS $H/tools.tar -o tools.tar; echo $? > "$out/fetch_exit"
mkdir -p /opt/qa && tar -xf tools.tar -C /opt/qa
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq > "$out/apt-update.txt" 2>&1
apt-get install -y -qq ./thoron.deb > "$out/apt.txt" 2>&1; echo $? > "$out/install_exit"
aa-status > "$out/aa-status.txt" 2>&1
cp /etc/apparmor.d/thoron-browser "$out/profile.txt" 2>/dev/null
cdp() { runuser -u tester -- /opt/qa/tools/thoron-qa cdp --browser "$1" --work "/tmp/cdp-$2" \
  --page chrome://sandbox --png "/tmp/$2.png" --text "$out/sandbox-$2.txt" --start-wait 900 --settle 30 \
  > "$out/cdp-$2.txt" 2>&1; echo $? > "$out/cdp_$2_exit"; }
cdp /usr/bin/thoron-browser deb
runuser -u tester -- mkdir -p /home/tester/p
runuser -u tester -- tar -xf portable.tar.xz -C /home/tester/p
prog=$(ls -d /home/tester/p/ThoronPortable/Application/*/thoron | head -1)
runuser -u tester -- timeout 900 /home/tester/p/ThoronPortable/thoron --headless=new --no-first-run \
  --dump-dom about:blank > "$out/portable-stdout.txt" 2> "$out/portable-stderr.txt"
echo $? > "$out/portable_exit"
# the README's way: the .deb's profile with the copy's path
sed -E "s#^profile [^ ]+ [^ ]+#profile thoron-portable-check $prog#" /etc/apparmor.d/thoron-browser \
  > /etc/apparmor.d/thoron-portable-check
cp /etc/apparmor.d/thoron-portable-check "$out/readme-profile.txt"
apparmor_parser -r /etc/apparmor.d/thoron-portable-check > "$out/parser.txt" 2>&1; echo $? > "$out/parser_exit"
cdp "$prog" readme
echo reached > "$out/reached"
{ echo "@@BEGIN@@"; tar -C "$out" -cz . | base64 -w 76; echo "@@END@@"; } > /dev/ttyS1
sync
"#;

/// The help of `thoron-qa-linux linux-apt-repo-check`.
pub const APT_REPO_DOC: &str = r"Thoron's signed APT repository with apt itself (ROADMAP P2.10). Run on Windows.

On a clean Ubuntu test machine of thoron-qa wsl-test-vm, as root, the release packages go into a flat repository
made by thoron-release apt-repo and signed with a throwaway key (the real one is the owner's, P2.11). A local
server answers as GitHub does: the release's download address redirects to a file host. With the key's keyring in
`Signed-By` and nothing else trusted:

    update      `apt-get update` reads the signed InRelease and lists thoron-browser (amd64, arm64) and
                thoron-browser-sse4
    install     `apt-get install thoron-browser-sse4` installs the SSE4.2 build from the repository
    upgrade     a newer version in the repository: `apt-get upgrade` brings the newer SSE4.2 build and never the
                AVX2 one (another package, which conflicts)
    tampered    a changed InRelease is refused (its signature is bad)
    other key   an index signed with another key is refused
    expired     an index past its Valid-Until is refused
    packages    a package list that is not the one InRelease names is refused (its hash)

    thoron-qa-linux linux-apt-repo-check --deb avx2=<.deb> --deb sse4=<.deb> --deb arm64=<.deb>
        --root <test machines folder> --work <scratch> [--machine thoron-test-2604]
        [--gnupg-home <a GnuPG home of thoron-key-ceremony unlock> --key <its fingerprint>]

With --gnupg-home and --key the repository is signed with that key instead of a throwaway one: Thoron's own APT
signing subkey, unlocked for the check (docs/release/KEYS.md). Its copy in the test machine and in the scratch
folder is deleted at the end, and the test machine is restored from its clean state before each check.
Exit status 0 only when every step passes.
";

/// `thoron-qa-linux linux-apt-repo-check`: SCRIPT.
pub const APT_REPO_SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# As root inside a clean test machine: $1 work folder, $2 tools, $3.. the packages as variant=path
set -u
W="$1"; TOOLS="$2"; shift 2
out="$W/out"; rm -rf "$out"; mkdir -p "$out"
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq > /dev/null 2>&1
apt-get install -y -qq gnupg gpgv > "$out/apt-tools.txt" 2>&1
"$TOOLS/thoron-qa-linux" linux-apt-repo-check probe --tools "$TOOLS" --out "$out/probe.json" "$@" \
  > "$out/probe.txt" 2>&1
echo done > "$out/reached"
"#;

/// The help of `thoron-qa-linux linux-arm64-smoke-check`.
pub const ARM64_DOC: &str = r#"The Linux ARM64 package run under emulation (ROADMAP P2b.3). Run on Windows.

On a clean Ubuntu test machine of thoron-qa wsl-test-vm (an x64 machine), Ubuntu's own ARM64 libraries come from
its ports archive (multiarch, `dpkg --add-architecture arm64`) and QEMU's user-mode emulation of AArch64 runs ARM64
programs. Then:

    install     the ARM64 `.deb` installs with apt, its dependencies taken as ARM64 packages, as on an ARM64 PC
    version     `thoron --version` runs under emulation and names Thoron
    page        twice, the browser starts headless with its usual processes (the children it starts are emulated
                too: qemu-user registers itself for ARM64 programs, from the machine's next start on, so the machine
                is restarted between the install and the starts), opens a local page and prints the page after its
                script ran ("arm64 smoke 42": the program, its resources, V8 and Blink work)

The sandbox needs kernel help that user-mode emulation does not give, so these starts on a throwaway profile and a
local page have none (`--no-sandbox`): a test of the program, not of its sandbox, which needs an ARM64 PC (P2b.5).

    thoron-qa-linux linux-arm64-smoke-check --deb <thoron-browser_*_arm64.deb> --root <test machines folder>
        --work <scratch> [--machine thoron-test-2604]
Exit status 0 only when every step passes.
"#;

/// `thoron-qa-linux linux-arm64-smoke-check`: PAGE.
pub const ARM64_PAGE: &str = r"data:text/html,<title>t</title><p id=x>arm64 smoke</p><script>document.getElementById('x').textContent += ' ' + (6*7)</script>";

/// `thoron-qa-linux linux-arm64-smoke-check`: SCRIPT.
pub const ARM64_SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# As root inside a clean x64 test machine: $1 the ARM64 .deb, $2 the results folder, $3 install or run
set -uo pipefail
DEB="$1"; OUT="$2"; STEP="$3"
mkdir -p "$OUT"; chmod 777 "$OUT"
if [ "$STEP" = install ]; then
  export DEBIAN_FRONTEND=noninteractive
  codename=$(. /etc/os-release && echo "$VERSION_CODENAME")
  dpkg --add-architecture arm64
  # the machine's own sources are for amd64 only; ARM64's come from the ports archive
  f=/etc/apt/sources.list.d/ubuntu.sources
  [ -f "$f" ] && ! grep -q '^Architectures:' "$f" && sed -i '/^Types:/a Architectures: amd64' "$f"
  printf 'Types: deb\nURIs: http://ports.ubuntu.com/ubuntu-ports\nSuites: %s %s-updates %s-security\nComponents: main universe\nArchitectures: arm64\nSigned-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg\n' \
    "$codename" "$codename" "$codename" > /etc/apt/sources.list.d/ports-arm64.sources
  apt-get update -qq > "$OUT/apt-update.txt" 2>&1
  apt-get install -y -qq qemu-user libc6:arm64 > "$OUT/apt-qemu.txt" 2>&1; echo $? > "$OUT/qemu_exit"
  cp "$DEB" /tmp/thoron-arm64.deb
  apt-get install -y -qq /tmp/thoron-arm64.deb > "$OUT/apt-thoron.txt" 2>&1; echo $? > "$OUT/install_exit"
  exit 0
fi
prog=/opt/kuchisofts/thoron/thoron
file -b "$prog" > "$OUT/file.txt"
timeout 900 qemu-aarch64 -L / "$prog" --version > "$OUT/version.txt" 2>&1; echo $? > "$OUT/version_exit"
for run in first second; do
  work=$(mktemp -d)
  timeout 1800 qemu-aarch64 -L / "$prog" --headless=new --no-zygote --no-sandbox --disable-gpu --no-first-run \
    --user-data-dir="$work/profile" --virtual-time-budget=5000 --dump-dom "$PAGE_URL" \
    > "$OUT/dom-$run.txt" 2> "$OUT/stderr-$run.txt"
  echo $? > "$OUT/$run-exit"
  rm -rf "$work"
done
"#;

/// The help of `thoron-qa-linux linux-browser-update-check`.
pub const BROWSER_UPDATE_DOC: &str = r#"A Linux copy that updates itself, updated by its own updater (ROADMAP P3.23). Run on Windows.

On a clean Ubuntu test machine of thoron-qa wsl-test-vm, as the plain user `tester` (who has no sudo), the
portable package is unpacked (with --per-user, installed from it with `install-for-this-user` into
~/.local/share/thoron, its profile in ~/.config/thoron, and the unpacked folder removed) and started headless.
github.com, where the updater looks, is a server on the machine's own 127.0.0.1 (`--host-resolver-rules`, every
other name unresolvable) with a certificate made for this run and trusted by this browser only; it serves an
update manifest signed on this PC (the private key never enters the machine) whose `portable` entry names the next
version's update .zip, made as a release makes it (thoron-release portable-linux update-zip). As on Windows
(thoron-qa-mail about-updater-states-check) the next version is this build's package with its version folder named
as the next version (and, for --crashed-starts and --profile-question, the version the program tells too). The
manifest names that package under the variant the archive tells itself, in its file `variant` (linux-x64-avx2,
linux-x64-sse4 or linux-arm64-armv8): a copy asks for its own variant and is offered nothing under another. An
archive without that file, or of a variant no Linux package is made for, is refused before the machine is touched.
The manifest and its signature are removed from the run's folder when the run is over, whatever it came to: with
--manifest-key the release key signed them, and a copy of the release would take them from the channel's address
for as long as the manifest is good. A run that is stopped from outside leaves them in <work>/<machine> (in www,
and in www-after for --crashed-starts): the next run starts by removing that folder, and so can a person.
Then:

    first start  Thoron starts, makes its profile and is closed; thoron-profile-check takes its snapshot
    update       The copy is given a share of 1 (the whole 48 hours) in its take-up record (`Application/Update/
                 take-up`, ROADMAP P3.29), so it waits its turn first. Thoron starts again and its About page
                 asks the updater to look: the line says the release installs by itself within 48 hours, and
                 nothing is downloaded or installed; then Check again is pressed, as a person asks, and the line
                 says it is updating, with its percentage, then asks for a relaunch; the next version's folder is
                 beside the old one, and update.log has the look that waited (`reason=take_up`). With
                 --scheduled (a per-user install), the command of the systemd user timer's unit runs instead,
                 word for word, while Thoron is closed: once while the copy waits its turn, which must end by
                 itself and install nothing, then with a share of 0, which installs, and ends by itself
    relaunch     Thoron is closed and started again: `Application/current` names the next version and the
                 browser runs from its folder
    profile      thoron-profile-check finds the profile 1:1; no sudo or pkexec ran at any time

With --previous, the update is the one the users of the last release get: the copy in the machine is unpacked (or
installed for the user) from that release's portable package, and the stand-in offers it the update .zip of
--archive itself, with nothing renamed and no version raised. --archive must be of the same variant and of a higher
version. --deb is then the last release's .deb, whose version is held against that package's: the machine has what
the last release's packages brought, so a library this build newly needs shows as a browser that does not start
after the update, unless apt brought it with them. After the relaunch the SHA-256 of the program that runs (of /proc/<pid>/exe, the file and not its
name) is brought back, and it must be that of Application/<version>/thoron in --archive. --previous goes with the
plain run and with --per-user (with --scheduled too), not with the five runs below, which make their later releases
of the archive itself.

With --evidence (the plain run or --per-user) the run's evidence is written to a file, for a run that failed too:
the copy (portable or per-user), the variant, the build and the version it came from, the SHA-256 of the program
that ran after the relaunch (`binary_sha256`), that of the updater in --archive (`updater_sha256`, the package's
Application/<version>/thoron_update), that of the program before, the name of the package before, one line
for each problem and the verdict. With --previous it is the evidence of the update from the last release. Without
it, it is the evidence of the build's own update: the copy is --archive itself and the offer the same package under
the version after it, so the evidence names this build as the one it came from too, and its own program and
package as the ones before. The program that runs after the relaunch is then held to the package's as with
--previous, and --deb must be this build's own. A problem's text is kept on one line and names no folder of this
PC: the folders the command line names are hidden in what the machine wrote before it is read, so this run's own
FAIL lines say <hidden> for them too. The evidence of an earlier run under that name is removed once the command
line is read, before the machine is touched, so a run that stops early leaves none; any other file of that name is
refused and left as it is. No file the command line names may be in <work>/<machine>, which every run deletes
before it begins. thoron-release release prepare asks every Linux release for the evidence of its own two runs,
--own-update-check for the plain one and --own-per-user-update-check for the one with --per-user. From a variant's
second Linux release on it asks for the evidence of both runs with --previous too, --update-check for the plain one
and --per-user-update-check for the one with --per-user, and holds it against its record of the last release
(docs/perf/follow-up). Every one of these files must name the updater prepare packages: the updater is a build
target of its own that the .deb does not hold (thoron-release portable-linux build --updater puts it in), and with
--previous or --evidence an --archive without one is refused.

With --badge (ROADMAP P3.33), the .deb is installed with apt instead, a copy the updater never changes: it only
tells. Thoron starts in a window on a virtual display inside the machine (Xvfb), with UI DevTools (its toolbar and
menus) beside DevTools, both on 127.0.0.1. Its About page is opened, which makes the copy look now (otherwise it
looks 10 minutes after the start): the line says the release is out. Then the page leaves for
chrome://accessibility, the app menu's button is read (its label must be "Update") and pressed through UI
DevTools, as a click, and the open menu is read from the browser window's accessibility tree (read again, not
pressed again, while it is open without its items): one of its items is "Thoron <version> is available", and
the button's accessible name says "Update" too. Nothing is installed: the stand-in was asked for nothing but the
manifest, its signature and the key statements (paths ending in /update.json, /update.json.sig, /update.key),
apt's version of the package is the same, and dpkg --verify finds every file as apt put it. Then the stand-in
stops and the copy's last verified look is aged 20 days in the profile's Local State: Thoron starts again, its
About page says the look was blocked and gives the overdue note, and the app menu shows the overdue badge. The
time is set back in the profile, not the machine's clock: all WSL machines of a PC share one clock.

With --two-at-once (ROADMAP P3.36), two browsers of one portable copy update it at once: the launcher (the
copy's profile, DevTools 9335) and the version's own program with a profile of its own (9336), with a share of
0 in the take-up record, so both install at once. Both About pages are opened at once (the package is sent at
about 30 MB a second, so the two looks meet). Exactly one installs (update.log: one `apply_package` with
`code=0`); the other must find the update busy (update.log: `busy`; a run without it fails, since nothing then
shows the lock was met). That look ends without a line, so its About page is opened again two minutes later and
asks for a relaunch with no second download (update.log: one `download_done`, ROADMAP P3.42); a copy of Thoron
0.1.11 or older downloads it again, and its install answers that the version is already current (`code=11`,
counted as done). Both are closed and the launcher starts the copy again: `Application/current` names the next
version, then the older one, the next version's folder holds the very same files as the older one (one sha256
of every file's path and sha256 per folder; the next version is this build's folder renamed), no staging folder is
left, and the browser runs from the next version's folder. The copy's own view after the relaunch (its About page
up to date) is not read here, since the renamed folder still sees the release as new; it is shown on Windows
(sandbox-browser-update-check --portable), where two builds are used.

With --crashed-starts (ROADMAP P3.30), a portable copy leaves a version that crashes at start by itself. The archive
is a build made for tests: only that has --thoron-test-crash, which ends a start in a crash. The two later releases
are this build with its folder and the version the program tells renamed, so a crash comes from the switch alone.
The browser runs in a window on a virtual display, and every start is through the copy's launcher. The copy updates
itself, then three starts crash, each with a crash report of its own. The fourth start, without the switch, must
make the version before current again, note the crashed one as passed over (the update log counts each crash and
then the way back) and start the older version through the launcher. That version's own look at the release it
left must say so and download nothing. Then the release after it comes out: it must install, and the About page's
own Relaunch button must start it, as the only version running. The profile must compare equal from before the
update to after the way back.

With --profile-question (ROADMAP P3.52), the newer release is one Chromium major version higher, in its folder's name
and in the version its program tells. After three crashed starts that version does not go back by itself: it asks
first what happens to the profile. A scripted zenity, first in PATH, writes down its arguments and gives each case's
answer. The profile's bookmarks and Local State are changed after the first crash, whose start took the snapshot.
Each case starts from the same copy: put-back and keep go back to the older version, with the profile as it was
before the update or as it is; try-again goes on in the newer one; closed ends the start with nothing written, and
the next one asks again; damaged has a byte more in the snapshot's bookmarks, so putting the profile back must not
be offered. Then the desktop's own zenity shows the question once: its window must come up (real-dialog.png in the
machine's out folder is the picture, to be looked at), Escape closes it, and the start must end by itself. No process
may ask for root.

With --go-back (ROADMAP P3.27), the About page takes a copy back to the version it ran before. No update is driven:
the archive is relabelled as two later releases, one of the same Chromium major version and one of a higher one, and
the version folder of each is put beside the older one's as the updater leaves it. go-back and per-user (a copy
installed for one user) confirm the warning across one major version; called-off answers "stay" to a page that asks
whether to leave it, then restarts for another reason; put-back crosses a major version and gets the profile back
from the snapshot; damaged (the snapshot has one byte more) and no-copy (it is gone) confirm the second warning and
keep the profile. Each time the browser starts again through the package's launcher in the version it should,
`current`, `passed-over` and update.log say so, and the profile is the one of before or after the update. Look at the
pictures of the page in the machine's out folder: <case>-drive-page.png, -warning.png and -second-warning.png. No
process may ask for root.

    thoron-qa-linux linux-browser-update-check --archive <thoron-*-linux-*-portable.tar.xz>
        --deb <the same build's thoron-browser_*.deb> --root <test machines folder> --work <scratch dir>
        --linux-tools <folder> [--machine thoron-test-2604] [--manifest-key <file>] [--per-user [--scheduled] |
        --badge | --two-at-once | --crashed-starts | --profile-question | --go-back]
    thoron-qa-linux linux-browser-update-check --archive <this build's portable .tar.xz>
        --deb <this build's thoron-browser_*.deb> --root <test machines folder> --work <scratch dir>
        --linux-tools <folder> [--machine thoron-test-2604] [--manifest-key <file>] [--per-user] --evidence <file>
    thoron-qa-linux linux-browser-update-check --archive <this build's portable .tar.xz>
        --previous <the last release's portable .tar.xz> --deb <the last release's thoron-browser_*.deb>
        --root <test machines folder> --work <scratch dir> --linux-tools <folder> [--machine thoron-test-2604]
        [--manifest-key <file>] [--per-user [--scheduled]] [--evidence <file>]
Exit status 0 only when every step passes.
"#;

/// `thoron-qa-linux linux-browser-update-check`: SCRIPT.
pub const BROWSER_UPDATE_SCRIPT: &str = r#"#!/bin/bash
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
set -u
W="$1"; TOOLS="$2"; SPKI="$3"; DEB="$4"; COPY="${5:-portable}"; HOW="${6:-about}"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"; chmod 777 "$out"
export DEBIAN_FRONTEND=noninteractive
# what the browser needs to run, as apt resolves the .deb's dependencies; then the package itself goes again
apt-get update -qq > "$out/apt-update.txt" 2>&1
cp "$DEB" /tmp/thoron.deb && chmod 644 /tmp/thoron.deb
apt-get install -y -qq /tmp/thoron.deb > "$out/apt-deps.txt" 2>&1; echo $? > "$out/deps_exit"
apt-get remove -y -qq thoron-browser >> "$out/apt-deps.txt" 2>&1
apt-get install -y -qq curl >> "$out/apt-deps.txt" 2>&1
step() { echo "$1" > "$out/reached"; }
as_tester() { runuser -u tester -- env HOME=/home/tester "$@"; }
PKG=/home/tester/p/ThoronPortable
PROFILE="$PKG/User Data"
PROFILE_ARG=""
APP="$PKG/Application"
start_thoron() {  # $1 a name for the files; waits until DevTools answers
  as_tester bash -c "cd '$PKG' && exec ./thoron --headless=new --no-first-run --no-default-browser-check --remote-debugging-port=@DEVTOOLS@ '--host-resolver-rules=MAP github.com 127.0.0.1:@PORT@, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1' --ignore-certificate-errors-spki-list=$SPKI $PROFILE_ARG about:blank" > "$out/$1-run.txt" 2>&1 &
  for i in $(seq 60); do curl -s -m 2 http://127.0.0.1:@DEVTOOLS@/json/version > /dev/null && return 0; sleep 1; done
  return 1
}
drive() {  # $1 update or close; $2 seconds
  timeout $(( $2 + 60 )) runuser -u tester -- env HOME=/home/tester "$TOOLS/thoron-qa-linux" linux-browser-update-check drive "$1" @DEVTOOLS@ "$out/drive-$1.json" "$TOOLS" "$W/read_status.js" "$APP" > "$out/drive-$1-err.txt" 2>&1
}
stop_thoron() {
  drive close 30
  for i in $(seq 60); do pgrep -u tester -f "$APP/" > /dev/null || return 0; sleep 1; done
  pkill -KILL -u tester -f "$APP/"; return 1
}
seed_take_up() {  # $1 the copy's take-up record (ROADMAP P3.29): take-up-wait (a share of 1) or take-up-now (0)
  as_tester mkdir -p "$APP/Update" && as_tester cp "$W/$1" "$APP/Update/take-up"
}
run_scheduled() {  # $1 a name for the files: what the systemd user timer runs, word for word, with the stand-in's
  # address and certificate added
  as_tester timeout 900 bash -c "$cmd '--host-resolver-rules=MAP github.com 127.0.0.1:@PORT@, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1' --ignore-certificate-errors-spki-list=$SPKI" > "$out/$1-run.txt" 2>&1
  echo $? > "$out/$1_exit"
}
watch_sudo() {  # every process that asks for root during the run
  while true; do pgrep -a '^(sudo|pkexec|su)$' >> "$out/root-asked.txt"; sleep 1; done
}

step unpack
as_tester mkdir -p /home/tester/p
as_tester tar -xf "$W/older.tar.xz" -C /home/tester/p; echo $? > "$out/unpack_exit"
if [ "$COPY" = per-user ]; then
  # installed for this user from the folder, which then goes: the installed copy is the one that runs
  as_tester /home/tester/p/ThoronPortable/install-for-this-user > "$out/per-user-install.txt" 2>&1
  echo $? > "$out/per-user_exit"
  as_tester rm -rf /home/tester/p
  PKG=/home/tester/.local/share/thoron; PROFILE=/home/tester/.config/thoron; APP="$PKG/Application"
  # the per-user copy's profile is Chromium's own default; a headless start keeps a folder of its own unless told
  PROFILE_ARG="--user-data-dir=$PROFILE"
fi
head -n 1 "$APP/current" > "$out/current-before.txt"
watch_sudo & watcher=$!
"$TOOLS/thoron-qa-linux" linux-browser-update-check serve "$W/www" "$W/tls" @PORT@ "$out/served.txt" > "$out/serve.txt" 2>&1 &
server=$!
sleep 2

step "first start"
start_thoron first && echo yes > "$out/first-started"
sleep 5
stop_thoron && echo yes > "$out/first-closed"
as_tester "$TOOLS/thoron-profile-check" snapshot "$PROFILE" --out "$out/profile-before.json" > "$out/snapshot-before.txt" 2>&1
echo $? > "$out/snapshot-before_exit"

step update
# the whole turn of the staged take-up: the copy installs nothing by itself until it is asked
seed_take_up take-up-wait
if [ "$HOW" = scheduled ]; then
  cmd=$(sed -n 's/^ExecStart=//p' /home/tester/.config/systemd/user/thoron-update.service)
  echo "$cmd" > "$out/scheduled-command.txt"
  run_scheduled scheduled-wait
  ls "$APP" > "$out/folders-while-waiting.txt"
  # its turn has come
  seed_take_up take-up-now
  run_scheduled scheduled
else
  # the drive presses Check again once the line says the copy waits its turn
  start_thoron second && echo yes > "$out/second-started"
  drive update 900
fi
cp "$APP/Update/update.log" "$out/update.log" 2>/dev/null
ls "$APP" > "$out/folders-after-update.txt"
head -n 1 "$APP/current" > "$out/current-after-update.txt"

step relaunch
stop_thoron && echo yes > "$out/second-closed"
start_thoron third && echo yes > "$out/third-started"
sleep 5
pid=$(pgrep -u tester -o -f "$APP/.*/thoron ")
readlink "/proc/$pid/exe" > "$out/running-exe.txt" 2>&1
# the file the process runs, whatever its name says (with --previous or --evidence it is held to the package's own)
sha256sum "/proc/$pid/exe" 2> /dev/null | cut -d ' ' -f 1 > "$out/running-sha256.txt"
stop_thoron && echo yes > "$out/third-closed"
head -n 1 "$APP/current" > "$out/current-after.txt"

step profile
as_tester "$TOOLS/thoron-profile-check" snapshot "$PROFILE" --out "$out/profile-after.json" > "$out/snapshot-after.txt" 2>&1
as_tester "$TOOLS/thoron-profile-check" compare "$out/profile-before.json" "$out/profile-after.json" > "$out/compare.txt" 2>&1
echo $? > "$out/compare_exit"
kill $watcher $server 2>/dev/null
step done
"#;

/// `thoron-qa-linux linux-browser-update-check --badge` (ROADMAP P3.33): the script.
pub const BROWSER_UPDATE_BADGE_SCRIPT: &str = r#"#!/bin/bash
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
set -u
W="$1"; TOOLS="$2"; SPKI="$3"; DEB="$4"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"; chmod 777 "$out"
export DEBIAN_FRONTEND=noninteractive
step() { echo "$1" > "$out/reached"; }
watch_sudo() {  # every process that asks for root during the run
  while true; do pgrep -a '^(sudo|pkexec|su)$' >> "$out/root-asked.txt"; sleep 1; done
}
drive() {  # $1 badge or close; $2 seconds; $3 its result file's name (drive-$1.json when not given)
  name="${3:-drive-$1.json}"
  timeout $(( $2 + 60 )) runuser -u tester -- env HOME=/home/tester "$TOOLS/thoron-qa-linux" linux-browser-update-check drive "$1" @DEVTOOLS@ "$out/$name" "$TOOLS" "$W/read_status.js" /opt/kuchisofts/thoron > "$out/${name%.json}-err.txt" 2>&1
}
start_badge() {  # $1 a name for the run file; waits until DevTools answers
  runuser -u tester -- env -u WAYLAND_DISPLAY HOME=/home/tester DISPLAY=:99 /usr/bin/thoron-browser \
    --ozone-platform=x11 --no-first-run --no-default-browser-check --user-data-dir=/home/tester/badge-profile \
    --remote-debugging-port=@DEVTOOLS@ --enable-ui-devtools=@UI_DEVTOOLS@ \
    --enable-features=ui-debug-tools-enable-synthetic-events \
    '--host-resolver-rules=MAP github.com 127.0.0.1:@PORT@, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1' \
    --ignore-certificate-errors-spki-list=$SPKI about:blank > "$out/$1-run.txt" 2>&1 &
  for i in $(seq 60); do
    curl -s -m 2 http://127.0.0.1:@DEVTOOLS@/json/version > /dev/null && return 0
    sleep 1
  done
  return 1
}
close_badge() {  # $1 the file to write yes in once every browser of the copy ended
  drive close 30
  for i in $(seq 60); do pgrep -u tester -f /opt/kuchisofts/thoron/ > /dev/null || break; sleep 1; done
  if pgrep -u tester -f /opt/kuchisofts/thoron/ > /dev/null; then
    pkill -KILL -u tester -f /opt/kuchisofts/thoron/
  else
    echo yes > "$out/$1"
  fi
}

step install
# the .deb as a person installs it, and a virtual display: the app menu's badge is drawn in a window only
apt-get update -qq > "$out/apt-update.txt" 2>&1
cp "$DEB" /tmp/thoron.deb && chmod 644 /tmp/thoron.deb
apt-get install -y -qq /tmp/thoron.deb xvfb curl > "$out/apt-install.txt" 2>&1; echo $? > "$out/install_exit"
dpkg-query -W -f '${Version}' thoron-browser > "$out/version-before.txt" 2>&1
watch_sudo & watcher=$!
"$TOOLS/thoron-qa-linux" linux-browser-update-check serve "$W/www" "$W/tls" @PORT@ "$out/served.txt" > "$out/serve.txt" 2>&1 &
server=$!
Xvfb :99 -screen 0 1280x800x24 -nolisten tcp > "$out/xvfb.txt" 2>&1 &
display=$!
sleep 2

step badge
# in a window on the virtual display; DevTools for its pages, UI DevTools for its toolbar and menus, both 127.0.0.1
start_badge badge && echo yes > "$out/started"
drive badge 300
close_badge closed

step overdue
# the stand-in is gone and the last verified look is 20 days old: the copy says its update information is overdue
kill "$server" 2>/dev/null
wait "$server" 2>/dev/null
runuser -u tester -- env HOME=/home/tester "$TOOLS/thoron-qa-linux" linux-browser-update-check age "/home/tester/badge-profile/Local State" 20 > "$out/age.txt" 2>&1
echo $? > "$out/age_exit"
start_badge overdue && echo yes > "$out/overdue-started"
drive badge 300 drive-overdue.json
close_badge overdue-closed

step "nothing installed"
dpkg-query -W -f '${Version}' thoron-browser > "$out/version-after.txt" 2>&1
dpkg --verify thoron-browser > "$out/verify.txt" 2>&1; echo $? > "$out/verify_exit"
kill $watcher $server $display 2>/dev/null
step done
"#;

/// `thoron-qa-linux linux-browser-update-check --two-at-once` (ROADMAP P3.36): the script.
pub const BROWSER_UPDATE_TWO_SCRIPT: &str = r#"#!/bin/bash
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
set -u
W="$1"; TOOLS="$2"; SPKI="$3"; DEB="$4"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"; chmod 777 "$out"
export DEBIAN_FRONTEND=noninteractive
# what the browser needs to run, as apt resolves the .deb's dependencies; then the package itself goes again
apt-get update -qq > "$out/apt-update.txt" 2>&1
cp "$DEB" /tmp/thoron.deb && chmod 644 /tmp/thoron.deb
apt-get install -y -qq /tmp/thoron.deb > "$out/apt-deps.txt" 2>&1; echo $? > "$out/deps_exit"
apt-get remove -y -qq thoron-browser >> "$out/apt-deps.txt" 2>&1
apt-get install -y -qq curl >> "$out/apt-deps.txt" 2>&1
step() { echo "$1" > "$out/reached"; }
as_tester() { runuser -u tester -- env HOME=/home/tester "$@"; }
PKG=/home/tester/p/ThoronPortable
APP="$PKG/Application"
start_thoron() {  # $1 a name for the files, $2 its DevTools port, $3 the program and its own arguments
  as_tester bash -c "cd '$PKG' && exec $3 --headless=new --no-first-run --no-default-browser-check --remote-debugging-port=$2 '--host-resolver-rules=MAP github.com 127.0.0.1:@PORT@, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1' --ignore-certificate-errors-spki-list=$SPKI about:blank" > "$out/$1-run.txt" 2>&1 &
  for i in $(seq 60); do curl -s -m 2 "http://127.0.0.1:$2/json/version" > /dev/null && return 0; sleep 1; done
  return 1
}
drive() {  # $1 update, again or close; $2 the DevTools port; $3 seconds
  timeout $(( $3 + 60 )) runuser -u tester -- env HOME=/home/tester "$TOOLS/thoron-qa-linux" linux-browser-update-check drive "$1" "$2" "$out/drive-$1-$2.json" "$TOOLS" "$W/read_status.js" "$APP" > "$out/drive-$1-$2-err.txt" 2>&1
}
closed() {  # every browser of the copy ended
  for i in $(seq 60); do pgrep -u tester -f "$APP/" > /dev/null || return 0; sleep 1; done
  pkill -KILL -u tester -f "$APP/"; return 1
}
watch_sudo() {  # every process that asks for root during the run
  while true; do pgrep -a '^(sudo|pkexec|su)$' >> "$out/root-asked.txt"; sleep 1; done
}

step unpack
as_tester mkdir -p /home/tester/p
as_tester tar -xf "$W/older.tar.xz" -C /home/tester/p; echo $? > "$out/unpack_exit"
head -n 1 "$APP/current" > "$out/current-before.txt"
older=$(cat "$out/current-before.txt")
# a share of 0 in the copy's take-up record (ROADMAP P3.29): both browsers install at once
as_tester mkdir -p "$APP/Update" && as_tester cp "$W/take-up-now" "$APP/Update/take-up"
watch_sudo & watcher=$!
"$TOOLS/thoron-qa-linux" linux-browser-update-check serve "$W/www" "$W/tls" @PORT@ "$out/served.txt" > "$out/serve.txt" 2>&1 &
server=$!
sleep 2

step "two at once"
# the launcher with the copy's profile, and the version's own program with a profile of its own
start_thoron first @DEVTOOLS@ ./thoron && echo yes > "$out/first-started"
start_thoron second @SECOND_DEVTOOLS@ "'$APP/$older/thoron' '--user-data-dir=$PKG/second-profile'" && echo yes > "$out/second-started"
# both About pages at once; the drive of the browser that installs ends at its relaunch line
drive update @DEVTOOLS@ 900 & one=$!
drive update @SECOND_DEVTOOLS@ 900 & two=$!
wait -n $one $two
# the other found the update busy (update.log: busy), which ends its look without a line: it gets two minutes
# more, then its About page is opened again, a look of its own
for i in $(seq 120); do kill -0 $one 2>/dev/null || kill -0 $two 2>/dev/null || break; sleep 1; done
waiting=""
for port in @DEVTOOLS@ @SECOND_DEVTOOLS@; do
  if pgrep -u tester -f "browser-update-check drive update $port " > /dev/null; then
    pkill -u tester -f "browser-update-check drive update $port "; waiting=$port
  fi
done
wait $one $two 2>/dev/null
echo "$waiting" > "$out/again-on"
[ -n "$waiting" ] && drive again "$waiting" 900
cp "$APP/Update/update.log" "$out/update.log" 2>/dev/null

step relaunch
drive close @SECOND_DEVTOOLS@ 30
drive close @DEVTOOLS@ 30
closed && echo yes > "$out/both-closed"
cat "$APP/current" > "$out/current-after.txt"
ls "$APP" > "$out/folders-after.txt"
# each folder's files, and one sha256 of every file's path and sha256 in it: the next version is this build's
# folder renamed, so a whole update holds the same files, byte for byte
for v in $(ls "$APP"); do
  [ -d "$APP/$v" ] || continue
  sum=$( (cd "$APP/$v" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 -r sha256sum) | sha256sum | cut -d' ' -f1)
  echo "$v $(find "$APP/$v" -type f | wc -l) $sum"
done > "$out/files-per-folder.txt"
start_thoron third @DEVTOOLS@ ./thoron && echo yes > "$out/third-started"
sleep 5
pid=$(pgrep -u tester -o -f "$APP/.*/thoron ")
readlink "/proc/$pid/exe" > "$out/running-exe.txt" 2>&1
drive close @DEVTOOLS@ 30
closed && echo yes > "$out/third-closed"
kill $watcher $server 2>/dev/null
step done
"#;

/// `thoron-qa-linux linux-browser-update-check --crashed-starts` (ROADMAP P3.30): the script.
pub const BROWSER_UPDATE_CRASHED_SCRIPT: &str = r#"#!/bin/bash
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
set -u
W="$1"; TOOLS="$2"; SPKI="$3"; DEB="$4"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"; chmod 777 "$out"
export DEBIAN_FRONTEND=noninteractive
# what the browser needs to run, as apt resolves the .deb's dependencies; then the package itself goes again
apt-get update -qq > "$out/apt-update.txt" 2>&1
cp "$DEB" /tmp/thoron.deb && chmod 644 /tmp/thoron.deb
apt-get install -y -qq /tmp/thoron.deb xvfb > "$out/apt-deps.txt" 2>&1; echo $? > "$out/deps_exit"
apt-get remove -y -qq thoron-browser >> "$out/apt-deps.txt" 2>&1
apt-get install -y -qq curl >> "$out/apt-deps.txt" 2>&1
step() { echo "$1" > "$out/reached"; }
as_tester() { runuser -u tester -- env HOME=/home/tester "$@"; }
PKG=/home/tester/p/ThoronPortable
PROFILE="$PKG/User Data"
APP="$PKG/Application"
launch() {  # $1 a name for the files; $2 the switch for the build for tests, or nothing
  as_tester env -u WAYLAND_DISPLAY DISPLAY=:99 bash -c "cd '$PKG' && exec ./thoron --ozone-platform=x11 --no-first-run --no-default-browser-check --remote-debugging-port=@DEVTOOLS@ '--host-resolver-rules=MAP github.com 127.0.0.1:@PORT@, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1' --ignore-certificate-errors-spki-list=$SPKI ${2:-} about:blank" > "$out/$1-run.txt" 2>&1 &
}
start_thoron() {  # $1 a name for the files; $2 a switch, or nothing; waits until DevTools answers
  launch "$1" "${2:-}"
  for i in $(seq 60); do curl -s -m 2 http://127.0.0.1:@DEVTOOLS@/json/version > /dev/null && return 0; sleep 1; done
  return 1
}
drive() {  # $1 update, again, relaunch or close; $2 seconds; $3 the result file's name, or $1
  name="${3:-$1}"
  timeout $(( $2 + 60 )) runuser -u tester -- env HOME=/home/tester "$TOOLS/thoron-qa-linux" linux-browser-update-check drive "$1" @DEVTOOLS@ "$out/drive-$name.json" "$TOOLS" "$W/read_status.js" "$APP" > "$out/drive-$name-err.txt" 2>&1
}
closed() {  # every process of the copy ended
  for i in $(seq 60); do pgrep -u tester -f "$APP/" > /dev/null || return 0; sleep 1; done
  pkill -KILL -u tester -f "$APP/"; return 1
}
count_dmp() {  # the crash reports of the unlocked portable copy
  find "$PROFILE/Crash Reports" -type f -name '*.dmp' 2>/dev/null | wc -l
}
running_versions() {  # the version folders the copy's running processes have in their path, each once
  for p in $(pgrep -u tester -f "$APP/"); do
    readlink "/proc/$p/exe" 2>/dev/null
  done | sed -n "s#^$APP/\([^/]*\)/.*#\1#p" | sort -u
}
watch_sudo() {  # every process that asks for root during the run
  while true; do pgrep -a '^(sudo|pkexec|su)$' >> "$out/root-asked.txt"; sleep 1; done
}

step unpack
as_tester mkdir -p /home/tester/p
as_tester tar -xf "$W/older.tar.xz" -C /home/tester/p; echo $? > "$out/unpack_exit"
head -n 1 "$APP/current" > "$out/current-before.txt"
# a share of 0 in the copy's take-up record (ROADMAP P3.29)
as_tester mkdir -p "$APP/Update" && as_tester cp "$W/take-up-now" "$APP/Update/take-up"
watch_sudo & watcher=$!
"$TOOLS/thoron-qa-linux" linux-browser-update-check serve "$W/www" "$W/tls" @PORT@ "$out/served.txt" > "$out/serve.txt" 2>&1 &
server=$!
Xvfb :99 -screen 0 1280x800x24 -nolisten tcp > "$out/xvfb.txt" 2>&1 &
display=$!
sleep 2

step "first start"
start_thoron first && echo yes > "$out/first-started"
sleep 5
drive close 30
closed && echo yes > "$out/first-closed"
as_tester "$TOOLS/thoron-profile-check" snapshot "$PROFILE" --out "$out/profile-before.json" > "$out/snapshot-before.txt" 2>&1
echo $? > "$out/snapshot-before_exit"

step update
start_thoron update
drive update 900
drive close 30
closed
head -n 1 "$APP/current" > "$out/current-after-update.txt"

step crashes
: > "$out/crashes.txt"
for n in 1 2 3; do
  before=$(count_dmp)
  launch "crash-$n" --thoron-test-crash; started=$!
  ended=no
  for i in $(seq 90); do  # the launcher has ended, and with it every process of the copy
    kill -0 $started 2>/dev/null || pgrep -u tester -f "$APP/" > /dev/null || { ended=yes; break; }
    sleep 1
  done
  [ "$ended" = yes ] || pkill -KILL -u tester -f "$APP/"
  after=$(count_dmp)
  echo "$n $before $after $ended" >> "$out/crashes.txt"
done

step "way back"
start_thoron back
sleep 5
pid=$(pgrep -u tester -o -f "$APP/.*/thoron ")
readlink "/proc/$pid/exe" > "$out/running-exe.txt" 2>&1
head -n 1 "$APP/current" > "$out/current-back.txt"
head -n 1 "$APP/Update/passed-over" > "$out/passed-over.txt" 2>/dev/null
running_versions > "$out/versions-running.txt"
cp "$APP/Update/update.log" "$out/update-back.log" 2>/dev/null

step "passed over"
wc -l < "$out/served.txt" > "$out/served-before.txt"
drive again 120
cp "$out/served.txt" "$out/served-passed.txt" 2>/dev/null
head -n 1 "$APP/current" > "$out/current-passed.txt"
cp "$APP/Update/update.log" "$out/update-passed.log" 2>/dev/null
drive close 30
closed

step profile
as_tester "$TOOLS/thoron-profile-check" snapshot "$PROFILE" --out "$out/profile-after.json" > "$out/snapshot-after.txt" 2>&1
as_tester "$TOOLS/thoron-profile-check" compare "$out/profile-before.json" "$out/profile-after.json" > "$out/compare.txt" 2>&1
echo $? > "$out/compare_exit"

step "next release"
cp "$W/www-after"/* "$W/www/"
# each release draws a share of its own: 0 again, so this one installs at once too (ROADMAP P3.29)
as_tester cp "$W/take-up-now" "$APP/Update/take-up"
start_thoron next
drive update 900 update-after
drive relaunch 120
sleep 5
pid=$(pgrep -u tester -o -f "$APP/.*/thoron ")
readlink "/proc/$pid/exe" > "$out/running-exe-after.txt" 2>&1
head -n 1 "$APP/current" > "$out/current-after.txt"
running_versions > "$out/versions-running-after.txt"
drive close 30
closed
kill $watcher $server $display 2>/dev/null
step done
"#;

/// `thoron-qa-linux linux-browser-update-check --profile-question` (ROADMAP P3.30, P3.52): the script.
pub const BROWSER_UPDATE_QUESTION_SCRIPT: &str = r#"#!/bin/bash
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
set -u
W="$1"; TOOLS="$2"; SPKI="$3"; DEB="$4"
out="$W/out"; rm -r "$out" 2>/dev/null; mkdir -p "$out"; chmod 777 "$out"
export DEBIAN_FRONTEND=noninteractive
# what the browser needs to run, as apt resolves the .deb's dependencies; then the package itself goes again
apt-get update -qq > "$out/apt-update.txt" 2>&1
cp "$DEB" /tmp/thoron.deb && chmod 644 /tmp/thoron.deb
apt-get install -y -qq /tmp/thoron.deb xvfb > "$out/apt-deps.txt" 2>&1; echo $? > "$out/deps_exit"
apt-get remove -y -qq thoron-browser >> "$out/apt-deps.txt" 2>&1
apt-get install -y -qq curl >> "$out/apt-deps.txt" 2>&1
apt-get install -y -qq zenity xdotool imagemagick >> "$out/apt-deps.txt" 2>&1
step() { echo "$1" > "$out/reached"; }
as_tester() { runuser -u tester -- env HOME=/home/tester "$@"; }
PKG=/home/tester/p/ThoronPortable
PROFILE="$PKG/User Data"
APP="$PKG/Application"
c=setup
dialogs=""  # the folder of the scripted zenity, or nothing: the real one
launch() {  # $1 a name for the files; $2 the switch for the build for tests, or nothing
  as_tester env -u WAYLAND_DISPLAY DISPLAY=:99 PATH="$dialogs$PATH" ZENITY_CASE="$out/$c" bash -c "cd '$PKG' && exec ./thoron --ozone-platform=x11 --no-first-run --no-default-browser-check --remote-debugging-port=@DEVTOOLS@ '--host-resolver-rules=MAP github.com 127.0.0.1:@PORT@, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1' --ignore-certificate-errors-spki-list=$SPKI ${2:-} about:blank" > "$out/$1-run.txt" 2>&1 &
}
start_thoron() {  # $1 a name for the files; waits for DevTools
  launch "$1"
  for i in $(seq 60); do curl -s -m 2 http://127.0.0.1:@DEVTOOLS@/json/version > /dev/null && return 0; sleep 1; done
  return 1
}
drive() {  # $1 update, again, relaunch or close; $2 seconds; $3 the result file's name, or $1
  name="${3:-$1}"
  timeout $(( $2 + 60 )) runuser -u tester -- env HOME=/home/tester "$TOOLS/thoron-qa-linux" linux-browser-update-check drive "$1" @DEVTOOLS@ "$out/drive-$name.json" "$TOOLS" "$W/read_status.js" "$APP" > "$out/drive-$name-err.txt" 2>&1
}
closed() {  # every process of the copy ended
  for i in $(seq 60); do pgrep -u tester -f "$APP/" > /dev/null || return 0; sleep 1; done
  pkill -KILL -u tester -f "$APP/"; return 1
}
wait_end() {  # ended=yes once the start just launched has ended with every process of the copy; else it is ended here
  ended=no
  for i in $(seq 90); do
    kill -0 $started 2>/dev/null || pgrep -u tester -f "$APP/" > /dev/null || { ended=yes; return; }
    sleep 1
  done
  pkill -KILL -u tester -f "$APP/"
}
count_dmp() {  # the crash reports of the unlocked portable copy
  find "$PROFILE/Crash Reports" -type f -name '*.dmp' 2>/dev/null | wc -l
}
running_versions() {  # the version folders the copy's running processes have in their path, each once
  for p in $(pgrep -u tester -f "$APP/"); do
    readlink "/proc/$p/exe" 2>/dev/null
  done | sed -n "s#^$APP/\([^/]*\)/.*#\1#p" | sort -u
}
restore_copy() {
  rm -rf /home/tester/p/ThoronPortable
  cp -a /home/tester/kept /home/tester/p/ThoronPortable
}
watch_sudo() {  # every process that asks for root during the run
  while true; do pgrep -a '^(sudo|pkexec|su)$' >> "$out/root-asked.txt"; sleep 1; done
}

step unpack
as_tester mkdir -p /home/tester/p
as_tester tar -xf "$W/older.tar.xz" -C /home/tester/p; echo $? > "$out/unpack_exit"
head -n 1 "$APP/current" > "$out/current-before.txt"
# a share of 0 in the copy's take-up record (ROADMAP P3.29)
as_tester mkdir -p "$APP/Update" && as_tester cp "$W/take-up-now" "$APP/Update/take-up"
watch_sudo & watcher=$!
"$TOOLS/thoron-qa-linux" linux-browser-update-check serve "$W/www" "$W/tls" @PORT@ "$out/served.txt" > "$out/serve.txt" 2>&1 &
server=$!
Xvfb :99 -screen 0 1280x800x24 -nolisten tcp > "$out/xvfb.txt" 2>&1 &
display=$!
sleep 2

step "first start"
start_thoron first
sleep 5
drive close 30
closed
as_tester mkdir -p "$PROFILE/Default"
as_tester cp "$W/bookmarks-before" "$PROFILE/Default/Bookmarks"
as_tester rm -f "$PROFILE/Default/EncryptedBookmarks2"

step update
start_thoron update
drive update 900
drive close 30
closed
head -n 1 "$APP/current" > "$out/current-after-update.txt"
newer=$(head -n 1 "$APP/current")

step crashes
: > "$out/crashes.txt"
for n in 1 2 3; do
  before=$(count_dmp)
  launch "crash-$n" --thoron-test-crash
  started=$!
  wait_end
  echo "$n $before $(count_dmp) $ended" >> "$out/crashes.txt"
  if [ "$n" = 1 ]; then
    as_tester cp "$W/bookmarks-after" "$PROFILE/Default/Bookmarks"
    as_tester rm -f "$PROFILE/Default/EncryptedBookmarks2"
    as_tester sed -i '1s/^{/{"thoron_check_after_update":true,/' "$PROFILE/Local State"
  fi
done
[ -f "$PKG/Snapshots/before-$newer/Default/Bookmarks" ] && echo yes > "$out/snapshot.txt"
cp -a /home/tester/p/ThoronPortable /home/tester/kept

step cases
mkdir -p /home/tester/fake-bin
cat > /home/tester/fake-bin/zenity <<'ZENITY'
#!/bin/bash
# writes down its arguments, then answers as zenity does with the line of the case's answers this start is
n=1; while [ -e "$ZENITY_CASE-dialog-$n.txt" ]; do n=$((n + 1)); done
printf '%s\n' "$@" > "$ZENITY_CASE-dialog-$n.txt"
case "$(sed -n "${n}p" "$ZENITY_CASE-answers.txt")" in
  try_again) exit 0 ;;
  put_back) echo "Go back and put my profile back"; exit 1 ;;
  keep) echo "Go back and keep my profile as it is"; exit 1 ;;
esac
sleep 2  # closed; one that ends within a second counts as not shown
exit 1
ZENITY
chmod 755 /home/tester/fake-bin/zenity
dialogs=/home/tester/fake-bin:
for c in put-back keep try-again closed damaged; do
  restore_copy
  case "$c" in
    put-back) echo put_back ;;
    try-again) echo try_again ;;
    closed) echo closed; echo keep ;;
    *) echo keep ;;
  esac > "$out/$c-answers.txt"
  if [ "$c" = damaged ]; then printf 'x' >> "$PKG/Snapshots/before-$newer/Default/Bookmarks"; fi
  if [ "$c" = closed ]; then
    launch closed-first
    started=$!
    wait_end
    echo "$ended" > "$out/closed-ended.txt"
    cp "$APP/Update/start-guard" "$out/closed-start-guard.txt"
  fi
  start_thoron "$c"
  sleep 5
  running_versions > "$out/$c-running.txt"
  drive close 30 "close-$c"
  closed
  head -n 1 "$APP/current" > "$out/$c-current.txt"
  head -n 1 "$APP/Update/passed-over" > "$out/$c-passed-over.txt" 2>/dev/null
  cp "$APP/Update/update.log" "$out/$c-update.log"
  cp "$PROFILE/Default/Bookmarks" "$out/$c-Bookmarks.txt"
  if grep -q thoron_check_after_update "$PROFILE/Local State"; then echo yes; else echo no; fi > "$out/$c-local-state.txt"
done

step "real dialog"
restore_copy
c=real-dialog
dialogs=""
launch real-dialog
started=$!
for i in $(seq 60); do
  window=$(DISPLAY=:99 xdotool search --name '^Thoron$' 2>/dev/null | tail -n 1)
  [ -n "$window" ] && break
  sleep 1
done
if [ -n "$window" ]; then
  echo yes > "$out/real-dialog-window.txt"
  sleep 2
  DISPLAY=:99 import -window root "$out/real-dialog.png" > "$out/real-dialog-import.txt" 2>&1
  # no window manager runs here, so nothing gave the dialog the keyboard
  DISPLAY=:99 timeout 20 xdotool windowfocus --sync "$window" key Escape > "$out/real-dialog-key.txt" 2>&1
fi
wait_end
echo "$ended" > "$out/real-dialog-ended.txt"
cp "$APP/Update/update.log" "$out/real-dialog-update.log"
kill $watcher $server $display 2>/dev/null
step done
"#;

/// `thoron-qa-linux linux-browser-update-check --go-back` (ROADMAP P3.27): the script.
pub const BROWSER_UPDATE_GO_BACK_SCRIPT: &str = r#"#!/bin/bash
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
set -u
W="$1"; TOOLS="$2"; SPKI="$3"; DEB="$4"
out="$W/out"; rm -rf "$W/out" 2>/dev/null; mkdir -p "$out"; chmod 777 "$out"
export DEBIAN_FRONTEND=noninteractive
# what the browser needs to run, as apt resolves the .deb's dependencies; then the package itself goes again
apt-get update -qq > "$out/apt-update.txt" 2>&1
cp "$DEB" /tmp/thoron.deb && chmod 644 /tmp/thoron.deb
apt-get install -y -qq /tmp/thoron.deb xvfb > "$out/apt-deps.txt" 2>&1; echo $? > "$out/deps_exit"
apt-get remove -y -qq thoron-browser >> "$out/apt-deps.txt" 2>&1
apt-get install -y -qq curl >> "$out/apt-deps.txt" 2>&1
step() { echo "$1" > "$out/reached"; }
as_tester() { runuser -u tester -- env HOME=/home/tester "$@"; }
PKG=/home/tester/p/ThoronPortable
PROFILE="$PKG/User Data"
PROFILE_ARG=""
APP="$PKG/Application"
start_thoron() {  # $1 a name for the files; waits until DevTools answers
  as_tester env -u WAYLAND_DISPLAY DISPLAY=:99 bash -c "cd '$PKG' && exec ./thoron \
--ozone-platform=x11 --no-first-run --no-default-browser-check --remote-debugging-port=@DEVTOOLS@ \
'--host-resolver-rules=MAP github.com 127.0.0.1:@PORT@, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1' \
--ignore-certificate-errors-spki-list=$SPKI $PROFILE_ARG about:blank" > "$out/$1-run.txt" 2>&1 &
  for i in $(seq 60); do curl -s -m 2 http://127.0.0.1:@DEVTOOLS@/json/version > /dev/null && return 0; sleep 1; done
  return 1
}
drive() {  # $1 close; $2 seconds; $3 the result file's name, or $1
  name="${3:-$1}"
  timeout $(( $2 + 60 )) runuser -u tester -- env HOME=/home/tester "$TOOLS/thoron-qa-linux" \
    linux-browser-update-check drive "$1" @DEVTOOLS@ "$out/drive-$name.json" "$TOOLS" "$W/read_status.js" "$APP" \
    > "$out/drive-$name-err.txt" 2>&1
}
closed() {  # every process of the copy ended
  for i in $(seq 60); do pgrep -u tester -f "$APP/" > /dev/null || return 0; sleep 1; done
  pkill -KILL -u tester -f "$APP/"; return 1
}
running_versions() {  # the version folders the copy's running processes have in their path, each once
  for p in $(pgrep -u tester -f "$APP/"); do
    readlink "/proc/$p/exe" 2>/dev/null
  done | sed -n "s#^$APP/\([^/]*\)/.*#\1#p" | sort -u
}
watch_sudo() {  # every process that asks for root during the run
  while true; do pgrep -a '^(sudo|pkexec|su)$' >> "$out/root-asked.txt"; sleep 1; done
}
use_copy() {  # $1 minor, major or per-user
  case "$1" in
    per-user)
      PKG=/home/tester/.local/share/thoron; PROFILE=/home/tester/.config/thoron
      APP="$PKG/Application"; PROFILE_ARG="--user-data-dir=$PROFILE" ;;
    *)
      PKG=/home/tester/p/ThoronPortable; PROFILE="$PKG/User Data"
      APP="$PKG/Application"; PROFILE_ARG="" ;;
  esac
}

step prepare
watch_sudo & watcher=$!
Xvfb :99 -screen 0 1280x800x24 -nolisten tcp > "$out/xvfb.txt" 2>&1 &
display=$!
sleep 2
rm -rf /home/tester/p /home/tester/new /home/tester/kept-minor /home/tester/kept-major \
  /home/tester/kept-per-user /home/tester/kept-per-user-profile
minor=$(tar -xOf "$W/minor.tar.xz" ThoronPortable/Application/current | head -n 1)
major=$(tar -xOf "$W/major.tar.xz" ThoronPortable/Application/current | head -n 1)
# each copy ready for its cases: used once in the older version, updated, used once in the newer one
echo 0 > "$out/unpack_exit"
for copy in minor major per-user; do
  as_tester rm -rf /home/tester/p
  as_tester mkdir -p /home/tester/p
  as_tester tar -xf "$W/older.tar.xz" -C /home/tester/p || echo 1 > "$out/unpack_exit"
  if [ "$copy" = per-user ]; then
    as_tester /home/tester/p/ThoronPortable/install-for-this-user > "$out/per-user-install.txt" 2>&1
    echo $? > "$out/per-user_exit"
    as_tester rm -rf /home/tester/p
  fi
  use_copy "$copy"
  newer=$minor; archive=minor
  [ "$copy" = major ] && newer=$major && archive=major
  older=$(head -n 1 "$APP/current")
  start_thoron "$copy-first"
  sleep 5
  drive close 30 "close-$copy-first"
  closed
  as_tester cp "$W/bookmarks-before" "$PROFILE/Default/Bookmarks"
  as_tester rm -f "$PROFILE/Default/EncryptedBookmarks2"
  as_tester mkdir -p /home/tester/new
  as_tester tar -xf "$W/$archive.tar.xz" -C /home/tester/new || echo 1 > "$out/unpack_exit"
  as_tester mv "/home/tester/new/ThoronPortable/Application/$newer" "$APP/$newer"
  if [ "$copy" = major ]; then
    as_tester mkdir -p "$APP/Update"
    as_tester bash -c "printf '%s' '$older' > '$APP/Update/pending-snapshot'"
  fi
  as_tester bash -c "printf '%s\n%s\n' '$newer' '$older' > '$APP/current'"
  start_thoron "$copy-newer"
  sleep 10
  drive close 30 "close-$copy-newer"
  closed
  [ "$copy" = major ] && [ -f "$PKG/Snapshots/before-$newer/snapshot.json" ] && echo yes > "$out/snapshot.txt"
  as_tester cp "$W/bookmarks-after" "$PROFILE/Default/Bookmarks"
  as_tester rm -f "$PROFILE/Default/EncryptedBookmarks2"
  as_tester sed -i '1s/^{/{"thoron_check_after_update":true,/' "$PROFILE/Local State"
  [ "$copy" = per-user ] || mv /home/tester/p/ThoronPortable "/home/tester/kept-$copy"
  rm -rf /home/tester/new
done

step cases
for c in go-back called-off put-back damaged no-copy per-user; do
  case "$c" in
    go-back) copy=minor; act=go-back ;;
    called-off) copy=minor; act=called-off ;;
    put-back) copy=major; act=go-back ;;
    damaged | no-copy) copy=major; act=go-back-anyway ;;
    per-user) copy=per-user; act=go-back ;;
  esac
  use_copy "$copy"
  if [ "$copy" != per-user ]; then
    rm -rf /home/tester/p/ThoronPortable
    as_tester mkdir -p "${PKG%/*}"  # the per-user copy's turn took it away
    cp -a "/home/tester/kept-$copy" /home/tester/p/ThoronPortable
  fi
  [ "$c" = damaged ] && printf ' ' >> "$PKG/Snapshots/before-$major/Default/Bookmarks"
  [ "$c" = no-copy ] && rm -rf "/home/tester/p/ThoronPortable/Snapshots/before-$major"
  start_thoron "$c"
  timeout 660 runuser -u tester -- env HOME=/home/tester "$TOOLS/thoron-qa-linux" \
    linux-browser-update-check drive go-back "$act" @DEVTOOLS@ "$out/$c-drive.json" \
    > "$out/$c-drive-err.txt" 2>&1
  running_versions > "$out/$c-running.txt"
  drive close 30 "close-$c"
  closed
  cp "$APP/current" "$out/$c-current.txt"
  cp "$APP/Update/passed-over" "$out/$c-passed-over.txt" 2>/dev/null
  cp "$APP/Update/update.log" "$out/$c-update.log"
  cp "$PROFILE/Default/Bookmarks" "$out/$c-Bookmarks.txt"
  cp "$PROFILE/Local State" "$out/$c-Local-State.txt"
done
kill $watcher $display 2>/dev/null
step done
"#;

/// `drive badge` (ROADMAP P3.33), on chrome://accessibility: the browser window's accessibility tree as the page's
/// own "show accessibility tree" dumps it (every attribute), with an open menu as its child.
pub const BROWSER_UPDATE_AX_TREE_JS: &str = r"(async () => {
  const cr = await import('chrome://resources/js/cr.js');
  const request = new XMLHttpRequest();
  request.open('GET', 'targets-data.json', false);
  request.send(null);
  const browsers = JSON.parse(request.responseText).browsers;
  const answered = new Promise((resolve) => cr.addWebUiListener('showOrRefreshTree', resolve));
  chrome.send('requestNativeUITree', [{sessionId: browsers[0].sessionId, requestType: 'showOrRefreshTree',
                                       filters: {allow: '*', allowEmpty: '', deny: ''}}]);
  const data = await answered;
  return data.tree || data.error || '';
})()";

/// `drive badge`: the browser's own accessibility on (chrome://accessibility's "Native accessibility API support"),
/// without which the tree has no menu items.
pub const BROWSER_UPDATE_AX_NATIVE_JS: &str =
    r"chrome.send('setGlobalFlag', [{flagName: 'native', enabled: true}]); true";

/// The help of `thoron-qa-linux linux-dark-mode-check`.
pub const DARK_MODE_DOC: &str = r#"Thoron on Linux follows the desktop's light and dark style while it runs (ROADMAP P2.22). Run on Windows.

Chromium 158 reads the desktop's style from the XDG desktop portal (`org.freedesktop.appearance`
`color-scheme`, what GNOME's and KDE's Settings write) and listens for its changes; the inherited patch for this
was not carried over to 158. This check proves it on a clean Ubuntu test machine of thoron-qa wsl-test-vm:
the .deb is installed with the portal and its GTK backend, and in a D-Bus session of the user `tester` on the
machine's display (WSLg) Thoron is started with DevTools on 127.0.0.1 and a throwaway profile. Then the
desktop's style is switched as GNOME's Settings switch it (`gsettings set org.gnome.desktop.interface
color-scheme`), without restarting anything:

    starts light  with the style "default" a web page and Thoron's own Settings page see a light scheme
                  (`prefers-color-scheme: light`)
    goes dark     after "prefer-dark" both see a dark scheme within 10 s
    back light    after "default" again both are light again within 10 s

    thoron-qa-linux linux-dark-mode-check --deb <thoron-browser_*.deb> --root <test machines folder>
        --work <scratch> [--machine thoron-test-2404]
Exit status 0 only when every step passes on every machine.
"#;

/// `thoron-qa-linux linux-dark-mode-check`: SCRIPT.
pub const DARK_MODE_SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# As root inside a clean test machine: $1 work folder, $2 Thoron's .deb, $3 tools
set -u
W="$1"; DEB="$2"; TOOLS="$3"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"; chmod 777 "$out"
export DEBIAN_FRONTEND=noninteractive
cp "$DEB" /tmp/thoron.deb
apt-get update -qq > "$out/apt-update.txt" 2>&1
apt-get install -y -qq /tmp/thoron.deb dbus-x11 dbus-user-session xdg-desktop-portal xdg-desktop-portal-gtk \
  dconf-cli dconf-gsettings-backend gsettings-desktop-schemas > "$out/apt-install.txt" 2>&1
echo $? > "$out/install_exit"
# the machine's display (WSLg's Wayland; its X11 socket is not always there) comes up a little after the
# machine starts
for i in $(seq 90); do [ -S /mnt/wslg/runtime-dir/wayland-0 ] && break; sleep 1; done
[ -S /mnt/wslg/runtime-dir/wayland-0 ] && echo yes > "$out/display" || echo no > "$out/display"
mkdir -p /home/tester/.config/xdg-desktop-portal
printf '[preferred]\ndefault=gtk\n' > /home/tester/.config/xdg-desktop-portal/portals.conf
chown -R tester:tester /home/tester/.config
runuser -u tester -- env HOME=/home/tester DISPLAY=:0 WAYLAND_DISPLAY=wayland-0 XDG_RUNTIME_DIR=/mnt/wslg/runtime-dir \
  XDG_CURRENT_DESKTOP=GNOME dbus-run-session -- bash -c "
    gsettings set org.gnome.desktop.interface color-scheme default
    portal=\$(ls /usr/libexec/xdg-desktop-portal /usr/lib/xdg-desktop-portal 2>/dev/null | head -1)
    gtkportal=\$(ls /usr/libexec/xdg-desktop-portal-gtk /usr/lib/xdg-desktop-portal-gtk 2>/dev/null | head -1)
    \$gtkportal > '$out/portal-gtk.txt' 2>&1 &
    sleep 2
    \$portal > '$out/portal.txt' 2>&1 &
    sleep 3
    '$TOOLS/thoron-qa-linux' linux-dark-mode-check probe --browser /usr/bin/thoron-browser --out '$out/probe.json' \
      > '$out/probe.txt' 2>&1
  "
echo done > "$out/reached"
"#;

/// `thoron-qa-linux linux-dark-mode-check`: SCHEME_JS.
pub const DARK_MODE_SCHEME_JS: &str = r"matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'";

/// The help of `thoron-qa-linux linux-keyring-check`.
pub const KEYRING_DOC: &str = r#"Saved passwords on Linux with GNOME's keyring or KDE's KWallet (ROADMAP P3.16, P5.8). Run on Windows.

On Linux Chromium keeps the key of saved passwords in the desktop's keyring (GNOME's through libsecret, KDE's
KWallet), under the name `Chromium Safe Storage`; Thoron keeps that name, so a Thorium profile copied into Thoron
keeps its passwords readable without moving a key. On a clean Ubuntu test machine of thoron-qa wsl-test-vm,
Thoron and upstream's thorium-browser are installed with the desktop's keyring; in a D-Bus session of the user
`tester`, through DevTools on 127.0.0.1:

    thorium saves   Thorium saves a made-up password on its password page (the store it would use for a
                    form); Login Data holds it encrypted with the keyring's key ("v11"), never in plain text
    imported        the profile is copied into Thoron (thoron-import-profile, verified by SHA-256)
                    and Thoron shows that password, readable, on its own password page
    thoron saves    Thoron saves a second made-up password; after a restart both are there and readable,
                    and Login Data holds both encrypted ("v11")
    one key         the keyring holds the key under `Chromium Safe Storage`, once (Thoron and Thorium share it)

--desktop gnome (the default): GNOME's keyring, unlocked with a made-up password, on the machine's display,
and the browsers started with `--password-store=gnome-libsecret`.

--desktop kde: KDE's KWallet as a KDE session has it (XDG_CURRENT_DESKTOP=KDE), and the browsers choose it by
themselves, as on a KDE desktop: KWallet 6 (kwalletd6 in front of ksecretd) where Ubuntu has it, KWallet 5
(kwalletd5) otherwise. The wallet `kdewallet` is made and opened the way KDE's PAM module does it at sign-in
(`pamOpen` with a hash of a made-up password), so its first-use dialog never comes; KWallet asks no question
when a program opens an open wallet ("Prompt on Open" is off, KWallet's default). The KWallet programs run on
a virtual display inside the test machine (Xvfb), nothing on the PC's screen. "one key" there: the wallet's
folder `Chromium Keys` holds `Chromium Safe Storage` and nothing else, and there is no `Thorium Keys` or
`Thoron Keys` folder.

    thoron-qa-linux linux-keyring-check --deb <thoron-browser_*.deb> --upstream <thorium-browser_*.deb>
        --root <test machines folder> --work <scratch> [--machine thoron-test-2404] [--desktop kde]
Exit status 0 only when every step passes on every machine.
"#;

/// `thoron-qa-linux linux-keyring-check`: SCRIPT.
pub const KEYRING_SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# As root inside a clean test machine: $1 work folder, $2 Thoron's .deb, $3 upstream's .deb, $4 tools
set -u
W="$1"; DEB="$2"; UP="$3"; TOOLS="$4"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"; chmod 777 "$out"
export DEBIAN_FRONTEND=noninteractive
cp "$DEB" /tmp/thoron.deb; cp "$UP" /tmp/upstream.deb
apt-get update -qq > "$out/apt-update.txt" 2>&1
apt-get install -y -qq /tmp/thoron.deb /tmp/upstream.deb dbus-x11 gnome-keyring libsecret-tools sqlite3 \
  > "$out/apt-install.txt" 2>&1
echo $? > "$out/install_exit"
# the machine's display (WSLg's Wayland; its X11 socket is not always there) comes up a little after the
# machine starts
for i in $(seq 90); do [ -S /mnt/wslg/runtime-dir/wayland-0 ] && break; sleep 1; done
[ -S /mnt/wslg/runtime-dir/wayland-0 ] && echo yes > "$out/display" || echo no > "$out/display"
runuser -u tester -- env HOME=/home/tester DISPLAY=:0 WAYLAND_DISPLAY=wayland-0 XDG_RUNTIME_DIR=/mnt/wslg/runtime-dir \
  XDG_CURRENT_DESKTOP=GNOME dbus-run-session -- bash -c "
    eval \$(printf 'made-up-keyring-password' | gnome-keyring-daemon --unlock --components=secrets)
    export GNOME_KEYRING_CONTROL SSH_AUTH_SOCK
    '$TOOLS/thoron-qa-linux' linux-keyring-check probe --tools '$TOOLS' --out '$out/probe.json' > '$out/probe.txt' 2>&1
    secret-tool search --all application chromium > '$out/keyring-chromium.txt' 2>&1
    secret-tool search --all application thorium > '$out/keyring-thorium.txt' 2>&1
    secret-tool search --all application thoron > '$out/keyring-thoron.txt' 2>&1
  "
echo done > "$out/reached"
"#;

/// The help of `thoron-qa-linux linux-per-user-install-check`.
pub const PER_USER_DOC: &str = r"Thoron installed for one Linux user, with its update timer (ROADMAP P3.10, design 7.5a). Run on Windows.

On a clean Ubuntu test machine of thoron-qa wsl-test-vm, the user `tester` (with a systemd user manager, as a
desktop login gives one) unpacks the portable package and, with a `sudo` on its path that only writes down that it
was asked, runs its `install-for-this-user`:

    no admin     the install and the removal never ask for `sudo` (or anything else that needs root)
    install      the program in ~/.local/share/thoron (no profile there), a menu entry, the user timer
                 thoron-update.timer enabled
    timer run    the timer's job (thoron-update.service) runs Thoron headless once, on a profile folder of its own,
                 and ends with success within a few minutes
    profile      the installed copy keeps its profile in ~/.config/thoron, as the .deb's (a headless start in
                 ~/.config/thoron-headless, as Chromium does), never in its program folder
    removed      `--remove` takes away the program, the menu entry and the timer; the profile stays, and nothing
                 of Thoron is left in the user's folder but its profiles, the NSS certificate store Chromium
                 makes for the user (~/.local/share/pki) and the unpacked package

    thoron-qa-linux linux-per-user-install-check --archive <thoron-*-linux-x64-*-portable.tar.xz>
        --deb <thoron-browser_*.deb> --root <test machines folder> --work <scratch> [--machine thoron-test-2604]
(The .deb only brings the libraries the browser needs, as a desktop has them, and is removed again.)
Exit status 0 only when every step passes.
";

/// `thoron-qa-linux linux-per-user-install-check`: SCRIPT.
pub const PER_USER_SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# As root inside a clean test machine: $1 work folder, $2 the portable .tar.xz, $3 the .deb (for its dependencies)
set -u
W="$1"; ARCHIVE="$2"; DEB="$3"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"; chmod 777 "$out"
# what the browser needs to run, as a desktop has it: the .deb's dependencies, the .deb itself removed again
export DEBIAN_FRONTEND=noninteractive
cp "$DEB" /tmp/thoron.deb
apt-get update -qq > /dev/null 2>&1
apt-get install -y -qq /tmp/thoron.deb > "$out/apt-deps.txt" 2>&1; echo $? > "$out/deps_exit"
apt-get remove -y -qq thoron-browser >> "$out/apt-deps.txt" 2>&1
uid=$(id -u tester)
loginctl enable-linger tester
for i in $(seq 60); do [ -S "/run/user/$uid/bus" ] && break; sleep 1; done
as_tester() { runuser -u tester -- env HOME=/home/tester XDG_RUNTIME_DIR="/run/user/$uid" \
  DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$uid/bus" PATH="/home/tester/fake-bin:/usr/bin:/bin" "$@"; }
# a sudo that only writes down that it was asked
mkdir -p /home/tester/fake-bin
printf '#!/bin/sh\necho "sudo $*" >> %s/sudo-asked.txt\nexit 1\n' "$out" > /home/tester/fake-bin/sudo
chmod 755 /home/tester/fake-bin/sudo; chown -R tester: /home/tester/fake-bin
as_tester mkdir -p /home/tester/Downloads/thoron
as_tester tar -xf "$ARCHIVE" -C /home/tester/Downloads/thoron
pkg=/home/tester/Downloads/thoron/ThoronPortable
( cd /home/tester && find . -path ./Downloads -prune -o -print | sort ) > "$out/before.txt"
as_tester "$pkg/install-for-this-user" > "$out/install.txt" 2>&1; echo $? > "$out/install_exit"
dest=/home/tester/.local/share/thoron
ls -A "$dest" > "$out/dest.txt" 2>&1
as_tester systemctl --user is-enabled thoron-update.timer > "$out/timer-enabled.txt" 2>&1
as_tester systemctl --user list-timers --all > "$out/timers.txt" 2>&1
start=$(date +%s)
as_tester timeout 600 systemctl --user start thoron-update.service > "$out/service-start.txt" 2>&1
echo $? > "$out/service_exit"; echo $(( $(date +%s) - start )) > "$out/service_seconds"
as_tester systemctl --user show -p Result -p ExecMainStatus thoron-update.service > "$out/service-show.txt" 2>&1
as_tester timeout 300 "$dest/thoron" --headless=new --no-first-run --dump-dom about:blank > /dev/null 2>&1
ls -d /home/tester/.config/thoron* 2>/dev/null > "$out/profiles.txt"
ls -A "$dest" > "$out/dest-after-start.txt" 2>&1
( cd /home/tester && find . -path ./Downloads -prune -o -print | sort ) > "$out/installed.txt"
as_tester "$dest/install-for-this-user" --remove > "$out/remove.txt" 2>&1; echo $? > "$out/remove_exit"
as_tester systemctl --user list-timers --all > "$out/timers-after.txt" 2>&1
( cd /home/tester && find . -path ./Downloads -prune -o -print | sort ) > "$out/after.txt"
echo done > "$out/reached"
"#;

/// The help of `thoron-qa-linux linux-portable-check`.
pub const PORTABLE_DOC: &str = r"The Linux portable package on a clean Ubuntu machine (ROADMAP P2.9, P3.12). Run on Windows.

On a test machine of thoron-qa wsl-test-vm, put back to its clean state, the user `tester` unpacks the
.tar.xz into a folder whose name has a space and accented and Cyrillic letters, with nothing installed but
what the browser needs to run (apt, from the .deb's own dependency list), and:

    starts      `./thoron` starts the browser (headless: the test machines' display is not always there) and
                it answers on DevTools; the
                profile is the package's own `User Data`, which the launcher made, and nothing appears in
                ~/.config/thoron (crash reports included)
    moved       the folder is moved to another name and started again: the profile comes along and is used
    sandbox     chrome://sandbox of that browser, read through DevTools, says it is adequately sandboxed
    update      (when the package carries `thoron_update`) the moved copy updates itself to a newer version and
                back, keeping its profile (thoron-qa-linux linux-portable-update)
                (WSL has no AppArmor; on Ubuntu with it, the launcher says what an administrator must allow)

    thoron-qa-linux linux-portable-check --archive <thoron-*-linux-x64-avx2-portable.tar.xz>
        --deb <the same release's .deb, for its dependency list> --root <test machines folder> --work <scratch>
Exit status 0 only when every step passes.
";

/// `thoron-qa-linux linux-portable-check`: SCRIPT.
pub const PORTABLE_SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# As root in a clean test machine: $1 work folder, $2 the .tar.xz, $3 the .deb (for what it depends on)
set -u
W="$1"; TAR="$2"; DEB="$3"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"; chmod 777 "$out"
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq > "$out/apt-update.txt" 2>&1
# what the browser needs to run, as apt resolves the .deb's dependencies; then the package itself goes
cp "$DEB" /tmp/thoron.deb
apt-get install -y -qq /tmp/thoron.deb > "$out/apt-deps.txt" 2>&1; echo $? > "$out/deps_exit"
apt-get remove -y -qq thoron-browser >> "$out/apt-deps.txt" 2>&1
as_tester() { runuser -u tester -- env HOME=/home/tester DISPLAY=:0 WAYLAND_DISPLAY=wayland-0 \
  XDG_RUNTIME_DIR=/mnt/wslg/runtime-dir "$@"; }
dir="/home/tester/__FOLDER__"
as_tester mkdir -p "$dir"
as_tester tar -xJf "$TAR" -C "$dir"; echo $? > "$out/unpack_exit"
# the machine's display (WSLg's Wayland; its X11 socket is not always there) comes up a little after the
# machine starts
for i in $(seq 90); do [ -S /mnt/wslg/runtime-dir/wayland-0 ] && break; sleep 1; done
[ -S /mnt/wslg/runtime-dir/wayland-0 ] && echo yes > "$out/display" || echo no > "$out/display"
pkg="$dir/ThoronPortable"
start() {  # $1 package folder, $2 name: the launcher with DevTools on 127.0.0.1, until it answers (at most 60 s)
  # (the first start on a freshly made machine takes a while: fonts and caches are made then)
  # The launcher waits for the browser it started (it reads why a locked copy stopped), so the browser, its child, is
  # asked to close and the launcher ends after it. A browser left running keeps the profile for the next start.
  as_tester bash -c "cd \"\$1\" || exit 1; ./thoron --no-first-run --no-default-browser-check --headless=new --remote-debugging-port=9445 \
    about:blank > '$out/$2-run.txt' 2>&1 & p=\$!; \
    for i in \$(seq 60); do sleep 1; curl -s -m 2 http://127.0.0.1:9445/json/version > '$out/$2-version.json' && \
      [ -s '$out/$2-version.json' ] && break; done; sleep 10; \
    if kill -0 \$p 2>/dev/null; then echo running > '$out/$2-ran'; pkill -TERM -P \$p; \
      for i in \$(seq 60); do kill -0 \$p 2>/dev/null || break; sleep 1; done; \
      if kill -0 \$p 2>/dev/null; then echo 'did not close within 60 s' > '$out/$2-stayed'; pkill -KILL -P \$p; kill -KILL \$p; \
      else wait \$p; echo \$? > '$out/$2-exit'; fi; fi; true" _ "$1"
}
apt-get install -y -qq curl > /dev/null 2>&1
start "$pkg" first
ls -A "$pkg" > "$out/package-after.txt"
[ -f "$pkg/User Data/Local State" ] && echo yes > "$out/profile-made"
[ -e /home/tester/.config/thoron ] && echo yes > "$out/config-thoron"
as_tester env BREAKPAD_DUMP_LOCATION=/tmp/cdp-crash "$W/tools/thoron-qa" cdp --browser "$pkg/Application/$(head -n1 "$pkg/Application/current")/thoron" \
  --work /tmp/cdp --page chrome://sandbox --png /tmp/sandbox.png --text "$out/sandbox.txt" > "$out/cdp.txt" 2>&1
moved="/home/tester/__MOVED__"
as_tester mv "$dir" "$moved"
before=$(stat -c %s "$moved/ThoronPortable/User Data/Local State" 2>/dev/null)
start "$moved/ThoronPortable" moved
grep -q "profile.*__MOVED__\|__MOVED__" "$moved/ThoronPortable/User Data/Local State" 2>/dev/null; echo $? > "$out/moved-named"
[ -f "$moved/ThoronPortable/User Data/Local State" ] && echo yes > "$out/moved-profile"
[ -e /home/tester/.config/thoron ] && echo yes >> "$out/config-thoron"
# the update of the moved copy (thoron-qa-linux linux-portable-update), when the package carries its updater
if [ -x "$moved/ThoronPortable/Application/$(head -n1 "$moved/ThoronPortable/Application/current")/thoron_update" ]; then
  as_tester "$W/tools/thoron-qa-linux" linux-portable-update --package "$moved/ThoronPortable" \
    --out "$out/update.json" > "$out/update.txt" 2>&1
fi
echo done > "$out/reached"
"#;

/// The help of `thoron-qa-linux linux-portable-lock-check`.
pub const PORTABLE_LOCK_DOC: &str = r#"A Linux portable copy locked with a passphrase, end to end (ROADMAP P4.9 on Linux). Run on Windows.

On a clean Ubuntu test machine of thoron-qa wsl-test-vm, the user `tester` unpacks the portable package and starts
it through its own launcher, headless, in a D-Bus session with GNOME's keyring (unlocked with a made-up password).
The launcher's question is answered by a stand-in for zenity that types made-up answers and writes down what it was
asked. Steps:

    seed       an unlocked copy saves a password (GNOME's key, "v11") and a cookie; closed, a second password with
               Chromium's fixed key ("v10") goes into its Login Data, as a browser without a keyring writes it
    lock       chrome://thoron-portable locks the copy: a recovery key shown and confirmed, the key file written, the
               copy marked as locked with its values still to be encrypted again; the values are as they were
    wrong      a wrong passphrase: the browser stops without starting, the launcher asks again, and quitting the
               question ends it; nothing changed
    unlock     the passphrase opens the copy: both passwords and the cookie read back in the browser; then every
               value in the databases is encrypted with the copy's key ("t10"), no checked copy of a database is
               left, nothing is pending, and no value is in a file as it is
    second     a second start while the copy is open asks nothing and is left to Chromium's own singleton (0 when
               the open browser takes it; 21, profile in use, when a headless one does not answer), never a second
               browser on the same profile
    recovery   the recovery key, typed as a person might (small letters, no dashes), opens the copy
    remember   the page remembers this PC in the user's keyring (one item there): the next start asks nothing and the
               passwords read; the page forgets it: the start after asks again, and the keyring's item is gone
    change     the page changes the passphrase: the old one is refused, the new one opens the copy
    tampered   a changed byte in the key file opens nothing (the passphrase is refused, nothing starts); a damaged
               key file stops the browser at once and the launcher shows why
    forged     Local State edited to ask for the lock's removal without the page's proof: the next start (with the
               passphrase) drops the request, the lock stays and the values stay under the copy's key
    remove     the page removes the lock with the passphrase: the next start (with the passphrase once more) puts
               every value back under Chromium's fixed key ("v10", which every Linux build reads), removes the key
               file, keeps the copy's key only for reading (Local State's former key, which opens the values the lock
               had) and no checked copy is left; the start after asks nothing, and both passwords and the cookie read
    relock     one password put back under the former key first, as a removal leaves one it could not turn; locked
               again: the lock makes a new key, and the start after it with the passphrase encrypts the values again,
               that one too; both passwords and the cookie read, Local State keeps the former key no longer, and
               that key opens none of the new lock's values
    at-risk    before a start, Login Data is gone and only its checked copy is there, in a folder that takes no new
               file: the browser stops (82) with the copy as it was and the launcher shows why; once the folder takes
               files, the next start puts Login Data back and both passwords read
    taken      the key file taken away and Local State edited to say "not locked": the browser finds the lock's values
               and stops (82), the launcher asks at once with the browser's reason, and "start without them" sets
               the locked databases aside (kept, not deleted) and starts the copy
    missing    locked again, then without its key file: the launcher asks first; "start without them" starts the
               copy unlocked

    thoron-qa-linux linux-portable-lock-check --archive <thoron-*-linux-x64-*-portable.tar.xz>
        --deb <thoron-browser_*.deb> --root <test machines folder> --work <scratch> [--machine thoron-test-2604]
(The .deb only brings the libraries the browser needs, as a desktop has them, and is removed again.)
Exit status 0 only when every step passes.
"#;

/// `thoron-qa-linux linux-portable-lock-check`: SCRIPT.
pub const PORTABLE_LOCK_SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# As root inside a clean test machine: $1 work folder, $2 the portable .tar.xz, $3 the .deb (for its dependencies),
# $4 tools
set -u
W="$1"; ARCHIVE="$2"; DEB="$3"; TOOLS="$4"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"; chmod 777 "$out"
export DEBIAN_FRONTEND=noninteractive
cp "$DEB" /tmp/thoron.deb
apt-get update -qq > /dev/null 2>&1
apt-get install -y -qq /tmp/thoron.deb dbus-x11 gnome-keyring libsecret-tools libsqlite3-0 > "$out/apt-deps.txt" 2>&1
echo $? > "$out/deps_exit"
apt-get remove -y -qq thoron-browser >> "$out/apt-deps.txt" 2>&1
runuser -u tester -- mkdir -p /home/tester/Downloads/thoron
runuser -u tester -- tar -xf "$ARCHIVE" -C /home/tester/Downloads/thoron
# the user's own runtime folder (root's would be inherited, and GNOME's keyring cannot start in it)
install -d -m 700 -o tester -g tester /tmp/xdg-tester
runuser -u tester -- env HOME=/home/tester XDG_RUNTIME_DIR=/tmp/xdg-tester XDG_CURRENT_DESKTOP=GNOME     dbus-run-session -- bash -c "
    eval \$(printf 'made-up-keyring-password' | gnome-keyring-daemon --unlock --components=secrets)
    export GNOME_KEYRING_CONTROL SSH_AUTH_SOCK
    '$TOOLS/thoron-qa-linux' linux-portable-lock-check probe --tools '$TOOLS' \
      --package /home/tester/Downloads/thoron/ThoronPortable --out '$out/probe.json' > '$out/probe.txt' 2>&1
  "
echo done > "$out/reached"
"#;

/// `thoron-qa-linux linux-portable-lock-check`: FAKE_ZENITY.
pub const PORTABLE_LOCK_FAKE_ZENITY: &str = r#"#!/bin/sh
printf 'ZENITY' >> "$ZENITY_LOG"; for a in "$@"; do printf ' [%s]' "$a" >> "$ZENITY_LOG"; done; echo >> "$ZENITY_LOG"
case "$*" in *--entry*) ;; *) exit "${ANSWER:-0}" ;; esac
line=$(head -n 1 "$TYPED")
[ -n "$line" ] || exit 1
sed -i 1d "$TYPED"
printf '%s\n' "$line"
"#;

/// The help of `thoron-qa-linux linux-portable-lock-edges-check`.
pub const PORTABLE_LOCK_EDGES_DOC: &str = r#"A locked Linux portable copy when something goes wrong: a start cut short, a drive that refuses a write, links, and
values its key does not open (ROADMAP P4.9 on Linux). Run on Windows.

The machine, the package, the keyring and the stand-in for zenity are those of linux-portable-lock-check, which is
about the lock's usual life; this one starts from a copy locked the same way. Steps:

    seed       a password, a second one under Chromium's fixed key and a cookie are saved, and the copy is locked
    memory     while the locked copy runs, the memory of the launcher's shell is read (/proc/<pid>/mem) and holds
               the passphrase nowhere, nor its end; as a control the same search finds the package's path there
    held       a removal of the lock is asked for, and Local State cannot be written (root makes it immutable for that
               start): the start says so on stderr, the key file stays, and the values are under the copy's key
    beside     the same request again, with something beside the key file that cannot be deleted (a folder with
               something in it, named as a key file that was set aside): the start says so on stderr, the key file
               stays, both passwords read, and the values are under the copy's key
    before     the same request again: the browser is killed (SIGKILL) as it asks the system to delete the key file.
               Local State on the drive has the key by then, and the key file is there; the next start asks for the
               passphrase and removes the lock (Local State then holds the key for reading and no longer says
               locked), the one after it asks nothing, and both passwords read
    after      locked and removed again, the browser killed right after the key file was deleted: the next start
               asks nothing and both passwords read
    late       locked and removed again; while the browser that removed the lock runs, Local State is replaced by
               the one from before that start, as a browser that was still closing would write it: after a usual
               close Local State holds the key for reading again and does not say locked, and the next start asks
               nothing
    stray      locked again (so the lock has a pre-lock file) and started; one byte of one saved password is changed
               and the pre-lock file deleted: the next start asks only for the passphrase, says on stderr that
               values were taken out, the other password and the cookie read, a whole copy of Login Data is kept
               and chrome://thoron-portable names it; the start after it takes nothing out
    named      a Login Data that is a link, then a Login Data For Account that is no database: stderr names each
    nothing    the lock removed, set again, and the databases of the lock before it put in place with the pre-lock
               file deleted: the passphrase opens none of them. With Quit every file is as it was; the browser started
               without the launcher's question ends with 84 and the reason on stderr; "start without them"
               asks for the passphrase once more, keeps a whole copy of each database and starts
    linked     the profile folder replaced by a link to a folder elsewhere and the key file deleted: "start without
               them" ends with 82 and a window that says why, and the databases are byte for byte as they were

`before` and `after` are real kills: strace holds the browser at the system call that deletes the key file, before
it is made or after it (delay_enter, delay_exit), and the check kills it there. strace is installed in the test
machine.

    thoron-qa-linux linux-portable-lock-edges-check --archive <thoron-*-linux-x64-*-portable.tar.xz>
        --deb <thoron-browser_*.deb> --root <test machines folder> --work <scratch> [--machine thoron-test-2604]
(The .deb only brings the libraries the browser needs, as a desktop has them, and is removed again.)
Exit status 0 only when every step passes.
"#;

/// `thoron-qa-linux linux-portable-lock-edges-check`: root's part of its `held` step, before the probe: while the file
/// `hold` is there, Local State is immutable, and `held` says so.
pub const PORTABLE_LOCK_EDGES_HOLDER: &str = r#"state="/home/tester/Downloads/thoron/ThoronPortable/User Data/Local State"
rm -f "$out/hold" "$out/held"
( while sleep 0.2; do
    if [ -e "$out/hold" ] && [ ! -e "$out/held" ]; then chattr +i "$state" && : > "$out/held"
    elif [ ! -e "$out/hold" ] && [ -e "$out/held" ]; then chattr -i "$state" && rm -f "$out/held"
    fi
  done ) 2> "$out/holder.txt" &
holder=$!
"#;

/// The help of `thoron-qa-linux linux-portable-update`.
pub const PORTABLE_UPDATE_DOC: &str = r"The update of a Linux portable copy (ROADMAP P3.12, P3.6), run inside a Linux machine by
thoron-qa-linux linux-portable-check. Offline: the browser runs headless and nothing is downloaded.

As the Windows check does (thoron-qa-portable portable-launcher-check), the build in the package is put in twice: the
package's own version and, beside it, the same files as a newer version, so which one a start runs is told by the
folder `chrome://version` names. In the package's folder:

    start     `./thoron` starts the version `current` names, with the profile in the package; the home page is
              set (a setting of the profile)
    update    the updater of that version, `thoron_update --apply`, puts the newer version in place; the next
              start runs it and keeps the home page
    status    `thoron_update --status` names the newer version as current and the older as previous
    rollback  `thoron_update --rollback --confirm`; the next start runs the older version again, the home page kept

    thoron-qa-linux linux-portable-update --package <ThoronPortable folder> --out <results.json>
";

/// The help of `thoron-qa-linux linux-settings-import-check`.
pub const SETTINGS_IMPORT_DOC: &str = r#"Settings' import from another browser of the Chromium family, on Linux (ROADMAP P3.14). Run on Windows.

On a clean Ubuntu test machine of thoron-qa wsl-test-vm, Thoron and upstream's thorium-browser are installed
with GNOME's keyring; in a D-Bus session of the user `tester` (the keyring unlocked with a made-up password),
headless, through DevTools on 127.0.0.1:

    source      Thorium saves a made-up password on its password page (encrypted with the keyring's key,
                "v11") and gets a persistent cookie for example.org (secure, HTTP only); then, closed, its
                profile gets a bookmark, a history entry and a second password encrypted with Chromium's fixed
                key ("v10", what a browser without a keyring writes), all made up
    listed      Thoron's Settings import (chrome://settings/importData, its own messages) lists "Thorium" and
                not Thoron itself
    import      the import of bookmarks, history, passwords and cookies from Thorium ends with success
    passwords   after a restart Thoron shows both passwords, readable, on its own password page
    cookie      the cookie is in Thoron's cookie jar with its value, right after the import and after a restart
    the data    Thoron's profile holds the bookmark (on its empty bookmarks bar, as Chromium puts it) and the
                history entry
    the report  the profile holds `Thoron import report.json`: from Thorium, the bookmark, the history entry,
                both passwords and the cookie counted, and no address or other value
    untouched   Thorium's files are as they were before the import

--desktop kde does the same with KDE's KWallet in place of GNOME's keyring, set up as thoron-qa-linux linux-keyring-check
--desktop kde sets it up (the wallet opened as at sign-in, the browsers choosing KWallet by themselves): Thoron's
import then reads Thorium's key from the open wallet.

    thoron-qa-linux linux-settings-import-check --deb <thoron-browser_*.deb> --upstream <thorium-browser_*.deb>
        --root <test machines folder> --work <scratch> [--machine thoron-test-2604] [--desktop kde]
Exit status 0 only when every step passes on every machine.
"#;

/// `thoron-qa-linux linux-settings-import-check`: SCRIPT.
pub const SETTINGS_IMPORT_SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# As root inside a clean test machine: $1 work folder, $2 Thoron's .deb, $3 upstream's .deb, $4 tools
set -u
W="$1"; DEB="$2"; UP="$3"; TOOLS="$4"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"; chmod 777 "$out"
export DEBIAN_FRONTEND=noninteractive
cp "$DEB" /tmp/thoron.deb; cp "$UP" /tmp/upstream.deb
apt-get update -qq > "$out/apt-update.txt" 2>&1
apt-get install -y -qq /tmp/thoron.deb /tmp/upstream.deb dbus-x11 gnome-keyring libsecret-tools sqlite3 openssl \
  > "$out/apt-install.txt" 2>&1
echo $? > "$out/install_exit"
runuser -u tester -- env HOME=/home/tester XDG_CURRENT_DESKTOP=GNOME dbus-run-session -- bash -c "
    eval \$(printf 'made-up-keyring-password' | gnome-keyring-daemon --unlock --components=secrets)
    export GNOME_KEYRING_CONTROL SSH_AUTH_SOCK
    '$TOOLS/thoron-qa-linux' linux-settings-import-check probe --tools '$TOOLS' --out '$out/probe.json' \
      > '$out/probe.txt' 2>&1
  "
echo done > "$out/reached"
"#;

/// `thoron-qa-linux linux-settings-import-check`: IMPORT_JS.
pub const SETTINGS_IMPORT_IMPORT_JS: &str = r"
(async () => {
  const cr = await import('chrome://resources/js/cr.js');
  const browsers = await cr.sendWithPromise('initializeImportDialog');
  const names = browsers.map(b => b.name);
  const thorium = browsers.find(b => b.name === 'Thorium');
  if (!thorium) return JSON.stringify({names, status: 'no Thorium'});
  const status = new Promise(resolve => cr.addWebUiListener('import-data-status-changed', s => {
    if (s !== 'inProgress') resolve(s);
  }));
  chrome.send('importData', [thorium.index, {
    import_dialog_bookmarks: true, import_dialog_history: true, import_dialog_saved_passwords: true,
    import_dialog_search_engine: false, import_dialog_autofill_form_data: false, import_dialog_cookies: true,
    import_dialog_startup: false, import_dialog_extensions: false, import_dialog_open_tabs: false}]);
  const timeout = new Promise(resolve => setTimeout(() => resolve('timed out'), 240000));
  return JSON.stringify({names, status: await Promise.race([status, timeout])});
})()
";

/// The help of `thoron-qa-linux linux-sse4-smoke-check`.
pub const SSE4_DOC: &str = r#"The Linux SSE4 package on an emulated processor without AVX (ROADMAP P2.7). Run on Windows.

On a clean Ubuntu test machine of thoron-qa wsl-test-vm, the SSE4 `.deb` is installed with apt and the browser runs
headless under QEMU's user-mode emulation of an Intel Westmere (2010: SSE4.2, no AVX), every process of it: the
browser process directly, and its renderer, utility and GPU processes through Chromium's own launch prefixes
(`--renderer-cmd-prefix`, `--utility-cmd-prefix`, `--gpu-launcher`). An AVX instruction outside the code that picks
one at run time stops a process with an illegal instruction. As a control, the AVX2 package the same way must
fail: that shows the emulation really refuses AVX.

    install     both packages install with apt (each in turn, they share their name)
    version     `thoron --version` of the SSE4 package runs on the emulated Westmere
    page        twice, the SSE4 browser opens a local page and prints it after its script ran ("sse4 smoke 42")
    control     the AVX2 browser on the same emulated processor does not print the page

The sandbox needs kernel help that user-mode emulation does not give, so these starts on a throwaway profile and a
local page have none (`--no-sandbox`).

    thoron-qa-linux linux-sse4-smoke-check --deb <thoron-browser_*_SSE4.deb> --control <thoron-browser_*_AVX2.deb>
        --root <test machines folder> --work <scratch> [--machine thoron-test-2604]
Exit status 0 only when every step passes.
"#;

/// `thoron-qa-linux linux-sse4-smoke-check`: PAGE.
pub const SSE4_PAGE: &str = r"data:text/html,<title>t</title><p id=x>sse4 smoke</p><script>document.getElementById('x').textContent += ' ' + (6*7)</script>";

/// `thoron-qa-linux linux-sse4-smoke-check`: SCRIPT.
pub const SSE4_SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# As root inside a clean test machine: $1 the SSE4 .deb, $2 the AVX2 .deb, $3 the results folder
set -uo pipefail
SSE4="$1"; AVX2="$2"; OUT="$3"
mkdir -p "$OUT"; chmod 777 "$OUT"
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq > "$OUT/apt-update.txt" 2>&1
apt-get install -y -qq qemu-user > "$OUT/apt-qemu.txt" 2>&1; echo $? > "$OUT/qemu_exit"
prog=/opt/kuchisofts/thoron/thoron
q="qemu-x86_64 -cpu $CPU"
start_page() {  # $1 name for the files
  work=$(mktemp -d)
  timeout 1800 $q "$prog" --headless=new --no-zygote --no-sandbox --disable-gpu --no-first-run \
    --renderer-cmd-prefix="$q" --utility-cmd-prefix="$q" --gpu-launcher="$q" \
    --user-data-dir="$work/profile" --virtual-time-budget=5000 --dump-dom "$PAGE_URL" \
    > "$OUT/dom-$1.txt" 2> "$OUT/stderr-$1.txt"
  echo $? > "$OUT/$1-exit"
  rm -rf "$work"
}
cp "$SSE4" /tmp/sse4.deb; cp "$AVX2" /tmp/avx2.deb
apt-get install -y -qq /tmp/sse4.deb > "$OUT/apt-sse4.txt" 2>&1; echo $? > "$OUT/sse4_exit"
timeout 900 $q "$prog" --version > "$OUT/version.txt" 2>&1; echo $? > "$OUT/version_exit"
start_page first
start_page second
apt-get install -y -qq --allow-downgrades /tmp/avx2.deb > "$OUT/apt-avx2.txt" 2>&1; echo $? > "$OUT/avx2_exit"
start_page control
"#;

/// The help of `thoron-qa-linux widevine-check`.
pub const WIDEVINE_DOC: &str = r"Widevine is not shipped and still works when a site needs it (ROADMAP P2.6). ONLINE, unlike the other
checks: run it on purpose.

Thoron does not ship Google's Widevine module (it may not be redistributed; `thoron-release package-audit`
checks the package). The browser downloads it from Google's component updater when it is needed, as Chromium
does. This check uses a throwaway profile and asks for it the way chrome://components does. It contacts
Google's update server and, for the last step, the Shaka Player project's Widevine test stream and test licence
server, played by a local page with the Shaka Player library (pinned, checked by its hash). Steps:

    absent    on a fresh profile the browser has no Widevine module (version 0.0.0.0)
    fetched   asked for, the component updater downloads and installs it
    keys      a page gets Widevine through Encrypted Media Extensions: key system access, media keys, and
              a licence request from the module for a test key id (after a restart of the browser if the
              running one cannot load the new module)
    plays     the Widevine test stream plays (its time moves on)

    thoron-qa-linux widevine-check --browser <out>\thoron.exe --work <scratch dir> [--no-playback]
Exit status 0 only when every step passes.
";

/// `thoron-qa-linux widevine-check`: PLAYER_PAGE.
pub const WIDEVINE_PLAYER_PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>widevine playback</title>
<video id="v" muted autoplay width="640"></video>
<script src="https://cdnjs.cloudflare.com/ajax/libs/shaka-player/4.11.0/shaka-player.compiled.js" integrity="sha384-XNcTTgbNeIx0wra+jzL4dD/FGK837OUayKB78VdFn9O+dFXDUdGLjcCQWpYahICo" crossorigin="anonymous"></script>
<script>
window.playError = '';
(async () => {
  try {
    shaka.polyfill.installAll();
    const player = new shaka.Player();
    await player.attach(document.getElementById('v'));
    player.addEventListener('error', (e) => { window.playError = 'shaka ' + e.detail.code; });
    player.configure({drm: {servers: {'com.widevine.alpha': 'https://cwip-shaka-proxy.appspot.com/no_auth'}}});
    await player.load('https://storage.googleapis.com/shaka-demo-assets/angel-one-widevine/dash.mpd');
    await document.getElementById('v').play();
  } catch (e) {
    window.playError = String(e && e.code ? 'shaka ' + e.code : e);
  }
})();
</script>"#;

/// `thoron-qa-linux widevine-check`: VERSION.
pub const WIDEVINE_VERSION: &str = r"import('chrome://resources/js/cr.js').then((cr) => cr.sendWithPromise('requestComponentsData')).then((d) => JSON.stringify((d.components || []).filter((c) => c.id === 'oimompecagnajdejgnnjijobebaeigek').map((c) => ({version: c.version, status: c.status}))[0] || null))";

/// `thoron-qa-linux widevine-check`: ASK.
pub const WIDEVINE_ASK: &str =
    r"chrome.send('checkUpdate', ['oimompecagnajdejgnnjijobebaeigek']); JSON.stringify('asked')";

/// `thoron-qa-linux widevine-check`: KEYS.
pub const WIDEVINE_KEYS: &str = r#"(async () => {
  const kid = new Uint8Array(16).fill(7);
  const data = new Uint8Array([0x08, 0x01, 0x12, 0x10, ...kid]);
  const system = [0xed, 0xef, 0x8b, 0xa9, 0x79, 0xd6, 0x4a, 0xce, 0xa3, 0xc8, 0x27, 0xdc, 0xd5, 0x1d, 0x21, 0xed];
  const size = 32 + data.length;
  const box = new Uint8Array([0, 0, 0, size, 0x70, 0x73, 0x73, 0x68, 0, 0, 0, 0, ...system,
                              0, 0, 0, data.length, ...data]);
  try {
    const access = await navigator.requestMediaKeySystemAccess('com.widevine.alpha', [{
      initDataTypes: ['cenc'],
      videoCapabilities: [{contentType: 'video/mp4; codecs="avc1.42E01E"', robustness: 'SW_SECURE_CRYPTO'}],
    }]);
    const keys = await access.createMediaKeys();
    const session = keys.createSession();
    const bytes = await new Promise((done, fail) => {
      session.addEventListener('message', (e) => done(e.message.byteLength));
      session.generateRequest('cenc', box.buffer).catch((e) => fail(e));
      setTimeout(() => fail(new Error('no message from the module in 20 s')), 20000);
    });
    return JSON.stringify({access: true, message: bytes});
  } catch (e) {
    return JSON.stringify({access: false, error: String(e && e.name ? e.name + ': ' + e.message : e)});
  }
})()"#;

/// `thoron-qa-linux widevine-check`: PLAYING.
pub const WIDEVINE_PLAYING: &str = r"(() => { const v = document.querySelector('video');
  return JSON.stringify(v ? {time: v.currentTime, error: v.error ? v.error.message : (window.playError || ''),
                             ready: v.readyState} : null); })()";

/// The help of `thoron-qa-linux netlog-hosts`.
pub const NETLOG_DOC: &str = r#"Which outside hosts a fresh profile contacts on its own, what asks for each and when (ROADMAP S.10, S.15).

Starts the browser headless on a throwaway profile with a local page (127.0.0.1) and Chromium's network
log turned on, waits, stops it, and reads the log. Nothing is typed or clicked, so every host listed is
contacted by the browser itself. This is an online measurement: the browser really reaches those hosts.
The log may be cut off when the browser is stopped; the parser does not need valid JSON. On Windows the
component updater hands its downloads to the system's background transfer service, which the browser's
log does not see; the tool has the browser make them itself, so that they are counted. It reports:

    hosts     every host other than the local machine that appears in the log, with how often
    requests  every request the browser made: the host, when (seconds after the browser was started),
              what asked (Chromium gives every caller of the network a "traffic annotation" and logs its
              number; the name is shown where it is known, and --annotations reads the whole table from
              a Chromium checkout), the path without its query, and the answer
    lookups   names the browser looked up without asking them anything
    ahead     connections the browser opened before any request for them (preconnects)
    arrived   the components the profile held at the end (what the downloads were)

    thoron-qa-linux netlog-hosts --browser <out>\Chrome-bin\thoron.exe --work C:\thoron-build\netlog --seconds 240
        --runs 3 --label "Thoron 158" --md <scratch>\hosts.md --json <scratch>\hosts.json
    thoron-qa-linux netlog-hosts ... --switch=--disable-features=OptimizationHints
        --absent optimizationguide-pa.googleapis.com
    thoron-qa-linux netlog-hosts ... --page chrome://newtab/
Exit status 1 when a host named with --absent is anywhere in a log (the test of ROADMAP S.15).

What it prints is made to be published: queries are dropped, extension and component ids are replaced by
<id> (an extension another program registered on the PC would name that program), and an address of the
local network is not shown. Read a report once before it is published all the same. A raw log
(--keep-log) holds the PC's addresses and paths: never commit one.
"#;
