# Iskra Grid roadmap

Iskra Grid is the spreadsheet of the Iskra Suite, alongside Writer (documents) and Stage
(presentations).
- It is pure Rust: a libcosmic/iced UI, our own grid layout and formula engine, and krilla for PDF.
- There is no Qt, KDE or GTK. Any C library needs the user's OK first.

Written by Opus as task T5.0 of `docs/SONNET-PLAN.md`. Sonnet starts only after **☑ G0**, when the
user has seen this file.

## 1. The v1 cut-off: "good enough for home and school"

**Grid v1 is done when** a user can do the following, and no data is lost when the file is opened
again in Excel and in LibreOffice:
1. Open a household budget, a class grade book or an invoice made in Excel or LibreOffice.
2. Edit it, and the formulas recalculate.
3. Sort and filter it, and add a bar chart.
4. Print it or save it as a PDF.
5. Save it as `.xlsx`.

**In v1** (P5, T5.1–T5.10):
- **Grid:**
  - many sheets;
  - 1M rows that scroll smoothly;
  - undo and redo;
  - copy and paste with Excel and LibreOffice.
- **Formulas:**
  - about 80 functions (the list is in T5.3);
  - the dependency graph;
  - cycle detection;
  - Excel's 1900 dates.
- **Files:** xlsx, ods and csv:
  - number formats;
  - column widths, merged cells and fonts;
  - fills, borders and frozen panes;
  - Polish number and date display.
- **Data:** sort, AutoFilter and freeze panes.
- **Conditional formatting:** cell rules and colour scales.
- **Charts:** bar, line and pie, kept on save.
- **Output and integration:**
  - PDF export, templates, and the agent socket (`grid_*`);
  - recovery, and the Polish UI.

**Not in v1** (later, in this file's §5):
- pivot tables;
- macros or VBA. Files with them open, and the macros are kept but never run;
- array formulas and dynamic arrays beyond reading their cached values;
- external links;
- data validation UI. The rules are kept on save;
- sparklines;
- the solver;
- collaboration;
- localised function names;
- more than 3 chart types;
- printing, which waits on decision D3. PDF export is in v1.

## 2. Crate choice (spiked 2026-12-09)

**The spike:** `/var/tmp/grid-spike` in the Arch chroot.
- It wrote a 4-row budget with a `SUM` formula using rust_xlsxwriter.
- It read the file back with calamine: the value and the formula text were correct.
- It opened the file with umya-spreadsheet, added a cell and saved it.
- It read that file with calamine: the old values, the new cell and the formula all survived.

`cargo tree -e normal,build` shows no `-sys`, `cc`, `cmake` or `bindgen` crate in any of the
three.

| Crate | Does | Licence | Last release | Activity (2026-12-09) | Pure Rust | Deps |
|---|---|---|---|---|---|---|
| `calamine` 0.40 | Read xlsx, xls, xlsb, **ods** (values, formulas as text) | MIT | 2026-12-07 | 41 open issues, pushed 12-07, 2.5k★, 22M downloads | yes | 46 |
| `rust_xlsxwriter` 0.105 | Write xlsx only (very complete: formats, charts, conditional formatting, tables) | MIT/Apache-2.0 | 2026-11-29 | 3 open issues, pushed 12-08 | yes | 28 |
| `umya-spreadsheet` 3.1 (4.0 beta) | **Read and write** xlsx, keeping styles, merges, conditional formats and charts | MIT | 3.1.1 stable; 4.0.0-beta.1 2026-10-26 | 89 open issues, pushed 12-07, 1.8M downloads | yes | 87 |

**Revised 2026-12-10 after the T5.4 gate (Opus): umya is dropped.**
- **The gate result:** umya 3.1.1 alone (read, then write, no Grid model) lost data on 6 of 20
  public xlsx files, and the limit was 2. It lost:
  - `xl/externalLinks`;
  - drawings;
  - `<pane>` freeze;
  - `<pageSetup>`.

  It also panicked on one file and used more than 8 GB on another.
- **New decision: our own xlsx package code, the pattern of Writer's docx** (206 of 208 corpus
  files round-trip unchanged) and Stage's pptx:
  - `zip` and `quick-xml` through `iskra-office-core`.
  - Every part Grid doesn't model is copied byte for byte.
  - A sheet that wasn't edited is written back byte for byte.
  - An edited sheet is reserialised: we parse what we model (`sheetData` cells, formulas,
    shared strings, `cols`, `mergeCells`, `sheetViews`/`pane`, `conditionalFormatting`,
    `autoFilter`), and keep every other child element of `<worksheet>` verbatim, in order.
  - `styles.xml`: we read `numFmts`, `fonts`, `fills`, `borders` and `cellXfs`. New styles are
    appended, and nothing is rewritten.
  - Streaming parse, so there is no DOM of a whole sheet: poc-shared-strings must open in bounded
    memory.
- **calamine stays:** ods reading; `.xls`/`.xlsb` read-only; the values-only fallback.
- **rust_xlsxwriter is not used.**
- **The gate stays: at most 2 of the 20 files may lose data, and there must be no panic.**

The original decision, kept for the record:
- **xlsx: read and write with `umya-spreadsheet` 3.1.x**, pinned and not the 4.0 beta.
  - "No data lost on round trip" is the v1 goal. Only umya reads *and* writes the same workbook
    object, so parts that Grid does not model (data validation, defined names, print setup,
    charts Grid doesn't draw) pass through untouched.
  - rust_xlsxwriter is the better writer, but it is write-only. Using it would mean
    re-serialising everything ourselves, and anything we don't model would be lost.
- **ods: read with `calamine`, and write our own** `content.xml` and `styles.xml`.
  - Use the zip and XML helpers that move to `iskra-office-core` in T5.1. Writer already writes
    .odt the same way.
- **csv: our own**, about 150 lines.
  - It detects the delimiter (`;` is common in Polish CSVs) and handles quoting.
  - There is no crate for this; the `csv` crate is pure Rust, but our own code is smaller than
    the glue it would need.
- **Fallback:** if umya fails to open a file, calamine opens it values-only and read-only, and a
  banner says "Opened as values only; saving will lose formatting".
  - calamine also gives us `.xls` and `.xlsb` read-only for free.
- **The risk** is umya's 89 open issues and its slower, heavier loading.
  - T5.4's round-trip test on 20 real files is the gate.
  - If umya loses data on more than 2 of them, **stop and ask Opus**. The fallback plan is to
    read with calamine, add our own styles reader, and write with rust_xlsxwriter.

**Grid's own model is the truth.**
- umya's workbook is kept beside it only to carry the parts we don't model.
- On save, we write our model's cells, formats and layout into that workbook, then save it.
- Never edit the umya object directly from the UI.

## 3. Module split

```
apps/iskra-grid/src/
  main.rs        app, menus, ribbon, agent socket (ipc.rs/ai.rs from Photos via #[path])
  model.rs       Workbook → Sheet → sparse cells (BTreeMap<row, BTreeMap<col, Cell>>),
                 styles table (interned), column widths/row heights, merges, freeze, undo ops
  formula/       lexer.rs parser.rs (AST) eval.rs functions.rs graph.rs (deps, dirty, cycles)
  format.rs      number-format codes → display string, locale (pl/en) from LANG
  io/            xlsx.rs (umya) ods.rs (calamine + own writer) csv.rs
  layout.rs      grid geometry: column x / row y prefix sums, hit testing, visible range
  render.rs      draw visible cells, headers, selection, frozen panes (canvas)
  ui/            grid.rs (canvas widget, editing, keys) sheets.rs (tabs) ribbon.rs find.rs
  clipboard.rs   TSV + HTML table in and out (T5.5)
  chart.rs       bar/line/pie model + render + xlsx chart parts (T5.8)
  ```

**Rules:**
- `formula` depends only on `model` (no UI), so the golden tests run headless.
- `io` never touches the UI.
- `layout` is pure maths, with unit tests.

## 4. What moves to `apps/iskra-office-core` (T5.1)

**Moves from Writer:**
- the zip and XML helpers (`src/io/xml.rs`);
- font loading (`src/layout/fonts.rs`);
- the PDF export helpers (the krilla page setup, font embedding and metadata);
- the template gallery's file handling (scanning `~/Templates/Iskra`, previews cache);
- the recovery-file writer (20 s, `~/.local/share/iskra/<app>/recovery`).

**Stays in Writer:** the document model, layout, docx/odt/rtf and the ribbon contents.

**The ribbon widget itself** moves only if it moves cleanly. If not, Grid copies the pattern and
the copy is listed here as debt.

## 5. After v1 (not planned yet)

In rough order of what users ask for:
1. pivot tables;
2. data validation UI;
3. localised function names;
4. more chart types;
5. printing (after D3);
6. array formulas;
7. find in all sheets;
8. named ranges UI;
9. sparklines;
10. external links.

## 6. Order and parallel work (2026-12-09)

P4 (Writer) is running now. T5.1 moves code out of Writer, so **T5.1 waits for ☑ D**.

**Sonnet's order after ☑ G0:**
1. T5.2, the model and virtual grid. It needs no office-core.
2. T5.3, the formula engine. It is headless, and its golden tests need files: see the note below.
3. After ☑ D: T5.1, then T5.4 and T5.5.
4. ☑ G1.
5. T5.6–T5.10.
6. ☑ G2.

**The golden files for T5.3:**
- LibreOffice is not on the user's Mac (check `ls /Applications/LibreOffice.app`).
- If it isn't there, Opus provides `tests/golden/*.xlsx` from public test files whose cached
  values were computed by Excel or LibreOffice: Apache POI's `test-data/spreadsheet`, and
  LibreOffice's `sc/qa/unit/data`.
- Fetch them with the same sparse-clone method as `tools/corpus-fetch.sh`.
