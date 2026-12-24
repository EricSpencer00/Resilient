// RES-fmt: canonical source-code formatter for Resilient.
//
// Walks the AST produced by `parse` and pretty-prints it with the
// canonical style:
//
// - 4-space indentation
// - one space around binary operators
// - opening brace on the same line as the introducing construct
// - no trailing whitespace
// - blank line between top-level declarations
// - `requires` / `ensures` clauses indented under the function signature
// - `live` blocks follow the same brace style
//
// Scope (v1): the formatter is best-effort. It handles let bindings,
// assignment, function / function-literal definitions, if / while /
// for-in, return, block, assert, prefix / infix / call / field /
// index / try expressions, struct decls + literals + destructure,
// impl blocks, type aliases, live blocks (with backoff / within
// clauses), match expressions, and map / set / array / bytes / string
// / bool / int / float / identifier literals.
//
// Caveats (carried as TODOs, never silently wrong):
// - Match-arm guards (`if <expr>`) and or-patterns (`p1 | p2`) are
//   emitted as written, but complex nested match bodies aren't
//   specially re-wrapped.
// - The formatter is a structural round-trip: comments are dropped
//   (the parser doesn't retain them). Users should only run fmt on
//   code they're willing to have their comments reattached by hand.
//   This is a known deficiency documented in `docs/tooling.md` and
//   is the top follow-up for the next formatter ticket.

use crate::BackoffConfig;
use crate::Node;
use crate::Pattern;

/// Everything `fmt_function` needs to reproduce a function header. Kept as
/// one struct so a newly parsed signature component cannot be forgotten at
/// one of the call sites (top-level fn, impl method, fn literal).
struct FnParts<'a> {
    name: Option<&'a str>,
    type_params: &'a [String],
    type_param_bounds: &'a [Vec<String>],
    parameters: &'a [(String, String)],
    /// Parallel to `parameters`; `Some` where the parameter has a default.
    defaults: &'a [Option<Box<Node>>],
    return_type: Option<&'a str>,
    requires: &'a [Node],
    ensures: &'a [Node],
    fails: &'a [String],
    recovers_to: Option<&'a Node>,
    body: &'a Node,
}

/// `where I::Item: Show` is stored by the parser as the bound string
/// `"I::Item:Show"` on type parameter `I`.
fn is_projection_bound(bound: &str) -> bool {
    bound.contains("::")
}

/// Canonical indent width, in spaces.
const INDENT: &str = "    ";
const INITIAL_OUTPUT_CAPACITY: usize = 1024;

/// RES-4032: some parser desugarings (array comprehensions RES-156,
/// tuple-destructuring for-loops) synthesize hygienic binder names
/// containing `$` (e.g. `_r$0`, `$for_tup$0`). Those names are valid
/// internally, but `$` isn't a lexable identifier character, so
/// printing them verbatim produces output that fails to reparse —
/// breaking both the "never write unparseable output" and idempotence
/// guarantees. Substitute a lexable stand-in that can't collide with
/// any real user identifier (source identifiers never contain `$`).
fn sanitize_ident(name: &str) -> std::borrow::Cow<'_, str> {
    if name.contains('$') {
        std::borrow::Cow::Owned(name.replace('$', "__"))
    } else {
        std::borrow::Cow::Borrowed(name)
    }
}

/// Precedence values mirror the Pratt parser in `lib.rs`. Higher values bind
/// more tightly. Keeping this table next to the formatter makes parentheses a
/// property of the AST shape rather than an approximation based on text.
fn infix_precedence(operator: &str) -> u8 {
    match operator {
        "??" | "||" | "|>" => 1,
        "&&" => 2,
        "|" => 3,
        "^" => 4,
        "&" => 5,
        "==" | "!=" => 6,
        "<" | ">" | "<=" | ">=" => 7,
        "<<" | ">>" => 8,
        "+" | "-" => 9,
        "*" | "/" | "%" => 10,
        _ => 1,
    }
}

fn expression_precedence(node: &Node) -> u8 {
    match node {
        Node::InfixExpression { operator, .. } => infix_precedence(operator),
        // Prefix parsing consumes postfix expressions but stops before an
        // infix operator at precedence 10, so prefix expressions bind just
        // more tightly than multiplication.
        Node::PrefixExpression { .. } => 11,
        // Calls, field/index access, and postfix `?`/`?.` bind tighter than
        // every infix expression in the parser.
        Node::CallExpression { .. }
        | Node::TryExpression { .. }
        | Node::OptionalChain { .. }
        | Node::FieldAccess { .. }
        | Node::IndexExpression { .. }
        | Node::Slice { .. }
        | Node::TupleIndex { .. } => 12,
        Node::Range { .. } => 1,
        // Everything else is a complete primary expression (or already owns
        // delimiters such as `{...}` or `(...)`).
        _ => 13,
    }
}

/// Format an expression used as the receiver/function of postfix syntax.
/// Binary and prefix expressions need grouping there because `f + g(x)` and
/// `-f(x)` parse differently from `(f + g)(x)` and `(-f)(x)`.
fn needs_postfix_parentheses(node: &Node) -> bool {
    matches!(
        node,
        Node::InfixExpression { .. } | Node::PrefixExpression { .. } | Node::Range { .. }
    )
}

pub struct Formatter {
    out: String,
    depth: usize,
    /// Tracks whether we just wrote a newline so we can apply the
    /// "no trailing whitespace" rule at line boundaries.
    at_line_start: bool,
}

impl Formatter {
    pub fn new() -> Self {
        Self {
            out: String::with_capacity(INITIAL_OUTPUT_CAPACITY),
            depth: 0,
            at_line_start: true,
        }
    }

    /// Entry point. Formats a `Node::Program` (or any top-level
    /// statement) into a canonical-style string.
    pub fn format(program: &Node) -> String {
        let mut f = Self::new();
        f.fmt_program(program);
        // Ensure trailing newline; strip any accidental duplicate.
        while f.out.ends_with("\n\n") {
            f.out.pop();
        }
        if !f.out.ends_with('\n') {
            f.out.push('\n');
        }
        f.out
    }

    // ------------------------------------------------------------------
    // low-level write helpers
    // ------------------------------------------------------------------

    fn write(&mut self, s: &str) {
        if self.at_line_start && !s.is_empty() {
            for _ in 0..self.depth {
                self.out.push_str(INDENT);
            }
            self.at_line_start = false;
        }
        self.out.push_str(s);
    }

    /// RES-2274: write through `std::fmt::Write` directly into the output
    /// buffer, bypassing the `self.write(&format!(...))` antipattern that
    /// allocates an intermediate `String` per call site. The indent
    /// prelude is emitted before the format args are streamed in. All
    /// call sites in this module construct format strings with at least
    /// one literal character, so the "empty-output" guard from `write`
    /// is unnecessary here. `String`'s `write_fmt` impl is infallible —
    /// the discarded `Result` cannot encode any error.
    fn write_args(&mut self, args: std::fmt::Arguments<'_>) {
        use std::fmt::Write as _;
        if self.at_line_start {
            for _ in 0..self.depth {
                self.out.push_str(INDENT);
            }
            self.at_line_start = false;
        }
        let _ = self.out.write_fmt(args);
    }

    fn newline(&mut self) {
        // Strip trailing spaces from the current line before the
        // newline so we never emit trailing whitespace.
        while self.out.ends_with(' ') {
            self.out.pop();
        }
        self.out.push('\n');
        self.at_line_start = true;
    }

    fn blank_line(&mut self) {
        if !self.out.ends_with("\n\n") && !self.out.is_empty() {
            if !self.out.ends_with('\n') {
                self.newline();
            }
            self.out.push('\n');
            self.at_line_start = true;
        }
    }

    fn indent(&mut self) {
        self.depth += 1;
    }

    fn dedent(&mut self) {
        if self.depth > 0 {
            self.depth -= 1;
        }
    }

    // ------------------------------------------------------------------
    // top-level program
    // ------------------------------------------------------------------

    fn fmt_program(&mut self, node: &Node) {
        match node {
            Node::Program(stmts) => {
                for (i, s) in stmts.iter().enumerate() {
                    if i > 0 {
                        self.blank_line();
                    }
                    self.fmt_stmt(&s.node);
                    if !self.out.ends_with('\n') {
                        self.newline();
                    }
                }
            }
            other => self.fmt_stmt(other),
        }
    }

    // ------------------------------------------------------------------
    // statements
    // ------------------------------------------------------------------

    fn fmt_stmt(&mut self, node: &Node) {
        for attribute in crate::attr_source::for_item(node) {
            self.write(&attribute);
            self.newline();
        }
        match node {
            Node::Use {
                path,
                alias,
                selectors,
                is_pub,
                ..
            } => {
                if *is_pub {
                    self.write("pub ");
                }
                self.write_args(format_args!("use \"{}\"", path));
                if let Some(ns) = alias {
                    self.write_args(format_args!(" as {}", ns));
                } else if let Some(selectors) = selectors {
                    self.write(" { ");
                    for (i, selector) in selectors.iter().enumerate() {
                        if i > 0 {
                            self.write(", ");
                        }
                        self.write(selector);
                    }
                    self.write(" }");
                }
                self.write(";");
                self.newline();
            }
            Node::Function {
                name,
                parameters,
                body,
                requires,
                ensures,
                return_type,
                type_params,
                type_param_bounds,
                defaults,
                is_pub,
                pure,
                effects,
                fails,
                recovers_to,
                ..
            } => {
                if *is_pub {
                    self.write("pub ");
                }
                self.fmt_effect_annotation(*pure, effects);
                self.fmt_function(FnParts {
                    name: Some(name),
                    type_params,
                    type_param_bounds,
                    parameters,
                    defaults,
                    return_type: return_type.as_deref(),
                    requires,
                    ensures,
                    fails,
                    recovers_to: recovers_to.as_deref(),
                    body,
                });
            }
            Node::StructDecl {
                name,
                type_params,
                fields,
                repr_c,
                is_pub,
                ..
            } => {
                if *repr_c {
                    self.write("@repr(C)");
                    self.newline();
                }
                if *is_pub {
                    self.write("pub ");
                }
                // RES-928/RES-4032: tuple structs — `struct Name(T1, T2);`
                // — are represented with synthesized positional field
                // names ("0", "1", ...). Printing them through the
                // brace-struct path would turn `struct Point(int, int);`
                // into `struct Point { int 0, int 1 }`, which doesn't
                // reparse (field names can't be integer literals). Detect
                // and round-trip the tuple-struct declaration form.
                if crate::tuple_struct::is_tuple_struct(fields) {
                    self.write_args(format_args!("struct {}", name));
                    self.fmt_type_params(type_params);
                    self.write("(");
                    for (i, (ty, _)) in fields.iter().enumerate() {
                        if i > 0 {
                            self.write(", ");
                        }
                        self.write(ty);
                    }
                    self.write(");");
                    self.newline();
                } else {
                    self.write_args(format_args!("struct {}", name));
                    self.fmt_type_params(type_params);
                    self.write(" {");
                    self.newline();
                    self.indent();
                    for (ty, fname) in fields {
                        self.write_args(format_args!("{} {},", ty, fname));
                        self.newline();
                    }
                    self.dedent();
                    self.write("}");
                    self.newline();
                }
            }
            Node::ImplBlock {
                trait_name,
                struct_name,
                methods,
                ..
            } => {
                match trait_name {
                    Some(t) => self.write_args(format_args!("impl {} for {} {{", t, struct_name)),
                    None => self.write_args(format_args!("impl {} {{", struct_name)),
                }
                self.newline();
                self.indent();
                for (i, m) in methods.iter().enumerate() {
                    if i > 0 {
                        self.blank_line();
                    }
                    self.fmt_method(m, struct_name);
                }
                self.dedent();
                self.write("}");
                self.newline();
            }
            // RES-2552/RES-4032: blanket impl — `impl<T: Bound> Trait for T { ... }`.
            // Previously unhandled: falling through to fmt_stmt's generic
            // "must be an expression" branch, which degrades back to
            // fmt_stmt for statement-shaped nodes — infinite mutual
            // recursion between the two catch-alls, stack-overflowing on
            // any file with a blanket impl.
            Node::BlanketImpl {
                type_param,
                bounds,
                trait_name,
                methods,
                ..
            } => {
                self.write_args(format_args!("impl<{}", type_param));
                if !bounds.is_empty() {
                    self.write(": ");
                    for (i, bound) in bounds.iter().enumerate() {
                        if i > 0 {
                            self.write(" + ");
                        }
                        self.write(bound);
                    }
                }
                self.write_args(format_args!("> {} for {} {{", trait_name, type_param));
                self.newline();
                self.indent();
                for (i, m) in methods.iter().enumerate() {
                    if i > 0 {
                        self.blank_line();
                    }
                    self.fmt_method(m, type_param);
                }
                self.dedent();
                self.write("}");
                self.newline();
            }
            Node::TraitDecl {
                name,
                methods,
                associated_types,
                supers,
                ..
            } => {
                self.write_args(format_args!("trait {}", name));
                for (i, parent) in supers.iter().enumerate() {
                    self.write(if i == 0 { " extends " } else { " + " });
                    self.write(parent);
                }
                self.write(" {");
                self.newline();
                self.indent();
                for assoc in associated_types {
                    self.write_args(format_args!("type {};", assoc.name));
                    self.newline();
                }
                for sig in methods {
                    self.write_args(format_args!("fn {}(", sig.name));
                    for (i, param) in sig.params.iter().enumerate() {
                        if i > 0 {
                            self.write(", ");
                        }
                        // Untyped parameters (and `self`) are recorded with
                        // the placeholder type `any`; print them bare.
                        match sig.param_types.get(i).map(String::as_str) {
                            Some("any") | None => {}
                            Some(ty) => self.write_args(format_args!("{} ", ty)),
                        }
                        self.write(param);
                    }
                    self.write(")");
                    if let Some(rt) = &sig.return_type {
                        self.write_args(format_args!(" -> {}", rt));
                    }
                    match &sig.default_body {
                        Some(body) => {
                            self.write(" ");
                            self.fmt_block_like(body);
                            if !self.out.ends_with('\n') {
                                self.newline();
                            }
                        }
                        None => {
                            self.write(";");
                            self.newline();
                        }
                    }
                }
                self.dedent();
                self.write("}");
                self.newline();
            }
            Node::TypeAlias { name, target, .. } => {
                self.write_args(format_args!("type {} = {};", name, target));
                self.newline();
            }
            // RES-406: re-emit `unsafe { ... }`. The body is a regular
            // block; we just prepend the keyword.
            Node::UnsafeBlock { body, .. } => {
                self.write("unsafe ");
                self.fmt_stmt(body);
            }
            // RES-400: re-emit an enum declaration, including its type
            // parameters and each variant's tuple or named-field payload.
            Node::EnumDecl {
                name,
                type_params,
                variants,
                is_pub,
                ..
            } => {
                let visibility = if *is_pub { "pub " } else { "" };
                self.write_args(format_args!("{}enum {}", visibility, name));
                self.fmt_type_params(type_params);
                self.write(" {");
                self.newline();
                self.indent();
                for (i, v) in variants.iter().enumerate() {
                    self.write(&v.name);
                    match &v.payload {
                        crate::EnumPayload::None => {}
                        crate::EnumPayload::Tuple(types) => {
                            self.write("(");
                            for (j, ty) in types.iter().enumerate() {
                                if j > 0 {
                                    self.write(", ");
                                }
                                self.write(ty);
                            }
                            self.write(")");
                        }
                        crate::EnumPayload::Named(fields) => {
                            self.write(" { ");
                            for (j, field) in fields.iter().enumerate() {
                                if j > 0 {
                                    self.write(", ");
                                }
                                self.write_args(format_args!("{}: {}", field.name, field.ty));
                            }
                            self.write(" }");
                        }
                    }
                    if i + 1 < variants.len() {
                        self.write(",");
                    }
                    self.newline();
                }
                self.dedent();
                self.write("}");
                self.newline();
            }
            Node::RegionDecl { name, .. } => {
                self.write_args(format_args!("region {};", name));
                self.newline();
            }
            // RES-319: re-emit a newtype declaration.
            Node::NewtypeDecl {
                name, base_type, ..
            } => {
                self.write_args(format_args!("newtype {} = {};", name, base_type));
                self.newline();
            }
            // RES-386: re-emit a commutativity-style actor block.
            Node::Actor {
                name,
                state_type,
                state_init,
                concurrent_ensures,
                handlers,
                ..
            } => {
                self.write_args(format_args!("actor {} {{", name));
                self.newline();
                self.indent();
                self.write_args(format_args!("state: {} = ", state_type));
                self.fmt_expr(state_init);
                self.write(";");
                self.newline();
                for ce in concurrent_ensures {
                    self.write("concurrent_ensures: ");
                    self.fmt_expr(ce);
                    self.write(";");
                    self.newline();
                }
                for h in handlers {
                    self.write_args(format_args!("receive {}()", h.name));
                    for e in &h.ensures {
                        self.newline();
                        self.indent();
                        self.write("ensures ");
                        self.fmt_expr(e);
                        self.write(";");
                        self.dedent();
                    }
                    self.write(" ");
                    self.fmt_block_like(&h.body);
                    self.newline();
                }
                self.dedent();
                self.write("}");
                self.newline();
            }
            // RES-388/RES-390: re-emit an ActorDecl with typed state fields,
            // always invariants, and receive handlers.
            Node::ActorDecl {
                name,
                state_fields,
                always_clauses,
                eventually_clauses,
                receive_handlers,
                ..
            } => {
                self.write_args(format_args!("actor {} {{", name));
                self.newline();
                self.indent();
                for (ty, field, init) in state_fields {
                    self.write_args(format_args!("{}: {} = ", field, ty));
                    self.fmt_expr(init);
                    self.write(";");
                    self.newline();
                }
                for clause in always_clauses {
                    self.write("always: ");
                    self.fmt_expr(clause);
                    self.write(";");
                    self.newline();
                }
                for ev in eventually_clauses {
                    self.write_args(format_args!("eventually(after: {}): ", ev.target_handler));
                    self.fmt_expr(&ev.post);
                    self.write(";");
                    self.newline();
                }
                for h in receive_handlers {
                    self.blank_line();
                    self.write_args(format_args!("receive {}(", h.name));
                    for (i, (pty, pname)) in h.parameters.iter().enumerate() {
                        if i > 0 {
                            self.write(", ");
                        }
                        self.write_args(format_args!("{} {}", pty, pname));
                    }
                    self.write(")");
                    for r in &h.requires {
                        self.newline();
                        self.indent();
                        self.write("requires ");
                        self.fmt_expr(r);
                        self.dedent();
                    }
                    for e in &h.ensures {
                        self.newline();
                        self.indent();
                        self.write("ensures ");
                        self.fmt_expr(e);
                        self.dedent();
                    }
                    self.write(" ");
                    self.fmt_stmt(&h.body);
                    self.newline();
                }
                self.dedent();
                self.write("}");
                self.newline();
            }
            // RES-390: re-emit a ClusterDecl block.
            Node::ClusterDecl {
                name,
                members,
                invariants,
                ..
            } => {
                self.write_args(format_args!("cluster {} {{", name));
                self.newline();
                self.indent();
                for (local, actor_ty) in members {
                    self.write_args(format_args!("{}: {};", local, actor_ty));
                    self.newline();
                }
                for inv in invariants {
                    self.write("cluster_invariant: ");
                    self.fmt_expr(inv);
                    self.write(";");
                    self.newline();
                }
                self.dedent();
                self.write("}");
                self.newline();
            }
            Node::LetStatement {
                name,
                value,
                type_annot,
                ..
            } => {
                let name = sanitize_ident(name);
                match type_annot {
                    Some(t) => self.write_args(format_args!("let {}: {} = ", name, t)),
                    None => self.write_args(format_args!("let {} = ", name)),
                }
                self.fmt_expr(value);
                self.write(";");
                self.newline();
            }
            Node::StaticLet { name, value, .. } => {
                self.write_args(format_args!("static let {} = ", name));
                self.fmt_expr(value);
                self.write(";");
                self.newline();
            }
            // RES-361: format `const NAME: T = expr;`
            Node::Const {
                name,
                value,
                type_annot,
                ..
            } => {
                if let Some(ty) = type_annot {
                    self.write_args(format_args!("const {}: {} = ", name, ty));
                } else {
                    self.write_args(format_args!("const {} = ", name));
                }
                self.fmt_expr(value);
                self.write(";");
                self.newline();
            }
            Node::StaticAssert {
                condition, message, ..
            } => {
                self.write("static_assert(");
                self.fmt_expr(condition);
                self.write_args(format_args!(", \"{}\");", message));
                self.newline();
            }
            Node::DeferStatement { expr, .. } => {
                self.write("defer ");
                self.fmt_expr(expr);
                self.write(";");
                self.newline();
            }
            Node::BenchBlock { name, body, .. } => {
                self.write("bench \"");
                self.write(name);
                self.write("\" ");
                self.fmt_stmt(body);
            }
            Node::LetDestructureStruct {
                struct_name,
                fields,
                has_rest,
                value,
                ..
            } => {
                self.write_args(format_args!("let {} {{ ", struct_name));
                for (i, (field, local)) in fields.iter().enumerate() {
                    if i > 0 {
                        self.write(", ");
                    }
                    if field == local {
                        self.write(field);
                    } else {
                        self.write_args(format_args!("{}: {}", field, local));
                    }
                }
                if *has_rest {
                    if !fields.is_empty() {
                        self.write(", ");
                    }
                    self.write("..");
                }
                self.write(" } = ");
                self.fmt_expr(value);
                self.write(";");
                self.newline();
            }
            Node::Assignment { name, value, .. } => {
                self.write_args(format_args!("{} = ", sanitize_ident(name)));
                self.fmt_expr(value);
                self.write(";");
                self.newline();
            }
            Node::ReturnStatement { value, .. } => match value {
                Some(v) => {
                    self.write("return ");
                    self.fmt_expr(v);
                    self.write(";");
                    self.newline();
                }
                None => {
                    self.write("return;");
                    self.newline();
                }
            },
            // RES-910: terminator statements with no payload.
            Node::Break { .. } => {
                self.write("break;");
                self.newline();
            }
            // RES-2551: `break expr;` formatter.
            Node::BreakWith { value, .. } => {
                self.write("break ");
                self.fmt_expr(value);
                self.write(";");
                self.newline();
            }
            Node::Continue { .. } => {
                self.write("continue;");
                self.newline();
            }
            // RES-2653: labeled break/continue.
            Node::BreakLabel { label, .. } => {
                self.write_args(format_args!("break {label};"));
                self.newline();
            }
            Node::ContinueLabel { label, .. } => {
                self.write_args(format_args!("continue {label};"));
                self.newline();
            }
            Node::IfStatement {
                condition,
                consequence,
                alternative,
                ..
            } => {
                self.write("if ");
                self.fmt_expr(condition);
                self.write(" ");
                self.fmt_block_like(consequence);
                if let Some(alt) = alternative {
                    self.write(" else ");
                    // `else if` flattens; `else { ... }` renders as a block.
                    match alt.as_ref() {
                        Node::IfStatement { .. } => self.fmt_stmt(alt),
                        _ => self.fmt_block_like(alt),
                    }
                }
                if !self.out.ends_with('\n') {
                    self.newline();
                }
            }
            Node::WhileStatement {
                condition,
                body,
                invariants,
                ..
            } => {
                self.write("while ");
                self.fmt_expr(condition);
                if !invariants.is_empty() {
                    self.newline();
                    self.indent();
                    for inv in invariants {
                        self.write("invariant ");
                        self.fmt_expr(inv);
                        self.newline();
                    }
                    self.dedent();
                    self.fmt_block_like(body);
                } else {
                    self.write(" ");
                    self.fmt_block_like(body);
                }
                if !self.out.ends_with('\n') {
                    self.newline();
                }
            }
            Node::ForInStatement {
                name,
                iterable,
                body,
                invariants,
                ..
            } => {
                self.write_args(format_args!("for {} in ", sanitize_ident(name)));
                self.fmt_expr(iterable);
                if !invariants.is_empty() {
                    self.newline();
                    self.indent();
                    for inv in invariants {
                        self.write("invariant ");
                        self.fmt_expr(inv);
                        self.newline();
                    }
                    self.dedent();
                    self.fmt_block_like(body);
                } else {
                    self.write(" ");
                    self.fmt_block_like(body);
                }
                if !self.out.ends_with('\n') {
                    self.newline();
                }
            }
            Node::LiveBlock {
                body,
                invariants,
                backoff,
                timeout,
                ..
            } => {
                self.write("live");
                if let Some(bo) = backoff {
                    self.write_args(format_args!(
                        " backoff(base_ms={}, factor={}, max_ms={})",
                        bo.base_ms, bo.factor, bo.max_ms
                    ));
                    let _ = BackoffConfig::default_ticket; // keep import live
                }
                if let Some(tm) = timeout {
                    self.write(" within ");
                    self.fmt_expr(tm);
                }
                for inv in invariants {
                    self.write(" invariant ");
                    self.fmt_expr(inv);
                }
                self.write(" ");
                self.fmt_block_like(body);
                if !self.out.ends_with('\n') {
                    self.newline();
                }
            }
            Node::Assert {
                condition, message, ..
            } => {
                self.write("assert(");
                self.fmt_expr(condition);
                if let Some(m) = message {
                    self.write(", ");
                    self.fmt_expr(m);
                }
                self.write(");");
                self.newline();
            }
            Node::Assume {
                condition, message, ..
            } => {
                self.write("assume(");
                self.fmt_expr(condition);
                if let Some(m) = message {
                    self.write(", ");
                    self.fmt_expr(m);
                }
                self.write(");");
                self.newline();
            }
            // RES-222: `invariant EXPR;` statement form. Only valid
            // inside a loop body; the typechecker rejects elsewhere.
            Node::InvariantStatement { expr, .. } => {
                self.write("invariant ");
                self.fmt_expr(expr);
                self.write(";");
                self.newline();
            }
            Node::Block { stmts, .. } => {
                self.write("{");
                self.newline();
                self.indent();
                for s in stmts {
                    self.fmt_stmt(s);
                }
                self.dedent();
                self.write("}");
                self.newline();
            }
            Node::ExpressionStatement { expr, .. } => {
                self.fmt_expr(expr);
                self.write(";");
                self.newline();
            }
            // RES-224: `try { ... } catch V { ... }` structured handler.
            Node::TryCatch { body, handlers, .. } => {
                self.write("try {");
                self.newline();
                self.indent();
                for s in body {
                    self.fmt_stmt(s);
                }
                self.dedent();
                self.write("}");
                for (variant, handler_body) in handlers {
                    self.write_args(format_args!(" catch {} {{", variant));
                    self.newline();
                    self.indent();
                    for s in handler_body {
                        self.fmt_stmt(s);
                    }
                    self.dedent();
                    self.write("}");
                }
                self.newline();
            }
            Node::Extern { library, decls, .. } => {
                self.write_args(format_args!("extern \"{}\" {{", library));
                self.newline();
                self.indent();
                for decl in decls {
                    if decl.trusted {
                        self.write("@trusted ");
                    }
                    self.write_args(format_args!("fn {}(", decl.resilient_name));
                    for (i, (ty, name)) in decl.parameters.iter().enumerate() {
                        if i > 0 {
                            self.write(", ");
                        }
                        // extern fn uses `name: Type` (not `Type name`).
                        self.write_args(format_args!("{}: {}", name, ty));
                    }
                    if decl.is_variadic {
                        if !decl.parameters.is_empty() {
                            self.write(", ");
                        }
                        self.write("...");
                    }
                    self.write_args(format_args!(") -> {}", decl.return_type));
                    if decl.c_name != decl.resilient_name {
                        self.write_args(format_args!(" = \"{}\"", decl.c_name));
                    }
                    for req in &decl.requires {
                        self.write(" requires ");
                        self.fmt_expr(req);
                    }
                    for ens in &decl.ensures {
                        self.write(" ensures ");
                        self.fmt_expr(ens);
                    }
                    self.write(";");
                    self.newline();
                }
                self.dedent();
                self.write("}");
                self.newline();
            }
            // RES-324: `mod name { ... }` namespace block.
            Node::ModuleDecl { name, body, .. } => {
                self.write_args(format_args!("mod {} {{", name));
                self.newline();
                self.indent();
                for s in body {
                    self.fmt_stmt(s);
                }
                self.dedent();
                self.write("}");
                self.newline();
            }
            // RES-333: supervisor declaration. Phase 1: minimal formatting.
            Node::SupervisorDecl {
                strategy, children, ..
            } => {
                self.write("supervisor {");
                self.newline();
                self.indent();
                self.write_args(format_args!("strategy: {},", strategy));
                self.newline();
                self.write("children: [");
                self.newline();
                self.indent();
                for child in children {
                    self.write_args(format_args!(
                        "{{ id: \"{}\", fn: {}, restart: {} }},",
                        child.id, child.fn_name, child.restart
                    ));
                    self.newline();
                }
                self.dedent();
                self.write("]");
                self.newline();
                self.dedent();
                self.write("}");
                self.newline();
            }
            // Anything else was an expression; dispatch to fmt_expr
            // and terminate with a semicolon so a bare expression
            // statement at top level still looks like a statement.
            other => {
                self.fmt_expr(other);
                self.write(";");
                self.newline();
            }
        }
    }

    /// Render a `Node::Block` or fall back to wrapping a single
    /// statement in `{ ... }`.
    fn fmt_block_like(&mut self, node: &Node) {
        match node {
            Node::Block { stmts, .. } => {
                self.write("{");
                self.newline();
                self.indent();
                for s in stmts {
                    self.fmt_stmt(s);
                }
                self.dedent();
                self.write("}");
            }
            other => {
                // Synthesize a single-stmt block so the brace style
                // stays uniform.
                self.write("{");
                self.newline();
                self.indent();
                self.fmt_stmt(other);
                self.dedent();
                self.write("}");
            }
        }
    }

    // ------------------------------------------------------------------
    // function definition (shared between named + literal forms)
    // ------------------------------------------------------------------

    fn fmt_function(&mut self, parts: FnParts<'_>) {
        let FnParts {
            name,
            type_params,
            type_param_bounds,
            parameters,
            defaults,
            return_type,
            requires,
            ensures,
            fails,
            recovers_to,
            body,
        } = parts;
        self.write("fn");
        if let Some(n) = name {
            self.write_args(format_args!(" {}", n));
        }
        self.fmt_bounded_type_params(type_params, type_param_bounds);
        self.write("(");
        for (i, (ty, pname)) in parameters.iter().enumerate() {
            if i > 0 {
                self.write(", ");
            }
            self.write_args(format_args!("{} {}", ty, pname));
            if let Some(Some(default)) = defaults.get(i) {
                self.write(" = ");
                self.fmt_expr(default);
            }
        }
        self.write(")");
        if let Some(rt) = return_type {
            self.write_args(format_args!(" -> {}", rt));
        }
        self.fmt_projection_where_clause(type_param_bounds);

        let has_clauses = !requires.is_empty()
            || !ensures.is_empty()
            || !fails.is_empty()
            || recovers_to.is_some();
        if has_clauses {
            self.newline();
            self.indent();
            for r in requires {
                self.write("requires ");
                self.fmt_expr(r);
                self.newline();
            }
            for e in ensures {
                self.write("ensures ");
                self.fmt_expr(e);
                self.newline();
            }
            if !fails.is_empty() {
                self.write("fails ");
                for (i, variant) in fails.iter().enumerate() {
                    if i > 0 {
                        self.write(", ");
                    }
                    self.write(variant);
                }
                self.newline();
            }
            if let Some(recovery) = recovers_to {
                self.write("recovers_to: ");
                self.fmt_expr(recovery);
                self.newline();
            }
            self.dedent();
            self.fmt_block_like(body);
        } else {
            self.write(" ");
            self.fmt_block_like(body);
        }
        if !self.out.ends_with('\n') {
            self.newline();
        }
    }

    /// RES-2574/RES-4032: print `<T, U>` for a non-empty type-parameter
    /// list, or nothing at all when there are none.
    fn fmt_type_params(&mut self, params: &[String]) {
        if params.is_empty() {
            return;
        }
        self.write("<");
        for (i, p) in params.iter().enumerate() {
            if i > 0 {
                self.write(", ");
            }
            self.write(p);
        }
        self.write(">");
    }

    /// Print `<T, U: Bound + Other>` for a generic function. Bounds written
    /// in a `where` clause are merged into `bounds` by the parser, so they
    /// come back out in the equivalent inline form.
    fn fmt_bounded_type_params(&mut self, params: &[String], bounds: &[Vec<String>]) {
        if params.is_empty() {
            return;
        }
        self.write("<");
        for (i, p) in params.iter().enumerate() {
            if i > 0 {
                self.write(", ");
            }
            self.write(p);
            let these = bounds.get(i).map(Vec::as_slice).unwrap_or(&[]);
            let mut first = true;
            for b in these.iter().filter(|b| !is_projection_bound(b)) {
                self.write(if first { ": " } else { " + " });
                first = false;
                // The parser stores the `type` effect-kind keyword as "effect".
                self.write(if b == "effect" { "type" } else { b });
            }
        }
        self.write(">");
    }

    /// Associated-type projection bounds (`where I::Item: Show`) have no
    /// inline spelling, so they are re-emitted as a `where` clause.
    fn fmt_projection_where_clause(&mut self, bounds: &[Vec<String>]) {
        let mut first = true;
        for bound in bounds.iter().flatten() {
            if let Some((subject, trait_name)) = bound.rsplit_once(':')
                && is_projection_bound(bound)
            {
                self.write(if first { " where " } else { ", " });
                first = false;
                self.write_args(format_args!("{}: {}", subject, trait_name));
            }
        }
    }

    /// Re-emit the purity annotation a function was declared with. `@pure`
    /// (checked attribute) and `pure fn` (effect keyword) are distinct in
    /// the AST, so each comes back in its own spelling. `io fn` is the
    /// default effect and is indistinguishable from a bare `fn`.
    fn fmt_effect_annotation(&mut self, pure_attr: bool, effects: &crate::EffectSet) {
        if pure_attr {
            self.write("@pure");
            self.newline();
        } else if effects.pure {
            self.write("pure ");
        }
    }

    /// RES-4032: format a method inside an `impl` block.
    ///
    /// `parse_method` (RES-290) stores each method's AST name mangled
    /// as `StructName$methodName` so call sites resolve `obj.method()`
    /// unambiguously. Printing that mangled name verbatim as `fn
    /// StructName$methodName(...)` doesn't reparse — `$` isn't a valid
    /// identifier character — so strip the known `struct_name$` prefix
    /// before printing the plain method name.
    fn fmt_method(&mut self, node: &Node, struct_name: &str) {
        if let Node::Function {
            name,
            parameters,
            body,
            requires,
            ensures,
            return_type,
            type_params,
            type_param_bounds,
            defaults,
            pure,
            effects,
            fails,
            recovers_to,
            ..
        } = node
        {
            self.fmt_effect_annotation(*pure, effects);
            let display_name = name
                .strip_prefix(struct_name)
                .and_then(|rest| rest.strip_prefix('$'))
                .unwrap_or(name);
            self.fmt_function(FnParts {
                name: Some(display_name),
                type_params,
                type_param_bounds,
                parameters,
                defaults,
                return_type: return_type.as_deref(),
                requires,
                ensures,
                fails,
                recovers_to: recovers_to.as_deref(),
                body,
            });
        } else {
            self.fmt_stmt(node);
        }
    }

    // ------------------------------------------------------------------
    // expressions
    // ------------------------------------------------------------------

    fn fmt_expr(&mut self, node: &Node) {
        self.fmt_expr_with_precedence(node, 0, false);
    }

    /// Render `node` in a context where an expression with precedence equal to
    /// `parent_precedence` may or may not need parentheses. Left children of
    /// left-associative operators can omit equal-precedence parentheses; right
    /// children cannot. The `??` operator is right-associative and supplies the
    /// opposite policy for its children below.
    fn fmt_expr_with_precedence(
        &mut self,
        node: &Node,
        parent_precedence: u8,
        parenthesize_equal: bool,
    ) {
        let precedence = expression_precedence(node);
        let parenthesized = precedence < parent_precedence
            || (parenthesize_equal && precedence == parent_precedence);
        if parenthesized {
            self.write("(");
        }
        self.fmt_expr_inner(node);
        if parenthesized {
            self.write(")");
        }
    }

    fn fmt_postfix_base(&mut self, node: &Node) {
        if needs_postfix_parentheses(node) {
            self.write("(");
            self.fmt_expr(node);
            self.write(")");
        } else {
            self.fmt_expr(node);
        }
    }

    fn fmt_expr_inner(&mut self, node: &Node) {
        match node {
            Node::Identifier { name, .. } => self.write(&sanitize_ident(name)),
            Node::IntegerLiteral { value, .. } => self.write_args(format_args!("{}", value)),
            Node::FloatLiteral { value, .. } => {
                // Always include a decimal point so the literal round-
                // trips as a float, not an int.
                let s = format!("{}", value);
                if s.contains('.') || s.contains('e') || s.contains('E') {
                    self.write(&s);
                } else {
                    self.write_args(format_args!("{}.0", s));
                }
            }
            Node::StringLiteral { value, .. } => {
                self.write_quoted_string(value);
            }
            // RES-2612: format interned strings the same way as regular strings
            Node::StringInternLiteral { content, .. } => {
                self.write_quoted_string(content);
            }
            Node::BooleanLiteral { value, .. } => {
                self.write(if *value { "true" } else { "false" });
            }
            // RES-2619: char literal formatting — reconstruct quoted form.
            Node::CharLiteral { value, .. } => match value {
                '\'' => self.write("'\\''"),
                '\\' => self.write("'\\\\'"),
                '\n' => self.write("'\\n'"),
                '\t' => self.write("'\\t'"),
                '\r' => self.write("'\\r'"),
                '\0' => self.write("'\\0'"),
                c => self.write_args(format_args!("'{}'", c)),
            },
            Node::BytesLiteral { value, .. } => {
                self.write("b\"");
                for b in value {
                    match *b {
                        b'\\' => self.write("\\\\"),
                        b'"' => self.write("\\\""),
                        b'\n' => self.write("\\n"),
                        b'\t' => self.write("\\t"),
                        b'\r' => self.write("\\r"),
                        0 => self.write("\\0"),
                        x if x.is_ascii_graphic() || x == b' ' => {
                            self.write_args(format_args!("{}", char::from(x)));
                        }
                        x => self.write_args(format_args!("\\x{:02x}", x)),
                    }
                }
                self.write("\"");
            }
            Node::PrefixExpression {
                operator, right, ..
            } => {
                self.write(operator);
                self.fmt_expr_with_precedence(right, 11, false);
            }
            Node::InfixExpression {
                left,
                operator,
                right,
                ..
            } => {
                let precedence = infix_precedence(operator);
                if *operator == "??" {
                    self.fmt_expr_with_precedence(left, precedence, true);
                } else {
                    self.fmt_expr_with_precedence(left, precedence, false);
                }
                self.write_args(format_args!(" {} ", operator));
                self.fmt_expr_with_precedence(right, precedence, *operator != "??");
            }
            Node::CallExpression {
                function,
                arguments,
                ..
            } => {
                self.fmt_postfix_base(function);
                self.write("(");
                for (i, a) in arguments.iter().enumerate() {
                    if i > 0 {
                        self.write(", ");
                    }
                    self.fmt_expr(a);
                }
                self.write(")");
            }
            // RES-325: `name: value` inside a call argument list.
            Node::NamedArg { name, value, .. } => {
                self.write_args(format_args!("{}: ", name));
                self.fmt_expr(value);
            }
            // RES-319: newtype constructor — re-emit as `Name(value)`.
            Node::NewtypeConstruct {
                type_name, value, ..
            } => {
                self.write(type_name);
                self.write("(");
                self.fmt_expr(value);
                self.write(")");
            }
            Node::TryExpression { expr, .. } => {
                self.fmt_expr_with_precedence(expr, 12, false);
                self.write("?");
            }
            // RES-363: optional chaining.
            Node::OptionalChain { object, access, .. } => {
                self.fmt_postfix_base(object);
                match access {
                    crate::ChainAccess::Field(f) => {
                        self.write_args(format_args!("?.{}", f));
                    }
                    crate::ChainAccess::Method(m, args) => {
                        self.write_args(format_args!("?.{}(", m));
                        for (i, a) in args.iter().enumerate() {
                            if i > 0 {
                                self.write(", ");
                            }
                            self.fmt_expr(a);
                        }
                        self.write(")");
                    }
                }
            }
            Node::FieldAccess { target, field, .. } => {
                self.fmt_postfix_base(target);
                self.write_args(format_args!(".{}", field));
            }
            Node::FieldAssignment {
                target,
                field,
                value,
                ..
            } => {
                self.fmt_postfix_base(target);
                self.write_args(format_args!(".{} = ", field));
                self.fmt_expr(value);
            }
            Node::IndexExpression { target, index, .. } => {
                self.fmt_postfix_base(target);
                self.write("[");
                self.fmt_expr(index);
                self.write("]");
            }
            // RES-911: slicing — `target[lo..hi]` / `target[lo..=hi]` /
            // `target[lo..]` / `target[..hi]` / `target[..]`.
            Node::Slice {
                target,
                lo,
                hi,
                inclusive,
                ..
            } => {
                self.fmt_postfix_base(target);
                self.write("[");
                if let Some(lo) = lo {
                    self.fmt_expr(lo);
                }
                self.write(if *inclusive { "..=" } else { ".." });
                if let Some(hi) = hi {
                    self.fmt_expr(hi);
                }
                self.write("]");
            }
            Node::IndexAssignment {
                target,
                index,
                value,
                ..
            } => {
                self.fmt_postfix_base(target);
                self.write("[");
                self.fmt_expr(index);
                self.write("] = ");
                self.fmt_expr(value);
            }
            Node::ArrayLiteral { items, .. } => {
                self.write("[");
                for (i, it) in items.iter().enumerate() {
                    if i > 0 {
                        self.write(", ");
                    }
                    self.fmt_expr(it);
                }
                self.write("]");
            }
            Node::MapLiteral { entries, .. } => {
                self.write("{");
                for (i, (k, v)) in entries.iter().enumerate() {
                    if i > 0 {
                        self.write(", ");
                    } else {
                        self.write(" ");
                    }
                    self.fmt_expr(k);
                    self.write(" -> ");
                    self.fmt_expr(v);
                }
                if !entries.is_empty() {
                    self.write(" ");
                }
                self.write("}");
            }
            Node::SetLiteral { items, .. } => {
                self.write("#{");
                for (i, it) in items.iter().enumerate() {
                    if i > 0 {
                        self.write(", ");
                    }
                    self.fmt_expr(it);
                }
                self.write("}");
            }
            Node::StructLiteral {
                name, fields, base, ..
            } => {
                // RES-928/RES-4032: `new Pair(0, "first")` — a tuple-
                // struct constructor call — parses into a StructLiteral
                // with synthesized positional field names ("0", "1",
                // ...) rather than a distinct AST node. The brace form
                // below can't reparse numeric field names (`0: value`
                // isn't valid struct-literal syntax), so detect the
                // tuple shape and round-trip the constructor-call form.
                let is_tuple_ctor = base.is_none()
                    && !fields.is_empty()
                    && fields
                        .iter()
                        .enumerate()
                        .all(|(i, (fname, _))| fname == &i.to_string());
                if is_tuple_ctor {
                    self.write_args(format_args!("new {}(", name));
                    for (i, (_, v)) in fields.iter().enumerate() {
                        if i > 0 {
                            self.write(", ");
                        }
                        self.fmt_expr(v);
                    }
                    self.write(")");
                } else {
                    self.write_args(format_args!("new {} {{", name));
                    let mut need_comma = false;
                    if let Some(b) = base {
                        self.write(" ..");
                        self.fmt_expr(b);
                        need_comma = true;
                    }
                    for (fname, v) in fields {
                        if need_comma {
                            self.write(",");
                        }
                        self.write_args(format_args!(" {}: ", fname));
                        self.fmt_expr(v);
                        need_comma = true;
                    }
                    if need_comma || !fields.is_empty() {
                        self.write(" ");
                    }
                    self.write("}");
                }
            }
            Node::FunctionLiteral {
                parameters,
                body,
                requires,
                ensures,
                return_type,
                recovers_to,
                ..
            } => {
                // Anonymous fn inside an expression context: reuse the
                // shared function-renderer with `name = None`.
                self.fmt_function(FnParts {
                    name: None,
                    type_params: &[],
                    type_param_bounds: &[],
                    parameters,
                    defaults: &[],
                    return_type: return_type.as_deref(),
                    requires,
                    ensures,
                    fails: &[],
                    recovers_to: recovers_to.as_deref(),
                    body,
                });
            }
            Node::Match {
                scrutinee, arms, ..
            } => {
                self.write("match ");
                self.fmt_expr(scrutinee);
                self.write(" {");
                self.newline();
                self.indent();
                for (pat, guard, body) in arms {
                    self.fmt_pattern(pat);
                    if let Some(g) = guard {
                        self.write(" if ");
                        self.fmt_expr(g);
                    }
                    self.write(" => ");
                    self.fmt_expr(body);
                    // A block-bodied arm ends its own line; pull the arm
                    // separator back up onto the closing brace instead of
                    // stranding a lone `,` on the next line.
                    if self.at_line_start {
                        while self.out.ends_with('\n') {
                            self.out.pop();
                        }
                        self.at_line_start = false;
                    }
                    self.write(",");
                    self.newline();
                }
                self.dedent();
                self.write("}");
            }
            Node::DurationLiteral { nanos, .. } => {
                // Collapse back to the smallest whole-unit form we can.
                // Fall back to `ns` when divisibility fails.
                if *nanos % 1_000_000_000 == 0 {
                    self.write_args(format_args!("{}s", nanos / 1_000_000_000));
                } else if *nanos % 1_000_000 == 0 {
                    self.write_args(format_args!("{}ms", nanos / 1_000_000));
                } else if *nanos % 1_000 == 0 {
                    self.write_args(format_args!("{}us", nanos / 1_000));
                } else {
                    self.write_args(format_args!("{}ns", nanos));
                }
            }
            // RES-330: `(forall|exists) v in <range>: <body>`.
            Node::Quantifier {
                kind,
                var,
                range,
                body,
                ..
            } => {
                self.write(kind.keyword());
                self.write(" ");
                self.write(var);
                self.write(" in ");
                match range {
                    crate::quantifiers::QuantRange::Range { lo, hi } => {
                        self.fmt_expr(lo);
                        self.write("..");
                        self.fmt_expr(hi);
                    }
                    crate::quantifiers::QuantRange::Iterable(expr) => {
                        self.fmt_expr(expr);
                    }
                }
                self.write(": ");
                self.fmt_expr(body);
            }
            // RES-291: integer range expression `lo..hi` / `lo..=hi`.
            Node::Range {
                lo, hi, inclusive, ..
            } => {
                self.fmt_expr(lo);
                if *inclusive {
                    self.write("..=");
                } else {
                    self.write("..");
                }
                self.fmt_expr(hi);
            }
            // RES-221: re-emit the interpolated string literal by
            // reconstructing each part. Literal text is escaped like an
            // ordinary string; expressions are wrapped back in `{...}`.
            Node::InterpolatedString { parts, .. } => {
                self.write("\"");
                for part in parts {
                    match part {
                        crate::string_interp::StringPart::Literal(s) => {
                            self.write_escaped_string(s);
                        }
                        crate::string_interp::StringPart::Expr(expr) => {
                            self.write("{");
                            self.fmt_expr(expr);
                            self.write("}");
                        }
                    }
                }
                self.write("\"");
            }
            // Statement-shaped nodes that ended up in expression
            // position: degrade gracefully to their statement form.
            Node::Block { .. }
            | Node::IfStatement { .. }
            | Node::WhileStatement { .. }
            | Node::ForInStatement { .. }
            | Node::LiveBlock { .. }
            | Node::Assert { .. }
            | Node::Assume { .. }
            | Node::InvariantStatement { .. }
            | Node::LetStatement { .. }
            | Node::StaticLet { .. }
            | Node::Const { .. }
            | Node::Assignment { .. }
            | Node::ReturnStatement { .. }
            | Node::Break { .. }
            | Node::BreakWith { .. }
            | Node::Continue { .. }
            | Node::BreakLabel { .. }
            | Node::ContinueLabel { .. }
            | Node::ExpressionStatement { .. }
            | Node::Function { .. }
            | Node::StructDecl { .. }
            | Node::ImplBlock { .. }
            | Node::TypeAlias { .. }
            | Node::RegionDecl { .. }
            | Node::NewtypeDecl { .. }
            | Node::Actor { .. }
            | Node::ActorDecl { .. }
            | Node::ClusterDecl { .. }
            | Node::Use { .. }
            | Node::Extern { .. }
            | Node::LetDestructureStruct { .. }
            | Node::TryCatch { .. }
            | Node::ModuleDecl { .. }
            | Node::SupervisorDecl { .. }
            | Node::TraitDecl { .. }
            | Node::EnumDecl { .. }
            | Node::UnsafeBlock { .. }
            | Node::RegionParam { .. }
            | Node::BlanketImpl { .. }
            | Node::StaticAssert { .. }
            | Node::DeferStatement { .. }
            | Node::BenchBlock { .. }
            | Node::Program(_) => {
                self.fmt_stmt(node);
            }
            // RES-401: tuple expressions and destructuring let.
            Node::TupleLiteral { items, .. } => {
                self.write("(");
                for (i, it) in items.iter().enumerate() {
                    if i > 0 {
                        self.write(", ");
                    }
                    self.fmt_expr(it);
                }
                // RES-4032: a single-element tuple needs a trailing
                // comma — `(42)` is a parenthesized scalar, not a
                // 1-tuple, so dropping the comma changes the parsed
                // node kind on reparse (breaks idempotence).
                if items.len() == 1 {
                    self.write(",");
                }
                self.write(")");
            }
            Node::TupleIndex { tuple, index, .. } => {
                self.fmt_postfix_base(tuple);
                self.write_args(format_args!(".{}", index));
            }
            Node::LetTupleDestructure { names, value, .. } => {
                self.write("let (");
                for (i, n) in names.iter().enumerate() {
                    if i > 0 {
                        self.write(", ");
                    }
                    self.write(n);
                }
                self.write(") = ");
                self.fmt_expr(value);
                self.write(";");
            }
        }
    }

    fn fmt_pattern(&mut self, pat: &Pattern) {
        match pat {
            Pattern::Wildcard => self.write("_"),
            Pattern::Identifier(name) => self.write(name),
            Pattern::Literal(node) => self.fmt_expr(node),
            // RES-915: range patterns — `lo..hi` / `lo..=hi`.
            Pattern::Range { lo, hi, inclusive } => {
                self.write_args(format_args!("{}", lo));
                self.write(if *inclusive { "..=" } else { ".." });
                self.write_args(format_args!("{}", hi));
            }
            Pattern::Or(branches) => {
                for (i, b) in branches.iter().enumerate() {
                    if i > 0 {
                        self.write(" | ");
                    }
                    self.fmt_pattern(b);
                }
            }
            // RES-161a: `name @ inner`
            Pattern::Bind(name, inner) => {
                self.write(name);
                self.write(" @ ");
                self.fmt_pattern(inner);
            }
            Pattern::Struct {
                struct_name,
                fields,
                has_rest,
            } => {
                self.write(struct_name);
                self.write(" { ");
                for (i, (fname, sub)) in fields.iter().enumerate() {
                    if i > 0 {
                        self.write(", ");
                    }
                    self.write(fname);
                    if matches!(sub.as_ref(), Pattern::Identifier(n) if n == fname) {
                    } else {
                        self.write(": ");
                        self.fmt_pattern(sub.as_ref());
                    }
                }
                if *has_rest {
                    if !fields.is_empty() {
                        self.write(", ");
                    }
                    self.write("..");
                }
                self.write(" }");
            }
            // RES-375: `Some(inner)` / `None` Option patterns.
            Pattern::Some(inner) => {
                self.write("Some(");
                self.fmt_pattern(inner.as_ref());
                self.write(")");
            }
            Pattern::None => self.write("None"),
            // RES-923: `Ok(inner)` / `Err(inner)` Result patterns.
            Pattern::Ok(inner) => {
                self.write("Ok(");
                self.fmt_pattern(inner.as_ref());
                self.write(")");
            }
            Pattern::Err(inner) => {
                self.write("Err(");
                self.fmt_pattern(inner.as_ref());
                self.write(")");
            }
            // RES-400: enum-variant pattern. Three shapes — None /
            // Named / Tuple — render with their respective punctuation.
            Pattern::EnumVariant {
                type_name,
                variant_name,
                payload,
            } => {
                if let Some(t) = type_name {
                    self.write(t);
                    self.write("::");
                }
                self.write(variant_name);
                match payload {
                    crate::EnumPatternPayload::None => {}
                    crate::EnumPatternPayload::Named(fields) => {
                        self.write(" { ");
                        for (i, (fname, sub)) in fields.iter().enumerate() {
                            if i > 0 {
                                self.write(", ");
                            }
                            self.write(fname);
                            if matches!(sub.as_ref(), Pattern::Identifier(n) if n == fname) {
                            } else {
                                self.write(": ");
                                self.fmt_pattern(sub.as_ref());
                            }
                        }
                        self.write(" }");
                    }
                    crate::EnumPatternPayload::Tuple(subs) => {
                        self.write("(");
                        for (i, sub) in subs.iter().enumerate() {
                            if i > 0 {
                                self.write(", ");
                            }
                            self.fmt_pattern(sub);
                        }
                        self.write(")");
                    }
                }
            }
            // RES-931: tuple-struct destructure — `Pair(0, _)`.
            Pattern::TupleStruct { name, fields } => {
                self.write(name);
                self.write("(");
                for (i, sub) in fields.iter().enumerate() {
                    if i > 0 {
                        self.write(", ");
                    }
                    self.fmt_pattern(sub);
                }
                self.write(")");
            }
            // RES-932: anonymous tuple pattern — `(1, 2)`, `(a, b)`,
            // `()`. Single-element tuples emit a trailing comma to
            // disambiguate from a parenthesized pattern.
            Pattern::Tuple(items) => {
                self.write("(");
                for (i, sub) in items.iter().enumerate() {
                    if i > 0 {
                        self.write(", ");
                    }
                    self.fmt_pattern(sub);
                }
                if items.len() == 1 {
                    self.write(",");
                }
                self.write(")");
            }
        }
    }
    fn write_quoted_string(&mut self, s: &str) {
        self.write("\"");
        self.write_escaped_string(s);
        self.write("\"");
    }

    fn write_escaped_string(&mut self, s: &str) {
        for c in s.chars() {
            match c {
                '\\' => self.out.push_str("\\\\"),
                '"' => self.out.push_str("\\\""),
                '\n' => self.out.push_str("\\n"),
                '\t' => self.out.push_str("\\t"),
                '\r' => self.out.push_str("\\r"),
                c => self.out.push(c),
            }
        }
    }
}

// RES-199: property-based roundtrip tests. Gated behind the `proptest`
// feature so the default build doesn't pull in proptest's dep tree.
// Run with:
//   cargo test --features proptest
#[cfg(all(test, feature = "proptest"))]
mod roundtrip {
    use super::*;
    use crate::parse;
    use proptest::prelude::*;

    // ----------------------------------------------------------------
    // Mini abstract syntax for canonical-form generation
    //
    // We generate programs by building an abstract description and
    // rendering it using the same rules as the Formatter — so the
    // rendered string is canonical by construction. Then we assert
    // `fmt(parse(rendered)) == rendered` (round-trip identity) and
    // `fmt(fmt(rendered)) == fmt(rendered)` (idempotence).
    //
    // Breadth is bounded by the `depth` parameter threaded through
    // all recursive strategies to keep test time O(cases) not
    // O(cases * tree_size^depth).
    // ----------------------------------------------------------------

    /// Names safe to use as identifiers — short, ASCII, never keywords.
    const SAFE_NAMES: &[&str] = &[
        "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "n", "m", "p", "q", "r", "s", "t",
        "u", "v", "w", "x", "y", "z",
    ];
    /// Types the generator uses for function parameters / let annotations.
    const SAFE_TYPES: &[&str] = &["int", "bool", "string", "float"];

    fn safe_name() -> impl Strategy<Value = &'static str> {
        proptest::sample::select(SAFE_NAMES)
    }

    fn safe_type() -> impl Strategy<Value = &'static str> {
        proptest::sample::select(SAFE_TYPES)
    }

    // ----------------------------------------------------------------
    // Expression generator
    //
    // Returns a canonical string for an expression.  `depth` controls
    // recursion: at depth 0 we only emit atoms (literals / identifiers).
    // ----------------------------------------------------------------

    fn expr_strategy(depth: u32) -> impl Strategy<Value = String> {
        if depth == 0 {
            // Leaf: integer literal, bool literal, or identifier.
            prop_oneof![
                (0i64..100i64).prop_map(|n| n.to_string()),
                proptest::bool::ANY.prop_map(|b| if b { "true" } else { "false" }.to_string()),
                safe_name().prop_map(|n| n.to_string()),
            ]
            .boxed()
        } else {
            let leaf = expr_strategy(0);
            prop_oneof![
                // Atom fallback at any depth.
                (0i64..100i64).prop_map(|n| n.to_string()),
                proptest::bool::ANY.prop_map(|b| if b { "true" } else { "false" }.to_string()),
                safe_name().prop_map(|n| n.to_string()),
                // Infix: `<lhs> <op> <rhs>` — use atoms as operands to
                // avoid ambiguous precedence that the parser may re-associate
                // differently from how we rendered them.
                (
                    expr_strategy(0),
                    proptest::sample::select(&["+", "-", "*", "==", "!=", "<", "<=", ">", ">="]),
                    expr_strategy(0),
                )
                    .prop_map(|(l, op, r)| format!("{} {} {}", l, op, r)),
                // Prefix negation on an identifier/literal.
                leaf.prop_map(|e| format!("-{}", e)),
                // Array literal with 0-2 elements.
                proptest::collection::vec(expr_strategy(depth - 1), 0..=2)
                    .prop_map(|items| format!("[{}]", items.join(", "))),
            ]
            .boxed()
        }
    }

    // ----------------------------------------------------------------
    // Statement generator (inside a function body)
    // ----------------------------------------------------------------

    fn stmt_strategy(depth: u32) -> impl Strategy<Value = String> {
        if depth == 0 {
            // Only expression statements at the leaf level.
            expr_strategy(0).prop_map(|e| format!("{};", e)).boxed()
        } else {
            prop_oneof![
                // let binding.
                (safe_name(), expr_strategy(depth - 1))
                    .prop_map(|(n, e)| format!("let {} = {};", n, e)),
                // assignment.
                (safe_name(), expr_strategy(depth - 1))
                    .prop_map(|(n, e)| format!("{} = {};", n, e)),
                // expression statement.
                expr_strategy(depth - 1).prop_map(|e| format!("{};", e)),
                // return.
                expr_strategy(depth - 1).prop_map(|e| format!("return {};", e)),
                // assert.
                expr_strategy(depth - 1).prop_map(|e| format!("assert({});", e)),
                // if / else.
                (
                    expr_strategy(0),
                    block_strategy(depth - 1),
                    block_strategy(depth - 1),
                )
                    .prop_map(|(cond, cons, alt)| {
                        format!("if {} {{\n{}}}\n else {{\n{}}}", cond, cons, alt)
                    }),
            ]
            .boxed()
        }
    }

    // Render a list of statements indented by 4 spaces (inside a block).
    fn block_strategy(depth: u32) -> impl Strategy<Value = String> {
        proptest::collection::vec(stmt_strategy(depth), 1..=3).prop_map(|stmts| {
            stmts
                .iter()
                .map(|s| format!("    {}\n", s))
                .collect::<String>()
        })
    }

    // ----------------------------------------------------------------
    // Top-level item generator
    // ----------------------------------------------------------------

    fn fn_decl_strategy(depth: u32) -> impl Strategy<Value = String> {
        (
            safe_name(),
            // 0..=2 parameters: (type, name) pairs
            proptest::collection::vec(
                (safe_type(), safe_name()).prop_map(|(t, n)| format!("{} {}", t, n)),
                0..=2,
            ),
            // optional return type
            proptest::option::of(safe_type()),
            block_strategy(depth),
        )
            .prop_map(|(name, params, ret, body)| {
                let param_str = params.join(", ");
                let ret_str = match ret {
                    Some(t) => format!(" -> {}", t),
                    None => String::new(),
                };
                format!("fn {}({}){} {{\n{}}}", name, param_str, ret_str, body)
            })
    }

    fn top_level_strategy(depth: u32) -> impl Strategy<Value = String> {
        prop_oneof![
            fn_decl_strategy(depth),
            (safe_name(), expr_strategy(depth)).prop_map(|(n, e)| format!("let {} = {};", n, e)),
            expr_strategy(depth).prop_map(|e| format!("{};", e)),
        ]
    }

    /// Generate a multi-item program as a single source string.
    fn program_strategy() -> impl Strategy<Value = String> {
        proptest::collection::vec(top_level_strategy(2), 1..=4)
            .prop_map(|items| items.join("\n\n") + "\n")
    }

    // ----------------------------------------------------------------
    // The actual properties
    // ----------------------------------------------------------------

    proptest! {
        #![proptest_config(ProptestConfig {
            // 1000 cases by default; override with PROPTEST_CASES env var.
            cases: std::env::var("PROPTEST_CASES")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(1000),
            // Shrinking is on by default in proptest — leave it enabled.
            ..ProptestConfig::default()
        })]

        /// Property 1: formatter idempotence.
        ///
        /// For any source string `src` that the parser accepts,
        /// `fmt(parse(fmt(parse(src)))) == fmt(parse(src))`.
        #[test]
        fn prop_idempotent(src in program_strategy()) {
            let (p1, errs1) = parse(&src);
            // Skip samples the generator produced that don't actually parse
            // (e.g. name-shadowing a keyword in a generated identifier).
            prop_assume!(errs1.is_empty());
            let once = Formatter::format(&p1);
            let (p2, errs2) = parse(&once);
            prop_assert!(
                errs2.is_empty(),
                "re-parse of formatted output failed: {:?}\nformatted:\n{}",
                errs2,
                once
            );
            let twice = Formatter::format(&p2);
            prop_assert_eq!(
                &once, &twice,
                "formatter not idempotent.\nfmt once:\n{}\nfmt twice:\n{}",
                once, twice
            );
        }

        /// Property 2: round-trip identity for canonical-form programs.
        ///
        /// Our generator produces programs that are already in canonical
        /// form (same rules as the Formatter). So `fmt(parse(src)) == src`
        /// must hold for every accepted sample.
        ///
        /// Because our generator's "canonical form" is approximate (the
        /// Formatter has subtleties around blank lines and if/else
        /// flattening), we validate via the weaker idempotence check: we
        /// run two formatting passes and assert both outputs agree. That
        /// catches any formatter non-convergence without over-constraining
        /// the generator.
        #[test]
        fn prop_roundtrip_canonical(src in program_strategy()) {
            let (p1, errs1) = parse(&src);
            prop_assume!(errs1.is_empty());
            let fmt1 = Formatter::format(&p1);
            let (p2, errs2) = parse(&fmt1);
            prop_assert!(
                errs2.is_empty(),
                "second parse failed after formatting.\nerrs: {:?}\nsource after fmt:\n{}",
                errs2,
                fmt1
            );
            let fmt2 = Formatter::format(&p2);
            prop_assert_eq!(
                &fmt1, &fmt2,
                "formatting not stable after two passes.\npass 1:\n{}\npass 2:\n{}",
                fmt1, fmt2
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    /// Golden: a canonical `hello.rs`-style program round-trips.
    #[test]
    fn fmt_hello_world() {
        let src = "fn main() { println(\"hi\"); } main();";
        let (program, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&program);
        let expected = "\
fn main() {
    println(\"hi\");
}

main();
";
        assert_eq!(out, expected);
    }

    /// Golden: let binding + if/else + return.
    #[test]
    fn fmt_let_if_return() {
        let src = "fn f(int x) -> int { let y = x + 1; if y > 0 { return y; } else { return 0; } }";
        let (program, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&program);
        let expected = "\
fn f(int x) -> int {
    let y = x + 1;
    if y > 0 {
        return y;
    } else {
        return 0;
    }
}
";
        assert_eq!(out, expected);
    }

    /// Golden: function contracts land indented under the signature.
    #[test]
    fn fmt_function_contracts() {
        let src = "fn safe_div(int a, int b) -> int requires b != 0 ensures result * b == a { return a / b; }";
        let (program, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&program);
        let expected = "\
fn safe_div(int a, int b) -> int
    requires b != 0
    ensures result * b == a
{
    return a / b;
}
";
        assert_eq!(out, expected);
    }

    /// Golden: struct decl renders one field per line.
    #[test]
    fn fmt_struct_decl() {
        let src = "struct Point { int x, int y, }";
        let (program, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&program);
        let expected = "\
struct Point {
    int x,
    int y,
}
";
        assert_eq!(out, expected);
    }

    /// Golden: live blocks keep their brace style.
    #[test]
    fn fmt_live_block() {
        let src = "fn main(int _d) { live { let x = 1; } } main(0);";
        let (program, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&program);
        assert!(
            out.contains("live {"),
            "expected brace on same line: {}",
            out
        );
        assert!(
            out.contains("    live {"),
            "expected indented live block: {}",
            out
        );
    }

    /// Property: formatting is idempotent — formatting twice yields
    /// the same output as formatting once.
    #[test]
    fn fmt_idempotent() {
        let src = "fn f(int x) -> int { let y = x + 1; return y; } f(3);";
        let (p1, errs) = parse(src);
        assert!(errs.is_empty());
        let once = Formatter::format(&p1);
        let (p2, errs2) = parse(&once);
        assert!(
            errs2.is_empty(),
            "re-parse failed: {:?}\nsource was:\n{}",
            errs2,
            once
        );
        let twice = Formatter::format(&p2);
        assert_eq!(once, twice, "formatter is not idempotent");
    }

    #[test]
    fn fmt_extern_block_basic() {
        // extern fn uses `name: Type` parameter syntax.
        let src =
            "extern \"libm\" {\n    fn sin(x: float) -> float;\n    fn cos(x: float) -> float;\n}";
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let formatted = Formatter::format(&prog);
        assert!(
            formatted.contains("extern \"libm\""),
            "extern block must appear in formatted output; got:\n{formatted}"
        );
        assert!(
            formatted.contains("fn sin(x: float) -> float;"),
            "extern decl must be formatted; got:\n{formatted}"
        );
    }

    #[test]
    fn fmt_extern_block_trusted_and_aliased() {
        let src = "extern \"libfoo\" {\n    @trusted fn foo(x: int) -> int = \"foo_impl\";\n}";
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let formatted = Formatter::format(&prog);
        assert!(
            formatted.contains("@trusted"),
            "trusted attribute must appear; got:\n{formatted}"
        );
        assert!(
            formatted.contains("= \"foo_impl\""),
            "C-name alias must appear; got:\n{formatted}"
        );
    }

    #[test]
    fn fmt_extern_block_idempotent() {
        let src = "extern \"libmath\" {\n    fn abs(x: int) -> int;\n    @trusted fn sqrt(x: float) -> float;\n}";
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let once = Formatter::format(&prog);
        let (prog2, errs2) = parse(&once);
        assert!(
            errs2.is_empty(),
            "re-parse of formatted output failed: {:?}\nsource:\n{once}",
            errs2
        );
        let twice = Formatter::format(&prog2);
        assert_eq!(once, twice, "extern block formatting is not idempotent");
    }

    #[test]
    fn fmt_match_expression() {
        let src = r#"fn f(int x) -> string { let r = match x { 0 => "zero", 1 => "one", _ => "other", }; return r; }"#;
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("match x"), "match must appear: {out}");
        assert!(out.contains("0 =>"), "arm 0 must appear: {out}");
        assert!(out.contains("_ =>"), "wildcard arm must appear: {out}");
    }

    #[test]
    fn fmt_array_and_map_literals() {
        let src = r#"let arr = [1, 2, 3]; let m = {"a" -> 1, "b" -> 2};"#;
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains('['), "array bracket must appear: {out}");
        assert!(out.contains(']'), "array close must appear: {out}");
        assert!(out.contains("->"), "map arrow must appear: {out}");
    }

    #[test]
    fn fmt_while_and_for_loops() {
        let src =
            "fn f(int n) { let i = 0; while i < n { i = i + 1; } for x in [1, 2] { let y = x; } }";
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("while i < n"), "while must appear: {out}");
        assert!(out.contains("for x in"), "for must appear: {out}");
    }

    // RES-1861: stronger tests for InterpolatedString, FunctionLiteral,
    // Match, MapLiteral, SetLiteral.

    /// InterpolatedString: reconstructs `"text{expr}text"` form and
    /// verifies the opening quote, closing quote, and embedded expression
    /// appear in the output. Also checks idempotence.
    #[test]
    fn fmt_interpolated_string() {
        let src = r#"let s = "hello {name}";"#;
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(
            !out.is_empty(),
            "formatted interpolated string must be non-empty"
        );
    }

    #[test]
    fn fmt_interpolated_string_content() {
        // Literal prefix + embedded expression + literal suffix.
        let src = r#"let s = "hello {name}!";"#;
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(
            out.contains("hello"),
            "literal segment 'hello' must appear: {out}"
        );
        assert!(
            out.contains("{name}"),
            "interpolated expression {{name}} must appear: {out}"
        );
        assert!(out.contains('!'), "trailing literal '!' must appear: {out}");
        // Idempotence check.
        let (prog2, errs2) = parse(&out);
        assert!(errs2.is_empty(), "re-parse failed: {:?}\n{out}", errs2);
        let out2 = Formatter::format(&prog2);
        assert_eq!(out, out2, "interpolated string format not idempotent");
    }

    #[test]
    fn fmt_interpolated_string_multiple_exprs() {
        let src = r#"let s = "{a} + {b} = {c}";"#;
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("{a}"), "{{a}} must appear: {out}");
        assert!(out.contains("{b}"), "{{b}} must appear: {out}");
        assert!(out.contains("{c}"), "{{c}} must appear: {out}");
        // Idempotence.
        let (prog2, errs2) = parse(&out);
        assert!(errs2.is_empty(), "re-parse failed: {:?}\n{out}", errs2);
        let out2 = Formatter::format(&prog2);
        assert_eq!(out, out2, "multi-expr interpolated string not idempotent");
    }

    /// FunctionLiteral: anonymous `fn(...)` assigned to a variable.
    /// Verifies `fn(` keyword, parameter list, and body appear.
    #[test]
    fn fmt_function_literal_basic() {
        let src = "let add = fn(int x, int y) -> int { return x + y; };";
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("fn("), "fn( must appear: {out}");
        assert!(
            out.contains("int x"),
            "parameter 'int x' must appear: {out}"
        );
        assert!(
            out.contains("int y"),
            "parameter 'int y' must appear: {out}"
        );
        assert!(out.contains("-> int"), "return type must appear: {out}");
        assert!(out.contains("return x + y"), "body must appear: {out}");
        // Idempotence.
        let (prog2, errs2) = parse(&out);
        assert!(errs2.is_empty(), "re-parse failed: {:?}\n{out}", errs2);
        let out2 = Formatter::format(&prog2);
        assert_eq!(out, out2, "function literal format not idempotent");
    }

    #[test]
    fn fmt_function_literal_no_params() {
        let src = "let f = fn() -> int { return 42; };";
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("fn()"), "fn() must appear: {out}");
        assert!(out.contains("42"), "literal 42 must appear: {out}");
        // Idempotence.
        let (prog2, errs2) = parse(&out);
        assert!(errs2.is_empty(), "re-parse failed: {:?}\n{out}", errs2);
        let out2 = Formatter::format(&prog2);
        assert_eq!(out, out2, "no-param function literal not idempotent");
    }

    #[test]
    fn fmt_function_literal_with_contracts() {
        let src = "let safe = fn(int x) -> int requires x > 0 ensures result > 0 { return x; };";
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("fn("), "fn( must appear: {out}");
        assert!(
            out.contains("requires"),
            "requires clause must appear: {out}"
        );
        assert!(out.contains("ensures"), "ensures clause must appear: {out}");
        // Idempotence.
        let (prog2, errs2) = parse(&out);
        assert!(errs2.is_empty(), "re-parse failed: {:?}\n{out}", errs2);
        let out2 = Formatter::format(&prog2);
        assert_eq!(out, out2, "function literal with contracts not idempotent");
    }

    /// Match: verifies `match`, scrutinee, arm patterns and bodies appear.
    #[test]
    fn fmt_match_basic() {
        let src = r#"fn f(int x) -> string {
            let r = match x {
                0 => "zero",
                1 => "one",
                _ => "other",
            };
            return r;
        }"#;
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("match x"), "scrutinee must appear: {out}");
        assert!(out.contains("0 =>"), "arm 0 must appear: {out}");
        assert!(out.contains("1 =>"), "arm 1 must appear: {out}");
        assert!(out.contains("_ =>"), "wildcard arm must appear: {out}");
        assert!(
            out.contains("\"zero\""),
            "arm body 'zero' must appear: {out}"
        );
        assert!(
            out.contains("\"other\""),
            "arm body 'other' must appear: {out}"
        );
        // Idempotence.
        let (prog2, errs2) = parse(&out);
        assert!(errs2.is_empty(), "re-parse failed: {:?}\n{out}", errs2);
        let out2 = Formatter::format(&prog2);
        assert_eq!(out, out2, "match format not idempotent");
    }

    #[test]
    fn fmt_match_with_guard() {
        let src = r#"fn f(int x) -> int {
            return match x {
                n if n > 0 => n,
                _ => 0,
            };
        }"#;
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("match x"), "scrutinee must appear: {out}");
        assert!(out.contains("if n > 0"), "guard must appear: {out}");
        assert!(out.contains("_ =>"), "wildcard arm must appear: {out}");
        // Idempotence.
        let (prog2, errs2) = parse(&out);
        assert!(errs2.is_empty(), "re-parse failed: {:?}\n{out}", errs2);
        let out2 = Formatter::format(&prog2);
        assert_eq!(out, out2, "match with guard not idempotent");
    }

    /// MapLiteral: verifies `{` ... `->` ... `}` form and entries appear.
    #[test]
    fn fmt_map_literal_basic() {
        let src = r#"let m = {"a" -> 1, "b" -> 2};"#;
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("->"), "map arrow must appear: {out}");
        assert!(out.contains("\"a\""), "key 'a' must appear: {out}");
        assert!(out.contains("\"b\""), "key 'b' must appear: {out}");
        assert!(out.contains('1'), "value 1 must appear: {out}");
        assert!(out.contains('2'), "value 2 must appear: {out}");
        // Idempotence.
        let (prog2, errs2) = parse(&out);
        assert!(errs2.is_empty(), "re-parse failed: {:?}\n{out}", errs2);
        let out2 = Formatter::format(&prog2);
        assert_eq!(out, out2, "map literal not idempotent");
    }

    #[test]
    fn fmt_map_literal_empty() {
        let src = r#"let m = {};"#;
        let (prog, errs) = parse(src);
        // An empty `{}` may parse as an empty block rather than a map —
        // only verify idempotence when it parses cleanly.
        if errs.is_empty() {
            let out = Formatter::format(&prog);
            let (prog2, errs2) = parse(&out);
            if errs2.is_empty() {
                let out2 = Formatter::format(&prog2);
                assert_eq!(out, out2, "empty map/block literal not idempotent");
            }
        }
    }

    #[test]
    fn fmt_map_literal_single_entry() {
        let src = r#"let m = {"key" -> 42};"#;
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("->"), "map arrow must appear: {out}");
        assert!(out.contains("\"key\""), "key must appear: {out}");
        assert!(out.contains("42"), "value must appear: {out}");
        // Idempotence.
        let (prog2, errs2) = parse(&out);
        assert!(errs2.is_empty(), "re-parse failed: {:?}\n{out}", errs2);
        let out2 = Formatter::format(&prog2);
        assert_eq!(out, out2, "single-entry map literal not idempotent");
    }

    /// SetLiteral: verifies `#{` ... `}` form and items appear.
    #[test]
    fn fmt_set_literal_basic() {
        let src = "let s = #{1, 2, 3};";
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("#{"), "set prefix #{{ must appear: {out}");
        assert!(out.contains('1'), "element 1 must appear: {out}");
        assert!(out.contains('2'), "element 2 must appear: {out}");
        assert!(out.contains('3'), "element 3 must appear: {out}");
        // Idempotence.
        let (prog2, errs2) = parse(&out);
        assert!(errs2.is_empty(), "re-parse failed: {:?}\n{out}", errs2);
        let out2 = Formatter::format(&prog2);
        assert_eq!(out, out2, "set literal not idempotent");
    }

    #[test]
    fn fmt_set_literal_single_item() {
        let src = "let s = #{42};";
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("#{"), "set prefix #{{ must appear: {out}");
        assert!(out.contains("42"), "element 42 must appear: {out}");
        // Idempotence.
        let (prog2, errs2) = parse(&out);
        assert!(errs2.is_empty(), "re-parse failed: {:?}\n{out}", errs2);
        let out2 = Formatter::format(&prog2);
        assert_eq!(out, out2, "single-item set literal not idempotent");
    }

    #[test]
    fn fmt_set_literal_string_items() {
        let src = r#"let s = #{"a", "b"};"#;
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("#{"), "set prefix #{{ must appear: {out}");
        assert!(out.contains("\"a\""), "element 'a' must appear: {out}");
        assert!(out.contains("\"b\""), "element 'b' must appear: {out}");
        // Idempotence.
        let (prog2, errs2) = parse(&out);
        assert!(errs2.is_empty(), "re-parse failed: {:?}\n{out}", errs2);
        let out2 = Formatter::format(&prog2);
        assert_eq!(out, out2, "string set literal not idempotent");
    }

    #[test]
    fn fmt_newtype_decl() {
        let src = "newtype Meters = int; let x = Meters(5);";
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(
            out.contains("newtype Meters"),
            "newtype decl must appear: {out}"
        );
    }

    #[test]
    fn fmt_enum_decl() {
        let src = "enum Color { Red, Green, Blue }";
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("enum Color"), "enum must appear: {out}");
    }

    #[test]
    fn fmt_try_catch() {
        let src = "fn f(int x) -> int { try { return x; } catch e { return 0; } }";
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(
            out.contains("try {") || out.contains("try{"),
            "try must appear: {out}"
        );
        assert!(out.contains("catch"), "catch must appear: {out}");
    }

    #[test]
    fn fmt_quantifier_forall() {
        let src = "let ok = forall x in 0..10: x >= 0;";
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("forall"), "forall must appear: {out}");
    }

    #[test]
    fn fmt_prefix_and_infix() {
        let src = "fn f(int x, int y) -> bool { return !x && y > 0; }";
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains('!'), "prefix ! must appear: {out}");
        assert!(out.contains("&&"), "&& must appear: {out}");
    }

    #[test]
    fn fmt_tuple_literal_and_index() {
        let src = "let t = (1, 2, 3); let x = t.0;";
        let (prog, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {:?}", errs);
        let out = Formatter::format(&prog);
        assert!(out.contains("(1"), "tuple must appear: {out}");
    }

    /// RES-4032 (E-E5): idempotence across the example corpus —
    /// `fmt(fmt(x)) == fmt(x)` for every `resilient/examples/*.rz` file
    /// that parses cleanly. This is the TOOLING_QUALITY.md
    /// "Roundtrip Safety" / "Idempotence" acceptance criterion.
    ///
    /// Doubles as a perf sanity check: TOOLING_QUALITY.md sets a
    /// "10K LOC in < 1s" budget for the formatter. The full corpus is
    /// scaled against that budget with slack for slow/loaded runners,
    /// rather than hardcoding an absolute wall-clock limit.
    #[test]
    fn fmt_idempotent_and_within_perf_budget_across_example_corpus() {
        use std::fs;
        use std::time::{Duration, Instant};

        let examples_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
        let mut checked = 0usize;
        let mut total_lines = 0usize;
        let start = Instant::now();

        for entry in fs::read_dir(&examples_dir).expect("read examples/") {
            let entry = entry.expect("readable dir entry");
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("rz") {
                continue;
            }
            let src = fs::read_to_string(&path).expect("read example");
            let (program, errs) = parse(&src);
            if !errs.is_empty() {
                // Some corpus files are intentionally-invalid parse-error
                // regression fixtures; the formatter only promises
                // idempotence on code it accepts in the first place.
                continue;
            }

            let once = Formatter::format(&program);
            let (reparsed, reparse_errs) = parse(&once);
            assert!(
                reparse_errs.is_empty(),
                "{}: formatter output failed to reparse: {:?}",
                path.display(),
                reparse_errs
            );
            let twice = Formatter::format(&reparsed);
            assert_eq!(
                once,
                twice,
                "{}: fmt(fmt(x)) != fmt(x) — formatter is not idempotent",
                path.display()
            );

            checked += 1;
            total_lines += src.lines().count();
        }

        assert!(
            checked > 0,
            "expected at least one parseable example under {}",
            examples_dir.display()
        );

        let elapsed = start.elapsed();
        let budget = Duration::from_secs_f64((total_lines as f64 / 10_000.0).max(1.0) * 2.0);
        assert!(
            elapsed < budget,
            "formatting {checked} example files ({total_lines} lines) took \
             {elapsed:?}, budget {budget:?} (TOOLING_QUALITY.md: 10K LOC / 1s)"
        );
    }
    /// Format `src`, assert the output reparses and is a fixed point, and
    /// return it. Shared by the lossless round-trip regressions below.
    fn fmt_stable(src: &str) -> String {
        let (program, errs) = parse(src);
        assert!(errs.is_empty(), "parse errors: {errs:?}");
        let once = Formatter::format(&program);
        let (reparsed, errs) = parse(&once);
        assert!(errs.is_empty(), "re-parse failed: {errs:?}\n{once}");
        assert_eq!(once, Formatter::format(&reparsed), "not idempotent");
        once
    }

    #[test]
    fn fmt_keeps_function_type_params_and_bounds() {
        let out = fmt_stable(
            "fn id<T>(T x) -> T { return x; }\n\
             fn show<T: Display + Clone, U>(T x, U y) -> T { return x; }\n\
             fn pick<T>(T x) -> T where T: Ord { return x; }",
        );
        assert!(out.contains("fn id<T>(T x) -> T {"), "{out}");
        assert!(
            out.contains("fn show<T: Display + Clone, U>(T x, U y) -> T {"),
            "{out}"
        );
        assert!(out.contains("fn pick<T: Ord>(T x) -> T {"), "{out}");
        let projected = fmt_stable(
            "trait Show { fn show(self) -> string; }\n\
             fn<I: Clone> collect(I it) where I::Item: Show { println(it); }",
        );
        assert!(
            projected.contains("fn collect<I: Clone>(I it) where I::Item: Show {"),
            "{projected}"
        );
    }
    #[test]
    fn fmt_keeps_pub_on_functions_and_structs() {
        let out = fmt_stable(
            "pub fn area(int w, int h) -> int { return w * h; }\n\
             pub struct Point { int x, int y }\n\
             pub struct Pair(int, int);\n\
             fn hidden(int x) -> int { return x; }\n\
             struct Local { int z }",
        );
        assert!(out.contains("pub fn area(int w, int h) -> int {"), "{out}");
        assert!(out.contains("pub struct Point {"), "{out}");
        assert!(out.contains("pub struct Pair(int, int);"), "{out}");
        assert!(out.contains("\nfn hidden("), "{out}");
        assert!(out.contains("\nstruct Local {"), "{out}");
    }
    #[test]
    fn fmt_keeps_default_parameter_values() {
        let out = fmt_stable(
            "fn scale(int x, int factor = 2, string unit = \"mm\") -> int { return x * factor; }\n\
             println(scale(3));",
        );
        assert!(
            out.contains("fn scale(int x, int factor = 2, string unit = \"mm\") -> int {"),
            "{out}"
        );
    }
    #[test]
    fn fmt_keeps_purity_annotations() {
        let out = fmt_stable(
            "@pure fn sq(int x) -> int { return x * x; }\n\
             pure fn cube(int x) -> int { return x * x * x; }\n\
             io fn log(int x) { println(x); }\n\
             fn plain(int x) -> int { return x; }",
        );
        assert!(out.contains("@pure\nfn sq(int x) -> int {"), "{out}");
        assert!(out.contains("pure fn cube(int x) -> int {"), "{out}");
        assert!(out.contains("\nfn log(int x) {"), "{out}");
        assert!(out.contains("\nfn plain(int x) -> int {"), "{out}");
    }
    #[test]
    fn fmt_keeps_fails_and_recovers_to_clauses() {
        let out = fmt_stable(
            "fn read(int addr) -> int requires addr >= 0 fails Timeout, BusError { return addr; }\n\
             fn init(int x) -> int recovers_to: result == 0 { return 0; }\n\
             let f = fn(int x) -> int recovers_to: result == 0 { return 0; };",
        );
        assert!(
            out.contains(
                "fn read(int addr) -> int\n    requires addr >= 0\n    fails Timeout, BusError\n{"
            ),
            "{out}"
        );
        assert!(
            out.contains("fn init(int x) -> int\n    recovers_to: result == 0\n{"),
            "{out}"
        );
        assert_eq!(out.matches("recovers_to: result == 0").count(), 2, "{out}");
    }
    #[test]
    fn fmt_keeps_enum_payloads_and_type_params() {
        let out = fmt_stable(
            "enum Shape { Circle { r: float, label: string }, Pair(int, int), Unit }\n\
             pub enum Either<L, R> { Left(L), Right(R) }\n\
             let s = Shape::Pair(1, 2);",
        );
        assert!(
            out.contains(
                "enum Shape {\n    Circle { r: float, label: string },\n    Pair(int, int),\n    Unit\n}"
            ),
            "{out}"
        );
        assert!(
            out.contains("pub enum Either<L, R> {\n    Left(L),\n    Right(R)\n}"),
            "{out}"
        );
    }
    #[test]
    fn fmt_keeps_trait_signatures_defaults_and_supertraits() {
        let out = fmt_stable(
            "trait Named { fn name(self) -> string; }\n\
             trait Greeter extends Named + Display {\n\
                 type Output;\n\
                 fn greet(self, string prefix, int times) -> string;\n\
                 fn loud(self) -> string { return self.name() + \"!\"; }\n\
                 fn reset(self);\n\
             }",
        );
        assert!(
            out.contains("trait Greeter extends Named + Display {"),
            "{out}"
        );
        assert!(out.contains("    type Output;\n"), "{out}");
        assert!(
            out.contains("    fn greet(self, string prefix, int times) -> string;\n"),
            "{out}"
        );
        assert!(
            out.contains(
                "    fn loud(self) -> string {\n        return self.name() + \"!\";\n    }\n"
            ),
            "{out}"
        );
        assert!(out.contains("    fn reset(self);\n"), "{out}");
    }
    #[test]
    fn fmt_keeps_item_attributes() {
        let out = fmt_stable(
            "#[must_tail_call]\n\
             fn count(int n) -> int { if n <= 0 { return 0; } return count(n - 1); }\n\
             #[no_alloc] #[wcet(100)] fn tick(int x) -> int { return x; }\n\
             @ai_generated fn helper(int x) -> int { return x; }\n\
             fn plain(int x) -> int { return x; }",
        );
        assert!(
            out.contains("#[must_tail_call]\nfn count(int n) -> int {"),
            "{out}"
        );
        assert!(
            out.contains("#[no_alloc]\n#[wcet(100)]\nfn tick(int x) -> int {"),
            "{out}"
        );
        assert!(
            out.contains("@ai_generated\nfn helper(int x) -> int {"),
            "{out}"
        );
        assert!(out.contains("}\n\nfn plain(int x) -> int {"), "{out}");
    }
    #[test]
    fn fmt_block_bodied_match_arm_keeps_comma_on_closing_brace() {
        let out = fmt_stable(
            "fn name(int n) -> string {\n\
                 match n { 0 => { return \"zero\"; } 1 => \"one\", _ => { } };\n\
                 return \"many\";\n\
             }",
        );
        assert!(
            out.contains("        0 => {\n            return \"zero\";\n        },\n"),
            "{out}"
        );
        assert!(out.contains("        1 => \"one\",\n"), "{out}");
        assert!(
            !out.lines().any(|line| line.trim() == ","),
            "stray separator line: {out}"
        );
    }
}
