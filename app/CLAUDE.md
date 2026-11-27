# app
The desktop app. Edits through the editor crate (`src/editor/`, `docs/editor-screen.md`, `docs/editor.md`). Renders through the runner crate (`src/runner/`: job file in, typed events out; `docs/runner.md`); never touches the game directly.
- State the UI shows or Rust sets lives in `ui/state.slint` (`AppState`, `ui.state()`), the editor's in `ui/editor/state.slint` (`EditorState`, `ui.editor()`). Each module wires its own callbacks in its `wire()`.
- Never wrap a live image in `clip: true` with `border-radius`: Slint then shows a cached copy (the preview froze). Round corners in the image itself.
- Symbols (✦ ▶ ✕ ✓ ◆ ❄ …) go in a Text of their own with `font-family: Theme.symbols` (the app's own DejaVu Sans, `fonts/`; a Button's `icon`/`icon-after`), never inside a sentence: Windows' default font lacks them and draws boxes or emoji.
- Help lines in the settings column stay one line; a wrapped one overlaps the next row.
- The keyboard: the window's `keys-scope` wraps everything (never put it on top: it would eat the first click after typing). A control takes the keys back from a text field on press with `KeyFocus.back += 1` (widgets.slint; the shared widgets already do); a new click area on the Edit screen does the same, except one that opens its own text field.
- Check UI changes by running the app: `SRL_APP_TEST` snapshots compared pixel for pixel, and for anything that moves, grab the real window (`xwd`), since a snapshot draws afresh.
- Deeper context: `docs/app.md`.
