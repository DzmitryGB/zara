# zara-interop

Interchange with other formats. Today: SVG import, PNG export and PDF export (`import_svg`), built on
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
- Raster images (`<image>` with PNG or JPEG data, including `preserveAspectRatio` and `slice`),
  as image objects that keep their pixels in the document and are exported again to SVG and PDF.
- Clip paths (also nested ones, several shapes in one clip, bounding-box units, even-odd
  clip rules), as group clips that stay editable data and are exported again as SVG clip paths
  and PDF clips; a clip with no area hides its content, as in a browser.
- Groups with transforms and nesting, element ids as names, `display:none` / `visibility:hidden`
  (skipped), group opacity (see below).
- Text, as **outlines** using installed fonts (generic families such as `sans-serif` are mapped
  to fonts that exist). Live text arrives with M5.

**Reported, not dropped silently** (the import report lists each with a count)

| Feature | What happens |
| --- | --- |
| Masks | ignored |
| Filters (blur, shadows, ...) | ignored |
| Blend modes | ignored |
| Pattern fills and strokes | dropped |
| GIF, WebP and SVG-in-SVG images | skipped (reported) |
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
  (`0` = every file). On the 982 icons of a GNOME system: 961 match (97.9%), 0 fail to import,
  and each of the 19 that differ uses a feature from the table above (nearly all masks, plus
  content outside the canvas). No difference is unexplained.

## PNG export

`export_png(doc, &PngOptions { dpi, background, area }, writer)` renders with the same tile
renderer as the canvas, so the file matches the screen. Document units are CSS pixels (96 per
inch), so `dpi / 96` is the scale; the density is stored in the file (pHYs).

- **Area:** everything visible, strokes included and rounded out to whole units, or any
  rectangle (the app uses the selection's bounds for "Selection only").
- **Background:** white, a colour, or transparent (straight alpha, 8-bit RGBA; opaque exports
  are RGB).
- **Memory and speed:** the image is rendered one strip of tiles at a time across all cores and
  streamed into the encoder, so memory is one strip (width x 256 px), not the image. A
  4000 x 3000 export of a small drawing takes about 0.3 s on the reference laptop. The limit is
  32,768 px on a side (`PngError::TooLarge`); dpi must be 1 to 4800.
- **Tested** against resvg at 96, 150 and 288 dpi (multi-tile, uneven edges: 15 to 155 of
  120k to 1M drawn pixels differ, all anti-aliasing), an area equals the same region of the
  full export pixel for pixel, translucent art over a transparent or coloured background,
  hidden objects excluded, and refused requests write nothing.

## PDF export

`export_pdf(doc, &PdfOptions { area, margin, title })` writes a one-page, true-vector PDF with
[krilla](https://crates.io/crates/krilla). It is built from the same flattened scene as the
canvas and the PNG export, so paint order, transforms, gradients and strokes match the screen.

- **Page:** the area is everything visible (strokes included, rounded out) or any rectangle,
  plus an optional margin. Document units are CSS pixels, the page is in points, so 96 px is
  exactly 1 inch. PDF pages top out at 200 inches a side (`PdfError::TooLarge`).
- **Drawn as vectors:** fills and strokes (width, joins, caps, miter limit, dashes), solid
  colours with alpha, linear and radial gradients (with their own transform and per-stop
  alpha). Text is already outlines, so no fonts are embedded. Title and creator are set.
- **Not yet:** spread methods other than pad (they come in as pad), multiple
  pages or artboards, PDF/A or PDF/X conformance, CMYK.
- **Speed:** 20,000 stroked shapes take about 0.17 s and give a 447 KB file.
- **Tested** by rasterising with poppler's `pdftoppm` and comparing with resvg (0 of 120,000
  drawn pixels differ on one drawing; 111 of 28,244 on a gradient, dash, join and skew
  drawing; 32 of 441,000 at 4x, i.e. it stays sharp), page sizes and metadata with `pdfinfo`,
  margins, areas, hidden objects, and refusals. Those tests skip themselves if poppler is not
  installed.
