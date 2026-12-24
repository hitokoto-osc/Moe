# Moe Next development

Use the pinned Rust toolchain, edition 2024 and workspace resolver 3. Target `main` with English Conventional Commit titles. Keep repository documentation in English. The original Go service is archived on `legacy/v1`.

- Put public module declarations in `name.rs` and leaf files under `name/`. Use sibling `*_tests.rs` files. No `mod.rs`. Every crate root forbids unsafe code.
- Parse untrusted inputs once. Use `IpAddr`, `SocketAddr`, `NonZeroU16` or a checked Port and domain types such as NodeId and Revision. Revalidate persisted data on read. Bind SQL parameters. Keep credentials out of config dumps, diagnostics, audits and test output.
- Represent every closed set with a predefined enum. Parse roles, modes, lifecycle states, command kinds, options and other protocol values at the boundary via `FromStr`, `TryFrom`, serde, SeaORM or a derived parser such as strum. Reject unknown values. Magic string comparisons and `matches!` on string literals for closed sets are forbidden. Keep wire spellings in declarations and migrations. Use typed HTTP header names and domain newtypes for validated identifiers.
- Reuse established, audited security libraries. Never implement authentication, encryption, MACs, digests, constant-time comparison or hex codecs by hand. Use `headers` and `http` for HTTP credentials and headers, `url` for origin parsing, rustls for TLS, RustCrypto `hmac` and `sha2` with `Mac::verify_slice` for MAC verification, `subtle::ConstantTimeEq` for secret comparisons and `hex` for encoding. Delegate browser sessions and certificate verification to the documented gateway. Keep secrets out of serializable types and clear owned key material with zeroize.
- Static asset handlers return a typed `Asset` implementing `IntoResponse`. Centralize MIME headers in its implementation. Register the shell, asset directory and every embedded file as Cargo build inputs.
- Known JSON shapes MUST use named Rust structs or enums with serde. `serde_json::Value`, `json!()`, untyped maps and string concatenation are forbidden for these shapes. Every JSON response, including errors and bare arrays, uses the shared `TypedResponse<T>` IntoResponse newtype. Fallible JSON handlers return `Result<TypedResponse<T>, HttpError>`. Centralize redaction and stable codes. Do not return raw Response or header tuples from handlers.
- Use snafu domain errors with `code()`. Never unwrap or panic on external input, I/O or task failure. Keep timestamps explicit in domain operations. Limit body size, concurrency, deadlines and shutdown drains. No database access from HTTP handlers. Never give the public router a write handle.
- Add config fields to the typed settings, example and generated schema in the same PR. Run `cargo run --locked -p moe-next -- --print-schema` to regenerate UTF-8 JSON.
- Test process behavior on temporary files with Python 3.11+ and the standard library. Use real listeners, disposable identities and a separate test process. Run from the repository root.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --bins --examples --locked
python -m pip install --only-binary=:all: -r tools/requirements-observability.txt
python tools/test-observability.py
python tools/test-schema.py
python -m unittest discover -s tests -v
python tools/test-postgres.py
```

For the console and public status page, run [both frontend builds](../../README.md#build-and-run-locally) before compiling Rust. The example binary used in the test suite binds loopback port 9443 for its temporary snapshot peer. Run those tests serially. See [service discovery](../spec/service-discovery-protocol.md) and [storage](../spec/storage.md).

## Database changes

Use SeaORM 2 and sea-orm-migration for both supported engines. Keep all runtime reads and writes in `crates/moe-next/src/storage/`. Use Entity queries, ActiveModel, typed column predicates, SeaQuery expressions and explicit transactions. SQLx is a transitive driver. Avoid handwritten SQL, statement interpolation and separate backend schema files. Parse stored values back into domain types and fail closed on invalid data.

1. From the workspace root, use the matching SeaORM CLI 2.x [migration generator](https://www.sea-ql.org/SeaORM/docs/migration/writing-migration/) to scaffold and register the next version. It generates a migration file. Review the schema changes and implement both directions explicitly.
2. Use Table, ColumnDef, Index and ForeignKey builders. Share entity identifiers and retain historical identifiers when renaming or dropping fields. Never rewrite an applied migration. Add a forward migration for constraint changes, including new enum variants. Keep storage enums as DeriveActiveEnum plus strum. Keep one definition per protocol value. Derive variant iteration or arrays instead of copying the enum into string tables.
3. Update the typed DeriveEntityModel definitions under `entity/src/`. Check the generated model and enum mapping against both backends. Use the shared Migrator and test upgrades from a populated predecessor.
4. Use these commands only against a disposable database selected by `MOE_NEXT_DATABASE`. The CLI reads that variable directly. Up applies pending versions. Down reverts **one** version and may drop data. The daemon upgrades automatically and never rolls back on startup.

```sh
sea-orm-cli migrate generate add_example_field
cargo run --locked -p migration -- up
cargo run --locked -p migration -- down
cargo run --locked -p migration -- up
```

Run the Python tests serially. The PostgreSQL runner requires local PostgreSQL tools on PATH or pg_config and a non-root account. It creates a temporary SCRAM-authenticated cluster bound to loopback, runs the same process suite against isolated databases and stops it. PostgreSQL runs in Linux CI. Both OS jobs run SQLite. The tests cover reapplying migrations, full rollback on disposable databases, command replay, partial uniqueness, credential rollback and discovery failure behavior.
