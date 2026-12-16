# The LilyForge mark

A quarter note written by hand that turns into an engraved one: the pen stroke at the top of the
stem straightens and settles into a stem of uniform weight, ending on an engraved notehead. The
dimension lines measure the note the way LilyPond does, in staff spaces: the stem is 3.5 spaces
from the centre of the head to its tip, and the head is 1.30 spaces wide and exactly one space high.

## Files

| File | Use |
| --- | --- |
| `mark.svg` | The mark on its own, for light backgrounds (README, documents). |
| `mark-dark.svg` | The same for dark backgrounds. |
| `icon.svg` | App icon on a square tile that fills the canvas: Windows and Linux, from 128 px up. |
| `icon-small.svg` | The simplified drawing for 64 px and below: no dimensions, heavier strokes. |
| `icon-macos.svg` | App icon on the macOS icon grid (an 824 px tile on a 1024 px canvas), from 128 px up. |
| `icon-macos-small.svg` | The simplified drawing on the macOS grid, for 64 px and below. |
| `social-preview.png` | The repository's social preview image (1280 × 640), set in the GitHub repository settings. |

Below 128 px the dimensions would only be noise, so every small size uses the simplified drawing.
The figures in the dimensions are drawn as strokes, so the mark depends on no font.

## Colours

| Role | Light | Dark |
| --- | --- | --- |
| Ink | `#16181d` | `#eceae3` |
| Dimensions (non-photo blue, the layout pencil of print production) | `#2b86c5` | `#6cb8ec` |
| Tile | `#f5f5f0` | `#f5f5f0` |

## Where the rendered files live

- App icons: `apps/lilyforge/src-tauri/icons/` (`icon.icns`, `icon.ico`, `32x32.png`,
  `128x128.png`, `128x128@2x.png`, `icon.png`). The `.icns` and `.ico` files carry the simplified
  drawing at 64 px and below and the full one above.
- Documentation site favicon: `docs/book/theme/favicon.svg` and `favicon.png`.

To regenerate them after changing a source file, render each SVG at 1024 px with a browser engine
(headless Chromium, for example), then downscale: `iconutil -c icns` builds the macOS file from
an `.iconset` folder, and ImageMagick (`magick 16.png 24.png … 256.png icon.ico`) builds the
Windows one.
