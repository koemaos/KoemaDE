# vendor/

Code of other projects that is built from this repository instead of fetched when it is built.

## vendor/smithay

A copy of [Smithay](https://github.com/Smithay/smithay), the library Koema Comp is built on (MIT,
see `smithay/LICENSE.txt` and `smithay/smithay-drm-extras/LICENSE`). The root `Cargo.toml` takes
the two crates Koema Comp uses, `smithay` and `smithay-drm-extras`, from here.

**Where it comes from.** Commit `a38bb709a0400759b6a4fab6129e0f1dd72808c3` of
`https://github.com/Smithay/smithay.git` (2026-11-19), the revision the root `Cargo.toml` pinned
before this folder.

**What is in it.** Only what Cargo needs to build the two crates: `Cargo.toml`, `build.rs` and
the two `test_gbm_*.c` files it compiles to probe the system's libgbm (without them the probes
fail quietly and two features of the build are off), `LICENSE.txt`, `src/`,
`benches/` and `examples/` (the manifest names them), and `smithay-drm-extras/` with
`Cargo.toml`, `LICENSE`, `README.md`, `src/` and `examples/`. Left out: the example compositors
(`anvil`, `smallvil`, `wlcs_anvil`), the test clients, Smithay's own `README.md` (its manifest still
names it; nothing is built from it), the changelog and guides, the CI files, the git history.

**What was changed in it.** In the commit that added the folder every file is byte for byte the
file of that commit of Smithay. Two commits changed it after that, and a third took Smithay's
`README.md` out; `git diff` between the first
and `HEAD` over `vendor/smithay` shows all of it.

- `Cargo.toml`: the `[workspace]` table lists only `smithay-drm-extras`, as the other members
  (the example compositors and test clients) are not here. Without it `cargo fmt --all` fails
  loading the copy's workspace.
- `src/xwayland/xwm/dnd.rs` and `src/xwayland/xwm/mod.rs`, a fix to drag and drop from a Wayland
  app to an X11 app (+55 −10 lines):
  - `XdndSelection`, which Koema Comp's X11 window manager owns while a drag is offered to an X11
    window, was answered to every X client that asked for it: while the drag was over any X11
    window, and after the drop, until the target said `XdndFinished`. Now it is answered only to
    the X client the active offer was made to, or to the client of the proxy window the target
    names, from any window of that client (toolkits ask from a window of their own). With no
    active offer nobody is answered. The `SelectionRequest` handler never asked the handler
    about it, because `XdndSelection` has no `SelectionTarget`.
  - The list of types of the drag stayed in `XdndSelection` after the drag. It is emptied when
    the offer ends: the drag leaves the window, the target says `XdndFinished`, or the target's
    window is destroyed.
  - An unfinished drop made the X11 window manager take `XdndSelection` back from the next X11
    app's drag, which then never started. A drop already made is over when another drag takes
    the selection.
  - X11 cannot tell who sent a request, only which window it names: a client that names the
    target's window and reads the answer off it is not kept out. This keeps out the client that
    asks for itself.
  - A target that never says `XdndFinished` keeps its offer, readable by its own client, until its
    window is destroyed or another drag takes the selection or reaches an X11 window.

  Clipboard and primary selection are not touched.

**How to redo it.**

```sh
git clone https://github.com/Smithay/smithay.git smithay-src
git -C smithay-src archive a38bb709a0400759b6a4fab6129e0f1dd72808c3 | tar -x -C smithay-rev
# from smithay-rev: Cargo.toml build.rs test_gbm_*.c LICENSE.txt src benches examples
# and smithay-drm-extras/{Cargo.toml,LICENSE,README.md,src,examples}, into vendor/smithay/
# (the same paths); then apply the later changes listed above
diff -r vendor/smithay smithay-rev   # only the files left out, and the listed changes, differ
```

**Every time the copy moves to a newer revision of Smithay.** A newer revision may or may
not have what this copy changes. Before redoing the copy from a newer revision, look at that
revision:

1. `src/xwayland/xwm/mod.rs`, the `Event::SelectionRequest` branch: is a request for `XdndSelection`
   answered only to the client the drag was offered to? At the revision of this copy it is answered
   to everybody, because the access question is asked only for selections with a `SelectionTarget`.
2. `src/xwayland/xwm/dnd.rs`: are the types of the drag emptied when the offer ends (the drag
   leaves, `XdndFinished`, the target's window destroyed)?
3. Build Koema Comp on that revision **without** this copy's change and run
   `cargo test -p koema-comp --test x11_dnd`: the tests of the leak fail while the defect is there.

If Smithay has it, the copy goes away (below). If it does not, redo the copy from the newer revision
and apply the change again (the list above says all of it), and the same tests pass.

**When it goes away.** When Smithay has what this copy changes and the project moves to a revision
of it that does: put `git = "https://github.com/Smithay/smithay.git", rev = "<that revision>"`
back in the two Smithay lines of the root `Cargo.toml` (and the `Cargo.lock` gets its `source`
lines back with `cargo update -p smithay`), delete this folder, and drop `exclude = ["vendor"]`
from the workspace.
