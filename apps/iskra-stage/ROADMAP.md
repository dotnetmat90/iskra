# Iskra Stage roadmap

Iskra Stage is the presentation app of the Iskra Suite, alongside Writer (documents) and Grid
(spreadsheets).
- It is pure Rust: a libcosmic/iced UI, cosmic-text for text, tiny-skia for drawing and krilla for
  PDF. These are the same crates as Writer.
- There is no Qt, KDE or GTK. Any C library needs the user's OK first.

Written by Opus as task T6.0 of `docs/SONNET-PLAN.md`. Sonnet starts only after **☑ S0**, when the
user has seen this file.

## 1. The v1 cut-off: "a school or family presentation"

**Stage v1 is done when** a user can do the following, and the deck opens again in PowerPoint and
Impress with its text, images and layout kept:
1. Open a `.pptx` made in PowerPoint or Impress.
2. Edit its text and images, and add slides from layouts.
3. Present it full screen, with a presenter view on a second screen.
4. Export it to PDF and save it as `.pptx`.

**In v1** (P6, T6.1–T6.8):
- **Slides:** 16:9 and 4:3, a thumbnail strip, a sorter with drag to reorder, and undo and redo.
- **On a slide:** text boxes, pictures, 5 preset shapes, tables, and charts from Grid.
- **Design:**
  - six layouts;
  - three Iskra themes;
  - five templates;
  - fade, push and wipe transitions;
  - appear and fade-in animations on click.
- **Presenting:** a presenter view with the next slide, notes, a timer and the clock, and the keys
  clickers send.
- **Files:** pptx read and write, odp read and PDF export.
- **More:** "Draft slides" through Iskra AI, the agent tools (`stage_*`), recovery and the Polish
  UI.

**Not in v1:**
- PowerPoint's full animation system. Others are kept on save and played as "appear";
- SmartArt. It is kept on save and shown from its fallback picture;
- video and audio on slides. They are kept on save, and a poster frame is shown;
- live collaboration;
- comments;
- odp writing;
- `.ppt` (binary) writing. Reading it only happens if a pure-Rust parser proves good enough, and
  otherwise there is a clear message;
- 3D, ink and morph.

## 2. Format: our own pptx code, as Writer's docx

**What's available:** crates.io has no pptx crate that reads *and* writes an editable model.
- The search on 2026-12-09 found extraction libraries (`office_oxide`, `anydoc`, `kreuzberg`) and
  one young parser, `betteroffice-pptx-parse` 0.6, which also serialises packages.
- None was spiked: all are aimed at text extraction or are less than a year old.

**Decision: Stage reads and writes pptx itself**, with `zip` and `quick-xml`, the same crates and
pattern as Writer's `src/io/docx.rs`:
- **Unknown parts and unknown XML are kept.** We parse what we model, and carry everything else
  through untouched, keyed by its part name and its position in the element tree.
  - Writer already does this for docx: 206 of 208 corpus files round-trip unchanged.
- **The package:** `[Content_Types].xml`, `presentation.xml`, `slideN.xml`,
  `slideLayoutN.xml`, `slideMasterN.xml`, `theme1.xml`, `notesSlideN.xml`, `media/*` and the
  `_rels` parts.
  - Masters and layouts are resolved down to each slide for display.
  - On save, an unedited slide writes back byte for byte. An edited slide is reserialised from
    the model, with its unknown children kept.
- **odp, read only:** `content.xml` and `styles.xml` (draw:page, draw:frame, draw:custom-shape,
  table:table) map to the same model. This uses the zip and XML helpers in `iskra-office-core`.
- **PDF:** each slide is one page, rendered by the same render path as the screen, through the
  PDF helpers in `iskra-office-core`.

## 3. The DrawingML subset

| DrawingML | v1 | Notes |
|---|---|---|
| `p:sp` with `p:txBody` | **read, edit, write** | bodyPr (insets, anchor, autofit: shrink computed once at load, normAutofit fontScale kept), paragraphs, runs (latin/ea font, size, b/i/u/strike, solid colour, hyperlink), bullets (char and autonumber), levels 1–5, line and paragraph spacing, alignment |
| `a:prstGeom` | **rect, roundRect, ellipse, line, rightArrow** drawn | Every other preset is kept and drawn as its bounding rect with its fill. Adding more is later work |
| `a:custGeom` | kept, drawn from the path list | moveTo, lnTo, cubicBezTo, close only; anything else is drawn as a rect |
| Fills | solid, gradient (linear and radial, 2+ stops), picture fill, none | Pattern fills are drawn as their foreground colour |
| Lines | solid colour, width, dash presets, head and tail arrows | |
| `p:pic` | **read, edit (replace, crop kept), write** | PNG, JPEG, GIF and BMP through `image`. SVG with a PNG fallback: show the fallback. EMF and WMF: show the fallback if there is one, else a grey box with the name |
| `a:tbl` in `p:graphicFrame` | **read, edit text, write** | Merges, cell fills, borders and the table style's first and banded rows. Other table-style parts are kept and drawn plain |
| `c:chart` | **read (cached values), draw, write** | Through Grid's `chart.rs` (T5.8), via `iskra-office-core`: bar, line and pie. Other kinds are kept and drawn from the fallback picture |
| `p:grpSp` | read, move as one, write | Ungroup is later work |
| Theme | colour scheme (12 slots, with lumMod/lumOff/tint/shade), font scheme (major and minor) | Effect styles: shadows are kept and not drawn in v1 |
| `p:transition` | fade, push, wipe played | The others are kept and played as a cut |
| `p:timing` | appear and fade on click | The others are kept and played as appear |
| Placeholders | `type` and `idx` resolved through layout and master | Needed for every real deck |
| Notes | read, edit, write | For the presenter view |

**Positions** are in EMU (914,400 per inch) in the model; we never round-trip through pixels. The
round-trip test compares them to 1 EMU.

## 4. What Stage shares through `iskra-office-core` (made in T5.1)

- **From Writer:**
  - zip and XML helpers;
  - font loading;
  - PDF export helpers;
  - the template gallery's file handling;
  - recovery files.
- **New in T6.x, if it doesn't fit there now:** a **text-frame layout** that turns
  paragraphs and runs in a box into positioned glyph runs with cosmic-text.
  - Writer's layout is page-flow, so Stage needs its own frame layout.
  - Put it in office-core so Grid's cell text and chart labels can use it later.
- **From Grid (T5.8):** the chart model and renderer.
- **Not shared:** Writer's page layout, Grid's grid. The ribbon widget is shared only if T5.1
  moved it.

## 5. Themes in the Iskra style

There are three built-in themes, made from DESIGN.md's palette and type: Inter Display for
headings and Inter for body text.

| Theme | Background | Text | Accent 1 | Use |
|---|---|---|---|---|
| **Graphite** (dark) | graphite | near-white | ember | the default for showing on a projector or TV |
| **Light** | white | graphite | ember | printing and handouts |
| **Paper** | warm off-white | ink | a muted ember | school, reading-heavy decks |

- Each one is a real `theme1.xml`, so PowerPoint and Impress show the same colours and fonts.
- Fonts that aren't on the other machine fall back to Calibri, Arial or Liberation, by the theme's
  font scheme.
- Contrast: text on the background is at least 4.5:1 in all three. Check this with a unit test on
  the palette values.

## 6. Module split

```
apps/iskra-stage/src/
  main.rs        app, ribbon, agent socket (ipc.rs/ai.rs from Photos via #[path])
  model.rs       Deck → masters/layouts/slides → shapes (enum: Text, Pic, Prst, Cust, Table, Chart, Group, Unknown)
                 EMU geometry, theme, undo ops (invertible, as Writer)
  io/            pptx.rs (read/write, keep unknown) odp.rs (read)
  layout.rs      placeholder inheritance, text frames (via office-core), autofit
  render.rs      a slide → tiny-skia (screen, thumbnails, PDF all through this)
  ui/            canvas.rs (select/move/resize) strip.rs sorter.rs present.rs (full screen + presenter) ribbon.rs
  anim.rs        transitions + on-click builds (T6.5)
```

**Rules:**
- `io` and `model` have no UI, so the round-trip tests are headless.
- Screen, thumbnails and PDF are drawn by one `render.rs`, so what you see is what exports.

## 7. Order and parallel work (2026-12-09)

- Grid (P5) is running now and owns `apps/iskra-office-core`.
- **Stage starts with T6.1 (model and canvas) and the T6.2 reader and writer**, inside
  `apps/iskra-stage` only. While P5 is still running, it copies anything it needs from Writer
  rather than editing office-core, and lists the copies as debt here.
- The move into office-core happens after ☑ G1.
- T6.6 (charts) waits for T5.8.
- T6.7 (AI) can use `iskra-ai` now (P3 is through checkpoint C).

**Test decks:** sparse-clone Apache POI's `test-data/slideshow` and LibreOffice's
`sd/qa/unit/data/pptx` into `/home/mattryznar/scratch/corpus/stage/`, outside the repo. Pick 15
for the T6.2 gate and record them in `tests/SOURCES.md`.

## 8. After v1 (not planned yet)

1. More shape presets;
2. shadows and effects;
3. comments;
4. odp writing;
5. video on slides;
6. more transitions;
7. ungroup;
8. SmartArt editing;
9. a shared live document.

## 9. Debt (kept by the developer, 2026-12-09)

Copies from Writer, made because `iskra-office-core` belongs to P5 until ☑ G1. Each moves into
office-core, and Stage then uses it from there:

| Copy | From | Notes |
|---|---|---|
| `src/xml.rs` | `iskra-writer/src/io/xml.rs` | the XML tree, unchanged |
| `src/fonts.rs` | `iskra-writer/src/layout/fonts.rs` | font name to installed family |
| `src/i18n.rs` (the `tr` / `trf` code and test) | `iskra-writer/src/ui/i18n.rs` | the Polish table is Stage's own |
| zip reading (`io/pptx.rs::read_zip`) and writing (`io/write.rs`) | Writer's docx code | with a size guard |

Used through `#[path]`, not copied: Photos' `style.rs`, `ipc.rs` and `chooser.rs`.

Limits of what is built so far, to remove before v1 (the task that does it in brackets):
- PDF pages are pictures (1920 px wide), so the text can't be selected (move to office-core's
  vector PDF helpers after ☑ G1).
- Text is drawn without underline, strike, hyperlinks, `spAutoFit` growth and the computed
  shrink of `normAutofit` (only a stored `fontScale` is applied) (T6.4).
- Text editing in the side panel is plain text per shape: formatting of the first run is kept for
  all of it. Per-run formatting comes with the ribbon (T6.4).
- Charts and SmartArt are drawn as a grey box (T6.6).
- Notes on a slide without a notes page get one on Save (a notes master is added when the
  package has none); the notes page's own layout is a plain body placeholder.
- Save and Export PDF write beside the opened file (or to ~/Documents/Untitled.*): there is no
  Save As dialog yet because the shared kit has an open chooser only (T6.7, with the ribbon).
- odp is read only; text, shapes, pictures and notes come across, tables and styles do not.
- Presenting uses two layer-shell surfaces (audience on the chosen output, presenter view on
  another), not `set_mode(Fullscreen)`, which cannot name an output. Both surfaces take the
  keyboard exclusively: cosmic-comp gave it only to the surface on the screen the pointer was
  on. The slide is drawn once per size and cached; no transitions or laser pointer yet (T6.5).
- In the QEMU TCG VM the frame log (`ISKRA_FPS=1`) reads 0.2 to 0.6 fps: software GL on emulated
  CPUs. It shows the log works; the 60 fps check is the user's, on the Vivobook (S2).

## T6.5 notes

- Transitions Stage plays: fade, push, wipe (set per slide, 750 ms). Any other transition in a deck is kept in the file as it is and plays as a cut; the transition belongs to the slide being entered.
- Animations: per-shape entrance on click, "Appear" and "Fade in". Other entrance presets read as "appear"; exit, emphasis and motion-path effects are kept untouched but not played. Editing a shape's animation rewrites the slide's whole `p:timing` (other effects on that slide are then dropped).
- Frame-time numbers in `tests` VM are TCG software emulation (0.2–0.6 fps); the real 60 fps check is on the Vivobook (S2).

## T6.6 notes

- **Debt (copy):** Grid keeps its chart code in the `iskra-grid` binary, tied to its workbook and widgets, not in `iskra-office-core`, so `src/chart.rs` is a small copy of the same ideas (series colours, "first row names the series, first column holds the categories"). When P5 moves chart code into `iskra-office-core`, replace it.
- Paste takes the clipboard's tab-separated text (what Grid copies) or semicolon-separated text; HTML tables on the clipboard are not read. Tables are capped at 20 x 8 cells.
- Charts: bar (column), line and pie, values written into the chart part (no embedded workbook, so PowerPoint shows them but cannot edit their data). Other chart types in a deck stay as they are and show as a grey box.
- Undoing a chart insert: the saved file holds no chart part, relationship or content-type override for it (tested).

## T6.7 notes

- "Draft slides" asks iskra-agent's `ai_ask` with `json=true`; slides are only made from the JSON (`[{layout, title, bullets[], notes}]`, or an object with `slides`). Free text gives the message "The AI did not answer with slides." The European-AI-only switch and the provider choice are applied by the agent, not by Stage; its refusal text is shown as it comes.
- Source text: the clipboard (copy in Writer), else the deck's own text as an outline. No direct read of a Writer file yet.
- Tested with a stub answer in `draft::tests` (the same shape a stub provider returns); on the test VM the real path reaches the agent and stops at "Could not reach Ollama" (no provider set up there).

## T6.8 notes

- `.desktop` in `data/`, MIME defaults for pptx, ppsx, potx, ppt and odp (`linux/files/etc/xdg/mimeapps.list`, which both images use), Stage in both `linux/build-image.sh` and `linux/x86_64/build-image.sh` (copy list, `.desktop` loop, crate loop, install list), and agent tools `stage_open`, `stage_state`, `stage_add_slide`, `stage_set_text`, `stage_export_pdf` in `iskra-agent`.
- `.ppt` (binary) is not parsed: opening one shows "Old .ppt files cannot be opened yet…". `.odp` opens read-only for editing purposes (saved as .pptx).
- Not done here: `tools/vm/build-all.sh` (P1's) does not list `iskra-stage`; the Hub search entry needs nothing beyond the `.desktop` (the launcher reads Name and Keywords).
