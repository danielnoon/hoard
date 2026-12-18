# 0079: A folder's walk takes only files with a media extension

- Date: 2026-12-18
- Status: Accepted

## Context

Hoard takes only media, in a fixed set of formats
([decision 0071](0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)). The library
judges a file by its contents after its commit and refuses anything else, and the
upload list fails that file's row with the reason. A folder of photos often holds files
that are not media (sidecars such as `.xmp` and `.aae`, `.json` from an export, notes),
and sending each one costs an upload, a probe and a failed row. The design had left open
what a folder's walk does with them; `vm-formats` settled it.

## Decision

Inside a folder, the core's walk takes only files whose extension, case ignored, is one
of a picture, a video or a sound (the set's and the convertible formats',
`walk::MEDIA_EXTENSIONS`). Any other file, one with no extension included, is passed over
and counted in the batch's `passed_over`; `measure_paths` counts the same way. A path the
user gives on its own is always sent, whatever its name, and the library judges it.

The owner chose this over the recommended option, passing over only a list of extensions
that are never media, and over sending every file for the library to refuse.

## Consequences

- A folder of photos with sidecars adds the photos alone, and no failed rows for the rest.
- A media file inside a folder with an unusual extension, or none, is skipped; the user
  adds it on its own. The count of files passed over is the only sign, and the apps show
  it with `gnome-formats` (and Android's adding, M4).
- The extension list must grow when a convertible format is added to the server.
