<div align="center">

<img src="docs/assets/images/logo-full-transparent.png" alt="Resilient" width="520">

### A statically-typed, compiled language built for code that *cannot fail.*

*Self-healing live blocks. Z3-backed contracts. Signed certificates. `no_std` from the metal up.*

[![License: MIT](https://img.shields.io/badge/License-MIT-664bd3.svg?style=flat-square)](LICENSE)
[![Contributions Welcome](https://img.shields.io/badge/contributions-welcome-9b7ff0.svg?style=flat-square)](CONTRIBUTING.md)
[![GitHub Issues](https://img.shields.io/github/issues/EricSpencer00/Resilient?style=flat-square&color=664bd3)](https://github.com/EricSpencer00/Resilient/issues)
[![Docs](https://img.shields.io/badge/docs-ericspencer.us%2FResilient-2d1f60.svg?style=flat-square)](https://ericspencer.us/Resilient/)
[![Toolchain: stable, edition 2024](https://img.shields.io/badge/toolchain-stable%2C%20edition%202024-664bd3.svg?style=flat-square)](.github/workflows/ci.yml)
[![unsafe: audited, not forbidden](https://img.shields.io/badge/unsafe-audited%2C%20not%20forbidden-9b7ff0.svg?style=flat-square)](CLAUDE.md)
[![Formal spec: Lean 4, partial](https://img.shields.io/badge/formal%20spec-Lean%204%2C%20partial-2d1f60.svg?style=flat-square)](docs/LEAN_SPEC.md)
[![Backends: interp + VM + JIT](https://img.shields.io/badge/backends-interp%20%2B%20VM%20%2B%20JIT-664bd3.svg?style=flat-square)](benchmarks/RESULTS.md)
[![Deps: locked, 322 crates](https://img.shields.io/badge/deps-locked%2C%20322%20crates-9b7ff0.svg?style=flat-square)](Cargo.lock)
<!-- Dep count = `grep -c '^\[\[package\]\]' Cargo.lock`, i.e. every locked
     package across the whole workspace including optional features. Refresh
     it with that command; do not eyeball it. For the default-feature build
     alone the number is far smaller (`cargo tree -e normal` ≈ 64). -->


[**📖 Docs**](https://ericspencer.us/Resilient/) &nbsp;·&nbsp;
[**🛝 Playground**](https://ericspencer.us/Resilient/playground/) &nbsp;·&nbsp;
[**🚀 Get Started**](https://ericspencer.us/Resilient/getting-started) &nbsp;·&nbsp;
[**🧭 Philosophy**](https://ericspencer.us/Resilient/philosophy) &nbsp;·&nbsp;
[**⚡ Performance**](https://ericspencer.us/Resilient/performance) &nbsp;·&nbsp;
[**🧠 Memory Model**](https://ericspencer.us/Resilient/memory-model) &nbsp;·&nbsp;
[**🩺 Examples**](https://github.com/EricSpencer00/Resilient-examples) &nbsp;·&nbsp;
[**🤝 Contributing**](CONTRIBUTING.md)

</div>

---

## What problem does Resilient solve?

Firmware for pacemakers, infusion pumps, brake controllers and flight
computers is still mostly written in C. One unchecked divide or
out-of-range value can stop the device, a transient sensor or memory
glitch can crash it, and showing that the code is correct takes a stack
of separate tools and a lot of manual review.

Resilient builds those safeguards into the language. You state what each
function requires and guarantees, the compiler proves what it can before
the code ever runs, the runtime recovers from faults instead of halting,
and the same code cross-compiles to bare-metal microcontrollers.

### Highlights

- **Contracts checked at compile time.** Write `requires` / `ensures` on
  any function. `rz --typecheck` rejects a call that would break a
  contract before the program runs, and Z3 (statically linked into the
  release binaries) proves the harder cases. Anything it cannot prove
  stays as a runtime check.
- **Self-healing `live { }` blocks.** When code inside a live block
  faults, the runtime restores the last known-good state and retries,
  with optional backoff and time limits, instead of crashing.
- **Built for bare metal.** The `#![no_std]` runtime uses no heap by
  default and is cross-compiled in CI for Cortex-M4F, Cortex-M0 and
  32-bit RISC-V, with a 64 KiB code-size budget on the Cortex-M demo.
- **Proofs you can check without trusting the compiler.** Each
  discharged obligation can be exported as an SMT-LIB2 certificate,
  optionally Ed25519-signed, that anyone can re-verify with stock Z3.
- **Three backends, one language.** A tree-walking interpreter, a
  bytecode VM, and a Cranelift JIT that runs `fib(25)` within about
  1.4× of native Rust ([benchmarks](benchmarks/RESULTS.md)).
- **Tooling you can use today.** The `rz` CLI, a REPL, a formatter, an
  LSP server with a VS Code extension, a browser playground, 600+
  example programs, and full demo projects (pacemaker, infusion pump,
  ABS brake controller) in
  [Resilient-examples](https://github.com/EricSpencer00/Resilient-examples).

### At a glance

```rust
// A sensor that fails twice before it gives a good reading.
fn read_sensor() -> int {
    if live_retries() < 2 {
        assert(false, "transient sensor fault");
    }
    return 512;
}

// The compiler rejects any call it can prove passes a zero divisor.
fn scale(int raw, int divisor) -> int
    requires divisor != 0
{
    return raw / divisor;
}

fn main() {
    // On a fault, roll back and retry instead of crashing.
    live {
        let raw = read_sensor();
        println("reading = " + scale(raw, 4));
    }
    return 0;
}
main();
```

`rz --typecheck sensor.rz` recovers from both faults and prints
`reading = 128`. Change `scale(raw, 4)` to `scale(raw, 0)` and the
program never runs:

```
Type error: sensor.rz:20:37: Contract violation: call to fn scale would fail `requires` clause at compile time
```

Compare it to [Rust embedded](https://ericspencer.us/Resilient/compare/rust-vs-resilient), [Ada / SPARK](https://ericspencer.us/Resilient/compare/ada-spark-vs-resilient), and [MISRA C](https://ericspencer.us/Resilient/compare/misra-c-vs-resilient), or read the [DO-178C](https://ericspencer.us/Resilient/standards/do-178c), [ISO 26262](https://ericspencer.us/Resilient/standards/iso-26262), and [IEC 62304](https://ericspencer.us/Resilient/standards/iec-62304) standards mappings.

> **Resilient is open source under the MIT license, and contributions from humans *and* AI agents are first-class.**

## Try it in 60 seconds

```bash
git clone https://github.com/EricSpencer00/Resilient.git
cd Resilient
cargo build --manifest-path resilient/Cargo.toml      # stable Rust 1.85+, no other deps

cat > hello.rz <<'EOF'
fn main() {
    println("Hello, Resilient!");
    return 0;
}
main();
EOF

./resilient/target/debug/rz hello.rz
```

Expect **warnings on a program this small — that is the language working, not an error**:

```
hello.rz:0:0: warning[resilience]: `main` scores 28/100 (F — few annotation signals)
                                   — add `requires`/`ensures` contracts to improve resilience
hello.rz:0:0: warning[mutation]: 2/2 mutation site(s) (100%) are in functions with no
                                 contracts — the Z3 verifier cannot kill them
Hello, Resilient!
```

The advisory score counts annotations and structural signals. An uncontracted
`main` scores an F; adding a contract can raise the score without proving that
the contract is correct or complete. It does not infer who wrote the code.
Nothing here needs Z3 installed — [SMT-backed verification](#smt-backed-verification-optional)
is optional and supplies separate, scoped evidence. See the
[assurance provisions](docs/ASSURANCE_PROVISIONS.md).

**Want to help?** [Good first issues][gfi] are scoped to a single file with a
reproduction and acceptance criteria, and [CONTRIBUTING.md](CONTRIBUTING.md)
opens with a human-sized path (clone → test → branch → PR). Contributions from
humans *and* AI agents are first-class.

[gfi]: https://github.com/EricSpencer00/Resilient/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22

## Trust model

Resilient treats AI-written code as **untrusted input** to a trusted
verifier — not as a participant in the proof. The compiler, Z3, and TLA+
re-derive every safety claim from the typed AST; nothing the LLM asserts
in a comment or message is taken at face value.

In short: the LLM is a *client* of the type system, not the prover.

- **[STRUCTURAL_ENFORCEMENT.md](docs/STRUCTURAL_ENFORCEMENT.md)** —
  the boundary, what's structural, what's external, what we trust.
- **[EXPRESSIBLE_INVALID_STATES.md](docs/EXPRESSIBLE_INVALID_STATES.md)** —
  the public registry of what Resilient *cannot yet* prevent
  structurally, with a closing ticket per gap.
- **[VERIFICATION_LIMITS.md](docs/VERIFICATION_LIMITS.md)** —
  RES-202: where verification's guarantees end and real-world
  uncertainty begins.

If you've read a critique that says "this is just self-consistency, not
safety," start with the first link.

## Core Philosophy

Resilient is a statically-typed, compiled programming language designed from the ground up for extreme reliability in embedded and safety-critical systems. Its core philosophy is built on three pillars:

### Resilience
Failures are inevitable. Resilient treats them as expected events, not exceptions. The language provides built-in mechanisms for code to "self-heal" and continue execution, ensuring the system never enters a non-functional state.

### Verifiability
It shouldn't just work; it must be provably correct. Resilient integrates concepts from formal methods to allow developers to define and verify system invariants at compile time.

### Simplicity
The syntax is designed to be minimal and unambiguous, reducing the cognitive load on the developer and minimizing the surface area for bugs.

## Target Applications

- **Automotive**: Engine control units (ECUs), autonomous driving systems, braking systems.
- **Aerospace**: Flight control systems, drone autopilots.
- **Industrial Automation**: Robotic arms, safety controllers on manufacturing lines.
- **Medical Devices**: Infusion pumps, monitoring equipment.

## Safety Standards

Resilient is not a certified tool and does not claim DO-178C,
ISO 26262, or IEC 61508 conformance — tool qualification is a
multi-year effort that has not started. What the language does
provide is a set of features (formal contracts, re-verifiable
SMT-LIB2 certificates, signed manifests, `static-only` heap
enforcement, ASCII-only identifiers, deterministic execution)
that map directly to specific objectives in each standard and
reduce the evidence burden on the integrator. See the
[Certification and Safety Standards](https://ericspencer.us/Resilient/certification)
page for the concrete objective-by-objective mapping and the
honest list of gaps.

## Where Resilient stands — the capability matrix

Most language comparisons are opinion dressed up as a scorecard. This one
isn't. Every cell answers a single **factual, checkable** question — *where
does this capability live for this language?* — on a four-tier ladder from
`●` **Core** (guaranteed by the language definition) down to `·` **None**.
Fifty languages, fifty capabilities, no star ratings.

<div align="center">
<a href="docs/compare/language-matrix.md">
<img src="docs/compare/language-matrix.svg" alt="Resilient compared with 49 other languages across 50 capabilities" width="920">
</a>
</div>

**How to read it:** darker = more native.
`● Core` · `◐ Standard` (official opt-in tooling) ·
`○ Ecosystem` (third-party only) · `· None`. Every rating is pinned to a
written rule for that capability, so any cell is falsifiable —
[see the methodology and the eight themed tables →](docs/compare/language-matrix.md).

Across all 50 capabilities Resilient rates **39 Core / 3 Standard /
3 Ecosystem / 5 None** — dense in verification, memory- and embedded-safety,
fault handling, and AI-code provenance, and **honestly weakest on ecosystem
maturity**: a single young implementation, a nascent registry, no qualified
toolchain, and no field track record yet. Those gaps are facts about the
language's age, not its design.

## Key Features

### Compile-Time String Interning

String literals are automatically deduplicated at compile time, reducing binary size by 5-30% for string-heavy programs and enabling O(1) string equality checks. See [docs/STRING_INTERNING.md](docs/STRING_INTERNING.md) for details.

### The "Live" Block: Self-Healing Code

The cornerstone of Resilient is the live block. Any code within a live block is supervised by the Resilient runtime. If a recoverable error occurs within this block, the runtime will not panic or halt. Instead, it will reset the state of the block to its last known-good state and re-execute it.

```
// Example of a live block that handles division by zero
live {
    let result = 100 / user_input;
    println("Result: " + result);
}
```

### Formal Methods Lite: Invariants with assert

For the MVP, we introduce a simple form of formal verification using an enhanced assert macro. These assertions define critical system invariants—conditions that must always be true.

```
// System invariant that must not be violated
assert(fuel_level >= 0, "Fuel level cannot be negative");
```

### Static Type Checking

Resilient includes static type checking to catch type errors before runtime. This helps prevent common errors and ensures more reliable code.

```
// Function with typed parameters
fn calculate_velocity(float distance, float time) {
    return distance / time;
}
```

### Improved Error Handling

Resilient provides detailed error messages and has sophisticated error recovery mechanisms, especially within live blocks.

### What Evidence Supports This Code? — The Resilience Pipeline

Agent-written code can be excellent; human authorship does not guarantee quality.
These passes help identify missing signals and review work. Assurance also needs
evidence that the specification captures the intended requirements, the
implementation conforms, and checks cover the properties that matter. A faithful
implementation of a wrong or incomplete spec can still fail its users.

| Pass | What it tells you |
|------|------------------|
| `vibe_debt` | Percentage of missing contract, effect-annotation and call-reference signals; an annotation heuristic |
| `resilience_score` | Grades weighted contract declarations, purity, `live` blocks, call references and body size; a review aid |
| `contract_inference` | Automatically infers `requires`/`ensures` from the function body (division by zero, index bounds, single-return expressions) |
| `behavioral_fingerprint` | Hashes selected contract, signature and recovery metadata; detects changes to that surface, not arbitrary body behavior |
| `anti_regression` | `#[stable(since="1.0", behavior="<digest>")]` — hard compile error if the fingerprint differs from the locked value; body-behavior preservation needs separate checks |
| `semantic_regression` | Diffs contract counts and `fails` variants between versions; any weakening is a hard error |
| `semver_behavior` | Classifies a diff as MAJOR, MINOR, or PATCH based on behavioral evidence — not just API surface |
| `blame_attribution` | Builds a callee→caller blame map so you know exactly which caller introduced the fault |
| `crash_only_cert` | `#[crash_only_cert]` — certifies a function only exits via `Ok`/`Err`/`result`, never partially |
| `no_panic_cert` | `#[no_panic]` — certifies absence of `unwrap`/`expect`/`panic`/`todo` in a function |

Run `rz --infer-contracts my_file.rz` to get contract suggestions for any function that lacks them.

Review inferred contracts against requirements: code and inferred specs can share
a mistake. Neither an advisory grade nor a passing TLC model establishes all
requirements or implementation correctness. See
[From Requirements to Assurance](docs/ASSURANCE_PROVISIONS.md) for a concrete
progress-property example and review checklist, including TLA+ refinement and
implementation-conformance evidence.

### AI-Aware Type System

The `--ai-threats` pass flags syntactic patterns worth reviewing in code from any
author. These patterns do not identify AI authorship or establish that a function
is incorrect; absence of a warning does not establish correctness:

| Pattern | What it catches |
|---------|----------------|
| `OffByOne` | `i <= len(arr)` — closes off the wrong end of a half-open range |
| `MissedElse` | `if cond { return X; } CODE` — implicit fall-through with no `else` |
| `SwallowedError` | `catch { }` — empty handler silently consumes errors |
| `MagicNumber` | numeric literal > 1 outside a recognised "small constant" context |
| `CopyPasteBlock` | two structurally-identical statement sequences within one fn |
| `UnboundedLoop` | `while true { ... }` with no `break` reachable |
| `GhostHandler` | error handler whose body is just a `println` or trivial `return` |
| `HallucinatedIdent` | call to an identifier 1–2 edits away from a known builtin |
| `NestedConditional` | three or more nested `if`-conditionals — flatten with `match` |
| `SilentSwallow` | `try` body that fails, `catch` arm that returns a literal |

Run `rz --ai-threats my_file.rz` for an advisory report, or annotate a function with `#[ai_review_required]` to make every threat in its body a hard compile error. See [docs/AI_THREAT_MODEL.md](docs/AI_THREAT_MODEL.md).

### Lean-Proven Semantics

Resilient ships its own operational semantics in Lean 4 at [`resilient/lean-spec/`](resilient/lean-spec/). For pure-arithmetic functions the compiler can emit a per-function Lean theorem stating that the AST means exactly what `eval` says it means:

```bash
rz --emit-lean-spec=double my_file.rz > lean-spec/Resilient/Generated/Double.lean
cd lean-spec && lake build
```

Three theorems are proven up-front: `eval_int_lit_id`, `eval_add_comm`, `eval_const_fold_sound`. Each subsequent compiler optimisation pass can be discharged against the same `eval` relation. CompCert exists for C; **no embedded-targeted language has this**. See [docs/LEAN_SPEC.md](docs/LEAN_SPEC.md).

## Getting Started

The shipped CLI is **`rz`** — short for Resilient, matches the `.rz` source extension.

### Install

Pick the path that matches what you have. Each leaves `rz` on `$PATH`.

#### One-liner (recommended)

Downloads Resilient 1.2.0 into `~/.rz/bin/rz` (no sudo needed):

```bash
curl -fsSL https://github.com/EricSpencer00/Resilient/releases/download/v1.2.0/install.sh | bash
```

Or use the versioned website URL:

```bash
curl -fsSL https://ericspencer.us/Resilient/v1.2.0 | bash
```

The installer verifies the release checksum and configures your shell automatically.
Open a new terminal to use `rz` if it is not already on your current PATH.
Pin a version with `RZ_VERSION=v1.2.0 …`. The installer supports releases with published `SHA256SUMS`; older releases without checksums are not supported.

#### Pre-built binaries

Grab the archive matching your platform from the
[releases page](https://github.com/EricSpencer00/Resilient/releases),
extract `rz`, and put it on `PATH`:

```bash
TAG=v1.2.0  # see the releases page for the latest
TARGET=aarch64-apple-darwin  # or x86_64-apple-darwin / *-unknown-linux-gnu
curl -fSL "https://github.com/EricSpencer00/Resilient/releases/download/${TAG}/rz-${TAG}-${TARGET}.tar.gz" \
    | tar xz -C /usr/local/bin
rz --version
```

**Z3 in the box:** all four Resilient 1.2.0 archives include statically linked Z3 and are built on native runners. No separate Z3 installation is needed for supported contract verification.

| Target | Native build | Z3 static-linked |
|---|---|---|
| `x86_64-unknown-linux-gnu` | Linux x86_64 | Yes |
| `aarch64-unknown-linux-gnu` | Linux arm64 | Yes |
| `aarch64-apple-darwin` | macOS arm64 | Yes |
| `x86_64-apple-darwin` | macOS x86_64 | Yes |

The release manifests record each executable's features, hashes and runtime dependencies. These archives still use the platform's system runtime libraries.

**LSP in the box (RES-4002):** every pre-built release binary, on all
four targets, ships with `--features lsp` — `rz --lsp` works
out of the box for editor integration (the VS Code extension,
`lspconfig`, etc.), no source rebuild required. This adds
~2.4 MB to the binary (`tower-lsp` + `tokio`'s transitive dep tree);
CI verifies each released binary actually answers an `initialize`
handshake via `scripts/release-lsp-smoke-test.sh`. The `cargo install
--path resilient` / `cargo build` path below still defaults to
`lsp` **off** — pass `--features lsp` explicitly for a from-source
build with editor support.

#### From source via cargo install

If you have Rust installed:

```bash
git clone https://github.com/EricSpencer00/Resilient.git
cd Resilient
cargo install --path resilient
rz --version
```

This puts `rz` in `~/.cargo/bin/rz` (already on `PATH` if cargo is configured
normally). Add `--features z3` for SMT-backed verification (requires
`brew install z3` or `apt-get install libz3-dev`), or `--features lsp`
for editor integration (`rz --lsp`) — both are off by default for a
from-source build to keep the fast path free of their dependency trees.
Pre-built release binaries (above) ship with `lsp` on already.

### Feature tiers

The project intentionally separates feature surfaces:

- **Stable:** Supported for scripts and CI on the default build.
- **Backend-limited:** Stable when the named backend/build feature is present;
  unavailable builds print a rebuild hint. Examples include `--jit`
  (`--features jit`), `--lsp` (`--features lsp`), and SMT-backed modes
  (`--features z3`, `--z3`).
- **Experimental:** User-facing, but policy/output may still evolve. Examples
  include `--ai-threats` and `--dump-ast-json`.

#### Docker (RES-203)

A prebuilt image is published to GitHub Container Registry on every
tagged release. Pull + run without installing Rust:

```bash
docker run --rm ghcr.io/ericspencer00/resilient:latest --help

# Run a source file by mounting it in:
docker run --rm -v "$PWD":/work -w /work \
    ghcr.io/ericspencer00/resilient:latest resilient/examples/hello.rz
```

The image is multi-arch (linux/amd64 + linux/arm64), built from `Dockerfile`
at repo root. Ships with the `--features z3` build so the SMT-backed
verifier works out of the box. Runs as an unprivileged `resilient` user
(UID 1001) — mount working directories with matching permissions if you
want the binary to write certificates / artifacts back.

### Hello, Resilient

```bash
cat > hello.rz <<'EOF'
fn main() {
    println("Hello, Resilient!");
    return 0;
}
main();
EOF

rz hello.rz
# Hello, Resilient!
```

### Running an example

The repo's `resilient/examples/` directory has 600+ working programs:

```bash
rz resilient/examples/sensor_monitor.rz

# With static type checking
rz --typecheck resilient/examples/sensor_monitor.rz

# With verification audit (shows static-vs-runtime contract coverage)
rz --audit resilient/examples/sensor_monitor.rz
```

For full mission-critical project demos — pacemaker, infusion pump, ABS
brake controller, traffic-light interlock, reactor coolant monitor, CAN
bus parser — see the dedicated companion repo:

➜ **[EricSpencer00/Resilient-examples](https://github.com/EricSpencer00/Resilient-examples)**

Each project there is a small, runnable program with its own README
explaining the safety property, the language features it exercises,
and the limitations or follow-up tickets.

### Running the REPL

Run `rz` with no file argument to start the REPL, or use `rz repl`
as an explicit alias if you prefer to spell it out.

```bash
rz
rz repl
```

### Building from source without installing

If you'd rather not install — typical contributor workflow:

```bash
cargo build --release --manifest-path resilient/Cargo.toml
./resilient/target/release/rz resilient/examples/hello.rz
```

### SMT-backed verification (optional)

Resilient ships with a hand-rolled contract verifier that handles
constant folding, let-binding propagation, control-flow assumptions,
and inter-procedural chaining. For contracts beyond that subset
(e.g. universal tautologies like `x + 0 == x`), build with the
optional `z3` feature to get full SMT-backed proofs:

```bash
# macOS:  brew install z3
# Linux:  sudo apt-get install libz3-dev z3
rz --audit prog.rz   # SMT proofs require a binary built with --features z3
```

If you're on `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, or
`aarch64-apple-darwin`, the pre-built release binary already has Z3
statically linked in (see "Pre-built binaries" above) — skip the
`apt-get`/`brew` step and `cargo install --path resilient` entirely.

The audit report tags clauses proven by Z3 separately so users can
see what the SMT layer added.

### Verification certificates (RES-071)

Once Z3 has discharged a contract obligation, you can ask the driver
to dump the proof as an SMT-LIB2 file so a downstream consumer can
re-verify it under their own solver — without trusting the Resilient
binary:

```bash
rz --emit-certificate ./certs resilient/examples/cert_demo.rz   # requires a --features z3 build
```

One file is written per discharged obligation:
`./certs/<fn_name>__<kind>__<idx>.smt2`. Each file is self-contained
(declares every free variable, pins call-site bindings, asserts the
negated goal, ends with `(check-sat)`). Feed it to stock Z3:

```bash
z3 -smt2 ./certs/ident_round__decl__0.smt2
# unsat        ← the proof: negation is unsatisfiable, so the original holds
```

Implies `--typecheck`. Default builds report a `Backend-limited:`
rebuild hint instead of emitting certificates.

#### Signed certificates (RES-194)

Pass `--sign-cert <path-to-ed25519-private-key.pem>` alongside
`--emit-certificate <dir>` to write a 64-byte Ed25519 signature to
`<dir>/cert.sig`. The signed payload is the byte-for-byte
concatenation of the `.smt2` files in the directory (sorted by
filename, joined with `\n`); the signature binds the certificate
set to the signer's key. Requires a `--features z3` build.

```bash
# Sign during emit:
rz -t --emit-certificate ./certs --sign-cert ~/.resilient-priv.pem resilient/examples/sensor_monitor.rz

# Verify against the binary's embedded public key (requires --features z3):
rz verify-cert ./certs

# Or against a custom public key (e.g. a rotated / test key):
rz verify-cert ./certs --pubkey ./trusted-pub.pem
```

Exit codes from `verify-cert`: `0` = valid signature, `1` =
tampered / wrong key, `2` = usage error (missing directory, etc.).

The committed public key lives at `resilient/src/cert_key.pem` and
is baked into the binary via `include_str!`. Key management (the
corresponding private key + rotation) is a human concern — the
signing key is NOT committed. See the ticket's Notes for the
rotation-follow-up plan.

The PEM format is a minimal `-----BEGIN ED25519 {PUBLIC,PRIVATE}
KEY-----` envelope around 64 hex chars (32 raw bytes). A tiny
helper is provided inside the `cert_sign` module; external tools
that want to generate a compatible keypair can use any Ed25519
library and format the output identically.

#### Certificate manifest (RES-195)

Every `--emit-certificate <dir>` run also writes a
`manifest.json` index:

```json
{
  "program": "fib.rz",
  "obligations": [
    {
      "fn": "fib",
      "kind": "ensures",
      "idx": 0,
      "cert": "fib__ensures__0.smt2",
      "sha256": "<64 hex>",
      "sig": "<128 hex>"
    }
  ]
}
```

- `sha256` is always present and always over the `.smt2` file's
  bytes — consumers can detect tampering without holding any
  cryptographic key.
- `sig` is present only when `--sign-cert` was passed; it's an
  Ed25519 signature over THIS cert's bytes (not the batch). The
  top-level `cert.sig` from RES-194 still covers the whole
  payload — both are written on signed runs so either can be
  used for verification.

The `verify-all` subcommand re-checks every obligation. It requires
a `--features z3` build; default builds report a `Backend-limited:`
rebuild hint.

```bash
# Fast cryptographic-only pass:
rz verify-all ./certs

# With a custom public key (for rotated / test keys):
rz verify-all ./certs --pubkey ./trusted-pub.pem

# Extra: re-run Z3 on each cert (if the `z3` binary is on PATH):
rz verify-all ./certs --z3
```

Output is a one-row-per-obligation table with `sha256`/`sig`/`z3`
columns (`ok`, `FAIL`, `-` = skipped). Exit 0 iff every checked
cell passes; exit 1 on any failure or missing file; exit 2 on
usage errors. Without `--z3`, the column is skipped — the
cryptographic checks alone are a strong regression signal.

### Embedded runtime (RES-075 + RES-097 + RES-098)

The sibling `resilient-runtime/` crate carves out the value layer
+ core ops in a `#![no_std]`-compatible form, ready for a
Cortex-M class MCU. RES-075 Phase A shipped the alloc-free
`Value::Int`/`Value::Bool` types; RES-097 verified the
cross-compile; RES-098 added an opt-in `alloc` feature for
`Value::Float` (always available — stack-only) and `Value::String`
(behind the feature).

```bash
# Host build, default features (alloc-free) — 11 unit tests
cd resilient-runtime
cargo build
cargo test

# Host build with alloc — 14 unit tests (adds Float + String coverage)
cargo build --features alloc
cargo test  --features alloc
```

#### Verified cross-compile

`resilient-runtime` builds for the `thumbv7em-none-eabihf` target
(Cortex-M4F class MCU) in both feature configs:

```bash
rustup target add thumbv7em-none-eabihf

# Default (alloc-free) — Cortex-M4F has native i64 instruction
# support, no compiler_builtins shim needed.
cargo build --target thumbv7em-none-eabihf
cargo clippy --target thumbv7em-none-eabihf -- -D warnings

# With --features alloc, embedded-alloc 0.5 is pulled in.
# The lib does NOT pick a #[global_allocator] — that's the
# binary's responsibility (LlffHeap from embedded-alloc is the
# common choice for Cortex-M).
cargo build --target thumbv7em-none-eabihf --features alloc
cargo clippy --target thumbv7em-none-eabihf --features alloc -- -D warnings
```

Embedded users wire the allocator in their binary's `main()`:

```rust
use embedded_alloc::LlffHeap as Heap;
#[global_allocator]
static HEAP: Heap = Heap::empty();

fn main() -> ! {
    // initialize HEAP with a fixed-size memory pool, then use
    // resilient_runtime::Value::String / Float freely.
    loop {}
}
```

The root Cargo workspace keeps `resilient/`, `resilient-runtime/`,
and `resilient-span/` as separate packages while sharing profile
settings and a single target directory. `resilient-runtime/` remains
the no-std runtime package that embedded applications can depend on
directly.

See [`resilient-runtime-cortex-m-demo/`](resilient-runtime-cortex-m-demo/)
for a buildable example that links the runtime with an
`embedded-alloc` global allocator on Cortex-M4F (RES-101). Run
`scripts/build_cortex_m_demo.sh` from the repo root to verify the
cross-compile; the demo is a build check, not a runtime
demonstration.

#### Sink abstraction for `println` (RES-180)

The runtime exposes a tiny `sink::Sink` trait — one method,
`write_str(&mut self, s: &str) -> Result<(), SinkErr>` — plus
a global `sink::println` / `sink::print` routed through the
currently-installed sink. Users wire a sink once at program
start with `sink::set_sink(&mut their_sink)`; subsequent
`println` calls thread text through it. On embedded this is
typically a UART / semihosting / ring-buffer writer; for tests
a memory-backed `BufSink` captures output for assertions.

Optional `std-sink` feature exports a `StdoutSink` convenience
type that forwards to `std::io::stdout()` for users who want
the old std-host behavior without rolling their own:

```rust
use resilient_runtime::sink::{set_sink, StdoutSink};
static mut STDOUT_SINK: StdoutSink = StdoutSink;
fn main() {
    unsafe { set_sink(&mut STDOUT_SINK); }
    resilient_runtime::sink::println("hello from the runtime").unwrap();
}
```

The core Sink / print / println surface is always available
— no feature flag needed. `StdoutSink` sits behind `std-sink`
because it pulls in `std`, which is incompatible with
`no_std` embedded deployments.

Thread-safety: the global sink pointer is held in an
`UnsafeCell` wrapped in a `Sync` newtype. Sound for embedded
bare-metal (single-core / single-thread). Tests serialize
via a shared `SINK_TEST_LOCK` (same pattern as RES-150's RNG
lock). Multi-threaded embedded use would need a
`critical-section` crate or a `spin::Mutex` — left for a
follow-up when the use case appears.

#### Code-size budget (RES-179)

CI runs `cargo bloat` against the release Cortex-M4F demo on
every push + PR via the `size-gate` workflow. The gate fails
if the `.text` section exceeds **64 KiB** (overridable via the
`SIZE_BUDGET_KIB` env var in `.github/workflows/size_gate.yml`).

Current measurement (release, `thumbv7em-none-eabihf`):

| Section | Size       | % of budget |
| ------- | ---------- | ----------- |
| `.text` | **2.3 KiB** (~2 355 bytes) | **3.6 %** |

Plenty of headroom — the budget is deliberately generous per the
ticket Notes; tighten in a follow-up once we have a stable
baseline across releases. The top .text contributors today are
`compiler_builtins::mem::memcpy` (~31 %), the demo's own `main`
(~21 %), and `embedded_alloc`'s `dealloc` / `alloc` wrappers
(~12 % / ~11 % respectively) — everything else is single-digit
bytes.

Run locally:

```bash
scripts/check_size_budget.sh                     # default 64 KiB
SIZE_BUDGET_KIB=32 scripts/check_size_budget.sh  # tighter budget
```

The script prints `cargo bloat`'s top-20 symbol table either
way, so a failing run attributes the regression without needing
to re-run anything.

#### `--features static-only` (RES-178)

For safety-critical projects that forbid dynamic allocation
entirely, the runtime crate exposes a mutually-exclusive
`static-only` feature. Under it, the reduced `Value` surface is:

| feature flags             | Value::Int | Value::Bool | Value::Float | Value::String |
| ------------------------- | :--------: | :---------: | :----------: | :-----------: |
| (default)                 | ✅         | ✅          | ✅           | ✕             |
| `--features alloc`        | ✅         | ✅          | ✅           | ✅            |
| `--features static-only`  | ✅         | ✅          | ✅           | ✕             |
| `alloc + static-only`     | *build fails: `compile_error!`* |

`static-only` is an assertion, not an enabler: setting it makes
any attempt to add a heap-bearing Value variant without
feature-gating it fail the build. The existing
`#[cfg(feature = "alloc")]` gates around `Value::String` (and
their future cousins for Array/Map when those land here) already
provide structural enforcement; `static-only` adds the intent
contract + the explicit mutex.

```bash
cd resilient-runtime
# Alloc-free build (same as default — feature is assertive).
cargo build --features static-only
cargo test  --features static-only     # 13 tests
# Prove the mutex:
cargo build --features "alloc static-only"   # compile_error!
```

The `resilient/` CLI crate is NOT built with `static-only` — the
compiler itself needs alloc. The feature is runtime-only.

#### Cortex-M0 / M0+ / M1 thumbv6m (RES-177)

The Armv6-M lower-end (Cortex-M0 class, e.g. RP2040's dual-M0+
cores or STM32F0) is the watch target for "did anything pull
in a dep that assumes M4F-only features?" — no FPU, no 32-bit
atomics, no DSP extensions. The runtime today uses **no
atomics** anywhere (RES-141's telemetry counters live in the
`resilient` CLI binary, not in `resilient-runtime`), so the
ticket's `#[cfg(target_has_atomic = "32")]` gating isn't
triggered today; the CI gate will catch any future regression
the moment a dep tries to pull in `AtomicU32`.

```bash
rustup target add thumbv6m-none-eabi
cd resilient-runtime
cargo build --target thumbv6m-none-eabi
cargo build --target thumbv6m-none-eabi --features alloc
cargo clippy --target thumbv6m-none-eabi -- -D warnings
```

`scripts/build_cortex_m0.sh` is the one-shot equivalent. The
`alloc` feature builds clean (embedded-alloc + linked_list_allocator
+ critical-section's M0 single-core backend all link). `Value::Float(f64)`
also compiles (soft-float via libgcc), but floats are slow on M0
— the ISA has no FPU, so every float op is a runtime library call.
Avoid floats on M0 when you can; stick to `Value::Int(i64)`.

#### RISC-V rv32imac (RES-176)

The runtime also cross-compiles to
`riscv32imac-unknown-none-elf` — the baseline ISA for HiFive,
GD32V, and ESP32-C3 class chips. Both the default (alloc-free)
and `alloc` feature sets build clean, and `embedded-alloc`'s
`linked_list_allocator` backend works on RISC-V without target
overrides.

```bash
rustup target add riscv32imac-unknown-none-elf
cd resilient-runtime
cargo build --target riscv32imac-unknown-none-elf
cargo build --target riscv32imac-unknown-none-elf --features alloc
cargo clippy --target riscv32imac-unknown-none-elf -- -D warnings
```

Run `scripts/build_riscv32.sh` from the repo root to execute all
three steps in one shot. CI gates the RISC-V build via the
`embedded` workflow (`.github/workflows/embedded.yml`) alongside
the Cortex-M job.

There's no separate RISC-V demo crate yet — one embedded demo
(RES-101's Cortex-M4F) is enough to exercise the `#[global_allocator]`
wiring; adding a second target would multiply maintenance for
zero new coverage.

### Available Examples

All in `resilient/examples/`. Each ships with a `.expected.txt`
sidecar so the smoke tests can verify they still produce the
documented output.

- `hello.rz` — `println("Hello, world!");`
- `minimal.rz` — smallest working program with a top-level return
- `int_math.rz` — arithmetic + integer operators
- `sensor_monitor.rz` — `live { }` block reading a synthetic sensor
- `self_healing.rz` — recovery after a transient error inside a live block
- `nested_array_demo.rz` — multi-dimensional array indexing/assignment
- `cert_demo.rz` — minimal program whose contract Z3 can discharge,
  used by `--emit-certificate` (RES-071)
- `imports_demo/` — multi-file import resolution
- `file_io_demo.rz` — round-trip through `file_read` / `file_write`
  (RES-143)

**Safety considerations for `file_read` / `file_write` (RES-143):**
the CLI has ambient filesystem authority and these builtins inherit
it with no sandboxing. Run untrusted Resilient programs inside a
chroot or container if you care about what they can touch. The
`resilient-runtime` sibling crate (used by embedded targets) has no
builtins table and therefore no file I/O surface — it stays
no_std-clean.

### Debugging

`--dump-tokens <file>` prints the lexer's token stream — one
`line:col Kind("lexeme")` per line, ending with `Eof` — and
exits. Useful when a parser error points at a mystery token and
you want to see what the scanner actually emitted, without
editing source (RES-112). Mutually exclusive with `--lsp`.

```sh
rz --dump-tokens resilient/examples/hello.rz
# 2:1  Function("fn")
# 2:4  Identifier("main")("main")
# 2:8  LeftParen("(")
# ...
# 6:1  Eof("")
```

`--dump-chunks <file>` compiles the program to VM bytecode and
prints a human-readable disassembly of every chunk — `main` plus
each user function — with constants, per-op offset/line/opname
columns, and absolute jump targets (RES-173). The output reflects
the RES-172 peephole pass, so what you see is what runs.

```sh
rz --dump-chunks resilient/examples/hello.rz
# === main ===
# constants:
#   const[0] = "Hello, Resilient world!"
# code:
#   0000  L2   Const 0      ; const[0] = "Hello, Resilient world!"
#   0001  L2   Call 0       ; -> println
#   0002  L2   Return
```

Mutually exclusive with `--dump-tokens` and `--lsp`. The output
format is stable — external tools are welcome to parse it; the
disassembler module comment documents the exact column contract.

### Formatter

`rz fmt <file>` pretty-prints a Resilient source file in
canonical style (4-space indent, brace-on-same-line, contracts
indented under the function signature). By default it prints to
stdout; pass `--in-place` to overwrite the file.

```bash
rz fmt resilient/examples/hello.rz    # print to stdout
rz fmt --in-place resilient/examples/hello.rz  # overwrite
```

The formatter refuses to touch input with parse errors (exits 1).
It is a structural round-trip — comments are not preserved today;
only run it on code you're willing to re-attach comments to by
hand. See [Tooling Reference](https://ericspencer.us/Resilient/tooling#formatter)
for the full contract.

### REPL Commands

- `help` - Show help message
- `exit` - Exit the REPL
- `clear` - Clear the screen
- `examples` - Show example code snippets
- `typecheck` - Toggle type checking

### Randomness (RES-150)

The `random_int(lo, hi)` and `random_float()` builtins are backed
by **SplitMix64**, a tiny deterministic PRNG. The seed is either
pinned with `--seed <u64>` (for reproducible runs) or derived from
the monotonic clock at startup and echoed to stderr as
`seed=<N>` so a failing run can be replayed verbatim.

**These are NOT cryptographic.** Do not use `random_*` for key
material, session tokens, salts, nonces, or anything an attacker
could exploit if guessed. SplitMix64 is chosen for determinism and
small code size (≈15 LOC, zero dependencies), not unpredictability.
When the language grows a cryptographic-grade primitive it will
live under a separate name with the appropriate guarantees.

## Editor & IDE Support

### Visual Studio Code

Install the [Resilient extension](https://marketplace.visualstudio.com/items?itemName=fromamerica.resilient-vscode) from the VS Code Marketplace for syntax highlighting, diagnostics, hover information, go-to-definition, and one-click file execution.

\`\`\`bash
# Or install from command line:
code --install-extension fromamerica.resilient-vscode
\`\`\`

**Features:**
- Syntax highlighting with TextMate grammar
- Real-time diagnostics (parse errors, type errors, contract violations)
- Language server protocol (LSP) support: hover types, completion, go-to-definition, find references
- One-click "Run Resilient File" button

**Setup:** The extension auto-detects the \`rz\` binary on \`$PATH\`. If \`rz\` is elsewhere, configure \`resilient.serverPath\` in settings.

### GitHub Syntax Highlighting

\`.rz\` files are recognized and highlighted on GitHub as of the [Resilient registration in Linguist](https://github.com/github-linguist/linguist). The VS Code extension grammar powers the coloring.

### Other Editors

Resilient supports LSP, so any editor with LSP client support (Vim, Neovim, Emacs, Sublime, etc.) can integrate the language server:

\`\`\`bash
# Start the LSP server:
rz --lsp   # requires a binary built with --features lsp

# Then point your editor's LSP client to this process.
\`\`\`

See [docs/lsp.md](docs/lsp.md) for editor-specific setup instructions.

## Performance

Run `cargo bench --manifest-path resilient/Cargo.toml` to benchmark the
tree-walker interpreter on three representative workloads (recursive
`fib(25)`, bubble-sort, and string concatenation). Results are saved to
`resilient/target/criterion/`; a captured baseline lives at
[`benchmarks/baseline.txt`](benchmarks/baseline.txt).

## Syntax Requirements

See the [SYNTAX.md](SYNTAX.md) file for detailed syntax requirements and examples. Key points:

- Function parameters carry explicit types; zero-parameter functions use `fn name()`
- Static variables maintain state between function calls
- Live blocks provide self-healing capabilities
- Assertions validate system invariants

## Project Status

Active development happens one ticket at a time. See [ROADMAP.md](ROADMAP.md)
for the goalpost ladder and [GitHub Issues](https://github.com/EricSpencer00/Resilient/issues)
for the live queue; closed issues are the historical ledger. Each commit
of the form `RES-NNN: summary` closes one ticket.

### What works today

- Functions (with and without parameters), forward references
- `let` and `static let` bindings, reassignment
- Arithmetic, comparison, logical, bitwise, and shift operators
- Prefix `!` and `-`
- Hex (`0xFF`) and binary (`0b1010`) integer literals with `_` separators
- Block `/* */` and line `//` comments
- `if` / `else`, `while` (with runaway guard)
- `live { }` self-healing blocks with retry
- `assert(cond, msg)` with operand values in the error
- Built-ins: `println`, `print`, `len`, `abs`, `min`, `max`, `sqrt`,
  `pow`, `floor`, `ceil`
- Clean `line:col:` error diagnostics
- 9,000+ passing tests covering lexer, parser, typechecker, interpreter,
  LSP, embedded cross-compile, and example programs (golden file
  sidecars in `resilient/examples/`)
- Zero panic paths in the parser or lexer — every error is recoverable

### Performance (RES-106)

A representative workload: fib(25), 242,785 recursive calls,
on Apple M1 Max. See `benchmarks/RESULTS.md` for the full
table including Python/Node/Lua/Ruby and the bench scripts.

| backend                  | fib(25) median | vs interp |
|--------------------------|----------------|-----------|
| Resilient (interp)       | 406.7 ms       | 1×        |
| Resilient (VM, RES-082)  | 33.7 ms        | 12×       |
| Resilient (JIT, RES-106) | **2.8 ms**     | **145×**  |
| Rust (native -O)         | 2.0 ms         | 204×      |

The Cranelift JIT (`--features jit --jit`) is **~12× faster
than the bytecode VM** and within **~1.4×** of native Rust on
this workload, beating Lua (7.1 ms), Python 3 (32.5 ms),
Node.js (62.8 ms), and Ruby (71.2 ms). Compile time is
included in the measurement (amortized across the ~242k
calls); for one-shot arithmetic the VM is the right backend.

### What's next

Current priorities live in [ROADMAP.md](ROADMAP.md) and the
[GitHub issue queue](https://github.com/EricSpencer00/Resilient/issues).
Use the roadmap for the goalpost ladder and issues for active,
ticket-sized work.

### Self-hosting progress (G20)

G20 is a long arc. The tree keeps the original RES-196 lexer
prototype for history, and the current parity harness now
cross-checks self-hosted front-end pieces against the Rust front end.

- **RES-196 prototype** — [`self-host/lex.rs`](./self-host/lex.rs)
  plus [`self-host/run.sh`](./self-host/run.sh) remains the first
  proof that Resilient could express a lexer at all.
- **Current parity path** — [`self-host/lexer.rz`](./self-host/lexer.rz)
  and [`self-host/parser.rz`](./self-host/parser.rz) run against
  `self-host/parity_corpus/` through:

  ```bash
  cargo test --manifest-path resilient/Cargo.toml --test self_host_parity
  ```

  For a contributor-facing coverage artifact, run
  `rz self-host-parity-report --json-out artifacts/self-host-parity.json`.
  See [`self-host/README.md`](./self-host/README.md) for the harness
  details and current coverage limits.
