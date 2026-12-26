# Versions

Thoron has two version numbers: its own, which people see, and a four-part build version based on
Chromium's, which websites, extensions and Windows use.

## The Thoron version

- It has the form `0.MINOR.PATCH`. It rises once for each release, and everything finished until a release
  ships under its version. The first releases skip numbers (0.1.5, then 0.1.9), because every finished change
  raised the version then. The release tools refuse a version that is not higher than the last release.
- Each release is tagged with it, as `v0.1.5`.
- The [changelog](https://github.com/KuchiSofts/thoron/blob/main/CHANGELOG.md) lists what changed in each
  Thoron version, one line per change.

You see it on the About page (`chrome://settings/help`), with the Chromium version it is built on below it.
`chrome://version`, `chrome://flags`, the installer, Windows' list of installed apps and the program files'
product version show it too.

## The build version

The build version has four numbers, like Chromium's: `160.0.8195.8001`. The first three are Chromium's. The
last one is Chromium's own last number times 100, plus the number of the rebuild:

| Chromium | Thoron build | What it is |
|---|---|---|
| 159.0.8154.13 | 159.0.8154.1300 | The first Thoron build on that Chromium version |
| 159.0.8154.34 | 159.0.8154.3400 | The first Thoron build on that Chromium version |
| 159.0.8154.34 | 159.0.8154.3401 | A rebuild of the same Chromium version |
| 160.0.8195.19 | 160.0.8195.1900 | The first Thoron build on that Chromium version (Thoron 0.1.9) |
| 160.0.8195.19 | 160.0.8195.1901 | A rebuild of the same Chromium version (Thoron 0.1.10) |
| 160.0.8195.45 | 160.0.8195.4500 | The first Thoron build on that Chromium version (Thoron 0.1.11) |
| 160.0.8195.80 | 160.0.8195.8000 | The first Thoron build on that Chromium version (Thoron 0.1.12) |
| 160.0.8195.80 | 160.0.8195.8001 | A rebuild of the same Chromium version (Thoron 0.1.13) |

It stays Chromium-based because websites, extensions, Chromium's component updates and the installer's
upgrade order rely on it. Websites and extensions see the Chromium version, as they expect.

You meet the build version:

- in the names of the packages, such as `thoron-160.0.8195.8001-win-x64-avx2-portable.zip`;
- as the name of the version folder in `Application`, next to `thoron.exe`;
- in the updater's messages, after the Thoron version, in brackets: "Thoron `<version>` is out"
  ([Updates](Updates#what-the-about-page-says)).

## Which version you have

Open the About page (menu, Help, About Thoron), or `chrome://version`. When you report a bug, give the version the About page shows.

## Which Chromium

The browser's source is pinned to one upstream commit and one Chromium version, named in
[source/UPSTREAM.json](https://github.com/KuchiSofts/thoron/blob/main/source/UPSTREAM.json). Today that is
Chromium 160.0.8195.80, which Thoron 0.1.13 and 0.1.12 are built on (0.1.11 was built on 160.0.8195.45, 0.1.9
and 0.1.10 on 160.0.8195.19, and the first release, 0.1.5, on Chromium 159.0.8154.34). A new Chromium version, or a
security update of it, comes as a new Thoron release ([Privacy and security](Privacy-and-security#upstream-changes)).

## Supported versions

After the first release, only the latest release is supported. Keep Thoron updating itself
([Updates](Updates)).
