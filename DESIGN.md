# Iskra design: ember on graphite

How Iskra should look and feel. Every Iskra app, the shell (taskbar, Hub, History, settings,
installer) and every new screen follows this file. The skills in `.claude/skills/` turn it into
steps for building and reviewing apps.

Reference screens: the "Iskra desktop: Hub and History" design canvas, which shows the
Hub/start menu with the taskbar, and the History timeline.

## 1. Visual theme and atmosphere

- Calm, warm and focused. Dark graphite surfaces with one ember spark ("iskra" means spark).
- Familiar to Windows users (bottom taskbar, a start button, window buttons on the right),
  but never a copy: no Windows logo, Segoe font, Live Tiles or Fluent acrylic look.
- Content first. Chrome stays quiet. Recent work with its state comes before app lists.
- Flat surfaces with soft rounded corners. Depth comes from surface steps and hairline borders,
  not heavy shadows or glass.

## 2. Colour palette and roles

| Token | Hex | Role |
|---|---|---|
| `bg` | `#101216` | Full-screen backgrounds (History, installer, login) |
| `desktop` | `#14161B` | Desktop and wallpaper base |
| `surface-1` | `#1A1D23` | Panels, sections, app window body |
| `surface-2` | `#1C1F26` | Floating panels (Hub, popups, menus), at 92–94% opacity over the desktop |
| `surface-3` | `#22252D` | Cards, inputs, secondary buttons, list rows |
| `line` | `#2C3039` | Default 1 px border |
| `line-strong` | `#3A3E48` | Border on emphasised controls, kbd keys |
| `text-1` | `#ECEDEF` | Primary text |
| `text-2` | `#C9CCD3` | Section headings, secondary labels |
| `text-3` | `#A3A7B0` | Metadata, captions (never smaller than 12 px) |
| `text-4` | `#8A8F99` | Axis labels and hints only |
| `ember` | `#FF7A2F` | THE accent: spark mark, focus ring, active/selected item, primary button |
| `ember-soft` | `#3A2A20` | Selected backgrounds, the spark button |
| `ember-tint` | `#2E211A` + border `#5A3A27` + text `#FFD2B3` | AI suggestions and AI actions |
| `ember-text` | `#FFB27F` | Links on dark surfaces |
| `on-ember` | `#1A0F08` | Text on an ember-filled button |
| `danger-text` | `#FFB4A8` | Destructive actions (outline buttons) |
| Activity colours | `#8C6BFF` writing, `#3DC9A0` research, `#E8A23D` media | History timeline and categories only |

Rules:
- One accent. Ember marks the ONE most important thing in a view: the focused or active item,
  or the single primary button. Never decoration.
- AI is always shown with the ember tint (chips and buttons), so people can tell AI actions apart.
- App identity uses muted app colours (Writer `#2B4A7A`, Files `#4B3A2B`, Browser `#2F5D50`,
  Player `#5A2F55`, Photos `#5D4A22`, Terminal `#2C3039`) with light text of the same hue.
- Text contrast is at least 4.5:1. Never use colour alone to carry meaning.
- Documents (Writer pages, PDF pages) stay paper-white (`#F4F1EC`, text `#2A2622`) inside the
  dark chrome.

## 3. Typography

- UI and body: Inter, 400 and 500, with 600 for emphasis. Headings: Space Grotesk 600.
  Code and terminal: JetBrains Mono.
- Scale (logical px at scale 1): 28 page title, 20 panel title, 16 section title,
  14 section heading and body, 13 controls, 12 metadata. Nothing below 12.
- Sentence case everywhere. Polish and English must both fit: leave room for about 30% longer
  Polish labels.

## 4. Component styles

- **Radii:** 20 floating panels, 18 sections, 14 cards and inputs, 12 buttons, 10 small
  buttons and taskbar items, 999 chips, 8 inner thumbnails.
- **Buttons:**
  - primary: ember fill, `on-ember` text, weight 600, 44 px tall, at most one per view;
  - secondary: `surface-3`, `line-strong` border;
  - quiet: transparent, `line` border;
  - AI: `ember-tint`;
  - destructive: transparent with `danger-text`.
- **Ask bar:** `surface-3` with a 1 px ember border, the spark icon, placeholder text
  "Ask, find a file or app, or type > for a command", and a kbd hint on the right. Search and AI
  always share one bar. There's no separate chatbot window.
- **Cards** ("continue" cards, recent items): `surface-3`, a `line` border, 12 px padding,
  a thumbnail of the real content, a title (14/500) and a state line (12, `text-3`), for example
  "Writer · page 7 · unsaved edits kept".
- **Taskbar:** 56 px, full width at the bottom, `desktop` at 94%.
  - Left to right: the spark button (`ember-soft` with an ember border), labelled window pills
    (app mark plus title; the active one gets `surface-3`, `line-strong` and a 2 px ember line
    under it), the pinned apps that are not open (their app icon alone, 44 px wide; one opens
    into a labelled pill), the History button, then the tray (Wi-Fi, volume, clock).
  - There is no second bar: the top bar (title, CPU, memory) is off unless the user turns it on.
    With it off, the tray shows "CPU n%" only while the CPU stays busy; a click lists the processes.
- **Wallpaper:** "Żar" (`tools/wallpaper/zar.svg`): `desktop`-dark sky, a planet's edge with an
  ember glow behind it and one spark. The same picture on the desktop, the login and the lock
  screen. The glow is the wallpaper's only colour; UI surfaces stay flat.
- **Chips:** pill-shaped, 13 px text, 8×12 padding. AI chips use the ember tint.
- **Kbd hints:** 12 px, `line-strong` border, 6 px radius.
- **Icons:** 1.8 px stroke outline icons, 18–20 px, in `text-2`. Never emoji, never filled
  multicolour icons in the chrome. (App icons are not chrome: see App icons.)
- **Window title bars (cosmic-comp theme):** 36 px, `surface-1`, title 13/500.
  - Minimise, maximise and close are on the right, as 40 px-wide flat hit areas.
  - Close hovers to `#C4453A`.
  - Known gap: libcosmic draws its own header buttons (narrower, and close hovers like the
    others), so the 40 px width and the red close need a libcosmic patch. Not done yet.
  - The active window has a 1 px ember border and the inactive one a `line` border.
  - Corner radius 10.
- **Settings and forms:** label above the field; fields are `surface-3`, 44 px tall, 14 radius;
  sections are `surface-1` cards with an h2.
- **Lists:** rows of at least 44 px, separated by gaps or hairlines, not boxed cards inside cards.

### App icons

One SVG per app, named after its app id:
`linux/files/usr/share/icons/hicolor/scalable/apps/org.iskra.Foo.svg`. Start from an existing one.

- **Tile:** a 64×64 canvas with a 56×56 tile, radius 15, 4 px in from every edge. A vertical
  gradient of one hue, lighter on top, and a 1 px light rim. Each app has its own hue: Writer blue,
  Grid green, Stage violet, PDF red, Photos ochre, Player plum, Settings slate, Run teal, Drivers
  olive. Ember is only for Install, which is Iskra itself. (The muted app
  colours in section 2 stay for app marks inside the UI.)
- **Symbol:** one solid object in paper white (`#FFFDF9` to `#E3DCD1`), known by its outline alone,
  with a hard shadow 1.6 px below it. No letters and no thin outlines.
- **Spark:** exactly one ember spark per icon, and it does the app's job: the sun in Photos, the
  lit cell in Grid, the record's centre in Player. On Install's ember tile it is paper white. It may light
  a dark screen around it with a soft radial gradient, never the tile.
- **Sizes:** one drawing for all sizes. Nothing that matters is thinner than 4 px on the canvas
  (1 px at 16). Check it at 16, 24, 32, 48, 64 and 128 px on `#14161B` and on a light background.
- **SVG:** shapes, linear and radial gradients and clip paths only. No text, bitmaps or filters. It
  must render in resvg, which both the panel and libcosmic use.
- Never another brand's icon, logo or letter-on-a-page mark.

## 5. Layout principles

- 8 px spacing grid: 8, 12, 16, 20, 24, 40, 56.
- Floating panels sit 24 px from the screen edges and the taskbar.
- Full-screen views use 40 px vertical and 56 px horizontal padding.
- In-app windows have a toolbar on top, content, and an optional right side panel (320–360 px)
  for details or AI.
- Recent work and state come first, then pinned items, then suggestions, then everything
  ("All apps" is a click away, not the default view).

## 6. Depth and elevation

- Elevation is shown by surface step (`bg` → `surface-1` → `surface-2` → `surface-3`) plus a
  1 px border.
- Shadow only on floating panels: one soft shadow (`0 16px 48px rgba(0,0,0,.45)`).
  None on cards.
- Blur, where the compositor supports it, only behind the taskbar and floating panels
  (radius about 24). It must look right with blur off.
- Motion: 150–200 ms ease-out for opening; 120 ms for hover and press. Respect reduced motion.
  No bouncing.

## 7. Do's and don'ts

Do:
- Show state: page numbers, tab counts, unsaved edits, the time.
- Keep everything always-saved; offer undo or History instead of "Are you sure?" dialogs
  wherever possible.
- Make every control reachable by keyboard, with a visible ember focus ring
  (2 px plus a 2 px offset).
- Give touch targets at least 44 px.
- Expose every action to iskra-agent, with the same name as its label.
- Write copy that is short, verb first, sentence case, in Polish and English.

Don't:
- Use more than one accent, gradients on UI surfaces, neon or glow.
- Copy Windows, macOS or any brand's assets, logos or fonts.
- Use bare icon-only taskbar items for open windows (their pills are labelled; only pinned apps
  that are not open are icons), or text under 12 px.
- Show AI as a separate chatbot. AI lives in the ask bar, the chips and the side panels.
- Record private windows or password apps in History.

## 8. Responsive behaviour

- Designed at a logical 1280×800 (2560×1600 at scale 2). It must work from 1024×640 to 4K.
- A window starts no larger than 1200×720, so that it fits a 1280×800 screen above the taskbar
  (`style::settings`). The installer on the live medium is the exception: it is full screen.
- Below 1100 px wide, the Hub drops to 2 continue cards and the History side column moves
  under the main panel.
- Scale 1, 1.5 and 2 must all be pixel-crisp: align borders to whole pixels at every scale.

## 9. Agent prompt guide

When building or changing any Iskra UI:
1. Read this file first, then the reference screens on the design canvas.
2. Use only the tokens above. Map them to libcosmic theme values, or to iced styles in custom
   widgets.
3. Start from the user's work and its state, not from a list of features.
4. Put AI actions in the ember tint, inside the existing ask bar, chips or side panel.
5. Check keyboard use, 44 px targets, 4.5:1 contrast, and the Polish length of every label.
6. Add the iskra-agent tool for each new action.
7. Show the user a before/after screenshot from the VM.
