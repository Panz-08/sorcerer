# Changelog

All notable changes to Sorcerer are documented here.

## [0.2.0] — 2026-12-13

### Added

- `sorce shrink` (`sh`) compresses images so they stay below a maximum file
  size. It flattens alpha onto white, applies an optional `--max-dim`
  downscale, then binary-searches JPEG quality (down to `--min-quality`) and
  progressively downscales until the target fits or the short side reaches
  64 px.
- `sorce shrink --to avif` uses the same quality search and downscaling with
  the native AVIF encoder.
- `sorce shrink -r/--recursive` walks directories and only picks up image
  files, so mixed folders no longer fail on documents or media.
- Human readable `--max` sizes: `500kb`, `900k`, `1.5mb`, `2M`, `750000`
  (K/M are binary).
- Default `<stem>.min.jpg` / `<stem>.min.avif` output, `-o` file or directory
  targets, atomic writes, overwrite protection, dry-run planning, and
  before/after byte summaries with percentage reduction.
- Unit and end-to-end coverage for size parsing, the shrink core, default
  naming, AVIF output, recursive collection, and invalid targets.

### Fixed

- Video→video conversions now honour `--resize`, `--rotate`, `--flip` and
  `--grayscale`; GIF conversions keep those transforms alongside the palette
  pipeline. Audio sources only accept audio targets and fail with a clear
  message instead of running a doomed ffmpeg command.
- ffmpeg, Ghostscript and the JXL/WebP encoders write to a temporary file and
  only replace the destination on success, so a failed conversion no longer
  deletes or truncates an existing output.
- PDF rendering into several chunks (non-contiguous page selections) no longer
  mixes page numbers or lets one chunk overwrite another, including the
  Ghostscript fallback which numbers pages from 1 per invocation.
- Office→CSV/TXT conversions honour the requested target filter instead of
  always asking LibreOffice for plain text.
- HTML→text keeps literal `&`/`<` characters, decodes entities and unknown
  entities without dropping the following text, and skips `<script>`/`<style>`
  content reliably.
- `sorce m`, `sorce i` and `sorce f` are recognised as subcommand aliases
  instead of being treated as file names for `convert`.
- Error tails from external tools no longer panic when the cut lands inside a
  multi-byte UTF-8 character.
- Merging PDFs together with images always uses the PDF unite path instead of
  the image-only writer.

## [0.1.0] — 2026-11-16

### Added

- Initial release of **Sorcerer** (`sorce`) by **Panz-08**.
- Full-screen ratatui interface with file browser, image/PDF/SVG/text/video
  previews, settings panel, conversion queue, and progress reporting.
- Native conversion engine:
  - raster images via the `image` crate (decode, resize, rotate, flip,
    grayscale, background flattening, encode);
  - SVG rendering through resvg / usvg / tiny-skia;
  - dependency-free PDF writer for images and text;
  - Markdown, HTML, and plain-text conversion.
- External backend integration:
  - Poppler for PDF rendering, text extraction, merging, and splitting;
  - Ghostscript and MuPDF as PDF render fallbacks;
  - LibreOffice headless for office document conversions;
  - ffmpeg / ffprobe for video, audio, GIF, and frame extraction.
- CLI commands: `convert`, `batch`, `merge`, `inspect`, `formats`, `doctor`,
  `tui`, and `completions`.
- Bare invocation (`sorce photo.jpg -o photo.png`) is treated as `convert`.
- Parallel batch conversion with configurable worker count.
- PDF page selection (`all`, `1`, `2-5`, `1,3,7-9`, `10-`).
- Output collision protection, dry-run planning, JSON inspection output, and
  shell completion generation.
- MIT license.

[0.2.0]: https://github.com/Panz-08/sorcerer/releases/tag/v0.2.0
[0.1.0]: https://github.com/Panz-08/sorcerer/releases/tag/v0.1.0
