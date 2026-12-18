# Decision records

Each big technical choice gets one short file here, called a decision record (often "ADR", architecture decision record). It says what we decided, why, and what else we considered. Months from now, this is how anyone (or any AI agent) can tell *why* Naka is the way it is.

## Index

| # | Decision | Status | Date |
| --- | --- | --- | --- |
| [0001](0001-build-in-rust.md) | Build Naka in Rust | Accepted | 2026-12-18 |
| [0002](0002-policy-rules-as-wasm-plugins.md) | Write policy rules as WebAssembly plugins | Proposed | 2026-12-18 |

## How to add one

1. Copy [0000-template.md](0000-template.md) to the next number, for example `0003-config-format.md`.
2. Fill it in. Keep it to one page.
3. Add it to the index above.
4. Open a pull request. Both maintainers review it.
5. Once agreed, set the status to `Accepted` and merge.

## Rules

- **Write one when** the choice is hard to undo, affects more than one part of the code, or someone will ask "why did we do it this way?"
- **Never rewrite an accepted record.** If we change our mind, write a new record and set the old one to `Superseded by 00NN`.
- **Statuses:** `Proposed`, `Accepted`, `Rejected`, `Superseded by 00NN`.
- **Numbers are never reused**, even for rejected records.
