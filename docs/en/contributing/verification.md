# Verification

Run the checks from the repository root. Record the revision or source
artifact, target and toolchain, exact commands, logs and SHA-256 for any
shared artifacts. Use `PASS`, `FAIL`, `NOT_RUN` and `BLOCKED` for observed
outcomes or qualification gaps.

For cross-repository consumers, `CheckedEngineeringBytes` computes SHA-256
over an immutable slice. `EngineeringIndex::observe_decoded` verifies the
envelope and returns the typed data from the same decode that collected the
index facts. Validate the index against the selected manifest and resource
revisions before relying on those facts. The digest token proves byte
identity only.

## Current candidate checks

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-features --all-targets -- -D warnings
cargo clippy --locked --no-default-features --all-targets -- -D warnings
cargo clippy --locked --no-default-features --features package --all-targets -- -D warnings
cargo test --locked --all-features
cargo test --locked --no-default-features
cargo test --locked --no-default-features --features package
cargo build --locked --release --all-features
cargo build --locked --release --no-default-features
cargo build --locked --release --no-default-features --features package
cargo doc --locked --all-features --no-deps
```

- Run the native matrix on Windows, Linux and macOS using the
  [verification workflow](../../../.github/workflows/verify.yml). On Windows,
  run `cargo test --locked --test native symlinked_native_resources_are_rejected -- --ignored`
  where the fixture can create a junction.
- Repeat required build and test lanes with the compiler in `rust-version`
  from `Cargo.toml`. A declared compiler version requires its own evidence.
  With the WASM target installed, run
  `cargo check --locked --no-default-features --target wasm32-unknown-unknown`
  and separately qualify the portable package feature when supported.
- Validate generated manifests, envelopes and inventories with a Draft
  2020-12 checker and compare with strict runtime behavior. Test the
  [Contracts compatibility example](../../../examples/contracts_compat.rs)
  with a trusted owner CLI and source revision. Record both identities.
- Exercise stale cross-operation revisions, rejected validation, recovery
  phases, path conflicts, opaque bytes, malformed JSON and archive bounds.
  Record property or fuzz tool, corpus, target, duration and findings
  when running parser or archive fuzzing.

Run the shared Draft 2020-12 vectors with an approved Ajv 8.20.0 module and
compare the Rust dispositions with `cargo test --locked --test schema_conformance`.
`cargo test --locked --test parser_mutations` runs bounded deterministic
parser and property cases. Run the public consumer qualification with a new
output directory.

```sh
node tests/check-schemas.cjs <path-to-ajv-dist-2020.js>
cargo run --locked --release --example qualified_consumer -- <new-directory>
```

## CAD migration and SolidCraft storage

Run the native migration regression and the pinned local storage harness
from Format Core. Use a SolidCraft checkout at revision
`e4b5b7f515939909d9eb6460c81b57c97b9451f6`.

```powershell
cargo test --offline --locked --test cad_project cad_migration_validates_source_transition_and_target_before_publication
$env:CIRNET_SOLIDCRAFT_CHECKOUT = '<local SolidCraft checkout>'
cargo test --offline --locked --test solidcraft_storage -- --include-ignored --nocapture
```

The harness reads Git object bytes from the local reference. It inventories
the design and each reconstructed authoritative part by SHA-256. It removes
only the recognized derived sidecars from the reconstructed copy and retains
the original bytes. This test covers storage and project transfer.

## Documentation checks

From this repository root, use `check-docs --product --root .` from an approved
CIRNET Rules checkout. Pass `--new-file <path>` for each added Markdown page.
Run `git diff --check` and confirm the diff matches the documentation scope.

Review relative links and heading anchors, matching English and Vietnamese
paths, translation meaning and source hashes, and changelog provenance.
See [writing documentation](writing-documentation.md) for conventions.
Run a targeted build check when an edited path is used by compilation,
packaging, tests or CI.

## Reproduce performance evidence

Use `cargo bench --locked --bench workloads` and record workload sizes, sample
count, build mode, filesystem and cache conditions. Compare like operations
with the same input, profile, machine and output storage. Report latency
distributions, throughput for byte workloads and peak memory measurement
method. Inspect, verify-only, verify-and-stage and full publication measure
different work. Record any sync or copy costs independently where measured.

Run `cargo bench --locked --bench workloads -- --incremental` for cold
validation, warm digest-checked reuse and single-document transaction latency.
Run `--engineering` for the typed document parse and projection workloads.

## Historical evidence

The original [0.1.0 verification and benchmark report](../../history/v0.1.0-verification.md)
records local Windows Foundation results, baseline provenance and artifact
checksums. The
[baseline CI run](https://github.com/cirnetlab/cirnet-format-project/actions/runs/46088261341)
applies to [commit `cc3a257`](https://github.com/cirnetlab/cirnet-format-project/commit/cc3a257e03560943b531341d1520bf7f0892eb2c).
The [0.2.0 hardening qualification report](../../history/v0.2.0-hardening-qualification.md)
records the exercised Windows candidate, scope gaps, benchmark comparison and
artifact digests.

The [canonical engineering qualification](../../history/v0.2.0-canonical-format-qualification.md)
records the authored 1.1 domain checks, compatibility inputs and incremental
validation measurements for the current candidate.
