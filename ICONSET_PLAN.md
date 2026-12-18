# Graphite Icon Creator — implementation plan

How to meet every requirement in [Promt.md](Promt.md) by building on what Graphite already has. The layout follows the Rhino-style reference: a top tabbed toolbar, a left quick-access shelf, a central canvas, and right-side tabbed panels.

## Core idea: one document = one icon set

| Concept | Graphite representation |
|---|---|
| Icon | An **artboard** whose name is the icon's base ID (for example `home`) |
| Variant | An artboard named `home_32x32_dark`, generated from the base artboard |
| Icon family | The base artboard plus its variants. They are laid out as one block and never split when wrapping |
| Icon-set project settings | One JSON blob stored as an undoable **document attribute**. It holds sizes, themes, color rules, scaling rules, icons per row, spacing, global variables, and variant lineage |
| Global layer | A layer stored once and wired into every artboard. Graphite's graph already allows one output to feed many inputs |
| Per-icon layer | Ordinary layers inside an artboard |
| Batch edit or regeneration | One `AddTransaction` plus `NameInteraction("Regenerate 24 variants")`, so it is a single labeled step in the existing History panel |

This keeps the existing tools (select, shape, pen, path, booleans, snapping, export) working on icons unchanged. It also makes the document format a normal `.graphite` file, which covers the "project file" requirement.

## What exists, what's partial, what's new

Legend: ✅ exists (expose it in the UI) · 🟡 partial (extend it) · 🆕 new work

### 1. Workspace and navigation
- 🆕 **Top tabbed toolbar** (Draw / Modify / Grid & Align / Variants & Export). Add a new `LayoutTarget::TopToolbar` rendered under the title bar, using `RadioInput` tabs with rows of `IconButton`s. Flyouts use `PopoverButton`.
- 🟡 **Left shelf.** Reorder the tool shelf (`tool/utility_types.rs:287,450`) to: select, rectangle, ellipse, polyline/pen, path, corner rounding, fill, navigate. Add flyouts that hold related shapes (polygon, star, line, arc) and pen/spline/freehand.
- 🆕 **Right panels**: Icon List, Box Editor, Global Variables, Colors, and SVG Code, alongside the existing Layers panel. Each panel is a Rust-built widget layout plus a roughly 10-line Svelte shell, following the existing `Collaboration` panel. The default dock layout becomes canvas | [Icon List · Layers · Box Editor · Variables · Colors] over [SVG Code].
- 🆕 **Layout engine**: icons per row, spacing, and family grouping that never splits a family. It runs as a "Reflow layout" command, and again automatically after generation.

### 2. Drawing, geometry, alignment
- ✅ Rectangle, ellipse, polyline and line drawing, fill and stroke, path editing, dragging and resizing.
- ✅ Grid snapping, plus snapping to edges, centers, corners, anchors and midpoints (`SnappingState`).
- 🟡 **Grid geometry before drawing.** A per-icon grid preset (for example a 24-unit grid with 1-unit subdivisions) sets the grid origin to follow the artboard (`origin_follows_artboard` already exists).
- 🟡 **Align** exists. 🆕 Add **Distribute horizontally/vertically** and **Space evenly** commands.
- 🆕 **Box Editor panel** (as in the screenshot): size W/H, scale, position X/Y and rotation. Each row has a Uniform toggle and an increment stepper, and the panel works on the current selection.
- 🆕 **Keyline guides**: circle, square, tall and wide rectangles, and diagonals, drawn as an optional overlay per artboard (`overlays/grid_overlays.rs`).

### 3. Styles, corners, layers
- 🆕 **Global Variables panel**: named colors, radii, stroke widths and outline widths. Values are bound to layer inputs, and "apply" updates every bound input in one undo step. Each variable can be a preset or a custom number.
- 🟡 **Corner rounding.** The rectangle node already supports per-corner radii, and a `Round Corners` node exists. 🆕 Add a corner-rounding tool: select corners (multi-select with Shift) and drag a handle or type a radius. Shared radius uses a variable, and individual overrides stay possible.
- 🟡 **Multi-selection** of shapes and layers exists. 🆕 Add multi-select of icons in the Icon List, with batch actions.
- 🆕 **Global vs per-icon layers.** Global layers live in a hidden "Globals" artboard and are wired into every icon. The Layers panel shows a 🌐 badge, and editing one shows a "Affects all N icons" banner.
- 🆕 **Scope indicator** in the status area: *Whole set* / *N selected icons* / *This icon only*.

### 4. Size and theme variants
- 🆕 **Variants & Export tab**:
  - Target sizes (64/32/24 and custom), and themes (bright and dark).
  - Scaling rules: geometry scale = target ÷ base, and stroke compensation `stroke × scale^k`, where k is configurable (0 = proportional, 1 = constant visual weight).
  - Color transition rules: a table that maps colors per theme.
- 🆕 **Generate**: duplicate each base artboard (`duplicate_layer`), wrap its content in a scale transform, adjust stroke weights (`stroke_set`), and remap colors. IDs follow `id_{w}x{h}_{theme}`.
- 🆕 **Layout**: bright block above dark block. Within each family the largest size comes first and smaller sizes sit below their parent, with columns aligned across sizes and themes.
- 🆕 **Duplicate-ID warnings** appear in the Icon List and in pre-export validation.
- ✅ Variants are ordinary artboards, so they stay independently editable.

### 5. Regeneration and undo
- 🆕 **Lineage**: each variant stores its base ID, the rules it was made with, and a content hash taken at generation time. If the current content differs from that hash, the variant shows a "✎ edited" badge.
- 🆕 **Regenerate scopes**: whole set, one family, one variant, or "apply this variant to its siblings". Before running, a confirm dialog lists the edited variants that would be overwritten. Variants outside the scope are left alone.
- ✅ **Undo and History panel** exist. Each batch action is one named transaction.

### 6. Input modes
- 🆕 **Preference**: Settings → Interface → **Input Mode**, with the options Auto, Compact, Spacious and Hybrid.
  - Compact is today's UI.
  - Spacious uses the existing `ui_scale` plus a CSS variable for 44–48 px targets and larger handles.
- 🆕 **Touch support**:
  - a floating quick-action bar
  - on-screen Shift, Ctrl and Alt toggles that feed the input preprocessor
  - long-press to open flyouts
  - pinch to zoom and two-finger pan

  This is the largest frontend-only item.

### 7. Workflow tools
- ✅ Live booleans: Union, Subtract, Intersect, and Difference (Exclude). Flatten = "Make Path Editable".
- ✅ Stroke → fill: Layer → Expand Fill/Stroke.
- ✅ Mirror and radial repeat nodes. 🆕 Add one-click buttons in the Modify tab that insert and configure them.
- 🆕 **Actual-size preview panel** at 16, 24 and 32 px on light and dark backgrounds. 🆕 Optional pixel snapping of strokes on export or regeneration for small sizes.
- 🟡 **Theme backdrops**: artboard backgrounds per theme group, plus a subtle overlay behind the bright and dark blocks.

### 8. SVG inspection and export
- 🆕 **SVG Code panel**: read-only monospace view of the selected icon's SVG, re-rendered on change through the existing clipboard-render path (`ExportTarget::Clipboard`).
- 🟡 **Clean output**: strip `xmlns:graphite` and editor attributes, make `viewBox` consistent, and add optional coordinate rounding.
- 🆕 **Batch export**:
  - one SVG per artboard, named by ID
  - a `<symbol>` sprite keyed by ID
  - a laid-out sheet (all artwork)
  - PNG and WebP previews

  One-click options: optimize, strokes → fills, and omit `width`/`height`. A desktop build writes to a folder; the web build downloads a zip.
- 🆕 **Pre-export validation**: duplicate IDs, missing variants, empty or invalid artboards, and file-name conflicts.
- 🆕 **Starter presets** in New Document: 24×24, 32×32 and 64×64 icon sets with a matching grid.

### Additional recommendations
- 🆕 Lineage display (§5) · ✅ Autosave and recovery (already built in) · 🆕 Reflow/reset layout (§1) · 🆕 Validation (§8).

## Build order (quickest path to a usable tool)

1. **Icon-set model + Icon List panel + layout engine.** Includes the document attribute, artboard naming, reflow, and duplicate-ID warnings. *Foundation for everything else.*
2. **Variant generation and regeneration.** Sizes, themes, scaling and color rules, lineage, edited badges, scoped regenerate, and single-step undo.
3. **Top tabbed toolbar + left shelf flyouts + default dock layout.** Exposes the existing booleans, mirror, repeat, stroke→fill and align.
4. **Box Editor, SVG Code, Actual-size preview panels.**
5. **Batch export, sprite, sheet, validation, starter presets.**
6. **Global Variables + Colors panels, global layers, scope indicator.**
7. **Keylines, distribute/space, corner-rounding tool.**
8. **Input modes and touch.**

Steps 1–2 are the "Phase 1 + variants" scope. Each step is shippable on its own.

## Running it

```
cargo run          # dev server at http://localhost:8080 (web)
cargo run desktop  # desktop app
```

## Build status

Everything in the build order above is implemented. Where it lives:

| Area | Code |
|---|---|
| Settings, naming, layout engine, color and stroke rules, SVG cleanup, sprite and sheet | `editor/src/messages/portfolio/icon_set/utility_types.rs` (unit tested) |
| Icon List, generation and regeneration, Box Editor, variables, colors, global layers, export, validation, top toolbar | `editor/src/messages/portfolio/icon_set/icon_set_message_handler.rs` |
| Per-icon render for code, previews and export | `NodeGraphExecutor::submit_icon_render` in `editor/src/node_graph_executor.rs` |
| Keylines and theme-block outlines | `keyline_overlay` and `theme_block_overlay` in `overlays/grid_overlays.rs` |
| Input Mode preference | `preferences/utility_types.rs` (`InputMode`), Preferences dialog, Interface section |
| Panels and toolbar UI | `frontend/src/components/panels/{IconList,BoxEditor,Variables,Colors,SvgCode}.svelte`, `window/TopToolbar.svelte`, `window/TouchQuickBar.svelte` |

Deviations from the plan, found while testing:

- The settings are stored with the document's view settings, not as an undoable attribute. Variant lineage is never pruned, so undoing a generation leaves records that point at deleted artboards; those are ignored.
- A layer's scale does not scale its stroke, so generated stroke weights are written directly as visible pixel widths.
- Creating the first icon in an infinite-canvas document removes the untouched, locked "Background" layer, since the first artboard would otherwise adopt it.
- Strokes → fills on export converts the strokes in the document as its own undo step, then asks you to export again. Undo afterwards restores the strokes.

## Running it

- Browser: `cargo run`, then open http://localhost:8080
- Desktop app: `cargo run build desktop` builds `target/release/Graphite/Graphite.exe`
