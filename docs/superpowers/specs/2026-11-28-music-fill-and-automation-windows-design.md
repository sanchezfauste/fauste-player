# Music fill and Automation windows — design

Status: approved (2026-11-28). Desktop only: Android has neither automation
nor the music fill.

## 1. Intent

Settings → Automation holds the music fill's rotations, the Log's
templates, the week plan, the dates and the music fill's rules in one long
page. With many rotations or templates the lists grow without bound and the
page becomes hard to use, and what is edited there (rotations, templates,
days) is content the operator builds, not configuration.

Each system gets its own window, opened from its own panel:

- **Music fill window**: the rotations and the music fill's rules.
- **Automation window**: the templates (each edited in place), the week
  plan and the dates.

Settings loses its Automation section.

## 2. Goals, non-goals, anti-goals

Goals:

- Long lists stay usable: every list has a search box and its own scroll;
  the selected item's editor is always in view beside it (master-detail).
- Both windows are found where the operator works: a visible gear button in
  their panel's header, the panel's menu, the top bar tile's menu (works
  while the panel is hidden), and an optional keyboard shortcut.
- Both windows behave as the library window: moved by the title bar,
  resized by the edges, minimised, maximised, closed; place and state
  saved with the session.
- One shared floating-window frame, used by the library window, these two
  windows and, later, unpinned panels (the pin design comes after this).

Non-goals:

- No change to what rotations, templates, the week plan or the rules do
  (automation spec and rework spec rules stand).
- No MIDI action for opening the windows.
- No Android version.
- The pin (floating panels) is a separate design.

Anti-goals (a failure even if it works):

- A popup opened from a popup: a template's plan opens inside the
  Automation window, never in another window.
- A hidden way in: every entry point is visible or in a menu; nothing
  depends on clicking a title.
- The library window behaving differently after it moves to the shared
  frame.

## 3. Approaches

1. **A shared floating-window frame (chosen).** The library window's frame
   (title bar drag, edge and corner resize, minimise, maximise, close,
   clamped to the screen) becomes one component with a saved
   `WindowView` per window. Written once, every window behaves the same,
   and the pin builds on it. Cost: the library window is moved onto it.
2. Copy the library window's pattern into each new window. Faster now, no
   risk to the library; three copies today and a fourth with the pin.
3. Plain `egui::Window`, as the template popup today. Cheapest; no
   minimise or maximise as the library, and the place lives in egui's
   memory, not in the session (a restore or a backup would not bring it
   back).

The maintainer chose 1 (2026-11-28).

## 4. The shared window frame

- **WF1. State.** `fp_model` gets `WindowView { open, rect, minimised,
  maximised }` (the library view's four fields, same lenient loading and
  repair: a rect that is not usable becomes `None`, the default place).
  `AppState` gets `windows: Windows { music_fill: WindowView, automation:
  WindowView }`, saved with the session like `library_view`. A
  `Command::SetWindowView(WindowId, WindowView)` stores one; `WindowId`
  is `MusicFill` or `Automation`. The library keeps its own `LibraryView`
  (its four window fields are read and written through the same
  component; no migration of saved sessions).
- **WF2. Frame.** One UI component draws a window from its `WindowView`:
  the slim title bar (title, Minimize, Maximize/Restore, Close; dragging
  the bar moves the window), edge and corner resize, a minimum size per
  window, clamped to the area between the top bar and the status bar.
  It sends the new view once when a drag or a resize ends, as the library
  window does today. Minimised, only the title bar is left. Maximised, it
  fills the area and cannot be moved or resized.
- **WF3. Default place.** A window with no saved rect opens centred, at a
  default size per window (Music fill 900 × 600, Automation 1100 × 680),
  clamped to the screen.
- **WF4. Library.** The library window is drawn by this component with
  its existing look and behaviour; its tests keep passing unchanged.
- **WF5. Order.** Windows are non-modal; the last one clicked is on top
  (egui's own layer order, kept while the app runs; not saved: at
  start-up the reopened windows stack in a fixed order, library at the
  bottom). Settings and the other modal dialogs stay above them.
  *(Builder-check call.)*

## 5. Opening the windows

- **OW1. Gear button.** The Music fill and Log panel headers get a gear
  button (`GEAR_SIX`), left of Hide and Maximize, same size and style as
  the header buttons. Tooltips: *Music fill settings…* and *Automation
  settings…*. It opens the window, or brings it to the front (and
  un-minimises it) when open. Not shown on a phone.
- **OW2. Panel menu.** The panel header's menu (RL16) gets the same entry
  above Maximize: *Music fill settings…* / *Automation settings…*.
- **OW3. Top bar tile menu.** A right click on the **Music fill** or
  **Log** tile opens a menu with that entry; it works while the panel is
  hidden. (Today the tiles have no menu.)
- **OW4. Log block header.** The block header's menu in the Log gets
  *Edit template…* when the block comes from a template: the Automation
  window opens on the Templates tab with that template selected (AW4).
  Hidden for a block that belongs only to its date.
- **OW5. Keyboard shortcuts.** Two new shortcut actions, *Music fill
  settings* and *Automation settings*, unbound by default, listed in
  Settings → Keyboard shortcuts. A press closes the window when it is
  open, not minimised and on top; otherwise it opens it, un-minimises it
  and brings it to the front. *(Builder-check call.)*
- **OW6. Nothing goes on air.** Opening, closing or editing in either
  window never starts playback (rule 10); the model rules are the same
  commands Settings sends today.

## 6. Music fill window

- **MW1. Layout.** Two tabs along the top, under the title bar:
  **Rotations** and **Rules**.
- **MW2. Rotations tab.** Master-detail:
  - Left, about 280 points wide: a search box, then the rotations in a
    scrolling list (the default one marked; the one the music fill plays
    now, `FillerState::rotation` or the default when that is `None`,
    marked too), then **New rotation**, **Duplicate**, **Make
    default** and **Delete rotation**. The search matches the name,
    ignoring case and accents (the library's folding); a selected rotation
    the search hides stays selected and its editor stays shown.
  - Right: the selected rotation's **Name** and its steps, exactly as in
    Settings today (source, At least, At most, Up, Down, Remove, Add
    step, the deleted-category note). The name, the source list and the
    count sliders share one width, the column's up to 380 points, and
    the count sliders' rails run to 10 (a larger count is typed) *(found
    on air, 2026-12-04: a 260-point list and 100-point rails over 0–99
    left the counts at the rail's left end)*. The Rules tab's sliders take
    the same width.
  - With no rotation selected (first open), the default one is selected.
- **MW3. Duplicate.** New: a copy of the selected rotation, named
  "<name> (copy)" (localised; a number is added when that name exists),
  placed after it and selected. A model rule with its test
  (`Command::DuplicateRotation(RotationId)`).
- **MW4. Rules tab.** The five rules as in Settings → Automation today
  (track separation in minutes and percent, artist separation, look-ahead,
  played tracks kept), with **Restore defaults** (it resets only these, as
  today; the rotations stay). They stay `Config` fields (rule 4).

## 7. Automation window

- **AW1. Layout.** Two tabs: **Templates** and **Week and days**.
- **AW2. Templates tab.** Master-detail:
  - Left, about 260 points: a search box, the templates in a scrolling
    list, **New template**, **Duplicate**, **Delete**, and the selected
    template's **Name**.
  - Right: the selected template's plan, as the template popup shows it
    today (`schedule::log_table` over `automation::plan_view` with its
    footer: + Track…, Category track…, Music fill, Block…, the row and
    block header menus, drag and drop).
  - With none selected, the first template is selected.
- **AW3. Week and days tab.** Left: the week plan (a template per weekday)
  and, under it, the month grid (amber: dates with changes). Right: the chosen date's
  template choice and its plan below it, edited in place as a template's
  (a date's plan is edited as the popup does today). Past dates show and
  cannot be edited (AR19). **Today** shows read-only too, with the note
  *Today is edited in the Log* and its template choice disabled: the Log
  column is the one live, editable view of today (no second live copy,
  no shared selection, no drags between two live lists). *(Maintainer,
  2026-11-28.)*
- **AW4. Opened on a target.** *Edit template…* (OW4) opens the
  Templates tab with the block's template selected (the search is cleared
  so it shows).
- **AW5. Deleted under it.** A selected template that is deleted selects
  the next one (or none, with an empty state that says there are no
  templates and offers New template). A date that passes while shown
  becomes read-only.
- **AW6. The template popup goes.** `ui::plan_window` and its test hook are
  removed; their behaviour moves into the Automation window. Its tests move
  with it.

## 8. Settings

- **ST1.** Settings → Automation is removed. Its Restore defaults moves to
  the Music fill window's Rules tab (MW4).
- **ST2.** Settings → Keyboard shortcuts lists the two new actions (OW5).

## 9. Persistence

- **PS1.** `windows` is saved with the session state (where `library_view`
  is), loaded leniently: a missing or unreadable value is the default
  (closed, default place). Nothing else changes in the store format.
- **PS2.** A window that was open when the app closed opens again at
  start-up, as the library window does.

## 10. Documentation and screenshots

- User guide: `automation.md` (rotations, templates and days, the rules),
  `settings.md` (no Automation section), `layout.md` (the gear button and
  the tile menus), `keyboard.md` (the two actions).
- Technical docs: `ui.md` (the frame component, the two windows, the
  removal of `plan_window`), `persistence.md` (`windows`).
- Specs: automation and rework specs point here for where rotations,
  templates, days and rules are edited.
- `scripts/site/screenshots.sh`: the Settings → Automation captures
  (`settings-automation.png`, `settings-plans.png`) and `template-popup.png`
  are replaced by captures of the two windows; `demo_session` opens them as
  needed.
- UI strings in every locale (en-US and es-ES written, the rest translated
  with AI).

## 11. Left to the builder

- The component's exact API, file layout and how the library window is
  moved onto it.
- Tab widget look (reuse the existing tab strip if it fits).
- Minimum sizes per window.
- Test split between the model (`DuplicateRotation`, `SetWindowView`,
  lenient loading) and kittest (entry points, master-detail, search,
  in-place editing, persistence of the rect).
