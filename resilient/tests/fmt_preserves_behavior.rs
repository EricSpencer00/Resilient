//! `rz fmt` must not change what a program does.
//!
//! The formatter prints from the AST, so anything the printer forgets is
//! silently deleted from the user's source. This used to happen to generic
//! parameters, `pub`, default arguments, purity annotations, `fails` /
//! `recovers_to` clauses, enum payloads, trait method bodies and item
//! attributes. Idempotence alone cannot catch that class of bug (dropping
//! the same thing twice is a fixed point), so this test formats every
//! golden example, runs the formatted copy, and requires the same stdout
//! and exit status as the original.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Examples whose output legitimately depends on source layout.
const LAYOUT_DEPENDENT: &[(&str, &str)] = &[(
    "error_stack_traces.rz",
    "prints line numbers; the formatter drops comments, which moves lines",
)];

/// Constructs resolved relative to the source file's own directory. The
/// formatted copy lives in a scratch directory, so these are skipped
/// rather than polluting `examples/` with temporary files.
const FILE_RELATIVE: &[&str] = &["use \"", "include_str(", "include_bytes("];

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_rz")
}

fn examples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples")
}

struct Outcome {
    success: bool,
    stdout: String,
}

fn run(path: &Path) -> Outcome {
    let output = Command::new(bin())
        .args(["--seed", "1"])
        .arg(path)
        .current_dir(examples_dir())
        .stdin(Stdio::null())
        .output()
        .expect("spawn rz");
    // Diagnostics name the file they came from; compare modulo that name.
    let stdout = String::from_utf8_lossy(&output.stdout)
        .replace(&path.display().to_string(), "<file>")
        .replace(
            path.file_name().and_then(|name| name.to_str()).unwrap(),
            "<file>",
        );
    Outcome {
        success: output.status.success(),
        stdout,
    }
}

/// `Ok(true)` when the example was compared, `Ok(false)` when skipped.
fn check_example(example: &Path, scratch: &Path) -> Result<bool, String> {
    let name = example.file_name().and_then(|n| n.to_str()).unwrap();
    if LAYOUT_DEPENDENT.iter().any(|(skip, _)| *skip == name) {
        return Ok(false);
    }
    let source = fs::read_to_string(example).map_err(|e| format!("{name}: {e}"))?;
    if FILE_RELATIVE.iter().any(|marker| source.contains(marker)) {
        return Ok(false);
    }
    let formatted = Command::new(bin())
        .arg("fmt")
        .arg(example)
        .stdin(Stdio::null())
        .output()
        .expect("spawn rz fmt");
    if !formatted.status.success() {
        // Negative examples that do not parse cannot be formatted.
        return Ok(false);
    }
    let copy = scratch.join(name);
    fs::write(&copy, &formatted.stdout).map_err(|e| format!("{name}: {e}"))?;

    let before = run(example);
    let after = run(&copy);
    if before.success != after.success || before.stdout != after.stdout {
        return Err(format!(
            "{name}: formatting changed program behaviour\n\
             --- original (success={}) ---\n{}\n\
             --- formatted (success={}) ---\n{}",
            before.success, before.stdout, after.success, after.stdout
        ));
    }
    Ok(true)
}

#[test]
fn formatting_golden_examples_preserves_stdout_and_exit_status() {
    let mut examples: Vec<PathBuf> = fs::read_dir(examples_dir())
        .expect("reading examples dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("rz"))
        .filter(|path| path.with_extension("expected.txt").exists())
        .collect();
    examples.sort();

    let scratch = std::env::temp_dir().join(format!("res_fmt_behaviour_{}", std::process::id()));
    fs::create_dir_all(&scratch).expect("create scratch dir");

    let workers = std::thread::available_parallelism().map_or(2, |n| n.get());
    let chunk = examples.len().div_ceil(workers).max(1);
    let results: Vec<Result<bool, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = examples
            .chunks(chunk)
            .map(|batch| {
                let scratch = &scratch;
                scope.spawn(move || {
                    batch
                        .iter()
                        .map(|example| check_example(example, scratch))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("worker panicked"))
            .collect()
    });
    let _ = fs::remove_dir_all(&scratch);

    let failures: Vec<&String> = results.iter().filter_map(|r| r.as_ref().err()).collect();
    assert!(
        failures.is_empty(),
        "{} example(s) behave differently after `rz fmt`:\n{}",
        failures.len(),
        failures
            .iter()
            .map(|failure| failure.as_str())
            .collect::<Vec<_>>()
            .join("\n\n")
    );

    let compared = results.iter().filter(|r| matches!(r, Ok(true))).count();
    assert!(
        compared >= 400,
        "only {compared} examples were compared; the corpus filter is too aggressive"
    );
}
