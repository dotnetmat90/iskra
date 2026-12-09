# Iskra Writer roadmap

Iskra Writer is the word processor of the Iskra Suite (with Iskra Grid, spreadsheets, and Iskra
Stage, presentations). Pure Rust: libcosmic/iced UI, cosmic-text shaping, our own layout engine,
krilla for PDF. No Qt, KDE or GTK; any C library needs the user's OK first.

Status marks: **done**, **partial** (works, gaps listed), **todo**.

## Where it stands (December 2026)

| Area | Status | Notes |
|---|---|---|
| Document model, undo/redo | done | Stories (body, headers, footers, notes, comments); invertible ops; typing coalesces |
| Layout and pagination | done | Own line breaker, justification, tabs with leaders, keep-with-next, widows/orphans, floats, tables with merges and repeated headers |
| .docx read/write | done | Unknown parts, styles, numbering and settings kept on round trip; generated samples round-trip identically |
| PDF export | done | krilla; fonts embedded, outline from headings, metadata |
| .odt, .rtf, Markdown, text | done | Import and export |
| UI | partial | Menus with icons, Word-style ribbon (groups with names, large and small buttons, outline icons on every tab), style gallery, format painter, change case, line spacing, symbols, page view, find/replace, comments and changes panel, page setup, properties, in-app file chooser, rich clipboard |
| Templates | partial | File → New from template: gallery by category with first-page previews, built-in templates, user templates and Word .dotx in `~/Templates/Iskra`, Save as template |
| Autosave and recovery | done | Every 20 s to `~/.local/share/iskra/writer/recovery`, offered at start |
| Hyphenation | done | `hypher` (pure Rust, Polish, English and 9 more) instead of the `hyphenation` crate: smaller, already wired in |
| Spell check | done | Polish and English, suggestions, user dictionary |
| PDF editing | todo | Phase 2 |
| AI, agent API | partial | Chips and the ask field go through iskra-agent's `ai_ask` (Anthropic only today). Agent tools on `iskra-writer.sock`. Any provider: docs/AI.md (SONNET-PLAN P3) |
| Tested on Iskra Linux | done | Phase 1 build (4 December 2026): 22.5 MB binary, ~73 MB RSS with the demo document (tiny-skia renderer, no wgpu); 314-page document lays out in 0.26–0.7 s, 127–147 MB |

## Review, 2026-12-09 (docs/REVIEW-2026-12-09.md)

- **Build and tests:** builds in the Arch aarch64 chroot, and all 26 tests pass.
- **The corpus is missing:** the 230-file corpus is no longer on the build machine (only its
  report is). SONNET-PLAN T4.0 fetches it again.
- **Gaps against Word and LibreOffice, in the order SONNET-PLAN P4 takes them:**
  1. Polish UI (High; T4.1);
  2. regex find (T4.2);
  3. ruler (High; T4.3);
  4. printing (High; T4.4, waits for decision D3: CUPS or a Rust IPP client);
  5. text boxes and shapes (T4.5);
  6. equations (T4.6);
  7. image wrapping from the UI (T4.7).
- **Gaps not scheduled yet:** grammar check, AutoCorrect, mail merge, citations, charts, columns
  in the UI, watermark.
- **Grid and Stage don't exist yet.** Phase 6 (`iskra-office-core`) is SONNET-PLAN T5.1, the
  first step towards them.

## Phase 1: solid core

- **Test corpus.** 230 public .docx files, kept outside the repository: 130 from Apache POI's
  test-data/document (Apache-2.0) and 100 from LibreOffice's sw/qa/extras/ooxmlexport/data
  (MPL-2.0, files under 300 KB). `iskra-writer check DIR` reads, writes, reads back and lays out
  each file and compares page counts with Word's own (docProps/app.xml). Done. First result:
  213 of 230 read (the other 17 are deliberately broken files from fuzzers); 211 round-trip
  with no change in content or formatting (99% of the valid files); pages equal to Word's on
  153 of 170 Word-saved files, within one page on 161. Not yet: Word-made PDFs to compare
  line breaks and images.
- **Notes, fields, structure.** Footnotes and endnotes (numbered i, ii… after the body):
  done, in .docx, .odt, .rtf and Markdown. Table of contents: done (Insert → Table of contents
  again updates it in place). Page number and page count fields: done. Cross-references to
  headings (text or page number, kept current by layout; REF/PAGEREF and bookmarks in .docx,
  .odt and .rtf): done. Section breaks (next page or continuous) from Insert: done; section
  ends now follow edits (they did not before).
- **Review.** Tracked insertions and deletions are recorded, shown, accepted and rejected (one or
  all): done. Comments in a sidebar with replies, resolve and reopen (kept in .docx through
  `commentsExtended.xml`, as Word does): done. A colour per author for changes and comments,
  and a "Show markup" switch (off: the document as if all changes were accepted): done. Still
  to do: tracked formatting changes, and comments in .odt and .rtf.
- **Spell check**: done. `spellbook` (pure Rust Hunspell) with the system's dictionaries
  (`hunspell-pl`, `hunspell-en_us`), loaded in the background; red squiggles; suggestions and
  "add to dictionary" on right-click; a paragraph without its own language is checked in
  Polish or English, whichever knows more of its words.
- **More formats.** .odt and .rtf, read and write: done (formatting, styles, lists, tables
  with merges, images, footnotes, page fields, header and footer, sections, properties; both
  open in macOS `textutil`). Gaps: tab stops are not written to .odt; .rtf is written with
  resolved formatting (no stylesheet) and list labels as text.
- **Speed.** A 300-page document opens in under 1 s and stays under 150 MB. Today the whole
  document is laid out again after each edit (paragraph layouts are cached); next: relayout
  only from the edited page on, lay out the visible pages first, and rasterize only visible
  pages at screen resolution (already done).

### Phase 1: what is left

- Page-count outliers in the corpus (e.g. lo/090716_Studentische_Arbeit_VWS: 6 pages, Word 23).
- Tracked formatting changes; comments in .odt and .rtf; tab stops in .odt.
- Speed: relayout only from the edited page on (today: every paragraph from cache, 6 ms on
  314 pages, so this waits until a profile says otherwise).

## Phase 2: Word-level UI

- Ribbon-style toolbar with Home, Insert, Layout, Review and View tabs, in the desktop's
  new style (similar to Windows 10 Office in function, not a copy). Done in DESIGN.md's
  "ember on graphite": the title with the document's state, the ribbon with Ask Iskra and
  Share, paper-coloured pages on a dark canvas, a 340 px side panel (Iskra's AI chips and ask
  field, find, comments, page setup, properties) and a 28 px status bar. The tokens live in
  apps/iskra-photos/src/style.rs, the kit every Iskra app includes with #[path]. Every action has one label and an
  agent tool on $XDG_RUNTIME_DIR/iskra-writer.sock (writer_state, writer_actions,
  writer_action, writer_ask, writer_open). The chips and the ask field send `ai_ask` to iskra-agent, which calls Claude with the user's key; Writer holds no key and no HTTPS client. Without the agent tool or a key the panel says "Add your AI key in Settings › AI".
- Style gallery with previews (done), format painter (done), find and replace with regular expressions,
  word count dialog (counting: done).
- Insert tables (done), images (inline: done; wrapping in the UI: todo), shapes, text boxes,
  equations (OMML read and render), symbols (done), links (done).
- Print preview and printing (CUPS over IPP, no C library), tagged PDF export with bookmarks
  (bookmarks: done), PDF editing: open with `hayro`, annotate, add and edit text,
  fill forms, sign, merge, split, reorder and rotate pages with `lopdf`.

## Phase 3: templates

- File → New gallery with previews and categories: done (search: todo).
- About 30 templates of our own design: letter, CV in three styles, cover letter, report,
  thesis, essay, meeting notes, memo, agenda, invoice, quote, flyer, newsletter, certificate,
  calendar, labels and envelopes. No Microsoft template content.
- Save as template; open and save .dotx; user templates in `~/Templates/Iskra`: done.
- Templates generated by AI from a description.

## Phase 4: cloud storage

- Google Drive, OneDrive, Dropbox, Nextcloud/WebDAV, S3-compatible and (if feasible) iCloud
  Drive through Apache OpenDAL, behind one "Locations" panel in Open and Save.
- OAuth in the browser; tokens in the system keyring (Secret Service via the `keyring`
  crate), never in files, the image or the repository.
- Offline cache, sync on save, conflicts keep both copies, version history.
- iskra-agent tools open and save on any connected location.
- Every new crate is checked for C or Qt dependencies first.

## Phase 5: AI and agent

- AI side panel on the selection: write, rewrite, shorten, change tone, translate, summarise,
  fix grammar. It goes through iskra-agent's `ai_ask`, which uses whichever provider and model
  Settings › AI picks for quick actions (docs/AI.md): Anthropic, OpenAI-compatible or a local
  model. Writer never holds a key.
- Every user action available to iskra-agent (an `iskra-writer --mcp` server and a Unix
  socket sharing the editor's own commands).

## Phase 6: shared core

- Move the document model, layout, file formats, cloud storage and templates into a shared
  `iskra-office-core` crate for Iskra Grid and Iskra Stage. The code is already split by
  `doc`, `layout`, `render` and `io` modules with no UI dependencies, so this is a move.
