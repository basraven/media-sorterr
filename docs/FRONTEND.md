# Frontend direction — “Dark Ember”

The admin console uses a warm, low-luminance **charcoal canvas + smoked glass +
ember accents + cream type** language inspired by the supplied dashboard
reference (palette/material/geometry only; none of its content or layout is
copied). It is the dark-mode interpretation of the reference, not the bright
orange canvas.

## Installed skill

The project vendors the `frontend-design` skill at
`.agents/skills/frontend-design/` (source: `agent-skills/skills`, including its
LICENSE.txt). It guides the interface away from generic AI aesthetics:
intentional type, committed color, spatial discipline, and restrained motion.

## Direction

- **Purpose:** review/archive media with evidence, not marketing.
- **Tone:** warm modern operations console — charcoal/black surfaces, smoked
  dark glass, ember-orange accents, cream sans type, pill controls.
- **Differentiation:** the plan becomes a contact sheet; cluster headers expose
  frames as minis; place-aware captions read like real captions
  (`Meal out - Balto's`, `Walk - Mariamunsterpad`, `At home - Hilversum`).

## Information architecture

- **Options menu navigation:** there is no persistent left sidebar. An
  **Options** button in the top bar opens a compact menu with **Runs**,
  **Settings**, quick analysis actions, and service health. Plan selection
  happens inside **Runs**.
- **Runs** unifies the current run review, active jobs, and past run history.
  The interface models one current run plus past runs — there are no parallel
  runs, and the backend rejects a new analysis while a job is active or a plan
  is in draft, approved, or executing state.
- **Editable storage cards:** Landing folder and Archive folder cards sit at the
  top of **Runs**, each with a **Change** folder picker. Pressing **Analyze
  landing** with an empty landing folder (or **Scan archive** with an empty
  archive folder) opens the folder picker first. Folder picker and Settings path
  fields auto-complete against existing folders as you type.
- **Layered Settings:** basic fields (folders and common behavior) are visible
  immediately; tuning options live under an expandable **Advanced settings**
  area. Both `paths.landing_zone` and `paths.archive_root` are editable live.
- **Preserve Dark Ember:** the unified navigation, storage cards, and settings
  layers reuse the existing smoked-glass, cream, and ember visual system.

## System

| Token | Choice |
| --- | --- |
| UI | Instrument Sans (variable) |
| Data/labels | IBM Plex Mono |
| Canvas | warm charcoal `#0b0b09` with a subtle ember radial glow |
| Cards | smoked glass `rgba(23,21,18,.93)` |
| Ink | cream `#f1ebe1` / muted warm `#938779` |
| Accent | ember `#ff7a2f`, burnt `#e85c0b` |
| Success | mint `#68c99b` |
| Danger | coral `#ef8c7e` |
| Archive dedup | periwinkle `#9aa5ff` |
| Hero | dark ember gradient with orange radial light, never a bright fill |
| Geometry | 22 px smoked-glass cards, 18 px strips, pill buttons/pills |
| Shadows | deep neutral elevation, orange only on controls |
| Atmosphere | subtle ember glow, low-luminance surfaces |

Fonts are self-hosted under `ui/assets/fonts/` (SIL OFL; licenses included), so
the app remains self-contained and never requests a third-party font CDN.

## Content previews

- The run review shows a **single planned folder tree** structure with the
  destination archive root, folders, counts, and every organized file. On
  phones it renders at full height and scrolls with the page; on wider screens
  tall trees expand in steps when scrolled to the bottom and have an
  Expand/Collapse control.
- The run review header shows a **contact sheet** of the first six items.
- Each cluster header shows up to three minis plus a `+N` count.
- Minis reuse the existing `/api/preview` stream at CSS display size; they do not
  create a second thumbnail-asset pipeline.
- Full previews remain available on click, including video range requests.

## Verification

`tests/visual/check.mjs` runs Playwright against the live server at desktop and
mobile sizes, exercises the Options menu, folder picker with folder
autocomplete, review queue, minis, plan details, and command palette, checks
for overflow/browser errors, and writes screenshots to `.local/visual/` for
inspection.

## Motion and density

- Short staggered fade on page sections; hover lift/scale on minis; no constant
  animation.
- Desktop and mobile: a compact glass **Options** popover in the top bar keeps
  the content canvas full-width; it closes on selection, outside click, or
  Escape.
- Navigation stays minimal: **Runs** and **Settings**, with plan switching and
  current/past run selection inside **Runs**.
- Review-priority/label-confidence sorting, contact sheets, evidence notes, and
  keyboard command palette reduce scanning effort instead of adding decoration.
