package dev.beaw.hoard.ui.grid

import dev.beaw.hoard.core.ChildKind
import dev.beaw.hoard.core.GridChild
import dev.beaw.hoard.core.Place
import org.junit.Assert.assertEquals
import org.junit.Test

/** Folder tiles (docs/design/android-screens.md, "Collections and Tags"). */
class FolderTilesTest {
    @Test
    fun the_icon_is_the_kinds() {
        assertEquals(FolderIcon.Folder, folderIcon(ChildKind.REGULAR))
        assertEquals(FolderIcon.SmartFolder, folderIcon(ChildKind.SMART))
        assertEquals(FolderIcon.Tag, folderIcon(ChildKind.TAG))
        assertEquals(FolderIcon.Folder, folderIcon(ChildKind.OTHER))
    }

    @Test
    fun a_folder_tile_opens_a_tag_or_a_collection() {
        fun child(kind: ChildKind) = GridChild(7, "n", kind, 3uL)
        assertEquals(Place.Tag(7), placeOfChild(child(ChildKind.TAG)))
        for (kind in listOf(ChildKind.REGULAR, ChildKind.SMART, ChildKind.OTHER)) {
            assertEquals(Place.Collection(7), placeOfChild(child(kind)))
        }
    }

    @Test
    fun a_filler_follows_folder_tiles_that_leave_their_last_row_short() {
        assertEquals(0, fillerAfter(0, 3))
        assertEquals(0, fillerAfter(6, 3))
        assertEquals(0, fillerAfter(3, 3))
        assertEquals(1, fillerAfter(7, 3))
        assertEquals(1, fillerAfter(1, 3))
        // One column: every row is full.
        assertEquals(0, fillerAfter(5, 1))
    }

    @Test
    fun without_a_filler_the_lazy_index_is_the_position() {
        // 6 folder tiles, 3 across: no filler; the items follow at once.
        assertEquals(5, lazyToPosition(5, 6, 3))
        assertEquals(6, lazyToPosition(6, 6, 3))
        assertEquals(16, lazyToPosition(16, 6, 3))
        assertEquals(42, positionToLazy(42, 0, 5))
        assertEquals(6, positionToLazy(6, 6, 3))
    }

    @Test
    fun with_a_filler_the_items_are_one_lazy_item_later() {
        // 7 folder tiles, 3 across: the filler is lazy item 7, the first item 8 (position 7).
        assertEquals(6, lazyToPosition(6, 7, 3))
        assertEquals(7, lazyToPosition(7, 7, 3))
        assertEquals(7, lazyToPosition(8, 7, 3))
        assertEquals(16, lazyToPosition(17, 7, 3))
        assertEquals(6, positionToLazy(6, 7, 3))
        assertEquals(8, positionToLazy(7, 7, 3))
        assertEquals(10, positionToLazy(9, 7, 3))
    }

    @Test
    fun a_position_and_its_lazy_item_map_back_and_forth() {
        for (children in 0..8) for (columns in 1..4) for (position in 0..20) {
            assertEquals(position, lazyToPosition(positionToLazy(position, children, columns), children, columns))
        }
    }

    @Test
    fun the_positions_in_view_are_those_of_the_lazy_items_in_view() {
        // 6 folder tiles, 3 across, no filler: items 4 to 8 are tiles 4 and 5, then items.
        assertEquals(4 to 5, positionsShown(4, 8, 6, 3))
        // 7 folder tiles with a filler: the lazy items 5 to 9 are tiles 5 and 6, the filler
        // (the first item's position) and the items 7 and 8.
        assertEquals(5 to 4, positionsShown(5, 9, 7, 3))
        // The filler alone, first and last in view: the first item's position.
        assertEquals(7 to 1, positionsShown(7, 7, 7, 3))
        // The filler first in view.
        assertEquals(7 to 2, positionsShown(7, 9, 7, 3))
        // The filler last in view.
        assertEquals(4 to 4, positionsShown(4, 7, 7, 3))
        // Only folder tiles.
        assertEquals(0 to 7, positionsShown(0, 6, 7, 3))
        // Nothing but items in a place with no folder tiles.
        assertEquals(5 to 3, positionsShown(5, 7, 0, 4))
    }

    @Test
    fun a_column_change_keeps_the_tile_in_view() {
        // 7 folder tiles, 40 items. 3 across: filler; the lazy item 20 is position 19.
        // At 7 across the filler is gone.
        assertEquals(positionToLazy(19, 7, 7), columnChangeTarget(20, 7, 3, 7))
        assertEquals(19, lazyToPosition(columnChangeTarget(20, 7, 3, 7), 7, 7))
        // The filler in view keeps the first item in view.
        assertEquals(positionToLazy(7, 7, 4), columnChangeTarget(7, 7, 3, 4))
        // 6 children: no filler at 3 columns, one at 4. Items shift by one lazy item.
        assertEquals(6, columnChangeTarget(6, 6, 3, 3))
        assertEquals(7, columnChangeTarget(6, 6, 3, 4))
        assertEquals(6, columnChangeTarget(7, 6, 4, 3))
        // An item past the filler at both counts keeps its position.
        assertEquals(positionToLazy(9, 7, 3), columnChangeTarget(positionToLazy(9, 7, 4), 7, 4, 3))
        assertEquals(10, columnChangeTarget(10, 7, 4, 3))
        // A tile in the folder tiles stays at its index.
        assertEquals(2, columnChangeTarget(2, 7, 3, 5))
    }

    @Test
    fun a_folder_tile_is_in_one_of_two_styles_by_its_width() {
        val large = folderStyle(100)
        assertEquals(FolderStyle(32, FolderText.Body, 8), large)
        assertEquals(large, folderStyle(240))
        assertEquals(FolderStyle(24, FolderText.Label, 4), folderStyle(99))
        assertEquals(folderStyle(99), folderStyle(0))
    }
}
