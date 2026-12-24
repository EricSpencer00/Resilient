//! A literal or comment that runs to end of input must be a parse error.
//! The scanner used to return a recovery token and stop, so everything
//! after the opening delimiter silently disappeared and the truncated
//! program ran "successfully".

fn parse_errors(source: &str) -> Vec<String> {
    let result = resilient::run_program(source);
    assert!(!result.ok, "malformed source unexpectedly ran: {source:?}");
    assert_eq!(result.stdout, "", "no statement may execute: {source:?}");
    result.errors
}

fn assert_error(source: &str, expected: &str) {
    let errors = parse_errors(source);
    assert!(
        errors.iter().any(|error| error.contains(expected)),
        "expected {expected:?} for {source:?}, got {errors:?}"
    );
}

#[test]
fn unterminated_string_is_rejected_at_its_opening_quote() {
    assert_error(
        "println(\"before\");\nlet s = \"abc\nprintln(s);\n",
        "2:9: unterminated string literal — missing closing `\"`",
    );
}

#[test]
fn unterminated_triple_quoted_and_raw_strings_are_rejected() {
    assert_error(
        "let s = \"\"\"abc\nprintln(s);\n",
        "1:9: unterminated string literal — missing closing `\"\"\"`",
    );
    assert_error(
        "let s = r\"abc\nprintln(s);\n",
        "1:9: unterminated string literal — missing closing `\"`",
    );
    assert_error(
        "let s = r\"\"\"abc\nprintln(s);\n",
        "1:9: unterminated string literal — missing closing `\"\"\"`",
    );
}

#[test]
fn unterminated_byte_string_is_rejected() {
    assert_error(
        "let b = b\"abc\nprintln(bytes_len(b));\n",
        "1:9: unterminated byte string literal — missing closing `\"`",
    );
}

#[test]
fn terminated_literals_with_escaped_quotes_still_run() {
    let result = resilient::run_program(
        "println(\"a \\\" b\");\nprintln(\"\"\"x\"\"\");\nprintln(r\"c\\d\");\nprintln(bytes_len(b\"ab\"));\n",
    );
    assert!(result.ok, "errors: {:?}", result.errors);
    assert_eq!(result.stdout, "a \" b\nx\nc\\d\n2\n");
}

#[test]
fn unterminated_block_comment_is_rejected_at_its_opening() {
    assert_error(
        "println(1);\n  /* never closed\nprintln(2);\n",
        "2:3: unterminated block comment — missing closing `*/`",
    );
}

#[test]
fn unbalanced_nested_block_comment_is_rejected() {
    assert_error(
        "/* outer /* inner */ still open\nprintln(1);\n",
        "1:1: unterminated block comment — missing closing `*/`",
    );
}

#[test]
fn closed_and_nested_block_comments_still_run() {
    let result = resilient::run_program(
        "/* a /* nested */ b */ println(1); /* trailing */\nprintln(2); // line\n",
    );
    assert!(result.ok, "errors: {:?}", result.errors);
    assert_eq!(result.stdout, "1\n2\n");
}

#[test]
fn unterminated_char_literal_is_rejected_on_its_own_line() {
    assert_error(
        "let c = 'a;\nprintln('z');\n",
        "1:9: unterminated character literal — missing closing `'`",
    );
    assert_error(
        "let c = '",
        "1:9: unterminated character literal — missing closing `'`",
    );
}

#[test]
fn empty_and_multi_character_literals_are_rejected() {
    for source in ["let c = 'ab';\n", "let c = '';\n"] {
        assert_error(
            source,
            "1:9: invalid character literal — expected exactly one character or escape sequence",
        );
    }
}

#[test]
fn well_formed_char_literals_still_run() {
    let result = resilient::run_program(
        "println('a');\nprintln('\\'');\nprintln('\\u{e9}');\nprintln('\\x41');\n",
    );
    assert!(result.ok, "errors: {:?}", result.errors);
    assert_eq!(result.stdout, "a\n'\n\u{e9}\nA\n");
}
