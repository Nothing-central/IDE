# Manual test checklist

Run the release build (`ide/target/release/nth-ide`) or the dev build. Use a
scratch folder for git tests. Commands below assume Linux paths.

0. **Startup**
   - `./ide/target/release/nth-ide --version` prints `nth-ide 0.1.0`.
   - `./ide/target/release/nth-ide --self-test` prints `[ok]` for git, nth embed
     install, templates, settings and exits 0 (`echo $?`).
   - Start `./ide/target/release/nth-ide` with a display. No panic and no error
     on stderr. Window title: "Nothing IDE".

1. **Open a repository and see status**
   - `mkdir -p /tmp/ide-git-demo && cd /tmp/ide-git-demo && git init -b main`
   - Create and commit `README.md` with `git add` + `git commit`.
   - In the IDE: Files → Open folder → `/tmp/ide-git-demo`.
   - Click the Git icon (branch) in the activity bar. The panel shows branch
     `main` and "No changes".
   - The status bar shows `⑂ main`.

2. **Stage, diff, unstage, commit**
   - Edit `README.md` in the editor and save (Ctrl+S). Create `notes.txt` with
     an editor or shell.
   - Git panel: `notes.txt` is under "Untracked", `README.md` under "Changes".
   - Click "Stage" on each, then click a staged path: the colored diff opens
     (+ green, - red, @@ gold).
   - Click "Unstage" on `notes.txt`: it returns to Untracked.
   - Type a commit message; commit is disabled while nothing is staged or the
     message is empty.
   - Click "Commit". Recent commits shows the new commit, the tree is clean,
     status bar dirty dot disappears.

3. **Risky-file warning**
   - Create `.env` with any text, stage it.
   - Type a commit message and click Commit. A "Commit risky files?" dialog
     lists `.env` with its reason. Cancel leaves the file staged; "Commit
     anyway" commits.

4. **Push dialog and default-branch confirmation**
   - Add a local bare repo as origin:
     `git init --bare /tmp/ide-origin.git`,
     `git remote add origin /tmp/ide-origin.git` (in the demo repo).
   - Git panel → "Push…". The dialog shows branch `main`, remote URL, upstream
     "(none yet)" and the commits going out. The Push button is disabled until
     you tick the default-branch confirmation. Close with Cancel first: nothing
     is pushed.
   - Push again, tick the checkbox (and "Set upstream"), press Push. Message
     "Push finished: …" appears.

5. **Fetch, pull --ff-only with divergence**
   - Make a second clone, push a commit to origin, then "Fetch" in the IDE:
     status bar shows `↓1`.
   - "Pull" downloads it (fast-forward).
   - To test divergence: commit locally, commit a different change in the clone
     and push, then "Pull" in the IDE. Pull fails with a clear error and does
     not merge or rewrite history.

6. **Branch switch on a dirty tree**
   - Dirty a tracked file. Use the branch combo to pick another branch (create
     one first with the "New branch name" field + Create).
   - Switch is refused with "Cannot switch … uncommitted changes". Commit or
     discard, then switch succeeds.

7. **Release helper: dry run (changes nothing)**
   - In a scratch Node repo with `package.json` (`"version": "1.0.0"`) and a
     `main` branch with an origin remote:
   - Git panel → Release helper. Project info shows `Node project · name
     1.0.0`.
   - Open the combo and choose Minor (preview `1.0.0 → 1.1.0`).
   - Click "Run preflight". Checks show pass/warn/fail (clean tree, allowed
     branch, upstream, tag not present, test command warn if empty).
   - Click "Dry run". The plan lists: write files, changelog, commit
     `release: v1.1.0`, annotated tag, push branch, push tag, optional gh
     release. `git status` and file bytes in the repo are unchanged
     (`git status --porcelain` empty).
   - "Release v1.1.0…" is enabled only after preflight passes and the dry run
     matches the current version.

8. **Release helper: real release**
   - Make the tree clean and run preflight + Dry run again.
   - Click "Release v1.1.0…", type `1.1.0` in the confirm box, click
     "Run release".
   - Check the output steps: all ✓; `git log -1 --format=%s` is
     `release: v1.1.0`; `git tag -n` shows the annotated tag; in the bare
     origin `git tag` shows `v1.1.0`. `CHANGELOG.md` has a new section.
   - Run preflight again for 1.1.0 → patch: the "tag does not exist" check
     fails (tag already exists locally and on the remote).
   - Failure handling: make a repo where the remote rejects the push (for
     example a pre-receive hook or no write permission). Execution stops at
     the first failed step and shows manual undo commands; nothing is undone
     automatically.

9. **Changelog grouping**
   - Make commits with `feat:`, `fix:`, `perf:`, `docs:` prefixes before the
     release. The changelog draft groups them under Features, Bug Fixes,
     Performance, Documentation. You can edit the text before release and the
     edited text is what gets written and committed.

10. **Each template**
    - Top bar `⋯` → New Project… → search "vite", then clear the search.
    - For each template: Next.js (TS and JS), Vite + React (TS and JS), Vite
      vanilla, Node CLI, Express API, Node library, Static site, Rust binary,
      Rust library, egui desktop, and the existing Next.js/VitePress/Rust/
      Android entries:
      1. Select it; check the file-tree preview under the form.
      2. Try an invalid name: `My App` fails for npm templates; `1bad` fails
         for Rust templates; the red message appears and Create is disabled.
      3. Enter a valid name and parent folder, then Create Project.
      4. JS templates: nth installs dependencies (check `node_modules`).
         Rust templates: no install. Templates with `post_create: git_init`
         get a `.git` folder with one commit.
    - Next.js TS: `node_modules/.bin/next build` succeeds (needs network for
      nth install). Vite React TS: `node_modules/.bin/vite build` succeeds.
      Node CLI: `node bin/cli.js World` prints a greeting.

11. **Packages tab: add as dev dependency**
    - Open a project with `package.json` and network access.
    - Packages sidebar → "Add as" combo → "Dev dependency".
    - Search for a small package (for example `is-odd`), click Add.
    - After install: `package.json` lists it under `devDependencies` (not
      `dependencies`); Dependencies lists it as a dev dependency.
    - Switch "Add as" to "Prod dependency" and add another package: it lands in
      `dependencies`. "Optional dependency" writes `optionalDependencies`.
    - Remove a dependency; it disappears from `package.json`.

12. **Theme toggle on every new panel**
    - Use the light/dark button in the top bar (or Settings → Appearance).
    - Check in both themes: Git panel (diff +/-, -, error banner), Android
      sidebar, Gradle tab, Logcat tab, Release helper, push dialog, commit
      warning dialog, New Project wizard.

13. **Gradle states**
    - Open a non-Gradle folder: bottom Gradle tab and Android sidebar show the
      "No Gradle wrapper … and no gradle on PATH" message (or use the wrapper
      if a `gradlew` exists). "List tasks" is disabled when the tool is
      missing.
    - Open a Gradle project (with `gradlew`): press "List tasks" in the Gradle
      tab. Tasks appear with group and description. Type in the filter box.
      Press "Run" on a simple task (for example `help`): a new terminal tab
      titled `Gradle: help` streams the output.

14. **adb states**
    - With `adb` not on PATH and `ANDROID_HOME` unset: Android sidebar shows
      "adb not found. Install Android platform-tools…" and the "Get Android
      platform-tools" button opens the download page. Logcat tab shows the
      same message.
    - With platform-tools installed: press "Refresh" in Android sidebar.
      Devices appear with state colors (device = green, unauthorized/offline =
      warning). Select a device; enter an APK path (Browse…) and press
      "Install APK"; enter `com.example.app/.MainActivity` and press "Launch
      activity". The result message shows adb's output.

15. **Logcat**
    - In the Logcat tab choose an online device and press "Start logcat".
      Lines stream (time, level, tag, message). The counter shows `shown /
      total lines (max 2000)`.
    - Change the level combo (Warn/Error only) and type a text filter: the
      view filters live. "Pause" freezes the view; "Clear" empties the buffer.
      "Stop" ends the stream.

16. **Editor settings**
    - Settings → Editor: change Tab width to 2, press Tab in the editor: two
      spaces are inserted to the next tab stop. Change to 8: eight spaces to
      the next stop.
    - Toggle Line numbers: gutter appears/disappears.
    - Toggle Word wrap: long lines wrap at the panel width instead of
      scrolling sideways.
    - Click around in a file: the status bar shows `Ln X, Col Y` that follows
      the caret.

17. **nth settings**
    - Settings → nth: "Run in background" no longer exists. "Enable automatic
      sync" off disables Sync/search/Remove and auto sync. "Show status bar
      indicator" hides/shows the nth chip.

18. **Command palette**
    - Ctrl+Shift+P: Git: Commit, Git: Push…, Git: Fetch, Git: Pull (ff-only),
      Android: Refresh Devices / Show Android Tab / List Gradle Tasks, plus
      the existing terminal, nth, ESLint, settings and theme entries all run
      and close the palette.
