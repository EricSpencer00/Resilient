//! Verbatim source text of item attributes, kept so `rz fmt` can re-emit
//! them.
//!
//! Attributes (`#[must_tail_call]`, `#[loop_bound(8)]`, `@refines(...)`)
//! are consumed by the parser into feature-specific side registries and
//! leave no trace in the AST. The formatter prints from the AST alone, so
//! without this table a format pass silently deleted every attribute —
//! turning a `#[must_tail_call]` function back into ordinary recursion,
//! for example. The registries store normalized arguments that cannot be
//! turned back into source, so the original spelling is captured here.
//!
//! Entries are keyed by item name plus the line of the item's own span,
//! which keeps same-named items (in different modules) apart.

use crate::Node;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static SOURCES: RefCell<HashMap<(String, usize), Vec<String>>> =
        RefCell::new(HashMap::new());
}

/// Forget every captured attribute. Called at the start of each parse.
pub(crate) fn reset() {
    SOURCES.with(|sources| sources.borrow_mut().clear());
}

/// The item an attribute attaches to, as `(name, line)`.
fn item_key(node: &Node) -> Option<(&str, usize)> {
    match node {
        Node::Function { name, span, .. }
        | Node::StructDecl { name, span, .. }
        | Node::EnumDecl { name, span, .. }
        | Node::TraitDecl { name, span, .. }
        | Node::TypeAlias { name, span, .. }
        | Node::NewtypeDecl { name, span, .. }
        | Node::LetStatement { name, span, .. }
        | Node::StaticLet { name, span, .. } => Some((name.as_str(), span.start.line)),
        _ => None,
    }
}

/// Attach `raw` to `node`. Attributes are recorded innermost-first (the
/// parser recurses through stacked attributes before it reaches the item),
/// so each new entry goes to the front to restore source order.
pub(crate) fn record(node: &Node, raw: String) {
    if let Some((name, line)) = item_key(node) {
        SOURCES.with(|sources| {
            sources
                .borrow_mut()
                .entry((name.to_string(), line))
                .or_default()
                .insert(0, raw);
        });
    }
}

/// Attributes written on `node`, in source order.
pub(crate) fn for_item(node: &Node) -> Vec<String> {
    let Some((name, line)) = item_key(node) else {
        return Vec::new();
    };
    SOURCES.with(|sources| {
        let sources = sources.borrow();
        if sources.is_empty() {
            return Vec::new();
        }
        sources
            .get(&(name.to_string(), line))
            .cloned()
            .unwrap_or_default()
    })
}

/// Slice the attribute starting at 1-based `line` / `column` out of
/// `input`. Handles `#[ ... ]` (balanced brackets) and `@name` with an
/// optional balanced `( ... )` argument list. Returns `None` when the
/// position does not hold a well-formed attribute, in which case the
/// formatter simply has nothing to re-emit.
pub(crate) fn capture(input: &[char], line: usize, column: usize) -> Option<String> {
    let line_start = line_start_offset(input, line)?;
    // Token columns are 1-based; tolerate an off-by-one in either direction
    // rather than depend on that convention.
    let start = [column.checked_sub(1), Some(column), column.checked_sub(2)]
        .into_iter()
        .flatten()
        .map(|delta| line_start + delta)
        .find(|&at| matches!(input.get(at), Some('#' | '@')))?;
    let end = match input[start] {
        '#' => {
            if input.get(start + 1) != Some(&'[') {
                return None;
            }
            balanced_end(input, start + 1, '[', ']')?
        }
        _ => {
            let mut at = start + 1;
            while input
                .get(at)
                .is_some_and(|c| c.is_alphanumeric() || *c == '_')
            {
                at += 1;
            }
            if at == start + 1 {
                return None;
            }
            if input.get(at) == Some(&'(') {
                balanced_end(input, at, '(', ')')?
            } else {
                at
            }
        }
    };
    Some(input[start..end].iter().collect())
}

fn line_start_offset(input: &[char], line: usize) -> Option<usize> {
    if line <= 1 {
        return Some(0);
    }
    let mut seen = 1;
    for (index, ch) in input.iter().enumerate() {
        if *ch == '\n' {
            seen += 1;
            if seen == line {
                return Some(index + 1);
            }
        }
    }
    None
}

/// `open_at` indexes an `open` delimiter; returns the offset just past its
/// matching `close`, skipping delimiters inside string literals.
fn balanced_end(input: &[char], open_at: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut at = open_at;
    while let Some(&ch) = input.get(at) {
        if in_string {
            if ch == '\\' {
                at += 1;
            } else if ch == '"' {
                in_string = false;
            }
        } else if ch == '"' {
            in_string = true;
        } else if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some(at + 1);
            }
        }
        at += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(src: &str) -> Vec<char> {
        src.chars().collect()
    }

    #[test]
    fn captures_bracket_attribute_with_nested_brackets_and_strings() {
        let src = chars("fn a() {}\n  #[state_machine(states=[A, B], note=\"]\")] fn f() {}");
        assert_eq!(
            capture(&src, 2, 3).as_deref(),
            Some("#[state_machine(states=[A, B], note=\"]\")]")
        );
    }

    #[test]
    fn captures_at_attribute_with_and_without_arguments() {
        let src = chars("@ai_generated\n@refines(spec = \"c.tla\", action = \"Inc\") fn f() {}");
        assert_eq!(capture(&src, 1, 1).as_deref(), Some("@ai_generated"));
        assert_eq!(
            capture(&src, 2, 1).as_deref(),
            Some("@refines(spec = \"c.tla\", action = \"Inc\")")
        );
    }

    #[test]
    fn rejects_positions_without_an_attribute() {
        let src = chars("fn f() {}\n#[unterminated");
        assert_eq!(capture(&src, 1, 4), None);
        assert_eq!(capture(&src, 2, 1), None);
        assert_eq!(capture(&src, 9, 1), None);
    }
}
