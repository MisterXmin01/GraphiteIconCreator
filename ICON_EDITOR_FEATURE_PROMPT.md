# Prompt: Turn an open-source vector editor into an icon-set creator

Copy everything below the line into a new session. Replace `<BASE PROJECT>` with the editor you are forking (for example Graphite, GodSVG, Inkscape or Penpot). Attach a screenshot of the layout you want, if you have one.

---

You are working in a fork of `<BASE PROJECT>`. Turn it into an editor for drawing, organizing, generating and exporting consistent **icon sets**. Reuse the base editor's tools wherever you can. Build only what is missing.

Work in this order:
1. Read the base project.
2. Map every requirement below to "already exists", "partly exists" or "new". Write that map to `ICONSET_PLAN.md`.
3. Build in the order given at the end.

Ask me before any decision that changes scope. After each step, test it in the running app, not only with unit tests. Show me screenshots.

## 0. Core model: one document = one icon set

- An **icon** is a frame or artboard. Its name is the icon's base ID, for example `home`.
- A **variant** is another frame generated from its base icon. It is named `{id}_{w}x{h}_{theme}`, for example `home_32x32_dark`.
- A **family** is a base icon plus all its variants. A family is laid out as one block and is never split when the layout wraps.
- **Project settings** are saved in the document file. They include:
  - sizes, themes, scaling rules and color rules
  - icons per row and spacing
  - the palette and global variables
  - folders, export options and pixel snap
  - variant lineage
- A **global layer** is stored once and appears in every icon. A **per-icon layer** belongs to one icon only.
- Every batch action is **one named undo step**. Examples: "Regenerate 24 variants", "Updated variable stroke-width".
- The project file is the editor's normal document format. Autosave and crash recovery must cover it.

## 1. Workspace layout

**Top tabbed toolbar.** It sits under the menu bar and has four tabs:

| Tab | Contents |
|---|---|
| **Draw** | Every drawing tool, including Navigate, Gradient and Round Corners. Plus "New Icon" and "Import Reference". |
| **Modify** | Duplicate, Group, Ungroup; booleans; Expand stroke → fill; Mirror; Radial repeat; Offset path, Simplify, Smooth, Close paths, Reverse paths; Split path at points. |
| **Grid & Align** | Grid presets, keylines, align, distribute, space evenly. |
| **Variants & Export** | Base size, target sizes, stroke rule; a **Generate** dropdown; the export mode; an **Options ⚙** popover; Check; Export. |

**Rules for the toolbars:**
- The tab row sits *above* the tool row.
- The toolbars are rounded panels and wrap cleanly without gaps.
- No toolbar row may change height or jump to a third row when the selection changes.
- The canvas control bar is **always exactly two rows**:
  - row 1: tool options
  - row 2: view controls (zoom, render mode, node graph)
- When a row is too narrow, it scrolls sideways instead of wrapping.

**Variants & Export stays on one row:**
- Generate, Regenerate and Reflow are **one button with a dropdown**. The sections are:
  - Generate missing variants · Reflow layout
  - Regenerate entire set · selected icons and their variants · selected variants · apply selected variant to its related copies
- All checkboxes go in **one Options popover** with "Generation" and "Export" headings. They are: pixel snap, optimize, strokes → fills, no width/height, PNG, WebP.

**Left quick-access shelf.** It holds select/transform, rectangle, ellipse, polyline/pen, path edit, corner rounding, fill/stroke and pan/zoom. Related tools open as flyouts, for example polygon, star, line and arc, or pen, spline and freehand. Groups are separated by dividers, with no empty gaps.

**Right panels.** They are docked tabs:
- **Icon List**
- **Layers**
- **Box Editor**
- **Global Variables**
- **Colors**

Under them sits a second dock with **SVG Code**, **Inspector** and **History**.

Every panel must scroll with the mouse wheel, the touchpad and touch. See §10.

**Default window state.** The app opens maximized, with the drawing visible. Never fit the view to a zero-size or minimized viewport.

## 2. Icon List panel

- It lists every base icon. Each icon expands to show its variants.
- Each row has:
  - a checkbox for multi-select
  - the ID, editable inline
  - an "edited" badge
  - a zoom-to button
  - a regenerate button
- The panel can be collapsed.
- Icons can be put in **folders**. A folder can be created from the checked icons, has a "Move here" button, and can be collapsed.
- Duplicate IDs are shown as a warning in the list.
- Selecting an icon in the list selects it on the canvas, and the reverse.
- A **scope line** always says what an edit will affect: "Scope: whole set (N icons)", "N selected icons" or "this icon only".

## 3. Drawing, geometry and alignment

- Use the base editor's shapes, pen, path editing, fills and strokes, drag and resize.
- **Grid presets** are set before drawing, for example a 24-unit grid with 1-unit subdivisions. The grid's origin follows the icon.
- Snapping works to the grid, edges, centers, corners, anchors and midpoints.
- **Align**, **Distribute horizontally/vertically** and **Space evenly** are available.
- **Keyline guides** are an optional overlay on every icon: circle, square, tall rectangle, wide rectangle, diagonals.
- **Box Editor panel.** It acts on the current selection and has:
  - rows for W/H, scale, X/Y and rotation
  - on each row, a uniform toggle and an increment stepper
  - corner radii, all corners or each one separately
- **Resizing never distorts rounded corners.** After a scale or resize, move the scale into the shape's real width and height, so a radius stays a circular arc. Skip this when the shape is skewed.
- Numeric input is always optional. Everyday drawing must work by direct manipulation.

## 4. Corners, styles and layers

- **Draggable corner handles** appear on selected rectangles, for up to about 8 selected shapes.
  - Dragging a handle sets that corner's radius.
  - **Shift + drag** sets all four corners.
  - The cursor changes over a handle.
  - One drag is one undo step, named "Rounded a Corner" or "Rounded All Corners".
  - Escape or right-click cancels the drag.
- **Global Variables panel.** It holds named colors, radii, stroke widths and outline widths. Variables are bound to layer properties. Changing a variable updates every bound property in one undo step. A variable can be a preset or a custom number.
- **Colors panel / palette.** "Replace color across the set" is one undo step.
- **Every color picker in the app** shows the palette and the color variables as clickable swatch rows. Clicking a swatch applies it.
- **Global layers** are marked with a 🌐 badge in Layers. Editing one shows a note: "Affects all N icons". "Make selected layers global" is one action.
- **Selection:**
  - Shift+click adds to the selection.
  - **Ctrl+click (Cmd on Mac) removes** the clicked item from the selection.
  - Box and lasso select work with the same modifiers.

## 5. Size and theme variants (in the editor, not export-only)

**Settings:**
- the base size, for example 64
- target sizes, for example 32 and 24
- themes, bright and dark
- the stroke rule, for example 60%

**Scaling:**
- Geometry scale = target ÷ base.
- Stroke weight = `stroke × scale^k`. A k of 0 means proportional; a k of 1 means constant visual weight.
- Stroke weights are written as real pixel widths, because scaling a layer may not scale its stroke.

**Color rules:** a table that maps colors per theme, used for bright → dark.

**Generate** duplicates each base icon, scales it, adjusts its strokes and remaps its colors. Every variant stays on the canvas and stays editable.

**Layout:**
- Each family is one column block. Smaller sizes sit below their parent.
- The bright block sits above the dark block, with the same size order in both.
- Columns line up across sizes and themes.
- Icons per row and spacing are settings. A family is never split.
- "Reflow layout" restores the layout after manual moves.

**Theme backdrops:** a subtle contrasting background behind the bright and dark groups, so white icons stay visible.

## 6. Regeneration, lineage and undo

- Each variant records its base ID, the rules it was made with, and a content hash taken when it was generated.
- If the variant's current content differs from that hash, it shows an **"✎ edited"** badge.
- Regeneration can be scoped to:
  - the whole set
  - selected icons and their variants
  - selected variants
  - "apply this variant to its related copies"
- Before regenerating, a dialog lists the edited variants that would be overwritten and asks for confirmation. Variants outside the scope are never touched.
- Every regeneration or batch edit is one labeled step in the History panel.

## 7. Workflow tools

- **Live booleans:** Union, Subtract, Intersect and Exclude. Sources stay editable until flattened.
- **Strokes → fills** in one click.
- **Mirror** and **radial repeat** (duplicate around a center), inserted with one click.
- **Path operations:** offset, simplify, smooth, close, reverse, split at points.
- **Actual-size preview** at 16, 24 and 32 px, on light and dark backgrounds.
- **Pixel snap:** optionally snap strokes to whole or half pixels at small sizes.
- **Reference images:**
  - Import any picture or SVG, through a "Reference" button on the Draw tab.
  - It is shown half see-through and locked, in its own frame beside the icons, never inside an icon.
  - It is excluded from icons, variants, layout, color replacement and export.
  - An SVG icon sheet imported as a reference stays one picture. It is not split into icons.

## 8. Import

- **Importing an icon sheet** (one SVG with many icons in it) splits it into one icon per group.
  - Background rectangles and labels are not counted as icons.
  - Test this with a real sheet and check the count.
- Importing a single SVG or a picture works as in the base editor.
- Imported content must render correctly: gradients, transforms and viewBox offsets.

## 9. SVG code, validation and export

- **SVG Code panel:** live, read-only SVG of the selected icon or variant.
- **Clean output:**
  - no editor-only attributes or namespaces
  - a consistent `viewBox`
  - optional coordinate rounding
- **Export modes:**
  - one SVG per icon, named by ID
  - an SVG sprite with `<symbol id="…">`
  - a laid-out SVG sheet
- **Options:**
  - optimize
  - strokes → fills
  - omit width and height (keep the viewBox)
  - batch PNG and WebP previews
- The desktop build writes to a folder. The web build downloads a zip.
- **Pre-export check:** duplicate IDs, missing variants, empty or invalid icons, file-name conflicts.
- **Starter presets** in New Document: 24×24, 32×32 and 64×64 icon sets with a matching grid.

## 10. Input: mouse, touchpad, wheel and touch

**This section is mandatory, and it is where the previous attempt fell short.** Test every point on the **desktop build** with real hardware, not only in a browser.

**Input Mode setting.** It lives under Settings → Interface & Input:
- **Auto:** follows the device.
- **Compact (keyboard & touchpad):** dense controls, hover tooltips, shortcuts.
- **Spacious (touchscreen / convertible):** 44–48 px touch targets, bigger handles and more spacing.
- **Hybrid:** compact layout with the touch aids available.

**Touch aids:**
- a **floating quick-action bar**
- **on-screen Shift, Ctrl/Cmd and Alt toggles** that feed the same modifier state as the keyboard
- **long-press** opens flyouts and context menus
- numeric steppers or a keypad for fields

**Touch must actually work:**
- One-finger draw, select, drag and resize on the canvas.
- **Two-finger pan and pinch-zoom** on the canvas.
- **One-finger scroll** in every panel, list and popover.
- Tap acts as a click, and long-press acts as a right-click.
- Handles are large enough to hit with a finger.

**Embedded-webview desktop apps (CEF, WebView2, Electron, Tauri):**
- Check that touch and pointer events are forwarded from the native window to the webview and to the canvas at all. A native window layer often swallows them, or turns them into mouse events with no pointer type.
- Write a small test page that logs `pointerdown`, `pointerType` and `touchstart`. Confirm what arrives *before* building gestures.

**Wheel and touchpad scrolling in panels:**
- High-resolution touchpad wheels send many tiny deltas. Accumulate fractional remainders; never round each event to zero or to a full page.
- Convert line and page delta modes to pixels yourself.
- Check that wheel events over a panel are routed to that panel, never to the canvas. A stale canvas-bounds rectangle in the native layer can send panel scrolls to the canvas.
- Scrolling must never jump to the bottom and then get stuck.
- If the webview's own scrolling is unreliable, scroll the nearest scrollable ancestor manually in JS, and clamp each step.
- Scrolling must work in: Icon List, Layers, Box Editor, Variables, Colors, SVG Code, History, the Modify tab and the dropdowns.

## Build order (each step must be usable on its own)

1. Icon-set model, Icon List and layout engine. This covers project settings, ID naming, reflow and duplicate-ID warnings.
2. Variant generation and regeneration: sizes, themes, scaling and color rules, lineage, edited badges, scoped regeneration, single-step undo.
3. The top tabbed toolbar, the left shelf flyouts and the default panel layout.
4. The Box Editor, SVG Code and actual-size preview panels.
5. Export (per icon, sprite and sheet), PNG and WebP, validation and starter presets.
6. Global Variables and Colors panels, palette swatches in every color picker, global layers, the scope line.
7. Keylines, distribute and space, the corner handles and the corner-rounding tool, icon-sheet import, reference images.
8. Input modes, **touch** and panel scrolling. Verify these on the desktop build.
9. A desktop build that opens maximized and works fullscreen.

## Definition of done

- Every item above works in the running desktop app, not only in the browser build.
- Every batch action is one named undo step.
- Unit tests cover: naming, layout, color and stroke rules, SVG cleanup, sprite and sheet output, sheet splitting.
- You have shown me screenshots of each area, and you have told me plainly what is not finished.
