# libnthsearch

Rust port of [`libnpmsearch`](https://github.com/npm/cli/tree/latest/workspaces/libnpmsearch)
for `nth`. Searches an npm-style registry through `/-/v1/search`.

Ported from the real `index.js`, 1:1 where Rust allows. Where it isn't 1:1, the
gap is flagged with `FLAG:` in `src/lib.rs`.

> **Status:** not compiled yet (no `cargo build` has been run on this
> workspace). `npm-registry-fetch` has not been ported; see
> [Known gaps](#known-gaps).

## Usage

```rust
use libnthsearch::{search, SearchOpts, SearchItem};

#[tokio::main] // libnthsearch brings no runtime; the caller does
async fn main() -> Result<(), libnthsearch::SearchError> {
    let opts = SearchOpts {
        limit: Some(10),
        sort_by: Some("popularity".into()),
        ..Default::default()
    };

    // &str, String, or Vec<String> (joined with ' ') all work as the query
    for item in search("rust cli", &opts).await? {
        if let SearchItem::Package(p) = item {
            println!("{:?}", p.fields.get("name"));
        }
    }
    Ok(())
}
```

## API

| JS (`libnpmsearch`)         | Rust                                                   |
| --------------------------- | ------------------------------------------------------ |
| `search(query, opts)`       | `search(impl Into<SearchQuery>, &SearchOpts)` returns `Result<Vec<SearchItem>, SearchError>` |
| `search.stream(query, opts)`| **not ported** (see below)                             |

Request: `GET /-/v1/search?text&size&from&quality&popularity&maintenance`,
then each element of `objects` goes through `mapJSON`.

### `SearchOpts`

| Field         | Type                       | Default | Notes                                              |
| ------------- | -------------------------- | ------- | -------------------------------------------------- |
| `detailed`    | `Option<bool>`             | `false` | `true` returns the whole result object             |
| `limit`       | `Option<u64>`              | `20`    | sent as `size`                                     |
| `from`        | `Option<u64>`              | `0`     | offset                                             |
| `quality`     | `Option<f64>`              | `0.65`  |                                                    |
| `popularity`  | `Option<f64>`              | `0.98`  |                                                    |
| `maintenance` | `Option<f64>`              | `0.5`   |                                                    |
| `sort_by`     | `Option<String>`           | none    | `optimal`, `quality`, `popularity`, `maintenance`; overrides all three weights. Unknown values are ignored |
| `opts`        | `Option<Box<SearchOpts>>`  | none    | JS `opts.opts`, for the CLI's `--searchopts`       |
| `registry`    | `Option<String>`           | npmjs   | invented by this port                              |
| `token`       | `Option<String>`           | none    | invented; `Authorization: Bearer`                  |
| `client`      | `Option<reqwest::Client>`  | none    | invented; bring your own client                    |

Precedence: outer opts, then `opts.opts`, then the defaults, then `sort_by`
overrides the weights.

### Results

- `detailed: false` returns `SearchItem::Package(SearchPackage)`.
- `detailed: true` returns `SearchItem::Detailed(DetailedItem)`: the package plus the other keys (`score`, `searchScore`, `flags`, ...).
- `SearchPackage.date` is `Option<JsDate>`: `Valid(DateTime<Utc>)` or `Invalid`, mirroring JS `new Date(...)` never throwing. `None` means the JS truthiness check failed and the original value is left untouched in `fields`.

## Commands this adds to `nth`

**None directly.** This crate is a library. It exposes `search()`, and
`nth/src/main.rs` has to call it. That wiring does not exist yet.

The command it backs, as `npm` has it (**from memory**; the npm CLI command
source, `lib/commands/search.js`, has not been seen):

| Command           | Aliases                    | What it does                                  |
| ----------------- | -------------------------- | --------------------------------------------- |
| `nth search <terms...>` | `s`, `se`, `find`    | search the registry and print matching packages |

Flags I expect it to need, also from memory: `--json`, `--parseable`,
`--color`, `--long`, `--searchlimit`, `--searchopts`, `--searchexclude`,
`--registry`, `--prefer-online`, `--prefer-offline`, `--offline`. Output
formatting, column layout and `--searchexclude` filtering live in the CLI
command, not in this library, so they are not ported here.

## Known gaps

- **`npm-registry-fetch` is not ported.** `fetch_json` in `lib.rs` is a minimal
  `reqwest` stand-in. Missing: retries and backoff, cache, user-agent and
  `npm-session` headers, proxy and CA config, per-scope registry lookup, real
  auth lookup by registry key, and its HTTP error classes.
- **No streaming.** `search.stream` is not ported. `search()` buffers the whole
  body, then splits `objects`. A body with no `objects` returns an empty `Vec`
  (my understanding of `objects.*` path streaming, not from seen source).
- **JS `undefined` overrides** a default in `{...defaults, ...opts}`. `None`
  here means "key absent", so that case is not representable.
- **JS Date parsing is lenient**; only ISO 8601 / RFC 3339 is parsed. Anything
  else becomes `JsDate::Invalid`.
- **`detailed: true`** hoists `package` out of the object, so its position
  among the sibling keys is not preserved.

## Dependencies

```bash
cargo add reqwest --features json
cargo add serde_json --features preserve_order   # shift_remove needs it
cargo add chrono
```

No async runtime is included. Call `search` from inside tokio (or any runtime
reqwest supports).

## License

ISC, matching upstream `libnpmsearch`. Add a `LICENSE` file to this crate
(FLAG: not yet created).
