//! A function declared inside another function must be able to call itself
//! under the strict type checker, and its recursive calls must still be
//! checked against its signature.

use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

fn run_strict(source: &str) -> Output {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path: PathBuf = std::env::temp_dir().join(format!(
        "res_nested_fn_self_recursion_{}_{}.rz",
        std::process::id(),
        id
    ));
    std::fs::write(&path, source).expect("write nested fn fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_rz"))
        .args(["--typecheck-strict", "--seed", "1"])
        .arg(&path)
        .output()
        .expect("spawn rz --typecheck-strict");
    let _ = std::fs::remove_file(path);
    output
}

const RECURSIVE: &str = "
fn outer(int n) -> int {
    fn inner(int x) -> int {
        if x <= 0 { return 0; }
        return inner(x - 1) + 1;
    }
    return inner(n);
}
println(outer(3));
";

#[test]
fn nested_function_may_call_itself() {
    let output = run_strict(RECURSIVE);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert!(!stderr.contains("Undefined variable"), "stderr: {stderr}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("3\n"));
}

#[test]
fn nested_recursive_call_is_checked_against_the_declared_signature() {
    let output = run_strict(&RECURSIVE.replace("inner(x - 1)", "inner(\"one\")"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "ill-typed recursion was accepted");
    assert!(
        stderr.contains("Type mismatch in argument 1: expected int, got string"),
        "stderr: {stderr}"
    );
}

#[test]
fn genuinely_undefined_callee_in_nested_function_is_still_rejected() {
    let output = run_strict(&RECURSIVE.replace("inner(x - 1)", "missing(x - 1)"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "undefined callee was accepted");
    assert!(
        stderr.contains("Undefined variable 'missing'"),
        "stderr: {stderr}"
    );
}

#[test]
fn nested_function_does_not_leak_into_the_enclosing_scope() {
    let output = run_strict(&RECURSIVE.replace("println(outer(3));", "println(inner(3));"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "nested fn escaped its scope");
    assert!(
        stderr.contains("Undefined variable 'inner'"),
        "stderr: {stderr}"
    );
}
