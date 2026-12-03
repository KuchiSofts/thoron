// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of what the UI Automation commands share: the control types' names and the words of a failed call.

use crate::uia::*;

#[test]
fn test_control_types_are_named_as_system_windows_automation_names_them() {
    assert_eq!(control_type_name(50000), "ControlType.Button");
    assert_eq!(control_type_name(50004), "ControlType.Edit");
    assert_eq!(control_type_name(50005), "ControlType.Hyperlink");
    assert_eq!(control_type_name(50020), "ControlType.Text");
    assert_eq!(control_type_name(50032), "ControlType.Window");
    assert_eq!(control_type_name(50038), "ControlType.Separator");
    // the ones it does not know (SemanticZoom, AppBar and later) and what is no control type
    assert_eq!(control_type_name(50039), "");
    assert_eq!(control_type_name(50040), "");
    assert_eq!(control_type_name(49999), "");
    assert_eq!(control_type_name(0), "");
}

#[test]
fn test_a_failed_call_is_said_as_powershell_says_it() {
    assert_eq!(
        Failure::new("SetValue", 1, "Operation is not valid.").to_string(),
        "Exception calling \"SetValue\" with \"1\" argument(s): \"Operation is not valid.\""
    );
    assert_eq!(
        Failure::new("SetFocus", 0, CANNOT_FOCUS).message,
        "Target element cannot receive focus."
    );
}

#[test]
fn test_parameters_bind_as_powershell_binds_them() {
    let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    let names = ["Process", "Password"];
    // a start that fits two names is refused
    assert_eq!(
        bind(&args(&["-P", "x"]), &names),
        Err(
            "Parameter cannot be processed because the parameter name 'P' is ambiguous. Possible matches include: \
             -Process -Password."
                .into()
        )
    );
    assert_eq!(
        bind(&args(&["-Pa", "x", "y"]), &names),
        Ok(vec![Some("y".into()), Some("x".into())])
    );
    // a lone dash is a value
    assert_eq!(bind(&args(&["-"]), &names), Ok(vec![Some("-".into()), None]));
    assert_eq!(int_param("Seconds", " 90 "), Ok(90));
    assert!(int_param("Seconds", "").is_err());
}
