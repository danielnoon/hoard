# 0145: A picture is edited in a mode of the viewer

- Date: 2026-12-29
- Status: Accepted

## Context

Rotate and crop were on the roadmap with no screen. Turning could act at once, as
moving an item to the Trash does, or wait for a Save, as cropping must.

## Decision

The owner chose the recommended option on 2026-12-29: Rotate and Crop in the item menu
turns the viewer into an editor that holds every tool. Nothing changes until Save, and
one Save makes one version however many steps it took.

Over quarter turns that act at once from the menu and keys, with cropping alone in a
mode: quicker for one sideways scan, and every turn a write and a version.

## Consequences

- Turning one picture takes entering the editor and saving.
- The viewer has a second state in which pages do not turn and the details are closed.
- Leaving with changes asks first.
