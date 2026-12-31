# 0207: Sharing and adding a device are in Library Settings

- Date: 2026-12-30
- Status: Accepted

## Context

M2 built Share With Other Devices as a dialog of its own, for an admin: the switch that opens the library to the network, its addresses, and an add-a-device code ([decision 0024](0024-gnome-m2-gains-search-and-sharing.md)). M3's Library Settings is for everyone, and holds each person's devices, people and invites, which all need the same switch and the same kind of code. Someone who is not an admin may add a device of their own and had no screen for it.

## Decision

The owner chose to fold the dialog into Library Settings: a Sharing group for an admin, and Add a Device as a page under Your Devices for every role. The main menu's item and Preferences' row stay and open Library Settings there.

## Consequences

- One home for devices, people, invites and sharing. A built dialog is rebuilt as a group and a page, by `gnome-settings-devices`; until then it stays as it is.
- The switch is offered only on the computer that holds the library. From another device, turning sharing off would cut that device off with no way back.
- The add-a-device code is asked of the active library, not of the bundled one alone.
