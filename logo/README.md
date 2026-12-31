# rws logo

The rws mark: a three-unit server rack whose bottom unit breaks forward into
rust-orange shards. The same mark is on [rws8.tech](https://rws8.tech).

| File | Use |
|---|---|
| `logo.svg`, `logo-512.png`, `logo-1024.png` | On light backgrounds |
| `logo-dark.svg`, `logo-dark-512.png`, `logo-dark-1024.png` | On dark backgrounds |
| `icon.svg`, `icon-512.png`, `icon-1024.png` | App icons, avatars, package listings (the mark on its own tile) |

PNGs are transparent where the mark isn't (the icon fills its tile), and
their width is the number in the name.

## Palette

| Colour | Hex | Where |
|---|---|---|
| Ink | `#16120F` | Rack units (light), dots on cream, the icon tile |
| Cream | `#F2EBE3` | Rack units (dark), status dots, icon bars |
| Rust orange | `#D2551E` | The breaking unit and its shards |
| Slot grey | `#7A706A` (light), `#6B625C` (dark) | Drive slots |

## Use

- Keep clear space around the mark of at least the height of one rack unit
  (a quarter of the mark's height) on every side.
- Don't recolour, stretch, rotate or add effects; use the dark variant on dark
  backgrounds rather than inverting the light one.
- At 32 px and below use `icon.svg`: the full mark's shards and slots
  disappear at that size.

## Source

The mark is drawn in code in `site/src/brand/mark.js`. `node site/scripts/logo.js`
writes the SVGs here and the favicon rws serves at `/favicon.svg`
(`crates/rws-server/src/app/controller/favicon/favicon.svg`); CI runs it with
`--check`. The PNGs are renders of the SVGs (Chromium, transparent background).
