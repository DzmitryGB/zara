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
- **Text** is drawn from the same glyph outlines as the canvas, so letters, ligatures and
  kerning are exactly what you see.

## Text in exports

Text is a document object (`Kind::Text`: the string, a style and an optional wrap width), laid
out by `zara-text`. How each format gets it:

| Format | What is written |
|---|---|
| SVG | **Live text**: a group carrying the font family (with a `sans-serif` fallback), size, weight, italic, letter spacing and the fill, holding one `<text>` per laid-out line at the x and baseline the layout gave it. Line breaks, wrapping and alignment therefore come out the same in any viewer that has the font. Names, quotes and `<`, `&` are escaped. Blank lines are skipped. |
| PNG | Glyph outlines, drawn by the canvas renderer. |
| PDF | Glyph outlines as vector paths, so no font is embedded and none can go missing; it stays sharp at any zoom. The text is not selectable or searchable in the PDF. |
| Convert to Path | The outlines become an ordinary path (one undo step); the string is gone. |

Tested: the live SVG text read by resvg (system fonts) differs from our render in none of
about 12,000 drawn pixels across single lines, several lines, centred and wrapped text; the
PDF read by poppler differs in 17 of 12,155 at 96 dpi and 14 of 95,372 at 288 dpi (ligatures,
kerning, umlauts and Japanese included) and `pdffonts` lists no fonts; and text survives an
SVG round trip with the same letters. A viewer without the font substitutes another one, so
SVG text can differ there; use Convert to Path first for a file that must look identical.

## PDF export

`export_pdf(doc, &PdfOptions { area, margin, title })` writes a one-page, true-vector PDF with
[krilla](https://crates.io/crates/krilla). It is built from the same flattened scene as the
canvas and the PNG export, so paint order, transforms, gradients and strokes match the screen.

- **Page:** the area is everything visible (strokes included, rounded out) or any rectangle,
  plus an optional margin. Document units are CSS pixels, the page is in points, so 96 px is
  exactly 1 inch. PDF pages top out at 200 inches a side (`PdfError::TooLarge`).
- **Drawn as vectors:** fills and strokes (width, joins, caps, miter limit, dashes), solid
  colours with alpha, linear and radial gradients (with their own transform and per-stop
  alpha). Text is exported as outlines (see "Text in exports"), so no fonts are embedded. Title and creator are set.
- **Not yet:** spread methods other than pad (they come in as pad), multiple
  pages or artboards, PDF/A or PDF/X conformance, CMYK.
- **Speed:** 20,000 stroked shapes take about 0.17 s and give a 447 KB file.
- **Tested** by rasterising with poppler's `pdftoppm` and comparing with resvg (0 of 120,000
  drawn pixels differ on one drawing; 111 of 28,244 on a gradient, dash, join and skew
  drawing; 32 of 441,000 at 4x, i.e. it stays sharp), page sizes and metadata with `pdfinfo`,
  margins, areas, hidden objects, and refusals. Those tests skip themselves if poppler is not
  installed.

## PDF import

`import_pdf` reads a PDF with hayro and turns each chosen page into a group named "Page N",
cut to the page's crop box, in pixels (96 per inch, so a US Letter page is 816 x 1056). Several
pages sit side by side with a 48 px gap. `pdf_info` lists the pages and their sizes first, for a
picker. The whole import is one undo step.

| PDF | Becomes |
|---|---|
| Paths, rectangles | path objects that keep the geometry they were drawn with plus the page transform, so stroke widths and gradients stay exact |
| Solid, axial and radial shading fills and strokes | solid colours and gradients |
| Even-odd fills | the equivalent non-zero outline |
| Dashes, caps, joins, miter limit | stroke styles |
| Clipping (`W n`, nested) | clip outlines on groups (the same data SVG clip paths import to) |
| Text | one outline object per run of glyphs, named "Text"; Type 3 fonts through their own drawing |
| Images and image masks | image objects (masks in the current fill colour) |
| Transparency groups | each shape inside is faded (exact unless shapes in the group overlap; reported) |
| Soft masks that are one flat colour or one gradient | folded into the paint's alpha (this is how gradients with transparency are written) |

Reported in the import log instead of being dropped silently: blend modes (drawn normally),
soft masks that are more than a flat colour or a gradient, tiling patterns, mesh and
function-based shadings, radial shadings with an inner circle or offset focus (drawn centred),
shadings that do not extend (drawn extended), and group opacity over overlapping shapes.

Not done yet: live text (comes with M5; text is outlines, drawn with hayro's stand-in fonts
when the PDF does not embed them), optional content layers, annotations beyond what hayro draws,
and encrypted files that need a password.

How it is checked (`tests/pdf_import.rs`), with poppler's `pdftoppm` as the independent reader:
hand-built PDFs for each feature compared pixel by pixel (paths, dashes and caps, clips, shadings,
fill alpha, soft masks, rotated and cropped pages), image and mask colours sampled at pixel
centres (poppler shows a tiny picture as hard pixels, we interpolate), Zara's own PDF export read
back, a real test page with logos and halftones, and a corpus of system PDFs also rewritten by
cairo and Ghostscript plus exported icons. In that corpus every page puts its ink where poppler
does (within 4 px); pages without text mostly match to a few percent, text pages differ in glyph
shapes. One page of a 20-page vector PDF with 3,000 shapes imports in about 10 ms.
