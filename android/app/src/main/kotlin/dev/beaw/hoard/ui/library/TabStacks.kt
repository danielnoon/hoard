// The four places' back stacks, with no Android types so host tests run them
// (docs/design/android.md, "The app's structure"; docs/design/android-screens.md, "Back"
// and "Opening the app").
package dev.beaw.hoard.ui.library

import dev.beaw.hoard.core.PathStep
import dev.beaw.hoard.core.Place

/** What a tap on a tab of the navigation did: the stacks after it, and whether to scroll to the top. */
data class Tapped(val stacks: TabStacks, val scrollToTop: Boolean)

/**
 * Each of the four places' own back stack, and the tab shown. Every stack starts at its
 * tab's top place ([placeOf]) and holds the places opened inside it, nearest last.
 */
data class TabStacks(val tab: PlaceTab, val stacks: Map<PlaceTab, List<Place>>) {
    /** The shown tab's stack. */
    val stack: List<Place> get() = stacks.getValue(tab)

    /** The place on screen. */
    val shown: Place get() = stack.last()

    /** Every place on any stack: the grids to keep. */
    val places: Set<Place> get() = stacks.values.flatten().toSet()

    /**
     * Opens [place] on the shown tab; when it is already on the stack the stack is cut back to it. A tap on a tile of a page
     * that is leaving gives that page as [from]: it opens nothing, so one tap opens one level
     * however fast it is repeated.
     */
    fun open(place: Place, from: Place? = null): TabStacks {
        if (from != null && from != shown) return this
        // A place already on the stack is returned to, not stacked a second time.
        val at = stack.indexOf(place)
        return if (at >= 0) withStack(tab, stack.take(at + 1)) else withStack(tab, stack + place)
    }

    /**
     * Back: up one level; at a top level other than All, All; at All's top, null, and the
     * app is left. [from] as for [open].
     */
    fun back(from: Place? = null): TabStacks? = when {
        from != null && from != shown -> this
        stack.size > 1 -> withStack(tab, stack.dropLast(1))
        tab != PlaceTab.All -> copy(tab = PlaceTab.All)
        else -> null
    }

    /**
     * A tap on [target] in the navigation: another tab shows with its stack as it was; the
     * shown tab deeper than its top goes to its top; at its top it asks for a scroll to the
     * top, which is an outcome and not state.
     */
    fun tap(target: PlaceTab): Tapped = when {
        target != tab -> Tapped(copy(tab = target), false)
        stack.size > 1 -> Tapped(withStack(tab, stack.take(1)), false)
        else -> Tapped(this, true)
    }

    /**
     * [place], the nested place the app opened at, has [path] for its ancestors (nearest
     * last): they go between the tab's top and it, once, and the shown place does not move.
     */
    fun withPath(place: Place, path: List<PathStep>): TabStacks {
        val own = tabOf(place)
        val at = stacks.getValue(own).indexOf(place)
        // Only while nothing lies between the top and the place: a second call changes nothing.
        if (at != 1 || path.isEmpty()) return this
        val ancestors = path.map { step -> if (place is Place.Tag) Place.Tag(step.id) else Place.Collection(step.id) }
        val list = stacks.getValue(own)
        return withStack(own, list.take(1) + ancestors + list.drop(1))
    }

    /** [place], the place kept, answered `Gone` or `NotAllowed`: its tab goes back to its top, and All is shown if that tab was. */
    fun lost(place: Place): TabStacks {
        val own = tabOf(place)
        val reset = withStack(own, stacks.getValue(own).take(1))
        return if (tab == own) reset.copy(tab = PlaceTab.All) else reset
    }

    private fun withStack(of: PlaceTab, list: List<Place>) = copy(stacks = stacks + (of to list))

    /** The stacks as a list of strings, for `rememberSaveable`: the tab, then one string for each tab's stack. */
    fun encode(): List<String> =
        listOf(tab.name) + PlaceTab.entries.map { t -> stacks.getValue(t).joinToString(",") { token(it) } }

    companion object {
        /** Every tab at its top, All shown. */
        fun fresh() = TabStacks(PlaceTab.All, PlaceTab.entries.associateWith { listOf(placeOf(it)) })

        /** The stacks of an app that opens at [place]: a nested place has its tab's top beneath it. */
        fun restore(place: Place?): TabStacks {
            place ?: return fresh()
            val own = tabOf(place)
            val top = placeOf(own)
            val stack = if (place == top || place == Place.Trash) listOf(top) else listOf(top, place)
            val base = fresh()
            return base.copy(tab = own, stacks = base.stacks + (own to stack))
        }

        /** What [encode] made, or null for anything else. */
        fun decode(list: List<String>): TabStacks? {
            val tab = PlaceTab.entries.firstOrNull { it.name == list.firstOrNull() } ?: return null
            if (list.size != PlaceTab.entries.size + 1) return null
            val stacks = HashMap<PlaceTab, List<Place>>()
            for ((i, t) in PlaceTab.entries.withIndex()) {
                val places = list[i + 1].split(",").map { placeOfToken(it) ?: return null }
                if (places.first() != placeOf(t) || places.any { tabOf(it) != t }) return null
                stacks[t] = places
            }
            return TabStacks(tab, stacks)
        }
    }
}

/** The tab a place belongs to; the Trash, as nothing else in M2, is All's. */
fun tabOf(place: Place): PlaceTab = when (place) {
    Place.Inbox -> PlaceTab.Inbox
    Place.Collections, is Place.Collection -> PlaceTab.Collections
    Place.Tags, is Place.Tag -> PlaceTab.Tags
    Place.All, Place.Trash -> PlaceTab.All
}

/** A place as a string without commas: what a saved stack and a back stack key hold. */
fun token(place: Place): String = when (place) {
    Place.All -> "all"
    Place.Inbox -> "inbox"
    Place.Trash -> "trash"
    Place.Collections -> "collections"
    Place.Tags -> "tags"
    is Place.Collection -> "collection:${place.id}"
    is Place.Tag -> "tag:${place.id}"
}

/** The place [token] made, or null. */
fun placeOfToken(token: String): Place? = when {
    token == "all" -> Place.All
    token == "inbox" -> Place.Inbox
    token == "trash" -> Place.Trash
    token == "collections" -> Place.Collections
    token == "tags" -> Place.Tags
    token.startsWith("collection:") -> token.removePrefix("collection:").toLongOrNull()?.let { Place.Collection(it) }
    token.startsWith("tag:") -> token.removePrefix("tag:").toLongOrNull()?.let { Place.Tag(it) }
    else -> null
}
