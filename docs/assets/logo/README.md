# Naka logo

> Status: Current · Last updated: 2026-12-22

The mark is a road running through a checkpoint. A call comes in on the left, passes through the booth, and leaves on the right in orange: checked. It is the whole idea of Naka in one shape, and it stays readable down to a 16 px browser tab.

## Files

The logo files are plain SVG, so they stay sharp at any size. The word "naka" and the social preview text are drawn as shapes, so no font has to be installed.

| File | Use it for |
| --- | --- |
| [naka-lockup.svg](naka-lockup.svg) | Mark and word, on light backgrounds (README, docs, slides) |
| [naka-lockup-dark.svg](naka-lockup-dark.svg) | Mark and word, on dark backgrounds |
| [naka-mark.svg](naka-mark.svg) | Mark alone on light backgrounds, and favicons |
| [naka-mark-dark.svg](naka-mark-dark.svg) | Mark alone on dark backgrounds |
| [naka-icon.svg](naka-icon.svg) | Square app icon on a dark tile (GitHub avatar, social cards) |
| [naka-social-preview.png](naka-social-preview.png) | The repo's social preview, 1280 × 640 (see below) |
| [naka-social-preview.svg](naka-social-preview.svg) | Source of the social preview, to edit and export again |

In a GitHub README, use a `<picture>` element so the right version shows in light and dark mode, as the top of the [README](../../../README.md) does.

## Social preview

The social preview is the picture shown when someone shares a link to the repo, for example on X, LinkedIn or Slack. GitHub has no API for it, so a maintainer uploads it by hand: in the repo, open **Settings**, find **Social preview**, click **Edit**, then **Upload an image** and pick `naka-social-preview.png`. It only shows once the repo is public.

To change it, edit `naka-social-preview.svg` and export it again as a 1280 × 640 PNG under 1 MB, keeping the text away from the edges.

## Colours

| Name | Hex | Used for |
| --- | --- | --- |
| Ink | `#15171E` | The booth, the road in, and the word on light backgrounds |
| Paper | `#F5F2EA` | The same parts on dark backgrounds |
| Signal orange | `#E5532D` | The checked road out, on light backgrounds |
| Signal orange (dark) | `#F26A43` | The checked road out, on dark backgrounds |

## Using it

- Keep the orange on the right-hand road only. It means "checked", so don't use it for the booth or the word.
- Don't stretch, rotate, outline or add effects to the mark.
- Leave clear space around it at least as wide as the road is thick.
- Below 24 px, use the mark alone, not the mark and word.

The word is set in Inter Display, which is free to use under the SIL Open Font License.
