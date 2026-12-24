//! One syntax error inside nested calls must be reported once, not once
//! per enclosing call level.

fn parser_errors(source: &str) -> Vec<String> {
    let result = resilient::run_program(source);
    assert!(!result.ok, "malformed source unexpectedly ran: {source:?}");
    result.errors
}

fn occurrences(errors: &[String], needle: &str) -> usize {
    errors
        .iter()
        .map(|error| error.matches(needle).count())
        .sum()
}

#[test]
fn nested_call_reports_unclosed_argument_list_once() {
    let errors = parser_errors("println(len(0..5));\n");
    assert_eq!(
        occurrences(&errors, "1:13: Expected ')' after call arguments"),
        1,
        "{errors:?}"
    );
}

#[test]
fn deeper_nesting_still_reports_once() {
    let errors = parser_errors("println(abs(min(1 2, 3)));\n");
    assert_eq!(
        occurrences(&errors, "Expected ')' after call arguments"),
        1,
        "{errors:?}"
    );
}

#[test]
fn distinct_errors_at_different_positions_are_all_kept() {
    let errors = parser_errors("let a = [1, 2;\nlet b = [3, 4;\n");
    assert_eq!(
        occurrences(&errors, "Expected ']' to close array literal"),
        2,
        "{errors:?}"
    );
}
