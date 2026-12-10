# zara-interop

Interchange with other formats. Today: SVG import (`import_svg`), built on
[usvg](https://crates.io/crates/usvg), which parses the file and resolves CSS, units, `use`,
inheritance, `viewBox` and `preserveAspectRatio` before Zara maps the result onto the document.

## SVG import: the subset

An import becomes **one group** (named after the file) on the active layer, centred in the view,
in a **single undo step**.

**Imported faithfully**

- Everything usvg reduces to paths: rectangles, circles, ellipses, lines, polylines, polygons,
  `use`, markers, CSS-styled shapes.
- Fills and strokes with solid colours, linear gradients and radial gradients, including
  `objectBoundingBox` units and `gradientTransform` (gradients carry their own transform).
- Stroke width, joins, caps, miter limit, dashes and offset, fill/stroke opacity.
- `fill-rule: evenodd`, converted to the equivalent non-zero outline: holes are reversed and
  every curve stays exact; only when contours cross is the outline resolved to polygons and
  refitted (and the report says so).
- `paint-order: stroke` (the shape is split into a stroke underneath and a fill on top).
- Groups with transforms and nesting, element ids as names, `display:none` / `visibility:hidden`
  (skipped), group opacity (see below).
- Text, as **outlines** using installed fonts (generic families such as `sans-serif` are mapped
  to fonts that exist). Live text arrives with M5.

**Reported, not dropped silently** (the import report lists each with a count)

| Feature | What happens |
| --- | --- |
| Clip paths | ignored |
| Masks | ignored |
| Filters (blur, shadows, ...) | ignored |
| Blend modes | ignored |
| Pattern fills and strokes | dropped |
| Images | skipped (raster import comes with M4b) |
| Gradient `spreadMethod` reflect/repeat | drawn as pad |
| Radial gradient focal point | drawn centred |
| Group opacity over overlapping shapes | each shape is faded separately, which differs where they overlap |
| `miter-clip` joins | drawn as miter |
| Content outside the SVG's canvas | shown (SVG viewers crop it) |

## How it is tested

- `tests/svg_import.rs`: small SVGs per feature, rendered with Zara's renderer and with resvg and
  compared pixel by pixel (at most 1% of drawn pixels may differ by more than 48/255, which is
  anti-aliasing at edges).
- `tests/corpus.rs`: imports real SVG files and compares each with resvg. By default it samples
  `/usr/share/icons`; set `ZARA_SVG_CORPUS` (directories separated by `:`) and `ZARA_SVG_MAX`
  (`0` = every file). On the 982 icons of a GNOME system: 951 match (96.8%), 0 fail to import,
  and each of the 29 that differ uses a feature from the table above (nearly all clip paths or
  masks). No difference is unexplained.
