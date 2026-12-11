package dev.beaw.hoard.ui.grid

import dev.beaw.hoard.core.ChildKind
import dev.beaw.hoard.core.GridChild
import dev.beaw.hoard.core.Place
import org.junit.Assert.assertEquals
import org.junit.Test

/** Folder tiles (docs/design/android-screens.md, "Collections and Tags"). */
class FolderTilesTest {
    @Test
    fun folder_columns_follow_the_width_as_the_design_says() {
        assertEquals(2, folderColumns(360f))
        assertEquals(3, folderColumns(412f))
        assertEquals(5, folderColumns(812f))
        assertEquals(6, folderColumns(920f))
        // Never none, however narrow.
        assertEquals(1, folderColumns(100f))
        assertEquals(1, folderColumns(0f))
    }

    @Test
    fun a_folder_tile_is_never_wider_than_160_dp() {
        for (w in 220..1600) {
            val columns = folderColumns(w.toFloat())
            val tile = (w - 32f - 8f * (columns - 1)) / columns
            assert(tile <= 160f + 1e-3f) { "$w dp: $tile" }
        }
    }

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
    fun folder_tiles_fill_rows_and_the_items_follow_each_on_its_own() {
        // 7 folder tiles, 3 across: rows of 3, 3 and 1; then 10 items.
        assertEquals(3, folderRows(7, 3))
        assertEquals(0, folderRows(0, 3))
        assertEquals(13, lazyCount(7, 10, 3))
        assertEquals(0, lazyToPosition(0, 7, 3))
        assertEquals(3, lazyToPosition(1, 7, 3))
        assertEquals(6, lazyToPosition(2, 7, 3))
        assertEquals(7, lazyToPosition(3, 7, 3))
        assertEquals(16, lazyToPosition(12, 7, 3))
    }

    @Test
    fun a_position_and_its_lazy_item_map_back_and_forth() {
        for (children in 0..8) for (columns in 1..4) for (position in 0..20) {
            val index = positionToLazy(position, children, columns)
            val back = lazyToPosition(index, children, columns)
            if (position < children) {
                assertEquals(position / columns * columns, back)
            } else {
                assertEquals(position, back)
            }
        }
        assertEquals(1, positionToLazy(4, 7, 3))
        assertEquals(3, positionToLazy(7, 7, 3))
        assertEquals(5, positionToLazy(9, 7, 3))
        // Without folder tiles the index is the position.
        assertEquals(42, positionToLazy(42, 0, 5))
    }

    @Test
    fun the_positions_in_view_are_those_of_the_lazy_items_in_view() {
        // Rows 1 to 3 of 7 folder tiles, 3 across, then the first item.
        assertEquals(3 to 5, positionsShown(1, 3, 7, 3))
        // Only folder rows: the last row holds one tile.
        assertEquals(0 to 7, positionsShown(0, 2, 7, 3))
        // Only items.
        assertEquals(10 to 4, positionsShown(6, 9, 7, 3))
        // Nothing but items in a place with no folder tiles.
        assertEquals(5 to 3, positionsShown(5, 7, 0, 4))
    }
}
