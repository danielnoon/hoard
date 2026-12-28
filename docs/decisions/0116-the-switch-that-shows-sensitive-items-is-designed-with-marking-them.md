# 0116: GNOME's switch that shows sensitive items is designed with marking them

- Date: 2026-12-28
- Status: Accepted

## Context

Seeing sensitive items takes two switches: an admin's grant to the user, and the user's
own choice per device ([auth.md](../design/auth.md#sensitive-items)). The roadmap gave
the grant to `design-gnome-library-settings` and left the device's switch, which
[gnome-screens.md](../design/gnome-screens.md#preferences) says M3 adds to Preferences,
to no slice by name. `design-gnome-selection` designs marking.

## Decision

The owner chose the recommended option on 2026-12-28, over designing the switch beside
the grant: "Show sensitive items on this computer" is designed in
`design-gnome-selection`, in Preferences, and shows once the user has been granted
sensitive items.

## Consequences

- Marking and seeing again are built together: without the switch nothing marked from
  GNOME could be seen again from GNOME.
- Until `design-gnome-library-settings` is built there is no screen that grants.
  [Decision 0118](0118-the-librarys-owner-is-granted-sensitive-items-from-the-start.md)
  grants the library's owner from the start, so the switch has someone to show to.
- The switch follows the grant at once, as every ability follows `me_changed`.
