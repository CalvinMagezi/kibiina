# Brand

Kibiina uses the maintainers' design system as its core: the same colours, type, shapes
and voice as the maintainers' other products. Only the mark and the name are
new. If something here disagrees with that guide, the guide wins.

## The name

- In the logo it is always lowercase: `kibiina`. Never `KIBIINA`, never `Kibiina` inside the logo.
- In sentences it is **Kibiina**. One group of devices is a *circle* in the code and specs today (see Q21 in `docs/OPEN_QUESTIONS.md`).
- It is the Luganda word for a group. Say so in the README and nowhere heavier. Do not decorate it with "tribal" or "African-inspired" styling.
- Do not shorten it to "Kibi" or "Ekibi" (a different word in Luganda).

## The mark: five seats

Five people seated around a fire, seen from above, with the shared record in the middle. Three seats are brand blue on the upper half and two are brand green on the lower half, the same split as the maintainers' pyramid mark. The centre dot is white on dark grounds and black on light grounds.

It is built from circles only: no gradients, no shadows, no outlines, flat colour. It stays readable down to 16 px.

### The mark as a health meter

In the app the seats can show how the circle is doing. A seat that is stale dims to 35% opacity. See `logo/kibiina-health-states.svg`. This is a UI behaviour, not a logo variant. Never use a dimmed mark as the logo, and never rely on the dimming alone: put the words next to it (see `docs/PRODUCT.md` on health).

## Files

All files are in `logo/` (SVG, the source of truth) and `png/` (generated).

| File | Use |
|------|-----|
| `kibiina-icon-color-on-dark.svg`, `-on-light.svg` | The mark alone. Use under the minimum lockup size |
| `kibiina-horizontal-*.svg` | Icon left, wordmark right. Headers, README, email footers |
| `kibiina-vertical-*.svg` | Icon above wordmark. Squares, covers, posters |
| `*-mono-white.svg`, `*-mono-black.svg` | One colour only, where colour is not possible |
| `kibiina-app-icon.svg` | Rounded charcoal tile for app stores and the Home Screen |
| `kibiina-app-icon-maskable.svg` | Full-bleed version for Android adaptive icons; the mark stays inside the safe zone |
| `kibiina-favicon.svg` | Browser tab icon |
| `kibiina-og.svg` | Social preview, 1200 by 630 |
| `png/icon-*.png` | 16, 32, 48, 180, 192 and 512 px app icons, plus a 512 maskable |

The wordmark in every lockup is outlined artwork made from Clear Sans Bold, not live text. Do not rebuild a lockup from live text.

## Rules

Taken from the maintainers' logo guide and applied here.

- **Grounds.** Colour lockups on charcoal (`#231F20`), black or white only. On a mid-tone, a photograph or a brand colour fill, use a mono lockup.
- **Clear zone.** Keep one third of the mark's height empty on every side.
- **Minimum size.** Horizontal lockup 100 px wide on screen (25 mm in print). Vertical lockup 60 px (15 mm). Below that, the mark alone, down to 16 px.
- **Do not** recolour the seats, swap blue and green, move a seat, stretch or skew, add a gradient or outline, set the wordmark in another typeface, or use the wordmark without the mark.
- **Type.** Clear Sans (Apache 2.0). Headlines Clear Sans Bold, uppercase for posters only. Body in sentence case.
- **Voice.** Warm, plain and short. "We" and "you". No em dashes. No emoji. See that guide for the voice.
- **Colour.** `tokens.css` holds the values. Use `text-blue` and `text-green` for text on light grounds, because raw brand green and blue fail contrast on white. Never use colour alone to say a state: add a word or an icon.

## Regenerating

`scripts/brand/build-logos.py` redraws every SVG from the seat geometry and a Clear Sans Bold file. It needs `fonttools` and `brotli` for the font and `rsvg-convert` for the PNGs. Change the geometry in one place, run it, commit the output.

## Not done yet

- A print one-pager and a letterhead.
- An endorsement line has been left out on purpose. Kibiina is open source and not a company's product.
- A short motion version for the health meter.
- A check of the mark and the name with Luganda and Runyoro speakers (ADR-0001).
