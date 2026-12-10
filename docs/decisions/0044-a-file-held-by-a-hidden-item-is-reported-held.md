# 0044: A file held by an item the uploader cannot see is reported as held

- Date: 2026-12-09
- Status: Accepted

## Context

Adding a file whose bytes already back an item makes no new item: the add is applied to
the existing one and the uploader is shown it
([data-model.md](../design/data-model.md#duplicates)). Planning `ingest-commit`, three
cases were open: the match is in the Trash, the match is only an attachment, and the
match is a sensitive item the uploader does not see. For the last, the orchestrator
recommended treating it as no match and making a new, ordinary item, which tells the
uploader nothing about the hidden item at the cost of a second, visible item for the
same file.

## Decision

Owner's choices, 2026-12-09:

- A match the uploader cannot see is reported as held (`hidden`), naming no item, and
  nothing of the add is applied to it. This went against the recommendation.
- A match in the Trash is restored, with the add applied to it (`restored`).
- Only a page's version counts as a match; an attachment does not.

## Consequences

- No second item is made for a file a hidden item holds, so marking something sensitive
  does not let a copy of it appear in everyone's grid through someone's add.
- The uploader learns that some item they cannot see holds the bytes they already have.
  Nothing else about it (its ID, tags, collections) is told, and nothing is changed on it.
- The add's tags and collections are lost for that file; the app's row says "Already in
  the library" with no Show ([interaction.md](../design/interaction.md#adding-files)).
- Re-adding a deleted file brings the item back from the Trash rather than making a new
  one beside it.
