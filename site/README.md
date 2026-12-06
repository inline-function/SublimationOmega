# Sublimation Omega website

Static, dependency-free showcase site generated from the repository.

## Build

```powershell
node scripts/build-site.js
```

Output goes to `site/dist/` (ignored by git).

For a local preview:

```powershell
node scripts/build-site.js
node scripts/serve-site.js
```

Then open <http://localhost:4173/>.

## GitHub Pages

The site is designed for the project page at
<https://inline-function.github.io/SublimationOmega/>. The workflow
`.github/workflows/pages.yml` builds with:

```text
SITE_BASE=/SublimationOmega/
SITE_ORIGIN=https://inline-function.github.io
```

Enable it once in **Settings → Pages → Source: GitHub Actions**.

## What is generated

- Landing page with the pixel terminal, proof panel and feature sections.
- `/docs/zh/...` and `/docs/en/...` from `wiki/`.
- `/examples/...` from `examples/`, including source and real `expected.txt`.
- `search-index.json`, `sitemap.xml`, `robots.txt`, `404.html`.

## Font

The site uses GNU Unifont, subset to the characters used by the wiki and
examples. The font is licensed under the SIL Open Font License 1.1; see
`site/assets/fonts/UNIFONT-OFL-1.1.txt` and `UNIFONT-README.txt`.

To regenerate the subset:

```powershell
# download unifont-16.0.04.otf from https://ftp.gnu.org/gnu/unifont/
# collect characters from wiki/, examples/ and the site copy
pyftsubset unifont.otf --text-file=chars.txt --flavor=woff2 `
  --output-file=site/assets/fonts/unifont-subset.woff2
```

## Structure

```text
site/
  assets/          # CSS, JS, font, icons, OG image
  data/            # example tags and featured flags
  dist/            # generated (ignored)
scripts/
  build-site.js    # generator
  serve-site.js    # local preview server
  lib/             # Markdown, highlighting, wiki/examples loaders
```