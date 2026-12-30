# Data model

All graphs are arena/ID-indexed (`DocId`, `PaneId`, `SplitNodeId`, `TabId`) — no cyclic pointers,
no `Arc<Mutex<…>>`. Each layout pass recomputes a flat hit-test table.

## Buffers & undo (`clycody-core`)

- `DocumentBuffer { id, path, version: DocVersion, dirty, text, undo_stack, redo_stack }`
- Text is rope-backed (ropey); the public API speaks `ByteRange` + `DocVersion` only, so the
  storage can change without touching layout/tui.
- `EditOp { range, inserted, replaced_hash }`
- `EditSource = User | LspFormat | AgentJob(job_id)`
- `UndoGroup { id, source, base_version, after_version, edits }` — an accepted agent hunk batch is
  **one** undo group; undo reverts the whole agent change.
- `DocVersion` is monotonic; every applied group bumps it.

## Folding

- `FoldRegion { id, start_line, end_line (inclusive), kind: AstBlock | Indent | ImportGroup | Comment }`
- `FoldState { regions, collapsed }` — folding never mutates the buffer; rendering and mouse
  clicks map visual rows → document lines through the projection.

## Tiling, tabs & docks (`clycody-layout`)

- `SplitNode = Leaf { pane_id } | Split { axis, ratio, first, second }` in a flat `Vec` arena.
- `ratio` clamped to `0.1..=0.9`; panes respect `min_pane_width` / `min_pane_height`.
- `Pane { id, tabs, active_tab }`, `Tab { id, title, content, dirty, scroll_line, scroll_col }`
- `TabContent = Document { doc_id } | AgentStream { job_id } | DiffReview { job_id } | Diagnostics`
- `DockState { side: Left | Bottom | Right, open, size_cells, tabs, active_tab }` — docks are
  separate from the tiling tree so toggling them never destroys split geometry.
- `focused_pane` is the single keyboard-focus authority; a click in another split focuses it first.

## Hit-testing

- `Rect { x, y, w, h }`, `HitEntry { rect, z_index, target }`, `HitMap { entries }`.
- Targets: `TabBarTab`, `TabClose`, `SplitDivider`, `DockResizeHandle`, `FoldGutter`,
  `EditorBuffer`, `AgentAction`, `ModalBackdrop`.
- Highest `(z_index, insertion order)` wins; overlays/modals sit on top.

### Drag flow

1. **Move:** coalesce; highlight dividers/handles on hover.
2. **Down(Left):** record `DragState { target, origin, initial_ratio }`.
3. **Drag(Left):** update ratio/size from `DragState` — do not re-hit-test (prevents slipping off 1-cell borders).
4. **Up(Left):** clear drag.
