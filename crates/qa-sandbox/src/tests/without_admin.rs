// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `without-admin`: the command line it gives, and on Windows a real program run by it.

use crate::without_admin::command_line;

#[test]
fn the_program_is_quoted_and_its_arguments_are_not() {
    assert_eq!(command_line(r"C:\a b\setup.exe", &[]), r#""C:\a b\setup.exe""#);
    assert_eq!(
        command_line("setup.exe", &["--silent".into(), "--x=1".into()]),
        r#""setup.exe" --silent --x=1"#
    );
}

#[cfg(windows)]
#[test]
fn the_program_has_medium_integrity_and_its_exit_code_comes_back() {
    use crate::without_admin::run;
    let cmd = std::env::var("ComSpec").unwrap();
    let args = |line: &str| vec!["/d".to_string(), "/c".into(), line.into()];
    assert_eq!(run(&cmd, &args("exit 1234")).unwrap(), 1234);
    // S-1-16-8192 is the medium integrity label; the administrators' group may be there, but only to deny
    assert_eq!(
        run(
            &cmd,
            &args("%SystemRoot%\\System32\\whoami.exe /groups | findstr S-1-16-8192 >nul")
        )
        .unwrap(),
        0
    );
    assert_eq!(
        run(
            &cmd,
            &args(
                "%SystemRoot%\\System32\\whoami.exe /groups | findstr S-1-5-32-544 | findstr /c:\"Enabled group\" >nul"
            )
        )
        .unwrap(),
        1
    );
    assert!(run(r"C:\no such folder\none.exe", &[]).is_err());
}
