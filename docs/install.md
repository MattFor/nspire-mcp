# Building and testing

Build from source with Rust 1.88 or newer. The crates of [nspire-driver](https://github.com/MattFor/nspire-driver)
are path dependencies, so its checkout must sit next to this repo.

```sh
cargo build --release
cargo test
```

The tests drive every tool through an in-memory MCP client against nspire-driver's simulator (a CX II and a
classic CX), including unplugging mid-transfer, full storage and busy calculators. `tests/snapshots/tools.json`
pins the tool list; after a deliberate change, review the diff and accept it with `UPDATE_SNAPSHOTS=1 cargo test`.
The hardware session needs a connected calculator and works only in `/nspire-driver-test-mcp`. It has run on a
CX II-T CAS with OS 6.4; the other models run against the simulator only.

```sh
NSPIRE_HW=1 cargo test --test stdio -- --ignored
```

CI checks out nspire-driver next to this repo, as the path dependencies expect.
