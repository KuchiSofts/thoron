#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Guided import of Chrome's saved passwords into Thoron (ROADMAP P3.17).

Chrome locks its saved passwords to itself (app-bound encryption): another program cannot read them, and Thoron
does not try. Chrome itself can write them to a CSV file, and Thoron's password manager can read such a file. This
tool guides those two steps and makes sure the file, which holds every password in plain text, does not stay:

    1. it opens Chrome and names its password settings, where "Export passwords" writes the CSV (a browser opens
       no chrome:// page given on its command line, on Windows, Linux and macOS alike:
       chrome/browser/ui/startup/url_util.cc, so the person types the address);
    2. it checks the file: Chrome's columns, at least one entry, not in a folder that a cloud service copies
       (OneDrive, Google Drive, Dropbox, iCloud, Box, Proton Drive, Nextcloud), and private to this Windows
       user's own folders;
    3. it opens Thoron and names its password settings, where "Import passwords" reads it;
    4. when the person says the import is done (or gives up, or the guide stops on an error), it overwrites the
       file with random bytes, flushes it to the disk, and deletes it; it does the same with the other copies of
       Chrome's file beside it ("passwords.csv", "passwords (1).csv"). A file it cannot delete (one that is open
       in another program) is named, with the command that wipes it.

It reads the file's first line (the column names) and counts the lines; it never prints, logs or keeps a value.
Overwriting does not reach copies that a disk keeps by itself (flash wear levelling, a snapshot, a backup); the
guide says so, and that is why step 2 refuses a synced folder before anything is imported.

    py -3 -I tools/migrate/chrome_passwords.py --chrome <chrome.exe> --thoron <thoron.exe>
    py -3 -I tools/migrate/chrome_passwords.py --wipe <file.csv>       only step 4
"""
import argparse
import os
import re
import secrets
import subprocess
import sys
from pathlib import Path

CHROME_COLUMNS = ("name", "url", "username", "password")
SYNCED = ("onedrive", "google drive", "googledrive", "my drive", "dropbox", "icloud", "icloud drive", "iclouddrive",
          "box", "box sync", "mega", "pcloud", "proton drive", "nextcloud")
# typed into the address bar by the person: a browser drops it from its command line (see above)
EXPORT_PAGE = "chrome://password-manager/settings"


class PasswordFileError(Exception):
    pass


def synced_folder(path: Path) -> str | None:
    """The name of the cloud service whose folder holds `path`, or None."""
    for part in path.resolve().parts[:-1]:
        name = part.casefold().strip()
        for service in SYNCED:
            if name == service or name.startswith(service + " - ") or name.startswith(service + "-"):
                return part
    return None


def own_folders() -> Path:
    """The person's own folders: the profile folder on Windows (C:\\Users\\<name>), the home folder on Linux.
    Other accounts of the PC cannot read what is inside them; a second drive's root or the Public folder they
    often can."""
    return Path.home()


def outside_own_folders(path: Path) -> bool:
    return own_folders().resolve() not in path.resolve().parents


def chrome_columns(first_line: str) -> bool:
    """True when `first_line`, the first line of a CSV file, names the columns of Chrome's password file."""
    columns = tuple(c.strip() for c in first_line.strip().lower().split(","))
    return columns[:len(CHROME_COLUMNS)] == CHROME_COLUMNS


def is_chrome_file(path: Path) -> bool:
    """True when the file at `path` starts with the columns of Chrome's password file. Only that line is read."""
    try:
        with path.open("r", encoding="utf-8-sig", newline="") as f:
            return chrome_columns(f.readline(4096))
    except (OSError, UnicodeDecodeError):
        return False


def check_file(path: Path) -> int:
    """How many entries Chrome's CSV at `path` holds. PasswordFileError when it is not one, or is somewhere it
    should not be. Only the first line and the number of lines are read."""
    if not path.is_file():
        raise PasswordFileError("there is no such file")
    where = synced_folder(path)
    if where:
        raise PasswordFileError(f"the file is in {where}, a folder a cloud service copies: move it to a folder "
                                "of this PC that is not synced (such as Downloads) first, and delete it there")
    if outside_own_folders(path):
        raise PasswordFileError("the file is not in your own folders, so other accounts of this PC may be able to "
                                f"read it: move it into a folder under {own_folders()} that no cloud service "
                                "copies, such as Documents, first")
    with path.open("r", encoding="utf-8-sig", newline="") as f:
        header = f.readline()
        entries = sum(1 for line in f if line.strip())
    if not chrome_columns(header):
        raise PasswordFileError("this is not Chrome's password file (its first line names other columns)")
    if entries == 0:
        raise PasswordFileError("the file holds no password")
    return entries


def wipe(path: Path, passes: int = 1) -> bool:
    """Overwrites the file at `path` with random bytes, flushes it to the disk, and deletes it. True when it is
    gone. A file that is not there is gone already."""
    if not path.exists():
        return True
    size = path.stat().st_size
    with path.open("r+b", buffering=0) as f:
        for _ in range(passes):
            f.seek(0)
            left = size
            while left > 0:
                block = secrets.token_bytes(min(left, 1 << 20))
                f.write(block)
                left -= len(block)
            f.flush()
            os.fsync(f.fileno())
        f.truncate(0)
        f.flush()
        os.fsync(f.fileno())
    path.unlink()
    return not path.exists()


def leftovers(path: Path) -> list[Path]:
    """The other copies of Chrome's file beside `path`: given "passwords.csv" or "passwords (1).csv", every one
    of "passwords.csv", "passwords (1).csv", "passwords (2).csv" and so on that starts with Chrome's columns. A
    link, a folder or a file of other columns is left alone."""
    base_stem = re.sub(r" \(\d+\)$", "", path.stem)
    pattern = re.compile(re.escape(base_stem) + r"( \(\d+\))?\.csv", re.I)
    found = []
    with os.scandir(path.parent) as entries:
        for entry in entries:
            if not pattern.fullmatch(entry.name) or entry.is_symlink() or not entry.is_file(follow_symlinks=False):
                continue
            candidate = path.parent / entry.name
            if candidate != path and is_chrome_file(candidate):
                found.append(candidate)
    return sorted(found)


def wipe_found(path: Path) -> tuple[int, list[Path]]:
    """Wipes `path` and its leftovers(). How many files are gone, and the ones that could not be wiped (open in
    another program, for example). One file that fails does not stop the others."""
    try:
        files = [path] + leftovers(path)
    except OSError:
        files = [path]
    gone, left = 0, []
    for file in files:
        try:
            ok = wipe(file)
        except OSError:
            ok = False
        if ok:
            gone += 1
        else:
            left.append(file)
    return gone, left


def wipe_command(path: Path) -> str:
    """The command that wipes `path` with this tool, from any folder."""
    python = "py -3" if os.name == "nt" else "python3"
    return f"{python} -I \"{Path(__file__).resolve()}\" --wipe \"{path}\""


def _open_browser(program: Path) -> None:
    subprocess.Popen([str(program)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def guide(chrome: Path, thoron: Path, ask=input, say=print) -> int:
    for name, flag, program in (("Chrome", "--chrome", chrome), ("Thoron", "--thoron", thoron)):
        if not program.is_file():
            say(f"{name}'s program is not at {program}: give its right path with {flag}. Nothing was imported.")
            return 1
    say(f"1. Chrome opens. Type {EXPORT_PAGE} into its address bar and press Enter, choose \"Export passwords\" "
        "and save the file in Downloads.")
    _open_browser(chrome)
    answer = ask("   The file it saved (drag it here, or type its path; empty to stop): ").strip().strip('"')
    if not answer:
        say("Nothing was imported.")
        return 1
    path = Path(answer)
    try:
        entries = check_file(path)
    except PasswordFileError as exc:
        say(f"   {exc}.")
        return 1
    # from here on the file is wiped however the guide ends: an error, Ctrl+C, or the end of its input
    try:
        say(f"2. The file holds {entries} saved password(s).")
        say(f"3. Thoron opens. Type {EXPORT_PAGE} into its address bar and press Enter, choose \"Import passwords\" "
            "and pick that file.")
        _open_browser(thoron)
        ask("   Press Enter when Thoron has imported them (or when you want to stop): ")
    finally:
        gone, left = wipe_found(path)
        say(f"4. The file was overwritten and deleted ({gone} file(s)). A copy a backup or a synced folder made "
            "on its own is not reached by this; check those if the file was ever there.")
        for file in left:
            say(f"   This file is still there: {file}. Close the program that has it open (such as Excel), then "
                f"run: {wipe_command(file)}")
    return 1 if left else 0


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--chrome", type=Path, help="Chrome's program, chrome.exe")
    p.add_argument("--thoron", type=Path, help="Thoron's program, thoron.exe")
    p.add_argument("--wipe", type=Path, help="only overwrite and delete this password file")
    a = p.parse_args(argv)
    if a.wipe:
        try:
            ok = wipe(a.wipe)
        except OSError:
            ok = False
        print("the file was overwritten and deleted" if ok else
              "the file could not be deleted: close the program that has it open (such as Excel) and try again")
        return 0 if ok else 1
    if not a.chrome or not a.thoron:
        p.error("--chrome and --thoron, or --wipe")
    try:
        return guide(a.chrome, a.thoron)
    except (KeyboardInterrupt, EOFError):
        print("\nStopped.")
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
