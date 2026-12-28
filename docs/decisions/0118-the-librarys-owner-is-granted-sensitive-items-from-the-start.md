# 0118: The library's owner is granted sensitive items from the start

- Date: 2026-12-28
- Status: Accepted

## Context

Seeing sensitive items takes an admin's grant to the user and the user's own switch on
each device ([auth.md](../design/auth.md#sensitive-items)). A library's owner was created
without the grant, and the screen that grants belongs to
`design-gnome-library-settings`, which is designed and built after the selection.
[Decision 0116](0116-the-switch-that-shows-sensitive-items-is-designed-with-marking-them.md)
puts the device's switch in Preferences, shown once the user is granted. Until an app
could grant, the switch would show to nobody, and an owner who marked items sensitive
from the GNOME app could not see them again from it.

## Decision

The owner chose this on 2026-12-28, over leaving the owner ungranted until library
settings are built (the recommended option): the library's owner is granted sensitive
items from the start. A new library's owner is created with the grant, and a migration
grants it once to the owner of a library that already exists.

## Consequences

- The device's switch stays off by default, the owner's local device included, so a
  library shows no sensitive item until its owner turns the switch on.
- It is an ordinary grant afterwards: an admin may withdraw it, and the migration does
  not give it back.
- Marking an item sensitive from the computer that holds the library has an Undo once
  the switch is on, and asks first while it is off.
- Every other user is still granted by an admin, which no app can do until library
  settings are built.
- The server's slice `grid-answers` builds it, ahead of the app's switch.
