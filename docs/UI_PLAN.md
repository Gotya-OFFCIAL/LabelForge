# LabelForge UI Plan

**Scope:** the native egui 0.38 designer in `crates/label-ui/src/main.rs`.

> **2026-12-14:** UI now follows Material 3 Expressive. The token values in §1 are superseded by [`M3_EXPRESSIVE.md`](M3_EXPRESSIVE.md); keep §3 acceptance rules and §4 feature sequence.
**Status:** M1 designer, M2 expressions and the M3 data/print/portal increment are complete. This plan covers visual consistency first, then the next five features.
**Source note:** this plan was written without read access to the repository. Every function name in §2.6 is a proposal. Confirm each symbol against `main.rs` before editing, and correct §2.6 in the same change.

## 1. Design tokens

Non-negotiable: slate `#EEF0F3`, canvas `#F4F1EB`, accent `#2563EB`, 8px spacing base, 6–8px rounding, Microsoft YaHei. Everything else in this section is a derived proposal to be checked for contrast (≥ 4.5:1 for text, ≥ 3:1 for control borders).

### 1.1 Color

| Token | Value | Use |
|---|---|---|
| `bg.app` | `#EEF0F3` | Window background, toolbar, panel chrome, status bar |
| `bg.canvas` | `#F4F1EB` | Pasteboard behind the label page |
| `bg.page` | `#FFFFFF` | Label page surface |
| `bg.elevated` | `#FFFFFF` | Cards, popups, dialogs, menus |
| `bg.input` | `#FFFFFF` | Text fields, combo boxes |
| `bg.hover` | `#E2E6EC` | Hover state (derived) |
| `bg.active` | `#D5DBE5` | Pressed state (derived) |
| `bg.selected` | `#DCE7FE` | Selected row, selected tab (derived accent tint) |
| `border.subtle` | `#D8DCE3` | Panel and section separators |
| `border.strong` | `#B8BFC9` | Control borders, page outline |
| `text.primary` | `#1F2933` | Labels, values, headings |
| `text.secondary` | `#5B6573` | Captions, units, hints |
| `text.disabled` | `#9AA3AF` | Disabled controls |
| `accent` | `#2563EB` | Primary buttons, active tool, selection outline, focus ring |
| `accent.hover` | `#1D4FD8` | Primary button hover (derived) |
| `accent.pressed` | `#1A43B8` | Primary button pressed (derived) |
| `on.accent` | `#FFFFFF` | Text on accent fill |
| `danger` | `#DC2626` | Errors, destructive actions |
| `warning` | `#D97706` | Validation warnings, out-of-bounds objects |
| `success` | `#16A34A` | Completed print, saved state |
| `guide` | `#8A93A0` | Rulers, guides, alignment lines |
| `grid.minor` | black at 6% alpha | Fine grid |
| `grid.major` | black at 12% alpha | Major grid lines |

### 1.2 Typography

- Family: **Microsoft YaHei** for all UI text, including numerals. Monospace (Consolas) only for raw data, expressions, and command output.
- Fallback chain: Microsoft YaHei → SimHei → egui default. Icons must not depend on YaHei glyph coverage; use one bundled icon font or a verified glyph set.
- Sizes: 12 caption and status bar, 13 body and controls, 14 section headers (bold), 16 dialog titles, 20 empty-state titles. Nothing below 12px at 100% scale.
- Line height 1.35. Uppercase group captions use letter spacing, not a smaller size.

### 1.3 Spacing

- Base unit: **8px**. Allowed steps: 4 (half step, only inside a control), 8, 16, 24, 32.
- Sibling controls: 8. Control group padding: 8. Panel padding: 8 horizontal, 8 vertical. Section gap: 16. Dialog padding: 16, or 24 for large dialogs.

### 1.4 Rounding and strokes

- Controls (buttons, inputs, tabs, combo boxes): **6px**.
- Panels, cards, dialogs, menus: **8px**.
- Small chips and canvas handles: 4px.
- Borders 1px. Focus ring 2px in `accent`. Shadow only on popups and dialogs, never on docked panels.

### 1.5 Component metrics

| Element | Size |
|---|---|
| Standard control height | 28px |
| Large control (dialog primary button) | 32px |
| Toolbar icon button | 28×28 |
| Text button minimum width | 64px |
| List row height | 24px |
| Panel header height | 32px |
| Toolbar height | 44px (28px control + 8px padding each side) |
| Status bar height | 24px |
| Left panel width | 260px default, 220px min, 400px max |
| Right panel width | 300px default, 260px min, 420px max |
| Property editor label column | 96px fixed |
| Minimum window size | 1280×720 |

### 1.6 Token rules

- Tokens live in one struct in `label-ui` and are applied once at startup through `egui::Style` and `egui::Visuals`. Draw code must not hard-code colors, rounding, or font sizes.
- A missing token is added to this section first, then used. No ad-hoc values.
- Dark theme (step 5) must be a swap of semantic token values, so token names describe roles (`bg.app`, `text.primary`), never colors.

## 2. Current UI inventory

### 2.1 Layout

- Top: full-width grouped toolbar.
- Middle: left panel, canvas, right property editor, with resizable splitters.
- Bottom: full-width status bar.

### 2.2 Toolbar groups

Contents are the expected set from the M1 feature list. Reconcile with the source before editing.

| Group | Expected contents |
|---|---|
| FILE | New, Open, Save, Save As, recent files, autosave recovery, export |
| PRINT | Print, printer setup, batch print (step 1), print preview (step 4) |
| TOOLS | Select, text, barcode, QR, image, shape, table, align, group and ungroup |
| INSERT | Insert object, insert variable, insert component (step 3) |
| CANVAS | Zoom in, zoom out, fit, 100%, grid, snap, rulers |
| HISTORY | Undo, redo, history list |

### 2.3 Left panels

| Panel | Purpose |
|---|---|
| Objects | Layer list of the current label: order, selection, grouping, visibility, lock |
| Library | Saved labels and reusable components, with search |
| Templates | Starting layouts applied to the current document |
| Products | Product records whose fields bind to text, barcode, QR, and table objects |

### 2.4 Right property editor

Context-sensitive editor for the current selection or the document: Text, Barcode, QR, Image, Shape, Table, Document.

### 2.5 Status bar

Expected segments: cursor position, selection count and size, zoom, label size and DPI, printer and driver, autosave state, expression or variable warnings.

### 2.6 Code anchors in `crates/label-ui/src/main.rs`

| Anchor | Region | Symbol to locate (verify) | Search hint |
|---|---|---|---|
| A1 | App bootstrap and theme | `main`, `LabelStudio::new` | `run_native`, `Style`, `Visuals` |
| A2 | Frame layout | `LabelStudio::update` | `TopBottomPanel`, `SidePanel`, `CentralPanel` |
| A3 | Toolbar | toolbar draw function | `FILE`, `PRINT`, `HISTORY` |
| A4 | Left panels | left panel draw function | `Objects`, `Library`, `Templates`, `Products` |
| A5 | Canvas | canvas draw function | `CentralPanel`, `Painter`, `Sense` |
| A6 | Property editor | property editor draw function | `Text`, `Barcode`, `QR`, `Document` |
| A7 | Status bar | status bar draw function | `BottomPanel` |
| A8 | Dialogs and menus | dialog draw functions | `Window::new`, `menu_button` |
| A9 | Application state | `LabelStudio` struct | `struct LabelStudio` |

If a symbol differs, fix this table in the same change that touches the code.

## 3. Prioritized punch list

### 3.1 Conventions

- Screenshot path: `docs/screenshots/<id>-<slug>-<WxH>.png`. Capture 1280×720 and 1920×1080 at 100% scaling; add `-before` or `-after` to the name for P0.
- Acceptance is checked at 100% and 150% OS scaling.
- IDs are stable. Do not renumber; close an item by marking it done here.
- Every P0 item needs a before and after pair before it is closed.

### 3.2 P0 — consistency and clipping

| ID | Anchor | Change | Acceptance | Screenshot |
|---|---|---|---|---|
| P0-1 | A1 | Create the token struct from §1 and apply it once at startup: colors, 6–8px rounding, 8px spacing, YaHei. | No hard-coded `Color32` or font sizes remain in toolbar, panel, editor, or status bar code. CJK text renders in YaHei. Window chrome is slate, pasteboard is canvas. | `p0-01-theme-tokens-1280x720.png` |
| P0-2 | A3 | Render the six groups as captioned sections with separators, uniform 28px controls, tooltips with shortcuts, and disabled states. | Captions FILE, PRINT, TOOLS, INSERT, CANVAS, HISTORY are visible in that order at 1280 wide. No label wraps or clips. Every button has a tooltip with its shortcut. | `p0-02-toolbar-groups-1280x720.png` |
| P0-3 | A5 | Canvas pasteboard `#F4F1EB`, white page with 1px `border.strong` outline, readable rulers and grid. | Page edge is distinguishable from the pasteboard. Selection handles are at least 8px and visible on both surfaces. Grid lines do not obscure objects. | `p0-03-canvas-contrast-1280x720.png` |
| P0-4 | A6 | Rebuild the property editor on one grid: 96px label column, 8px gaps, section headers, unit suffixes, drag and type numeric fields. | No label clips at the right panel's minimum width. Every field has a label and, where relevant, a unit. Tab order runs top to bottom. | `p0-04-property-editor-1280x720.png` |
| P0-5 | A2, A8 | Give every dialog a minimum size and a scroll area; move long forms into sections. | At 1280×720 every dialog shows all buttons without resizing, and no content is clipped. | `p0-05-dialog-overflow-1280x720.png` |
| P0-6 | A7 | Fix the status bar at 24px, single row, with stable left and right segment groups. | Height does not change when selection, zoom, or autosave state changes. No segment jitter. | `p0-06-status-bar-1280x720.png` |
| P0-7 | A3, A4, A6, A7 | Use the hover, pressed, selected, disabled, and focus tokens on every interactive widget. | Every interactive widget shows hover and disabled states. Keyboard focus ring is visible in `accent`. | `p0-07-interaction-states-1280x720.png` |

### 3.3 P1 — panel and editor completeness

| ID | Anchor | Change | Acceptance | Screenshot |
|---|---|---|---|---|
| P1-1 | A4 | Objects panel: 24px rows, type icon, name, visibility and lock toggles, z-order drag, `bg.selected` for selection. | Toggle hit areas are at least 20px. Multi-select highlights every selected row. Locked objects cannot be edited on canvas. | `p1-01-objects-panel-1280x720.png` |
| P1-2 | A4 | Library panel: search box, category filter, result count, empty state with a clear-filter action. | Filtering updates as you type. Empty state names the reason and offers the action. | `p1-02-library-search-1280x720.png` |
| P1-3 | A4 | Templates panel: fixed 96px thumbnail cells, name and size caption, double-click to apply. | No layout shift while thumbnails load. Thumbnails keep aspect ratio. Applying a template asks before discarding unsaved changes. | `p1-03-templates-grid-1280x720.png` |
| P1-4 | A4 | Products panel: search, sortable columns, detail area for the selected product. | Full keyboard navigation. Selection persists across tab switches. | `p1-04-products-list-1280x720.png` |
| P1-5 | A6 | Text editor: font, size, bold, italic, alignment, wrap or fit mode, vertical anchor, color, variable or expression binding, live expression preview. | Every control maps to a model field. An invalid expression shows an inline error and blocks print. | `p1-05-text-properties-1280x720.png` |
| P1-6 | A6 | Barcode editor: symbology, data source, human-readable text, quiet zone, rotation. | Changing symbology revalidates data. Invalid data blocks print with a specific message. | `p1-06-barcode-properties-1280x720.png` |
| P1-7 | A6 | QR editor: data, version or auto, error correction, module size, margin. | Canvas preview updates on every change. Error correction level is selectable. | `p1-07-qr-properties-1280x720.png` |
| P1-8 | A6 | Image editor: path, fill, contain, cover, keep aspect, opacity. | Each mode is visibly distinct on canvas. A missing file shows an inline error, not a blank object. | `p1-08-image-properties-1280x720.png` |
| P1-9 | A6 | Shape editor: stroke width and color, fill, corner radius, dash. | Zero-width stroke and no fill are both expressible. | `p1-09-shape-properties-1280x720.png` |
| P1-10 | A6 | Table editor: rows and columns, cell text or expression, column widths, row height, borders, header row. | Rows and columns can be added and removed. Cell expressions validate the same way as text. | `p1-10-table-properties-1280x720.png` |
| P1-11 | A6 | Document editor: width and height with unit, DPI, orientation, margins and safe area, printer and driver, copies. | Switching unit converts existing values. Resizing warns about objects outside the new page. | `p1-11-document-properties-1280x720.png` |
| P1-12 | A3, A8 | Shortcut hints in tooltips and a shortcuts help dialog. | Every toolbar action appears in the dialog with its shortcut. | `p1-12-shortcuts-dialog-1280x720.png` |
| P1-13 | A2 | Splitters with remembered widths and collapse buttons for both side panels. | Widths persist across restart. Minimum widths from §1.5 hold. | `p1-13-panel-resize-1280x720.png` |
| P1-14 | A5, A7 | Zoom, grid, and snap controls mirrored in the status bar; cursor feedback for 8-point scaling. | Status bar always matches canvas state. Each handle shows a distinct resize cursor. | `p1-14-canvas-controls-1280x720.png` |

### 3.4 P2 — polish

| ID | Anchor | Change | Acceptance | Screenshot |
|---|---|---|---|---|
| P2-1 | A1, A3 | One icon source for the whole app. No emoji. | All icons share stroke width and size, and render at 150% scaling. | `p2-01-icon-set-1280x720.png` |
| P2-2 | A5, A4 | Right-click context menus for canvas objects and the Objects panel: cut, copy, paste, duplicate, delete, lock, order. | Every action is also reachable from the toolbar or a shortcut. | `p2-02-context-menu-1280x720.png` |
| P2-3 | A4 | Inline rename in the Objects panel, with F2. | Empty and duplicate names are rejected with a message. Escape cancels. | `p2-03-inline-rename-1280x720.png` |
| P2-4 | A2 | Non-blocking notification area for autosave, export, and errors. | Messages do not cover the canvas selection. Errors stay until dismissed. | `p2-04-notifications-1280x720.png` |
| P2-5 | A6 | Color picker with swatches and a hex field. | Hex input accepts `#RRGGBB` and rejects invalid values. | `p2-05-color-picker-1280x720.png` |
| P2-6 | A2, A5 | High-DPI pass at 150% and 200%: crisp 1px lines, aligned rulers. | No blurred borders or half-pixel seams at 150%. | `p2-06-high-dpi-1920x1080.png` |
| P2-7 | A3, A4, A6 | Keyboard-only path through toolbar, panels, and property editor. | Every action in §2 can be reached without a mouse. | `p2-07-keyboard-focus-1280x720.png` |

The five features in §4 are tracked there and must not be duplicated as punch list items.

## 4. Continuation sequence for ds1017

One step per change set. Each step ends in a shippable state and must pass §5 before the next begins. Do not start a step while a P0 item is open.

### Step 1 — Batch print dialog

- **Goal:** a UI over the existing batch print path.
- **Anchors:** A3, A8, A9.
- **Scope:** record source, record range, copies, printer and driver, per-record variable mapping, progress with cancel, failure summary. Reuse the record source the CLI batch path already accepts; confirm its format. Driver list stays tspl and zpl.
- **Depends on:** P0-1, P0-5.
- **Done when:** a 50-record file prints with correct per-record `{DATE}`, `{TIME}`, and `{COUNTER}` values; cancel stops after the current label; failures list the record number and reason; the UI stays responsive during the run.
- **Screenshots:** `s1-batch-print-dialog-1280x720.png`, `s1-batch-print-progress-1280x720.png`.

### Step 2 — Product library: multiple tables and images

- **Goal:** one product holds several tables and several images, and any of their fields can bind to objects.
- **Anchors:** A4, A6, A9.
- **Scope:** data model change, Products panel sections for each table and image, binding picker with table prefix, migration for existing product files.
- **Depends on:** P1-4.
- **Done when:** a product with two tables and three images shows all five; the binding picker lists fields from both tables with their table name; a missing field shows an inline error; files saved before this step still open.
- **Screenshots:** `s2-product-library-multi-table-1280x720.png`, `s2-binding-picker-1280x720.png`.

### Step 3 — Component library

- **Goal:** save a selection as a reusable component and insert it later.
- **Anchors:** A4, A5, A9.
- **Scope:** Components section in the Library panel, save from selection, insert, named parameters for text and barcode data, thumbnail, persistence.
- **Depends on:** P1-2, and the binding picker from step 2.
- **Done when:** a three-object group can be saved, inserted into a new label, and edited through its parameters; components persist across restart; duplicate names are rejected with a message.
- **Screenshots:** `s3-component-library-1280x720.png`, `s3-component-insert-1280x720.png`.

### Step 4 — Print preview

- **Goal:** preview the exact raster that will be sent to the printer.
- **Anchors:** A5, A8.
- **Scope:** preview surface fed by the same render pipeline as print, record navigation for batches, 1:1 and fit zoom, effective DPI and driver display, warnings when preview and printer settings differ.
- **Depends on:** step 1 for record navigation.
- **Done when:** preview pixels match print output for text, barcode, QR, image, and table at 203 and 300 dpi; record navigation works across a batch; a typical label previews in under one second.
- **Screenshots:** `s4-print-preview-1280x720.png`, `s4-print-preview-records-1280x720.png`.

### Step 5 — Dark theme and i18n

- **Goal:** a second theme from the same tokens, and a string table for all UI text.
- **Anchors:** A1, plus every draw function.
- **Scope:** semantic tokens from P0-1, theme switch with persistence, all user-facing strings moved to a locale table, at least zh-CN and en-US, CJK font fallback.
- **Depends on:** P0-1 closed; no hard-coded strings or colors left.
- **Done when:** switching theme changes every surface with no unreadable text under the §1 contrast rule; a search for user-facing literals in draw code finds none; the layout holds with the longer English strings at 1280×720.
- **Screenshots:** `s5-dark-theme-1280x720.png`, `s5-dark-theme-1920x1080.png`, `s5-i18n-en-1280x720.png`, `s5-i18n-zh-1280x720.png`.

## 5. Handoff checklist

### 5.1 Build and run

- Use pwsh 7 (`pwsh.exe`) for all commands; the older shell times out on this machine's builds.
- `cargo fmt --all`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`
- `cargo build --release`
- `cargo run -p label-ui` — the binary is expected to be `label-studio`; confirm with `cargo run -p label-ui --bin label-studio`.
- Record release binary sizes in the change notes.

### 5.2 Screenshot capture

- Add a deterministic capture mode: an environment variable for the fixture document and one for the output directory, then request an egui viewport screenshot and save the returned image from the update loop. Confirm the exact egui 0.38 API for requesting and receiving the screenshot before relying on it.
- If in-process capture does not work on this renderer, fall back to an OS-level window capture scripted in pwsh.
- Keep fixtures in `docs/screenshots/fixtures/` so before and after shots show the same document.
- Capture 1280×720 and 1920×1080 at 100% scaling, then re-check at 150%.

### 5.3 Verification

- Close each §3 item only against its acceptance text, with the named screenshot present.
- Regression on every change: open an existing label, edit, save, reopen; undo and redo; autosave; expression engine (`{DATE}`, `{TIME}`, offsets, `{COUNTER}`, string functions, mod10, mod43); ZPL `^GFA` and TSPL output unchanged.
- No panic at the 1280×720 minimum window size, and none while resizing panels.
- fmt and clippy clean before handoff.

### 5.4 Known constraints

- egui 0.38 is pinned. Immediate mode: no retained widget tree, so layout is recomputed every frame; avoid per-frame allocation for large object counts.
- Native only. No web frontend, no Tauri or WebView, no HTML or CSS. All styling goes through `egui::Style`, `egui::Visuals`, and explicit `Painter` calls.
- Check 0.38 naming before use: corner radius type, `Stroke`, `Shadow`, and `FontDefinitions` have changed across releases.
- Microsoft YaHei is a Windows system font and must not be redistributed. Load it from the system font directory at runtime, fall back cleanly, and confirm that face selection from the `.ttc` collection works with the pinned egui version.
- UI print protocols are `auto` / `tspl` / `zpl` / `epl` / `cpcl`; keep them in sync with `label-render`.
- No dark-specific colors before step 5; they would break the token swap.
- No new crate dependency without adding it here.

### 5.5 Open questions to confirm on first read

- Exact symbol names for the §2.6 anchors.
- Package and binary name for the UI crate.
- Batch record source format used by the CLI.
- Storage format for library, templates, and products, and the migration path for step 2.
