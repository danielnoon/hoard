# 0196: A saved slideshow's source is a reference

- Date: 2026-12-29
- Status: Accepted

## Context

A show plays a place, a tag, a collection, a search or a selection. Saved, it could keep a reference to what it played, which follows the library, or a list of its own of the items it held, which a slideshow would then need its own filing and ordering for. A selection is the one source that is nothing but a list.

## Decision

The owner chose a reference: a saved slideshow names All, the Inbox, a tag, a collection or a search, and plays whatever that holds when it is played. A selection is saved through a new regular collection, which the dialog names and makes, and the slideshow refers to that collection. A view has one source. The source of a saved slideshow is changed on its page, with a chooser of places, tags, collections and a typed search; the draft had no chooser and replaced a slideshow by saving a show under its name, and the owner chose the chooser and that a name in use is refused.

## Consequences

- A slideshow keeps no items, so every tool that files and orders a collection serves a hand-picked show, and none is built twice.
- Saving a selection needs the capabilities that make a collection and file into it as well, and leaves a collection in the tree that the person can see and change.
- A search and a sort that are stored are rewritten when a name in them changes, as a smart collection's are ([0188](0188-a-saved-query-is-rewritten-when-a-name-in-it-changes.md)).
- A tag merged into another is followed: the slideshow plays the tag it was merged into (the owner, at the review).
- A slideshow whose tag or collection is deleted stays, with no source, and plays nothing until it is given another source.
- Several sources in one view are not designed.
