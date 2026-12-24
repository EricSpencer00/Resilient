//! The short array aliases (`sort`, `join`, `has`, ...) are runtime
//! builtins; the strict type checker must know them too, with the same
//! signatures as their `array_*` long forms.

use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

fn run_strict(source: &str) -> Output {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path: PathBuf = std::env::temp_dir().join(format!(
        "res_array_alias_typecheck_{}_{}.rz",
        std::process::id(),
        id
    ));
    std::fs::write(&path, source).expect("write array alias fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_rz"))
        .args(["--typecheck-strict", "--seed", "1"])
        .arg(&path)
        .output()
        .expect("spawn rz --typecheck-strict");
    let _ = std::fs::remove_file(path);
    output
}

#[test]
fn every_short_alias_typechecks_as_a_global_function() {
    let output = run_strict(
        "let xs = [3, 1, 2, 2];
         println(sort(xs));
         println(sort_desc(xs));
         println(reverse(xs));
         println(dedup(sort(xs)));
         println(flatten([[1], [2, 3]]));
         println(join([\"a\", \"b\"], \"-\"));
         println(has(xs, 3));",
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert!(!stderr.contains("Undefined variable"), "stderr: {stderr}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "[1, 2, 2, 3]\n[3, 2, 2, 1]\n[2, 2, 1, 3]\n[1, 2, 3]\n[1, 2, 3]\na-b\ntrue\nProgram executed successfully\n"
    );
}

#[test]
fn alias_arguments_are_type_checked() {
    let output = run_strict("println(join([\"a\"], 5));");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "ill-typed join was accepted");
    assert!(
        stderr.contains("Type mismatch in argument 2: expected string, got int"),
        "stderr: {stderr}"
    );
}

#[test]
fn user_definitions_may_still_shadow_the_aliases() {
    let output = run_strict(
        "fn reverse(int x) -> int { return 0 - x; }
         fn has(int a) -> bool { return a > 0; }
         println(reverse(3));
         println(has(1));
         let sort = 5;
         println(sort);",
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("-3\ntrue\n5\n"));
}
