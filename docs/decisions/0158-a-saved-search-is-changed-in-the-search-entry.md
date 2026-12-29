# 0158: A saved search is changed in the search entry

- Date: 2026-12-28
- Status: Accepted

## Context

A smart collection keeps a query and a sort, and the library lets both be changed. Where a person changes them was open.

## Decision

The owner chose the recommended option: Edit Search… in the collection's menu puts its saved search into the window's search entry, with suggestions and the results following as it is typed. The row above the results says which collection is being edited, with Save and Cancel, and the order in force is saved with the query. A dialog with a text entry and no results was the alternative.

## Consequences

- Editing a saved search is a search like any other, in Back too, until it is saved or cancelled.
- A saved search is edited as the whole library's: its scope is in its text.
