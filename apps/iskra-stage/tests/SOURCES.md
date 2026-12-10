# Test decks

The 15 `.pptx` files in `data/` are the gate of task T6.2 (`src/io/tests.rs`). Each is under
300 KB. They are public test files of two open-source projects; the whole clones are in
`/home/mattryznar/scratch/corpus/stage/`, outside the repo (`git clone --filter=blob:none --sparse`).

| Project | Licence | Clone | Commit |
|---|---|---|---|
| Apache POI, `test-data/slideshow` | Apache-2.0 (the ASF header of the project's own files) | https://github.com/apache/poi | `9af0ab6b9eadf71f7a3f1ea1a8877d286f112e1c` |
| LibreOffice core, `sd/qa/unit/data/pptx` | MPL-2.0 (`COPYING.MPL` at the repo root; the `sd/qa` sources carry the MPL header) | https://github.com/LibreOffice/core | `b259d831774f454f6addadc9eceb68efcbed4242` |

Both licences allow redistribution of the files; the files are unchanged copies, only renamed
with a `poi-` or `lo-` prefix. They are test data only, not shipped in the image.

| File here | Original | What it exercises |
|---|---|---|
| `poi-SampleShow.pptx` | `slideshow/SampleShow.pptx` | a plain deck: titles, bullets, pictures |
| `poi-shapes.pptx` | `slideshow/shapes.pptx` | many preset shapes, fills and lines |
| `poi-table_test.pptx` | `slideshow/table_test.pptx` | tables |
| `poi-layouts.pptx` | `slideshow/layouts.pptx` | every layout of a master |
| `poi-WithMaster.pptx` | `slideshow/WithMaster.pptx` | master shapes and background |
| `poi-sample_pptx_grouping_issues.pptx` | `slideshow/sample_pptx_grouping_issues.pptx` | nested groups |
| `poi-54542_cropped_bitmap.pptx` | `slideshow/54542_cropped_bitmap.pptx` | a cropped picture |
| `poi-bar-chart.pptx` | `slideshow/bar-chart.pptx` | a chart (kept, drawn as a box until T6.6) |
| `lo-pres-with-notes.pptx` | `sd/qa/unit/data/pptx/pres-with-notes.pptx` | speaker notes |
| `lo-bullet-indent.pptx` | `sd/qa/unit/data/pptx/bullet-indent.pptx` | bullets, indents, levels |
| `lo-onemaster-twolayouts.pptx` | `sd/qa/unit/data/pptx/onemaster-twolayouts.pptx` | layouts of one master |
| `lo-connectors.pptx` | `sd/qa/unit/data/pptx/connectors.pptx` | connectors (`p:cxnSp`) |
| `lo-crop-position.pptx` | `sd/qa/unit/data/pptx/crop-position.pptx` | picture crop and position |
| `lo-tdf91999_rotateShape.pptx` | `sd/qa/unit/data/pptx/tdf91999_rotateShape.pptx` | rotated shapes |
| `lo-hyperlinkOnImage.pptx` | `sd/qa/unit/data/pptx/hyperlinkOnImage.pptx` | a picture with a hyperlink (a kept relationship) |
