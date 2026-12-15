# libnthteam

Rust port of [`libnpmteam`](https://github.com/npm/cli/tree/latest/workspaces/libnpmteam)
for `nth`. Create, destroy and list teams, and add or remove team members, on
an npm-style registry.

Ported from the real `index.js`, 1:1 where Rust allows. Where it isn't 1:1, the
gap is flagged with `FLAG:` in `src/lib.rs`.

> **Status:** not compiled yet (no `cargo build` has been run on this
> workspace). `npm-registry-fetch` and `aproba` have not been ported; see
> [Known gaps](#known-gaps).

## Usage

Entities are `"scope:team"` or `"@scope:team"`.

```rust
use libnthteam::{TeamOpts, create, add, ls_users, rm, destroy, ls_teams};

#[tokio::main] // libnthteam brings no runtime; the caller does
async fn main() -> Result<(), libnthteam::TeamError> {
    let opts = TeamOpts {
        token: Some(std::env::var("NTH_TOKEN").unwrap()),
        description: Some("the dev team".into()),
        ..Default::default()
    };

    create("@myorg:devs", &opts).await?;
    add("someuser", "@myorg:devs", &opts).await?;

    for user in ls_users("@myorg:devs", &opts).await? {
        println!("{user}");
    }
    for team in ls_teams("myorg", &opts).await? {
        println!("{team}");
    }

    rm("someuser", "@myorg:devs", &opts).await?;
    destroy("@myorg:devs", &opts).await?;
    Ok(())
}
```

## API

| JS (`libnpmteam`)        | Rust                                     | Returns                    | Request                                          |
| ------------------------ | ---------------------------------------- | -------------------------- | ------------------------------------------------ |
| `create(entity, opts)`   | `create(&str, &TeamOpts)`                | `Value` (JSON)             | `PUT /-/org/:scope/team` `{name, description?}`  |
| `destroy(entity, opts)`  | `destroy(&str, &TeamOpts)`               | `bool` (always `true`)     | `DELETE /-/team/:scope/:team`                    |
| `add(user, entity, opts)`| `add(&str, &str, &TeamOpts)`             | `Value` (JSON)             | `PUT /-/team/:scope/:team/user` `{user}`         |
| `rm(user, entity, opts)` | `rm(&str, &str, &TeamOpts)`              | `bool` (always `true`)     | `DELETE /-/team/:scope/:team/user` `{user}`      |
| `lsTeams(scope, opts)`   | `ls_teams(&str, &TeamOpts)`              | `Vec<Value>`               | `GET /-/org/:scope/team?format=cli`              |
| `lsUsers(entity, opts)`  | `ls_users(&str, &TeamOpts)`              | `Vec<Value>`               | `GET /-/team/:scope/:team/user?format=cli`       |
| `edit()`                 | `edit() -> !`                            | never                      | panics: `edit is not implemented yet`            |

Every async function returns `Result<_, TeamError>`.

`TeamError` variants: `BadArgs` (bad entity), `Http { status, url, body }`
(non-2xx), `Request` (transport/JSON decode), `UnexpectedShape` (list
endpoint returned something that is neither array nor object).

### `TeamOpts`

| Field         | Type                      | Notes                                        |
| ------------- | ------------------------- | -------------------------------------------- |
| `registry`    | `Option<String>`          | default `https://registry.npmjs.org/`        |
| `token`       | `Option<String>`          | sent as `Authorization: Bearer ...`          |
| `otp`         | `Option<String>`          | sent as `npm-otp` header                     |
| `description` | `Option<String>`          | `create` only; omitted from body when `None` |
| `client`      | `Option<reqwest::Client>` | bring your own (proxy, timeouts, ...)        |

Only `description` exists in the JS source. The other four are inventions of
this port; the real `opts` object is forwarded wholesale to `npm-registry-fetch`.

## Known gaps

- **`npm-registry-fetch` is not ported.** `fetch` / `fetch_json` in `lib.rs` are
  a minimal `reqwest` stand-in. Missing: retries and backoff, cache,
  user-agent and `npm-session` / `npm-command` headers, proxy and CA config,
  per-scope registry lookup (`@scope:registry`), OTP and web-auth challenge
  flow, real auth lookup by registry key, and its HTTP error classes.
- **`aproba` is not ported.** `validate('SSO', ...)` becomes
  `TeamError::BadArgs`; message text does not match.
- **No streaming.** `lsTeams.stream` and `lsUsers.stream` are not ported.
  `ls_teams` / `ls_users` buffer the whole body, then split array elements (or
  object values). Behavior for other shapes is a guess.
- **`edit()` panics.** JS throws a catchable `Error`; Rust `unimplemented!()`
  needs `catch_unwind` to recover from.
- **Sync vs async errors.** `add`, `lsTeams` and `lsUsers` throw synchronously
  in JS on a bad entity; here the error comes through the future.

## Dependencies

```bash
cargo add reqwest --features json
cargo add serde_json --features preserve_order
cargo add percent-encoding regex
```

No async runtime is included. Call these from inside tokio (or any runtime
reqwest supports).

## License

ISC, matching upstream `libnpmteam`. Add a `LICENSE` file to this crate
(FLAG: not yet created).
