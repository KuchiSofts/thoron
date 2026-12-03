// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The command line of `thoron-key-ceremony`: what tools/release/key_ceremony.py printed, and its exit codes (0
//! done, 1 refused, 2 a mistake in the arguments).

use crate::{shown, Ceremony, ADBLOCK_KEY, APT_HOME, MINISIGN_KEY, MIN_PASSPHRASE, PUBLIC, UPDATE_KEY};
use std::io::{self, Write};

use thoron_common::pyargs::{Command, Namespace, Opt, Parser};

/// The help's text: tools/release/key_ceremony.py's docstring, its command lines naming this program.
pub const DOC: &str =
    "Thoron's release keys (ROADMAP P2.11, docs/release/KEYS.md): made once on a computer with no network, kept
in a backup encrypted with a passphrase, and unlocked only for the time a release is signed.

    make          --out <new folder>           the four keys and, in <folder>/public, their public halves.
                                               Refused while the computer has a network route, unless
                                               --allow-network: such keys are marked as test keys
    backup        --keys <folder> --out <new file>
                                               checks the keys against their public halves, then writes the
                                               whole folder encrypted (scrypt, AES-256-GCM) and reads it back
    restore-test  --backup <file> --public <folder>
                                               decrypts into a temporary folder, signs with every key, checks
                                               each signature against the public halves as published, and
                                               deletes the temporary folder
    unlock        --backup <file> --out <new folder>
                                               the keys a release signs with; the APT key's root stays in the
                                               backup (only its signing subkey is unlocked)
    lock          --keys <folder>              deletes a made or unlocked folder, every file overwritten first
    show          --public <folder>            where each public half goes

The keys:
    update-manifest.key    Ed25519, 32 bytes in base64: signs update.json (docs/update/MANIFEST.md). Its public
                           half is built into Thoron (GN thoron_update_public_key) and is thoron-release
                           release's --manifest-public-key
    adblock-resources.key  Ed25519, the same form: signs Thoron adblock's scriptlets and stand-ins
                           (GN thoron_adblock_resources_public_key, components/thoron_adblock/args.gni)
    minisign.key           minisign: signs SHA256SUMS (SHA256SUMS.minisig); public key minisign.pub, in the
                           README. Not encrypted by minisign itself: the backup is what protects it
    apt-gnupg/             a GnuPG home: an Ed25519 root that only certifies, and an Ed25519 subkey that signs
                           the APT repository's InRelease; public keyring thoron-archive-keyring.gpg; the root's
                           revocation certificate is in openpgp-revocs.d

Passphrases are typed, never given on a command line or read from a file, and no private key is printed. The
key folders are refused in a git repository or in a folder a cloud service synchronises; the encrypted backup
may be kept anywhere.

    thoron-key-ceremony make --out <stick>\\thoron-keys
    thoron-key-ceremony backup --keys <stick>\\thoron-keys
        --out <other stick>\\thoron-keys.thoronkeys
    thoron-key-ceremony restore-test --backup <other stick>\\thoron-keys.thoronkeys
        --public <stick>\\thoron-keys\\public
";

/// What the program takes from outside besides its arguments, so that tests and the Sandbox can give it.
pub struct Env<'a> {
    pub ceremony: Ceremony<'a>,
    /// Reads a passphrase after a prompt, without showing it (getpass).
    pub ask: &'a mut dyn FnMut(&str) -> io::Result<String>,
    pub network_route: &'a dyn Fn() -> bool,
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
}

fn ask(env: &mut Env, prompt: &str) -> crate::Result<String> {
    (env.ask)(prompt).map_err(|error| match error.kind() {
        // getpass's own `raise EOFError`, which the Python tool did not catch
        io::ErrorKind::UnexpectedEof => crate::CeremonyError::crash("EOFError"),
        _ => crate::CeremonyError(error.to_string()),
    })
}

fn ask_new_passphrase(env: &mut Env) -> crate::Result<String> {
    let _ = writeln!(
        env.out,
        "The backup's passphrase: at least 20 characters; six or more random words are good. Write it on paper \
         and keep the paper apart from the backup: without it the keys are lost for good."
    );
    let _ = env.out.flush();
    let first = ask(env, "passphrase: ")?;
    if first.chars().count() < MIN_PASSPHRASE {
        return Err(crate::CeremonyError(format!(
            "the passphrase is shorter than {MIN_PASSPHRASE} characters"
        )));
    }
    if ask(env, "the same passphrase again: ")? != first {
        return Err(crate::CeremonyError("the two passphrases differ".into()));
    }
    Ok(first)
}

/// The command line, as key_ceremony.py's argparse read it.
pub fn parser() -> Parser {
    let prog = "thoron-key-ceremony";
    let required = |name: &'static str| Opt::value(name).required();
    let command = |name: &'static str, opts: Vec<Opt>| Command::new(prog, name, "", opts);
    let commands = vec![
        command(
            "make",
            vec![
                required("--out"),
                Opt::flag("--allow-network").help("make test keys on a computer with a network"),
            ],
        ),
        command("backup", vec![required("--keys"), required("--out")]),
        command("restore-test", vec![required("--backup"), required("--public")]),
        command("unlock", vec![required("--backup"), required("--out")]),
        command("lock", vec![required("--keys")]),
        command("show", vec![required("--public")]),
    ];
    Parser::new(prog, DOC, Vec::new()).commands(Some("command"), true, commands)
}

/// Runs the program; the exit code.
pub fn main_with(argv: &[String], env: &mut Env) -> i32 {
    match run_cli(argv, env) {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(env.err, "{}", error.crash_line().unwrap_or_default());
            1
        }
    }
}

/// key_ceremony.py's `main`: the exit code, or the exception it did not catch (a crash, for its caller: the
/// program prints its traceback's last line, the Sandbox's ceremony keeps it as the step's error).
pub fn run_cli(argv: &[String], env: &mut Env) -> std::result::Result<i32, crate::CeremonyError> {
    let a = match parser().parse(argv) {
        Ok(a) => a,
        Err(stop) => return Ok(stop.write(env.out, env.err)),
    };
    let name = a.get("command").unwrap_or_default().to_string();
    match run(&name, &a, env) {
        Ok(()) => Ok(0),
        Err(error) if error.crash_line().is_some() => Err(error),
        Err(error) => {
            let _ = writeln!(env.err, "key ceremony: {error}");
            Ok(1)
        }
    }
}

fn run(name: &str, a: &Namespace, env: &mut Env) -> crate::Result<()> {
    let path = |option: &str| crate::py_path(a.get(option).unwrap_or(""));
    match name {
        "make" => {
            let online = (env.network_route)();
            if online && !a.flag("--allow-network") {
                return Err(crate::CeremonyError(
                    "this computer has a network route: the keys are made with no network (unplug the cable, turn \
                     Wi-Fi off, or use the offline Windows Sandbox of KEYS.md)"
                        .into(),
                ));
            }
            let out = path("--out");
            let info = env.ceremony.make(&out, !online, None)?;
            let _ = writeln!(
                env.out,
                "key ceremony: four keys made in {}; the public halves are in {}",
                shown(&out),
                shown(&out.join(PUBLIC))
            );
            let _ = writeln!(env.out, "{}", crate::where_they_go(&info).join("\n"));
            let _ = writeln!(env.out, "next: backup, then restore-test, then lock");
        }
        "backup" => {
            let passphrase = ask_new_passphrase(env)?;
            let out = path("--out");
            let found = env.ceremony.backup(&path("--keys"), &out, &passphrase)?;
            let _ = writeln!(env.out, "{}", found.join("\n"));
            let _ = writeln!(
                env.out,
                "key ceremony: {} written and read back; copy it to a second place, then run restore-test",
                shown(&out)
            );
        }
        "restore-test" => {
            let passphrase = ask(env, "passphrase: ")?;
            let found = env
                .ceremony
                .restore_test(&path("--backup"), &path("--public"), &passphrase)?;
            let _ = writeln!(env.out, "{}", found.join("\n"));
            let _ = writeln!(
                env.out,
                "key ceremony: the backup restores, and every key signs what the published keys verify"
            );
        }
        "unlock" => {
            let passphrase = ask(env, "passphrase: ")?;
            let out = path("--out");
            let info = env.ceremony.unlock(&path("--backup"), &out, &passphrase)?;
            let _ = writeln!(
                env.out,
                "key ceremony: the release keys are in {} (the APT root stayed in the backup):",
                shown(&out)
            );
            let _ = writeln!(
                env.out,
                "    thoron-release release prepare --minisign-key {} --manifest-key {} --adblock-key {}",
                shown(&out.join(MINISIGN_KEY)),
                shown(&out.join(UPDATE_KEY)),
                shown(&out.join(ADBLOCK_KEY))
            );
            let _ = writeln!(
                env.out,
                "    thoron-release apt-repo --gnupg-home {} --key {}",
                shown(&out.join(APT_HOME)),
                crate::field(&info, "apt_fingerprint")
            );
            let _ = writeln!(
                env.out,
                "when the release is signed: thoron-key-ceremony lock --keys {}",
                shown(&out)
            );
        }
        "lock" => {
            let keys = path("--keys");
            env.ceremony.lock(&keys)?;
            let _ = writeln!(env.out, "key ceremony: {} deleted", shown(&keys));
        }
        _ => {
            let info = crate::read_public(&path("--public"))?;
            let _ = writeln!(env.out, "{}", crate::where_they_go(&info).join("\n"));
        }
    }
    Ok(())
}
