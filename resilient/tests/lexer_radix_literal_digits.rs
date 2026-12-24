//! `0x`, `0o` and `0b` literals must have at least one digit, and every
//! digit must be valid for the radix. Both used to lex to a recovery
//! value and run: `0x` as 0, and `0b102` as `0b10` followed by a
//! separate literal `2`.

fn parse_error(source: &str) -> String {
    let result = resilient::run_program(source);
    assert!(!result.ok, "malformed literal unexpectedly ran: {source:?}");
    assert_eq!(result.stdout, "", "no statement may execute: {source:?}");
    result.errors.join("\n")
}

#[test]
fn radix_prefix_without_digits_is_rejected() {
    for prefix in ["0x", "0o", "0b"] {
        let errors = parse_error(&format!("let mask = {prefix};\nprintln(mask);\n"));
        assert!(
            errors.contains(&format!("1:12: integer literal `{prefix}` has no digits")),
            "{prefix}: {errors}"
        );
    }
}

#[test]
fn digit_outside_the_radix_is_rejected() {
    let binary = parse_error("let x = 0b102;\nprintln(x);\n");
    assert!(
        binary.contains("1:9: invalid digit `2` in base-2 integer literal `0b102`"),
        "{binary}"
    );
    let octal = parse_error("let x = 0o78;\nprintln(x);\n");
    assert!(
        octal.contains("1:9: invalid digit `8` in base-8 integer literal `0o78`"),
        "{octal}"
    );
}

#[test]
fn well_formed_radix_literals_keep_their_values() {
    let result = resilient::run_program(
        "println(0xFF);\nprintln(0b1010);\nprintln(0o17);\nprintln(0x_ff_ff);\nprintln(0x0);\nprintln(0b0);\n",
    );
    assert!(result.ok, "errors: {:?}", result.errors);
    assert_eq!(result.stdout, "255\n10\n15\n65535\n0\n0\n");
}
