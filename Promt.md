# Prompt: Improve GodSVG for icon-set creation

Redesign the GodSVG editor UI to make drawing, organizing, and refining consistent icon sets fast and intuitive. The workspace should keep icons and generated variants visible and editable together; generation should not send variants to a separate export-only view.

## 1. Workspace and navigation

Organize the workspace around a central editing area, a top tabbed toolbar, a left quick-access toolbar, and right-side inspector panels.

- **Top toolbar:** Use workflow tabs for **Draw**, **Modify**, **Grid & Align**, and **Variants & Export**. Tool-group buttons can open flyouts or sub-palettes for specialized tools.
- **Left toolbar:** Keep frequently used tools accessible: select/transform, rectangle, circle, polyline, path editing, corner rounding, fill/stroke, and pan/zoom. Include flyouts for related tools.
- **Right panels:** Provide tabs for **Icon List**, **Layers**, **Box Editor**, **Global Variables**, and **Colors**, along with GodSVG’s live SVG code inspector. Sync the code inspector with the selected icon or variant.

Keep icons and variants arranged in a clear, consistent layout. Let the project set the maximum number of icons per row and the spacing between them. Treat each icon and its variants as a grouped family; don’t split that family when the layout wraps.

## 2. Drawing, geometry, and alignment

Provide intuitive tools for drawing and editing basic shapes, including circles, rectangles, and polylines. Support fills, outlines, path editing, and direct manipulation such as drawing, dragging, and resizing.

Let users set an icon’s grid geometry before drawing. Add snapping to the grid and, where useful, to other shapes, edges, centers, and key points. Provide simple tools for aligning and spacing shapes.

Support optional numeric inputs for precise geometry and operations, without making them necessary for everyday drawing. Include editable fields, steppers, or other suitable controls for dimensions, positions, line widths, and operation values.

Include optional keyline guides for common icon proportions, such as circles, squares, tall and wide rectangles, and diagonals.

## 3. Styles, corners, and layers

Make reusable settings easy to set and update across an icon or icon set. These should include colors, corner-rounding radii, line widths, outline thicknesses, and other frequently reused style values. Support both shared presets and custom numeric values.

Let users select and round multiple corners at once while preserving the ability to adjust individual corners. Support multi-selection of shapes, corners, layers, and icons for batch editing wherever practical.

Clearly distinguish:

- **Global layers:** Shared across the icon set. For example, a global background layer exists in every icon, and changing its properties affects them all.
- **Per-icon layers:** Belong only to the selected icon.

Make it clear when an edit affects an entire set, a group of selected items, or only one icon or variant.

## 4. In-editor size and theme variants

Let users define target icon sizes, such as 64×64, 32×32, and 24×24. Provide a single action to generate variants for the whole set from the base icons. For example, users might draw a set of 64×64 white icons, then generate the smaller sizes and, separately, bright and dark versions.

Keep every generated variant in the editing area so it can be inspected and edited individually. Support configurable scaling rules—for example, scaling down geometry while increasing line or outline thickness to preserve visual weight.

For layout:

- Keep each icon’s family grouped together.
- Place each smaller size below its corresponding larger-size parent.
- Arrange the bright set above the dark set, with the same size ordering in each: largest first, then progressively smaller sizes.
- Keep corresponding icons aligned across size and theme variants.

Allow each icon to have an editable base ID. Give generated variants IDs that identify their size and theme, for example `id_64x64_bright`, `id_64x64_dark`, `id_32x32_bright`, and `id_32x32_dark`. Warn about duplicate IDs.

Let users configure color-transition rules for bright and dark variants. Make generated variants independently editable after creation.

## 5. Variant regeneration and undo

Let users rerun scaling or color transitions at different scopes:

- The entire icon set
- One icon and its variants
- A selected variant
- One icon’s selected variant applied to its related copies

Before regeneration, make the affected scope clear and ask for confirmation if manual edits will be overwritten. Preserve unrelated variants. Show which variants have manual edits that diverge from their generation rules.

Record regeneration and other batch actions, such as updating global variables, as single, clearly labeled undo steps. Provide a lightweight history list.

## 6. Input modes and accessibility

Add an **Input Mode** setting under **Settings → Interface & Input** with these options:

- **Auto**
- **Keyboard & Touchpad (Compact)**
- **Touchscreen / Convertible (Spacious)**
- **Hybrid**

The compact mode should favor dense controls, hover tooltips, and keyboard shortcuts. The spacious mode should use larger touch targets (around 44–48 px), more generous spacing, larger handles, a floating quick-action bar, and numeric steppers or keypad controls. Support long-press flyouts and optional on-screen Shift, Ctrl/Cmd, and Alt toggles for multi-selection and constrained edits. Drawing, selecting, and manipulating objects on a touchscreen should feel natural.

## 7. Workflow tools

Provide optional tools that speed up common icon workflows:

- **Boolean operations:** Live Union, Subtract, Intersect, and Exclude operations that keep source shapes editable until flattened.
- **Stroke conversion:** One-click conversion of strokes to fills.
- **Symmetry:** Live mirror drawing and duplicate-around-center (radial array) tools.
- **Actual-size preview:** A compact preview at common sizes, such as 16 px, 24 px, and 32 px, on both light and dark backgrounds. Optionally snap strokes to pixel or half-pixel boundaries for smaller sizes.
- **Theme visibility:** Show subtle contrasting backdrops behind bright and dark variant groups so they remain visible in the editor.

## 8. SVG inspection and export

Keep the live SVG code inspector synced to the selected icon or variant. Provide clean, predictable SVG output with minimal redundant markup, consistent `viewBox` handling, and optional coordinate rounding.

Let users export either one SVG per icon, named by its ID, or a combined SVG. For combined export, support both:

- An SVG sprite using `<symbol>` elements keyed by icon ID
- A laid-out SVG sheet

Include one-click export options to optimize SVG markup, convert strokes to fills, and omit explicit `width` and `height` while retaining the `viewBox`. Support batch export of PNG and WebP previews.

Provide starter project presets, such as 24×24, 32×32, and 64×64 grids.

## Design priorities

- Make common icon tasks quick, with precise controls available when needed.
- Keep generated variants visible and editable alongside their source icons.
- Make shared settings, per-icon settings, and variant overrides easy to distinguish.
- Keep layout, naming, regeneration, and export behavior predictable.
- Make batch changes safe and easy to undo.

## Additional recommendations to review

These are suggested additions beyond the requirements above:

- **Variant lineage:** Show which base icon and generation rules produced each variant, so users can understand and manage how variants relate.
- **Autosave and recovery:** Autosave project changes and provide recovery after unexpected closure.
- **Layout controls:** Offer a command to reflow or reset the variant layout after users move icons manually.
- **Project validation:** Provide a compact pre-export check for duplicate IDs, missing variants, invalid SVG, and export naming conflicts.