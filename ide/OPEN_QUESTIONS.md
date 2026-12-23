# Open questions and spec contradictions

Items where the task text and the repository disagree. Each was recorded and
handled as described here.

1. **Top-level license file.** The task says packages must hold "LICENSE
   files present", but the repository has no top-level `LICENSE`. Only
   `Nthsrc/LICENSE` (MIT, for the `nth` crate) exists. The release packages ship
   `LICENSE-nth` (copy of `Nthsrc/LICENSE`), `THIRD_PARTY_NOTICES.md` and
   `licenses/`. No top-level license was chosen or added.

2. **Crates named in M4 do not all exist in `nth`.** `libnthpublish`,
   `libnthteam`, `libnthorg` and `libnthaccess` are not dependencies of `nth`
   (the published npm CLI has those commands, but this Rust port does not).
   In `nth`, `libnthversion` and `libnthgit` had zero source references, and
   `libnthpack`, `libnthredact`, `libnthchalk`, `libnthabbrev`, `libnthfetch`,
   `libnthsemver`, `libnthtar`, `libnthssri` are used only by the CLI modules.
   Those crates are now optional behind the default-on `cli` feature. No
   `Nthsrc` code was deleted.

3. **"`nth_embed` depends on `nth` with `default-features = false`".**
   `nth_embed` is a module inside the IDE crate (`ide/src/nth_embed.rs`), not a
   separate crate. The dependency is declared in `ide/Cargo.toml`:
   `nth = { path = "../Nthsrc/nth", default-features = false }`.

4. **M1 says "a Git tab/panel; reuse the existing placeholder location"** and
   M0 found the old sidebar had a `libgit2` hint. M1 shells out to the `git`
   CLI as the task requires; the hint text was replaced by the real panel.

5. **M3 "workspace" test step.** `ide/` is a single-crate Cargo package, not a
   workspace; `Nthsrc/` is the workspace. The release workflow runs
   `cargo test --manifest-path ide/Cargo.toml --locked` and
   `cargo test --manifest-path Nthsrc/Cargo.toml --workspace --locked` (plus the
   `--no-default-features` check for `nth`).

6. **M3 Windows icon.** The task says to use a `.exe` icon "if an icon asset
   exists". `ide/assets/` has no `.ico`/`.png` app icon (only the desktop entry
   and the material icon cache), so no executable icon resource is embedded.
   The window title and app id are set.

7. **M3 baseline comparison.** The pre-change release build (existing profile,
   no `libnthconfig` opt-level override) stalled for 35+ minutes in
   `rustc --crate-name libnthconfig` and was stopped to keep the budget. No
   "before" binary size exists; build time before/after is reported from that
   observation and the completed builds after the override.

8. **`run_in_background` setting.** M7 requires removing stored-only controls.
   The "Run in background" checkbox did nothing (nth always runs on worker
   threads). It was removed from the UI and from `NthSettings`; old
   `settings.toml` files still load because unknown fields are ignored.

9. **Settings directory.** The package and window are now `nth-ide` /
   "Nothing IDE". The settings path changed from `<config>/ide-ide/settings.toml`
   to `<config>/nth-ide/settings.toml`; an old `ide-ide` settings file is not
   migrated. `[release]` settings are new.

10. **Tab width implementation.** egui's `TextEdit` has no tab-width option.
    The editor now turns a Tab key press into spaces up to the next tab stop
    (`editor.tab_width`, 2–8). Existing literal tab characters in files render
    as one glyph each. Word wrap switches the editor to a vertical-only scroll
    area; line numbers are drawn in a gutter to the left of the text.
