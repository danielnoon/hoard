# 0067: Android's media session publishes only what anyone may read

- Date: 2026-12-15
- Status: Accepted

## Context

Playing with Hoard out of sight needs Android's media controls (the notification, the lock
screen, headphone and Bluetooth buttons), so the player's session is opened to the system
through the framework session inside it. The review of `android-playback` had already found
the device's token riding in a media item, readable by any app that connected.

Media3 1.11.1's source (read 2026-12-15) shows that the framework session inside a Media3
session publishes the current item's media id, its `MediaMetadata` text fields, its artwork
URI and bitmap, the text and number values of its metadata extras, its request metadata's
URI, and, when the notification's controller may read the timeline, the queue. It does so
whatever `onConnect` decides, to any app that holds the session's token: in practice the
system, Bluetooth, a car and apps the user lets read notifications. Rejecting a controller
stops its commands, not its reading. The item's own URI (`localConfiguration`) is never
published, and is stripped from items sent to Media3 controllers in other processes. A Media3
controller that a token holder connects is admitted by the library version it states, its
own word, and is sent the player's error, whose bundle (`PlaybackException.toBundle`) holds
the cause's class and message; a network error's cause names the library's address.

## Decision

What the session holds is treated as public. A media item carries the file's and the
subtitles' URLs only in its local configuration, and otherwise only the title, the
library's name and the media type, with no extras, no request metadata and no artwork URI;
the cover or thumbnail is fetched by the app with its own headers and handed over as bytes,
and the session's bitmap loader refuses every URI. Headers stay in the app's process
(`PlaybackFiles`). The session's player reports each error with only its code and Media3's
own top-level message, with no cause and no extras. The notification's controller gets no
timeline, so no queue is published.

The `MediaSessionService` is not exported, so no other app binds to it or sends it media
buttons; who can reach the session is the app and the holders of the framework session's
token, which Android hands out. The service gives its session only to the app's own package
under its uid and to Media3's stand-in for a framework browser.

Commands are admitted separately (owner, 2026-12-15): Media3 controllers only from the app's
own package under its uid; a controller through the framework session, of any package, may
play, pause and seek and nothing that sets an item; anything else is rejected. There is no
media button receiver and no playback resumption.

## Consequences

Bluetooth, a car and the lock screen work without Hoard knowing which apps they are. Any app
allowed to read notifications can see what is playing in Hoard (its title, the library's
name, the cover), as with any media app; nothing it can read reaches the library. Anything
added to a media item later (chapters, a description, a link) must pass the same test:
would it be safe for any app to read? Android Auto, Wear and playback resumption are not
offered; adding them means admitting foreign Media3 controllers, which see the whole item
except its URI, and is a new decision.
