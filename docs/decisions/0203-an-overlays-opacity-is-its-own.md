# 0203: An overlay's opacity is its own

- Date: 2026-12-29
- Status: Accepted

## Context

Decision 0186 said overlay layers show at half opacity. The recommendation was to keep that fixed.

## Decision

The owner chose that each overlay has an opacity of its own, from 10 to 90 percent, starting at 50. This changes that one line of 0186.

## Consequences

- An overlay's options gain a row, and a saved view a number.
- Fully opaque and fully clear are left out: the first is a tile, the second is nothing.
