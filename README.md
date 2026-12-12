# Fast Vector Editor on Vello — Project Plan

Dec 1, 2026 · @Dz

## Goals and scope

Build a small, very responsive 2D vector editor in Rust on Vello: a usable MVP (M0–M4), then a polished 0.1 release (M6). The Windows build and PowerPoint paste come after 0.1 (M7).

**Goals**

- Xara-like responsiveness: pan, zoom and drag stay at 60 fps with 10,000 paths on a mid-range x86-64 machine, with no GPU required.
- Optional GPU acceleration through the same renderer interface, chosen at startup or switched at runtime.
- Core editing: shapes, Bézier paths, node editing, fills, strokes, gradients, groups, layers, boolean operations, text.
- Interop: own native format, SVG and PDF import, SVG, PNG and PDF export. Vector paste into PowerPoint on Windows follows after 0.1.
- Linux-first (Debian). A Windows build for the PowerPoint workflow comes after the 0.1 release.

**Non-goals for v1**

- Print workflows (CMYK, spot colours, colour management)
- Raster effects (blur, filters, live effects)
- Animation, real-time collaboration, plugins
- Full-fidelity SVG import: a defined subset only
- Pen-pressure and tablet input

## Architecture and stack

Speed comes from the architecture, not just the rasteriser. The UI thread never waits on rendering: renders run on worker threads, can be cancelled, and redraw only dirty tiles. Every backend sits behind one `Renderer` trait, so CPU, hybrid and GPU are swappable.

&#91;embedded content: architecture · UI, model, scheduler, renderer backends, tile cache\]

Edits flow down to tiles; nothing flows back up to block the UI thread.

| Layer | Choice | Why |
| --- | --- | --- |
| Language | Rust (stable) | Memory safety, fearless threading, and Vello's native ecosystem |
| CPU renderer (default) | vello\_cpu | Multithreaded, SIMD-optimised; needs no GPU |
| GPU renderer (optional) | vello\_hybrid, or classic Vello on GPUs with compute shaders | Same scene description; hybrid also covers weaker GPUs |
| Fallback renderer | tiny-skia | Stable CPU backend if the Vello sparse-strips crates churn |
| Geometry and brushes | kurbo, peniko | Shared with Vello: Bézier maths, flattening, colours, gradients |
| Window and canvas | Qt Quick window; wgpu for GPU rendering | A Qt Quick canvas item shows CPU-rendered tiles; GPU frames render offscreen in wgpu and are copied in, with zero-copy interop after 0.1 |
| UI (panels, menus, dialogs) | Qt 6 Qt Quick (QML) via cxx-qt | Polished look; the bridge is written in Rust; collapsible side panels instead of docking |
| Spatial index | rstar (R-tree) | Fast hit testing and dirty-region queries |
| Booleans | i\_overlay on flattened paths | Robust; curve-preserving booleans (e.g. linesweeper) evaluated later |
| Text | parley (+ fontique) | Linebender text layout and shaping that feeds Vello directly |
| SVG import | usvg | Normalises SVG (CSS, `<use>`, units) into a simple tree |
| PDF export | krilla | Rust PDF writer from the same ecosystem |
| PDF import | hayro (hayro-interpret) | Rust PDF interpreter from the same author as krilla and vello\_cpu; yields paths, fills and images. Fallback: lopdf plus own content-stream interpreter |
| Clipboard | arboard; Windows clipboard API for EMF | Cross-platform basics; vector paste into PowerPoint comes after 0.1 |
| Profiling | tracing + puffin | Frame-time capture in-app and in CI |

The crate choices reflect the ecosystem as of mid-2026. Confirm versions and maturity during M0.

**Render pipeline rules**

1. The document is a compact scene graph with stable object IDs, not an SVG DOM.
2. Each edit is a command: it updates the model, pushes undo, and marks the dirty rectangles.
3. The scheduler bumps a generation counter. Any in-flight render with an older generation is abandoned.
4. Workers render dirty tiles (256 px) at the current zoom into a tile cache keyed by zoom level and position.
5. While dragging, the moving selection renders to its own layer over the cached background. The background is not redrawn.
6. On zoom, the cached tiles are scaled immediately as a preview, then replaced progressively at full quality.
7. Flattened geometry is cached per object per zoom tolerance and rebuilt only when that object changes.

## Milestones and deliverables

There are nine milestones, done in order. M0 is a go/no-go gate on Vello's performance: if it fails, change the backend before investing in M1. M0–M4 together make the MVP, and M6 ends with release 0.1. The Windows build and PowerPoint paste (M7) come after that release. Each milestone ends with a tagged build and a benchmark run.

### M0 — Renderer spike

- [ ] Bare test window via winit + wgpu (the UI toolkit doesn't affect render speed)
- [ ] `Renderer` trait with vello\_cpu and Vello GPU backends, switchable at runtime
- [x] Tile cache, dirty regions, generation-based cancellable rendering on a worker pool
- [x] Benchmark harness: 5k–50k random paths, scripted pan/zoom/drag, frame-time report

**Accept when:** pan and zoom hold 60 fps at 1080p with 10k paths on the CPU backend on the reference laptop (i5-8250U), and the UI thread never blocks for more than 4 ms. **Gate:** if this fails after tuning, switch the default backend to tiny-skia or Skia before M1.

### M1 — Document core and Qt shell

- [x] Scene graph: groups, layers, paths, parametric rectangles and ellipses, transforms
- [x] Styles: solid fill, linear and radial gradients, stroke width, joins, caps, dashes
- [x] Transparency: flat, linear (start, end, angle) and radial (centre, edge, following the shape), with a swap button; applies to fill and stroke together; in the canvas, PNG, SVG and PDF
- [x] Command-based undo and redo
- [x] R-tree hit testing and dirty-rectangle queries
- [x] Native file format v0, versioned, with save and load
- [x] Qt 6 Qt Quick shell via cxx-qt: main window, menus, and a canvas item showing CPU-rendered tiles
- [ ] Build: Cargo with cxx-qt-build against a pinned Qt 6 LTS; CI for Linux (Windows CI joins in M7)

**Accept when:** a 100k-object file opens in under 1 s, a click hit-test takes under 1 ms, 1,000 undo steps round-trip exactly, and save/load round-trip tests pass. The Qt shell shows the canvas and handles window resizing and DPI changes with no visible stutter.

### M2 — Tools and UI panels

- [x] Collapsible QML side panels: layers, properties, colour picker; toolbar and menus
- [x] Selection: click, rubber-band, move, scale and rotate handles
- [x] Rectangle, ellipse and line tools
- [x] Snapping to grid and object bounds
- [x] Keyboard shortcuts and a hand/zoom tool
- [x] Stacking order: bring to front / send to back (Ctrl+F, Ctrl+B), one step forward / backward with Shift

**Accept when:** a simple diagram can be drawn and arranged end to end, and dragging 1,000 selected objects holds 60 fps.

### M3 — Path editing

- [x] Pen tool for Bézier paths
- [x] Node editing: add, delete, smooth/corner conversion, handle dragging
- [x] Boolean ops: union, subtract, intersect, exclude (i\_overlay on flattened paths, then a curve refit)
- [x] Join and break paths, reverse direction, object-to-path conversion

**Accept when:** a reference logo can be recreated by hand, and booleans give correct results on a 200-shape test corpus.

### M4 — Interop: MVP complete

- [x] SVG export, clean and readable
- [x] SVG import of a documented subset via usvg
- [x] PNG export at any DPI through vello\_cpu
- [x] PDF export through krilla
- [x] Clipboard: internal copy/paste, plus SVG and PNG out to other apps

**Accept when:** 50 sample SVGs (Inkscape, Figma, icon sets) import without visible differences within the subset, and exports open correctly in Inkscape and Firefox (PowerPoint is checked in M7).

### M4b — PDF import

- [x] Page picker for multi-page PDFs, with each page imported as a group
- [x] Paths, fills, strokes, dashes, clipping and transforms from content streams
- [x] Embedded raster images placed as image objects
- [x] Text imported as outlines (live text follows once M5 lands)
- [x] Unsupported features (shadings, blend modes, patterns) reported in an import log rather than silently dropped

**Accept when:** 30 sample PDFs (exports from Inkscape, Illustrator, LibreOffice, PowerPoint and a CAD tool) import with matching geometry, and a 20-page vector PDF imports one page in under 2 s on the reference laptop.

### M5 — Text

- [x] Point text and area text laid out with parley, with font selection via fontique
- [x] On-canvas text editing: caret, selection, basic styling
- [x] Convert text to outlines
- [x] Text in SVG and PDF export (live text in SVG, outlines in PNG and PDF)

**Accept when:** Latin text with ligatures and kerning edits smoothly, and it exports either as live text or as outlines.

### M6 — Polish and release 0.1

- [ ] Autosave and crash recovery
- [ ] Preferences and customisable shortcuts
- [ ] Performance regression checks in CI
- [ ] Packaging: .deb, and Flatpak on the KDE runtime (which provides Qt) or AppImage
- [ ] User guide and a known-limitations list

**Accept when:** a week of daily use passes without data loss, and every performance budget passes in CI.

### M7 — Windows build and PowerPoint paste (after 0.1)

- [ ] Windows build and installer, bundling Qt (windeployqt), and Windows CI alongside Linux
- [ ] EMF writer for paths, fills and strokes
- [ ] Clipboard offers EMF, SVG and PNG together
- [ ] Check that exported SVG, PNG and PDF open in PowerPoint (Insert → Pictures)

**Accept when:** pasting into PowerPoint 365 gives a vector picture, and Ungroup yields editable shapes.

## Risks and mitigations

The biggest risk is Vello's newer crates still moving. The `Renderer` trait and the M0 gate keep that from sinking the project.

| Risk | Impact | Mitigation |
| --- | --- | --- |
| vello\_cpu / vello\_hybrid APIs change or are not production-ready | High | Pin versions; isolate behind the `Renderer` trait; tiny-skia fallback; decide at the M0 gate |
| GPU driver bugs through wgpu on Linux | Medium | CPU is the default; GPU is opt-in, with automatic fallback on device loss |
| Curve booleans fail on edge cases | Medium | Flatten, boolean with i\_overlay, then refit curves; evaluate curve-native booleans after 0.1 |
| SVG import scope creep | Medium | usvg normalises the input; publish a supported subset; import is lossy by design |
| On-canvas text editing turns out bigger than expected | Medium | Latin and basic shaping only in v1; no text on a path; keep the first version small |
| Vector paste into PowerPoint only works on Windows | Low | M7 Windows build, after 0.1; on Linux, export SVG and use Insert, then Convert to Shape |
| Scope creep | High | Hold the non-goals list; the MVP cut-line is M4; new ideas go to a post-0.1 backlog |
| Qt and cxx-qt add build and packaging complexity | Medium | Pin a Qt 6 LTS release; CI builds Linux from M1 and Windows joins in M7; use the KDE Flatpak runtime |
| PDF content varies widely (shadings, fonts, broken files) | Medium | Import geometry first, text as outlines; log what is skipped; build the test corpus from real-world exports |
| wgpu and Qt Quick can't easily share GPU textures | Medium | CPU backend is the default; GPU frames render offscreen and are copied in; zero-copy Vulkan interop after 0.1 |

## Performance budgets and benchmarks

Every budget below is checked automatically in CI from M0 onwards. A regression of more than 10% fails the build.

**Reference hardware**

- **Budget machine:** Intel Core i5-8250U (4 cores/8 threads, AVX2) with Intel UHD Graphics 620. Every budget must pass here, CPU backend first. It also checks that vello\_hybrid runs on a weak integrated GPU.
- **High-end machine:** Intel Xeon W-2223 with an NVIDIA GeForce RTX 3060. Used for the GPU backend, 4K displays and stress scenes.

| Metric | Budget | Measured with |
| --- | --- | --- |
| Pan/zoom frame, 1080p, 10k paths, CPU backend | ≤ 16 ms first frame; full quality ≤ 100 ms | Scripted pan/zoom trace, frame-time histogram |
| Drag 1,000 selected objects | ≤ 16 ms per frame | Scripted drag trace |
| Longest UI-thread block | ≤ 4 ms | tracing spans on the event loop |
| Click hit-test, 100k objects | ≤ 1 ms | criterion microbenchmark |
| Open a 100k-object native file | ≤ 1 s | Load benchmark |
| Undo or redo one step | ≤ 10 ms | Command replay benchmark |
| Tile cache memory | Capped; default 256 MB | Allocator stats |
| Pan/zoom frame, 4K, 50k paths, GPU backend (RTX 3060) | ≤ 16 ms | Scripted pan/zoom trace on the high-end machine |
| Import one page of a 20-page vector PDF | ≤ 2 s | Import benchmark on the reference laptop |

**Benchmark corpus**

- Synthetic: random paths (5k–50k), gradient-heavy scenes, dense small text, deep group nesting
- Real-world: icon sets, a detailed map SVG, a technical drawing, and an Inkscape illustration
- Each backend runs the same scripts, so CPU and GPU results stay comparable

## Licensing and open decisions

Every planned dependency is permissively licensed (MIT and/or Apache 2.0) except Qt, which is LGPLv3. Linking Qt dynamically keeps the project's own licence a free choice. Run `cargo-deny` in CI to catch a copyleft or unknown licence entering the dependency tree, and ship a generated third-party notices file.

**Open decisions**

- [ ] Project licence: MIT/Apache, GPL, or closed source
- [ ] Native file format: compact binary (postcard) or zipped JSON for easy diffing
- [x] Windows: after the 0.1 release (M7)

## Credits and contributions

Zara is built by two collaborators working together in Claude Code sessions: **Dzmitry Batrakou** and **Claude** (Sonnet 5.5, by Anthropic). Each of Claude's commits carries a `Co-Authored-By` trailer, so the git history is the exact record of who did what and when.

| | Dzmitry Batrakou | Claude |
| --- | --- | --- |
| Role | Project owner and product lead | Implementer and verifier |
| Direction | The idea, this plan, the goals and non-goals, the choice of Vello and Qt, the reference hardware and the performance budgets; every call on scope and order (the GPU backend skipped for now, Windows and PowerPoint after 0.1) | Proposed designs and trade-offs when asked, and reported the risks and limits found along the way |
| Interface | The design: the floating tool dock with a placement setting, the combined options bar with the menus in its first row, the dark theme, Tab and F11 to hide the chrome, Alt for touch-select and Shift for additive, the transparency and fill/stroke controls, the corner-radius handle, text anchoring, and many details of look and wording | Built each piece in Qt Quick and Rust, and kept it quick (frame pacing is measured on every change) |
| Code | Reviewed, ran and steered every step, and decided what to build next | Wrote the implementation since the first commit: the renderer and tile pool, the document core with undo, selection, handles, path and node editing, booleans, text, SVG, PDF and PNG import and export, the clipboard, and the Qt shell |
| Testing | Hands-on testing on the real machine: the real window, touch input, the GNOME desktop and the title-bar extension; the bug reports that automated checks had missed | Unit and integration tests, scripted UI scenarios driven with synthetic input, benchmarks against the budgets, and pixel comparisons against resvg and poppler |

Neither side stands alone: the code is only as good as the direction and the hands-on testing it got, and the direction only reached a working editor because it was built and checked. What the automated checks cannot judge, such as how an interaction feels, is Dzmitry's call.

Zara also stands on other people's work: the Linebender projects (Vello, kurbo, peniko, parley, fontique), Qt and cxx-qt, usvg and resvg, krilla and hayro, i_overlay, rstar, and the other crates in `Cargo.lock`. Thank you to their authors.
