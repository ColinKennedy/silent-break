# silent-break

Whenever you write a new feature, look at `documentation/` first.
Read the [design](documentation/designs/analysis.md) for the matching
rules. Run the checks in [CI](.github/workflows/ci.yml) before finishing.

Keep static analysis in Rust. Use readable Python files in `tests/fixtures/`
for comparisons. The Rust harness reads them without executing them.
Run cargo fmt --all -- --check and cargo clippy --locked --workspace --all-targets --all-features -- -D warnings before pushing.
Open a pull request for review. Do not push changes directly to master.
