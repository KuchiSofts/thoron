# Install Thoron on Windows

Thoron for Windows 11 x64 comes in two forms.

- The portable package is one folder that you unpack and start. Nothing is installed, and your profile
  stays inside the folder.
- The installer puts Thoron into your own Windows account.

[`ThoronSetup.exe`](https://github.com/KuchiSofts/thoron/releases/latest/download/ThoronSetup.exe) installs
the latest Windows 11 x64 build. The full installer and the portable packages are on the
[release page](https://github.com/KuchiSofts/thoron/releases/latest).

[Verify the download](../../README.md#verifying-downloads) before you run the installer or unpack a portable copy.

The Windows 11 ARM64 beta is not published yet. Linux development is paused. The
[archived Linux guide](INSTALL_LINUX.md) covers test packages only.

## 1. Which package fits your processor

Every Windows package is made for one kind of processor, and its file name says which:

| In the file name | For |
|---|---|
| `win-x64-avx2` | x64 processors with AVX2. The faster build: try this one first |
| `win-x64-sse4` | Older x64 processors without AVX2 (they need SSE4.2 at least) |

**Not sure which processor you have?** Take the portable AVX2 package and start it (section 2). Its
launcher checks the processor first. When the package does not fit, it shows a message and starts nothing:

| The launcher says | What to do |
|---|---|
| "This copy of Thoron is made for processors with AVX2, which this computer's processor does not have. The SSE4 version of Thoron runs here: download it from the same page and put your "User Data" folder into it to keep your profile." | Take the `win-x64-sse4` package |
| "This computer's processor is too old for Thoron: it needs SSE4.2 at least." | Thoron does not run on this PC |
| "This copy of Thoron is made for a kind of processor this launcher does not know. Unpack the whole package again, or download the package for this computer." | The file `variant` is damaged or was changed: unpack the package again |

An **installed** AVX2 build does not check: on a processor without AVX2 it stops at once, without a
message. Only the portable launcher tells you.

## 2. The portable package

The file is called `thoron-<version>-<variant>-portable.zip`, for example
`thoron-160.0.8195.8001-win-x64-avx2-portable.zip`.

1. Download the `.zip` for your processor from the
   [releases page](https://github.com/KuchiSofts/thoron/releases).
2. Check the download (section 5).
3. Right-click the `.zip`, choose **Extract All...** and pick a folder your account can write to: your
   Documents, the Desktop or a USB drive. Not `C:\Program Files`: the launcher must be able to make the
   profile folder there.
4. Open the unpacked `ThoronPortable` folder and start **`Thoron.exe`**.
5. Windows may show "Windows protected your PC", because Thoron's programs are not signed yet (ROADMAP
   S.8). If you checked the download in step 2, choose **More info**, then **Run anyway**.

### What the folder holds

```
ThoronPortable\
    Thoron.exe      the launcher: always start Thoron with this one
    README.txt      a short note
    variant         which processors this copy is made for
    Application\    the browser; the file "current" names the version that starts
    User Data\      your profile; made at the first start
```

Good to know:

- Always start `Thoron.exe`. The `thoron.exe` inside `Application`, started on its own, uses the PC's
  own profile and not the one in the folder.
- Nothing in the folder holds a full path, so the folder can be moved and renamed.
- No console window opens. The launcher starts the browser and ends.
- A portable copy writes nothing into the registry and makes no scheduled task (measured on a clean
  Windows). What it still leaves on the PC: sometimes a temporary folder, your downloads
  in the PC's Downloads folder, and what Windows itself records about programs that ran. The details are in
  [PORTABLE.md](../release/PORTABLE.md#4-what-stays-in-the-folder-and-what-a-portable-copy-leaves-on-the-pc).
- Saved passwords and sign-ins are locked to your Windows account: read
  [Portable passphrase](PORTABLE_PASSPHRASE.md) before you save any.
- A portable copy updates itself from its About page; to do it by hand,
  see [Updates](UPDATES.md#5-update-a-portable-copy-by-hand).
- At its first start a portable copy offers to import from another browser (the welcome page, section 3).
  It does not offer to become the default browser: Windows does not know a portable copy as a program.

### Moving it, and USB drives

1. Close Thoron: every window.
2. Move or copy the whole `ThoronPortable` folder. You may rename it.
3. Start `Thoron.exe` in the new place. Your profile comes along.

On a USB drive:

- Thoron starts from any folder on the drive or from the drive's root, on drives formatted exFAT, FAT32 or NTFS.
  This was tested on a real USB drive (NTFS), and on virtual disks formatted exFAT and FAT32, also with the drive
  write-protected and with the drive pulled out while Thoron ran (ROADMAP P2.8, P3.12).
- "Access is denied" when you start `Thoron.exe` from the drive: Microsoft Defender's rule against unsigned
  programs from USB drives is on. It is off by default, and Thoron's programs are not signed yet (ROADMAP S.8).
  Leave the rule on and keep the folder on the PC's own disk, or ask whoever manages the PC.
- Close Thoron before you remove the drive. Pulled out while Thoron runs, Thoron keeps running without
  its files: close it then. Its profile stays whole, but what changed in the last seconds can be lost.
- On a write-protected drive the launcher says "Thoron cannot use the "User Data" folder beside it: the
  drive is write-protected, or a file has that name. Nothing was started, so that nothing is written to this
  computer instead."
- On another PC or another Windows account your bookmarks, history, settings and extensions come along,
  but saved passwords and sign-ins cannot be read there and may be lost
  ([why](PORTABLE_PASSPHRASE.md)).
- A drive formatted with FAT or exFAT has no file permissions: whoever holds the drive can change the
  program on it.

## 3. The installer

**What exists today:** the full installer of a build. A release will hold it as
`thoron-<version>-<variant>-installer.exe`, one for each processor variant (section 1).

1. Download the installer for your processor from the
   [releases page](https://github.com/KuchiSofts/thoron/releases).
2. Check the download (section 5).
3. Run it from a folder your account can write to, such as Downloads (it unpacks its files beside itself;
   from a read-only folder it stops and shows the code 109). Windows may warn about an unknown publisher, as in
   section 2, step 5.
4. It asks whether to install Thoron: choose **Install**. When it is done it says so: choose **OK**.
5. It installs Thoron for your Windows account only, into `%LOCALAPPDATA%\Thoron`: the program in
   `Application`, your profile in `User Data`. It needs no administrator rights.
6. Thoron is then in Windows' list of installed apps with its version. The program is
   `%LOCALAPPDATA%\Thoron\Application\thoron.exe`.
7. It also registers a task in Task Scheduler that looks for a newer release once a day with your own
   rights ([Updates](UPDATES.md), section 4). Uninstalling Thoron removes it.
8. At its first start Thoron opens a welcome page with two offers. **Import...** opens Settings' import
   dialog for your other browser ([Import](IMPORT.md)). **Open Windows' setting** opens Windows' own page
   for the default browser, where you confirm it or not; Thoron changes nothing by itself. Close the tab to
   skip both; the page does not come again, and both stay in Settings.

**For every user of the PC.** Someone with administrator rights can run the installer with
`--system-level`: Thoron then goes into `C:\Program Files\Thoron`, and each user still has a profile of
their own. Such a copy does not update itself, because the browser never asks for administrator rights: the
About page says when a newer release is out, and someone with administrator rights installs it the same
way. Installing it while Thoron runs closes Thoron after asking it to save its tabs.

Thoron installs next to Thorium and leaves it as it was: it has its own folder, program file, registry
key and file associations, and either one can be removed without affecting the other. To bring your
Thorium profile over, see [Import](IMPORT.md).

**Comes later:**

| What | Stage |
|---|---|
| Signed programs, so Windows does not warn | S.8 |

## 4. Remove Thoron

**A portable copy:**

1. Close Thoron.
2. If you want to keep your profile, copy the `User Data` folder somewhere first.
3. Delete the `ThoronPortable` folder.

Nothing of it stays in the registry.

**An installed Thoron:**

1. Close Thoron.
2. To be safe, copy `%LOCALAPPDATA%\Thoron\User Data` somewhere first.
3. Open Windows **Settings**, then **Apps**, then **Installed apps**. Find Thoron, open its **...** menu and
   choose **Uninstall**.
4. Leave the box that also deletes your browsing data unticked: then your profile stays in
   `%LOCALAPPDATA%\Thoron\User Data`. Tick it only if you want your profile gone.


## 5. Check a download

Each release holds `SHA256SUMS`, the SHA-256 of every file in it, and `SHA256SUMS.minisig`, its signature
with Thoron's key. The two checks below show that your file is the one Thoron published. The first time
takes about five minutes; later ones take one.

1. From the same release, download `SHA256SUMS` and `SHA256SUMS.minisig` into the folder that holds your
   download (usually Downloads).
2. Once: download `minisign-0.12-win64.zip` from
   [minisign's releases](https://github.com/jedisct1/minisign/releases), open it, and copy
   `minisign.exe` from its `minisign-win64\x86_64` folder into the same folder (on an ARM64 PC, from
   `aarch64`).
3. Open that folder in File Explorer, right-click an empty spot and choose **Open in Terminal**. Run:

   ```powershell
   .\minisign.exe -Vm SHA256SUMS -P RWRDocGSocH5oNG44mARtklr1fwkUNQ5SaVcmWu0TCRkf196n/H6Wruf
   ```

   It must answer `Signature and comment signature verified`. If it says anything else, delete the files
   and do not run them.
4. Then compare your file with the list. Put its name in the first line and run the four lines:

   ```powershell
   $file = "thoron-<version>-win-x64-avx2-portable.zip"
   $line = Select-String -Path SHA256SUMS -Pattern ("  " + [regex]::Escape($file) + "$") | Select-Object -First 1
   $have = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLower()
   if ($line -and $line.Line.Split(" ")[0] -eq $have) { "OK: $file is the published file" } else { "NOT the published file: do not run it" }
   ```

   `OK` means the file is the one in the signed list.

Keeping the profile by default is Thoron's rule, and it is checked on a clean Windows for every build
(install, first start, update and uninstall: [the installer page](../release/INSTALLER.md)). Step 2 is a
precaution all the same. Removing Thoron does not touch Thorium.
