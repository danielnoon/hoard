# 0128: A library on Windows has its folder's permissions

- Date: 2026-12-28
- Status: Accepted

## Context

On Unix the server makes a library's folders and files readable by its own user only, and
a stored blob read-only. Windows has access lists in place of modes. A folder in the user's
profile, or in the app's own data, is closed to the PC's other users already; one elsewhere,
on a second disk say, often is not. A file marked read-only there cannot be renamed over or
deleted.

## Decision

The owner's choice, 2026-12-28, over an access list set on the library: the server sets
nothing. A library has the permissions of the folder it is in, and a blob is not marked
read-only.

## Consequences

- Moving, sharing or backing up a library's folder works as the user expects of any folder.
- A library put outside the profile may be readable by the PC's other users. An app that
  lets a person choose the folder has to say so.
