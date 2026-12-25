# pgx design directions

Three complete TUI directions built from scratch for the query workbench. Each
direction owns a palette, border chrome shape, default panel proportions, grid
density, compact-hint layout and an editing mode preset. Pick one with `:design
<name>`, the `:designs` live preview picker, the command palette, or `:design`
with no argument; a direction writes the existing persisted fields (theme,
chrome, sidebar width, editor/results split, zebra stripes, row numbers,
compact density, casual editing), so every setting stays individually
adjustable afterward. Settings has Design and Compact density rows; Design reports `custom` until
the palette and every preset field match one direction, and cycling it starts
from Beacon when the current state is partial. `:set compact on|off` toggles
the same row and `:set chrome plain|rounded|double|thick` updates the current
palette as a custom theme.
Moving in the picker previews the full direction; Enter applies and persists
it, Esc restores the previous state.

The old palettes remain available for compatibility. The three directions
below are the recommended starting points.

## Beacon — dense operations console

**Idea.** A night-shift control surface: cool graphite compartments, one warm
amber signal for focus, teal reserved for machine state. Built for scanning
large result sets without losing the connection status.

**Palette (hex).**

- base `#0E1418`, sidebar `#090F12`, border `#2A3A42`
- text `#E5EEF0`, muted `#9BB0B6`
- signal amber `#F2B544`, machine teal `#1F6B70`
- syntax: keyword `#72C7E8`, string `#A9D18E`, number `#F2B544`,
  function `#E9DF9B`, null `#D4A6E8`, comment `#93A8AE`
- error `#F58A7A`, success `#84D8A9`

**Layout.** Sidebar 16% / editor 42%. Narrow schema rail gives the results grid
more horizontal room; row numbers stay on, zebra stripes stay off. Square,
tight framing (plain borders), no decorative whitespace. Compact density hides
the contextual hint bar and gives that row to the work area.

```
┌ pages ──────────────────────────────────────────────┐
│ SQL   History   Connections   Settings              │
├───────┬─────────────────────────────────────────────┤
│schema │ query tabs                                  │
│ 16%  ├─────────────────────────────────────────────┤
│       │ editor — 42% of body                        │
│       ├─────────────────────────────────────────────┤
│       │ Results | Output          3 rows · 4 ms     │
│       │   #  id    name        created_at            │
├───────┴─────────────────────────────────────────────┤
│ NORMAL  connection · idle · 3 rows                  │
│ :                                                   │
└─────────────────────────────────────────────────────┘
```

**Interaction.** Casual editing on. Row numbers anchor wide grids; compact
sidebar favors keyboard result navigation. Focus changes are the loudest
signal on screen: amber only appears on the active pane and selected tab.

**Why not the default.** It is not a generic near-black theme with one acid
green accent: the two chromatic anchors split operator action (amber) from
system state (teal), and the layout intentionally trades schema width for data
width.

## Atrium — daylight workspace

**Idea.** A calm, high-clarity workroom in cool porcelain and ink, with cobalt
for navigation and deep green for state. Built for daylight environments and
long reading sessions where dark chrome disappears into glare.

**Palette (hex).**

- base `#F2F5F1`, sidebar `#E3EBE6`, border `#B4C0B4`
- text `#17211F`, muted `#566762`
- cobalt `#2452C9`, deep green `#1C4D49`
- syntax: keyword `#1D4FBF`, string `#236B45`, number `#9A4A19`,
  function `#673A9E`, null `#983D6D`, comment `#5A6B67`
- error `#B1231C`, success `#1B6B43`

**Layout.** Sidebar 24% / editor 50%. Wider schema rail and zebra striping give
rows a readable rhythm on bright backgrounds; row numbers stay on, with
rounded chrome framing every pane. The hint bar stays visible for orientation.

```
┌ pages ──────────────────────────────────────────────┐
│ SQL   History   Connections   Settings              │
├──────────┬──────────────────────────────────────────┤
│ schema   │ query tabs                               │
│  24%     ├──────────────────────────────────────────┤
│          │ editor — 50% of body                     │
│          ├──────────────────────────────────────────┤
│          │ Results | Output      12 rows · 9 ms     │
│          │   #  id    name        status            │
│          │ ──────────────────────────────────────── │
│          │   #  ... (alternating row wash)          │
├──────────┴──────────────────────────────────────────┤
│ hints                                               │
│ NORMAL  connection · idle · 12 rows                 │
│ :                                                   │
└─────────────────────────────────────────────────────┘
```

**Interaction.** Casual editing on. Navigation accents are dark enough to read
without glow; state bar carries the darkest fill so it stays legible in
washed-out projectors. Selection uses white ink on cobalt.

## Velvet — editor-first night studio

**Idea.** A deep aubergine writing desk with coral focus, lilac keywords and
mint data. The editor gets the majority of the body; the results grid is a
quiet ledger underneath. Built for authoring long SQL and reading EXPLAIN
plans.

**Palette (hex).**

- base `#171426`, sidebar `#0E0C1C`, border `#383253`
- text `#ECE8F6`, muted `#A7A2C4`
- coral `#FF8E68`, violet `#5B4AB0`
- syntax: keyword `#C7B8FF`, string `#8EDEB8`, number `#FFB86B`,
  function `#FF9A78`, null `#F29BD8`, comment `#9792B8`
- error `#FF6B81`, success `#82E0B7`

**Layout.** Sidebar 22% / editor 58%. Editor-first split; zebra and row numbers
off so result cells read as one continuous table. Focus lines are violet-coral
rather than white, with double-line chrome framing the writing surface. The
hint bar stays visible.

```
┌ pages ──────────────────────────────────────────────┐
│ SQL   History   Connections   Settings              │
├────────┬────────────────────────────────────────────┤
│schema  │ query tabs                                 │
│ 22%    ├────────────────────────────────────────────┤
│        │ editor — 58% of body                       │
│        │ (writing surface)                          │
│        ├────────────────────────────────────────────┤
│        │ Results | Output       2 rows · 6 ms       │
│        │  id   payload                              │
├────────┴────────────────────────────────────────────┤
│ hints                                               │
│ NORMAL  connection · idle · 2 rows                  │
│ :                                                   │
└─────────────────────────────────────────────────────┘
```

**Interaction.** Helix-native editing (`casual` off) is the default direction
preset, switching the editor to Normal mode so motions and operators are the
primary voice. Toggle casual editing in Settings when a direct-type workflow is
wanted; the layout and palette do not change.
