# 0175: A page's versions are switched over the media and managed in the details

- Date: 2026-12-28
- Status: Accepted

## Context

A page can hold several versions, one the default
([data-model.md](../design/data-model.md#items-and-their-files)). No screen showed any
but the default, and rotate and crop will make versions.

## Decision

The owner chose both places on 2026-12-28: a control over the media, beside the page
count, that says which version of how many is shown and lists them; and a Versions
section in the details, where they are also managed.

The recommendation was the details alone, to put nothing new over the media. The owner
took the control as well, for flipping between renditions.

## Consequences

- A page with more than one version has one more control over it.
- The same actions are in two places and must agree.
- A page of one version shows neither.
